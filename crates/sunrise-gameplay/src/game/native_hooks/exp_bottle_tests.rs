//! `exp_bottle` sees the thrown stack and sets the experience before its orbs spawn, without
//! moving the level's random sequence (prepared resources).
use crate::game::native_entity_refs::tests::with_game_at;
use crate::game::server_side::ServerTurn;
use mod_api::{ExpBottleEvent, Hooks, ModEntry, ServerHost};
use std::sync::{Arc, Mutex};
use sunrise_core::geometry::{Direction, Vec3};
use sunrise_core::nbt::Tag;
use sunrise_core::random::{LegacyRandom, LevelRandom, RandomSource};
use sunrise_items::items::ItemStack;
use sunrise_level::chunk::Chunk;
use sunrise_sim::entities::ExperienceOrb;

/// What a listener saw: the position, the item and count, its `custom_data`, the experience.
type Seen = Arc<Mutex<Vec<([f64; 3], u32, Option<Tag>, i32)>>>;

/// Records every bottle and awards its own amount instead of the roll when it has one.
struct Listener(Option<i32>, Seen);
#[mod_api::__subscriptions]
impl Hooks for Listener {
    fn exp_bottle(&self, _: &mut dyn ServerHost, event: &mut ExpBottleEvent<'_>) {
        let bottle = mod_api::__private::item_key("minecraft:experience_bottle");
        assert_eq!(Some(event.stack.item()), bottle);
        let patch = event.stack.components();
        let data = patch.and_then(|p| p.as_nbt().get_str("minecraft:custom_data").cloned());
        self.1
            .lock()
            .unwrap()
            .push((event.pos, event.stack.count(), data, event.experience));
        if let Some(amount) = self.0 {
            event.experience = amount;
        }
    }
}

fn with_listener(
    amount: Option<i32>,
    test: impl FnOnce(),
) -> Vec<([f64; 3], u32, Option<Tag>, i32)> {
    let seen = Seen::default();
    let listener = Box::new(Listener(amount, seen.clone()));
    mod_platform::testing::with_mods(vec![ModEntry::new("bottles", listener)].into(), test);
    let seen = seen.lock().unwrap();
    seen.clone()
}

fn tagged_bottle() -> (ItemStack, Tag) {
    let data = Tag::compound([("strength", Tag::Int(4))]);
    let mut bottle = ItemStack::new("minecraft:experience_bottle", 1);
    bottle
        .data_mut()
        .set_loot_component("minecraft:custom_data", &Some(data.clone()));
    (bottle, data)
}

fn orb_points(lp: &ServerTurn) -> i32 {
    let orbs = lp.common.lv.bodies.orbs.iter();
    orbs.map(|(_, orb)| orb.value * orb.count as i32).sum()
}

fn seed_level_random(lp: &mut ServerTurn) {
    *lp.common.lv.world.random.get_mut() = LevelRandom::for_level(LegacyRandom::new(7));
}

/// The awarded points and the level's next draw after `ThrownExperienceBottle.onHit` with
/// `amount` for the roll of `3 + nextInt(5) + nextInt(5)`: one `nextInt(40)` for each orb.
fn vanilla(amount: impl FnOnce(i32) -> i32) -> (i32, i32, i32) {
    let mut random = LegacyRandom::new(7);
    let mut five = || random.next_int_bound(5).unwrap();
    let roll = 3 + five() + five();
    let points = amount(roll).max(0);
    let mut left = points as u32;
    while left > 0 {
        left -= ExperienceOrb::split(left);
        random.next_int_bound(40).unwrap();
    }
    (roll, points, random.next_int_bound(1000).unwrap())
}

#[test]
#[ignore = "daily"]
fn a_listener_sets_the_points_after_the_roll_and_before_the_orbs() {
    let root = crate::prepared_test_root::prepared_root(&[]);
    with_game_at(root, |game| {
        game.with_turn(|game, lp| {
            let chunk = Chunk::empty(0, 0);
            lp.common.lv.world.chunks.insert((0, 0), Arc::new(chunk));
            let (bottle, data) = tagged_bottle();
            let mut x = 0.5;
            // The points spawned and the level's next draw, for one bottle breaking.
            let mut splash = |face| {
                x += 3.0;
                let before = orb_points(lp);
                seed_level_random(lp);
                let at = Vec3::new(x, 70.5, 8.5);
                let motion = Vec3::new(0.0, 0.0, 1.0);
                game.experience_bottle_splash(lp, &bottle, at, face, false, motion);
                let next = lp.common.lv.world.random.get_mut().next_int_bound(1000);
                (orb_points(lp) - before, next.unwrap())
            };
            // No mod listens: vanilla's roll, from vanilla's draws.
            let (roll, points, next) = vanilla(|roll| roll);
            assert_eq!(points, roll);
            assert_eq!(splash(Some(Direction::Up)), (points, next));
            // A listener that changes nothing changes nothing.
            let seen = with_listener(None, || assert_eq!(splash(None), (points, next)));
            assert_eq!(seen, [([6.5, 70.5, 8.5], 1, Some(data), roll)]);
            // Its own amount spawns instead, more or less or none.
            for amount in [50, 1, 0, -5] {
                let (_, points, next) = vanilla(|_| amount);
                let seen = with_listener(Some(amount), || {
                    assert_eq!(splash(None), (points, next), "{amount}");
                });
                assert_eq!(seen[0].3, roll, "the listener sees the roll");
            }
        })
    });
}

#[test]
#[ignore = "daily"]
fn a_thrown_bottle_brings_its_components_to_the_listener() {
    use crate::game::server_side::potions_server::thrown_projectile;
    let root = crate::prepared_test_root::prepared_root(&[]);
    with_game_at(root, |game| {
        game.with_turn(|game, lp| {
            let chunk = Chunk::empty(0, 0);
            lp.common.lv.world.chunks.insert((0, 0), Arc::new(chunk));
            let registry = &game.pack.assets.registry;
            let stone = registry.default_state("minecraft:stone").unwrap();
            lp.common.lv.world.set(8, 64, 8, stone).unwrap();
            let (bottle, data) = tagged_bottle();
            let mut throw = || {
                let shot = thrown_projectile(bottle.clone(), Vec3::new(8.5, 66.0, 8.5), false);
                let own = sunrise_sim::save::Constructed::fresh();
                game.add_fresh_projectile(lp, shot, Vec3::new(0.0, -1.0, 0.0), own)
                    .unwrap();
                for _ in 0..5 {
                    game.tick_projectiles(lp).unwrap();
                }
                orb_points(lp)
            };
            let seen = with_listener(Some(0), || assert_eq!(throw(), 0, "suppressed"));
            let [(pos, 1, Some(seen_data), roll)] = &seen[..] else {
                panic!("one bottle broke once: {seen:?}");
            };
            assert_eq!(*seen_data, data);
            assert!((3..=11).contains(roll), "{roll}");
            assert!((pos[1] - 65.0).abs() < 1.0e-6, "on the stone: {pos:?}");
            with_listener(Some(20), || assert_eq!(throw(), 20));
        })
    });
}
