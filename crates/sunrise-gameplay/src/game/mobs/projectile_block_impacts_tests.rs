use crate::game::native_entity_refs::tests::with_game;
use std::sync::Arc;
use sunrise_core::geometry::Vec3;
use sunrise_gameplay_common::game::creatures::SpawnSite;
use sunrise_sim::entities::arrows::OwnerLookup as _;
use sunrise_sim::mobs::spawn_rules::Reason;
use sunrise_sim::projectiles::{Projectile, ProjectileKind};

const POS: [i32; 3] = [1, 64, 1];

/// The block a projectile of `kind` with `fire` ticks left leaves of `block`, and how many TNT are primed.
fn hit(
    game: &mut crate::game::ServerGame<'_>,
    lp: &mut crate::game::server_side::ServerTurn,
    kind: ProjectileKind,
    fire: i32,
    block: &str,
    set: &[(&str, &str)],
) -> (String, usize) {
    let registry = game.common.pack.assets.registry;
    let state = registry.default_state(&format!("minecraft:{block}"));
    let mut state = registry.state(state.unwrap()).unwrap().clone();
    for (key, value) in set {
        state.properties.insert((*key).into(), (*value).into());
    }
    let state = registry.resolve(&state).unwrap();
    lp.common
        .lv
        .world
        .set(POS[0], POS[1], POS[2], state)
        .unwrap();
    let mut p = Projectile::new(kind, Vec3::new(1.5, 65.0, 1.5), None);
    p.fire_ticks = fire;
    game.burning_projectile_hit(lp, &p, POS);
    let state = lp.common.lv.world.block(POS[0], POS[1], POS[2]);
    let state = game.common.pack.assets.registry.state(state).unwrap();
    let lit = state.properties.get("lit").map_or("", |lit| lit.as_str());
    let left = format!("{} {lit}", state.name);
    (left, lp.common.lv.bodies.tnts.iter().count())
}

#[test]
#[ignore = "daily"]
fn a_burning_projectile_lights_the_block_it_hits() {
    with_game(|game| {
        game.with_turn(|game, lp| {
            lp.common
                .lv
                .world
                .chunks
                .insert((0, 0), Arc::new(sunrise_level::chunk::Chunk::empty(0, 0)));
            lp.common
                .lv
                .block_ticks
                .add_empty_chunk(sunrise_core::position::ChunkPos::new(0, 0))
                .unwrap();
            for name in ["candle", "candle_cake", "campfire"] {
                for (fire, lit) in [(0, false), (20, true)] {
                    for kind in [ProjectileKind::SmallFireball, ProjectileKind::Snowball] {
                        let (left, _) = hit(game, lp, kind, fire, name, &[("lit", "false")]);
                        assert_eq!(left, format!("minecraft:{name} {lit}"));
                    }
                }
            }
            let wet = [("waterlogged", "true")];
            let (left, _) = hit(game, lp, ProjectileKind::SmallFireball, 20, "candle", &wet);
            assert_eq!(left, "minecraft:candle false");
            let tnt = hit(game, lp, ProjectileKind::SmallFireball, 0, "tnt", &[]);
            assert_eq!(tnt, ("minecraft:tnt ".into(), 0));
            let tnt = hit(game, lp, ProjectileKind::SmallFireball, 20, "tnt", &[]);
            assert_eq!(tnt, ("minecraft:air ".into(), 1));
        });
    });
}

/// The ender dragon is kept apart from the mobs; its shots still have an owner, whom mods are asked about.
#[test]
#[ignore = "daily"]
fn the_ender_dragon_is_the_owner_of_its_shots() {
    with_game(|game| {
        game.with_turn(|game, lp| {
            let dragon = game
                .spawn_dragon_facing(
                    lp,
                    [0.5, 100.0, 0.5],
                    SpawnSite::Finalizing(Reason::Command),
                    Some(0.0),
                )
                .unwrap();
            let at = crate::game::server_side::ServerAtRef {
                g: &*game,
                lp: &*lp,
            };
            assert!(at.owner_present(dragon));
            assert!(!at.owner_present(dragon + 1000));
        });
    });
}
