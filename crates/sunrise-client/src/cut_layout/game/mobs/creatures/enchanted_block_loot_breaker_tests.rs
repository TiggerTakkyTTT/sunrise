use mod_api::{EnchantedBlockLootEvent, Hooks, LevelHost, ModEntry};
use mod_platform::testing::with_mods;
use std::sync::{Arc, Mutex};
use sunrise_core::geometry::Vec3;
use sunrise_gameplay::game::native_entity_refs::tests::with_game;
use {
    sunrise_gameplay_common::game::creatures::MobEvent,
    sunrise_gameplay_common::game::creatures::Projectile,
    sunrise_gameplay_common::game::creatures::ProjectileKind,
};

const POS: [i32; 3] = [1, 64, 1];

/// Records the entity of every read.
struct Heard(Arc<Mutex<Vec<Option<u32>>>>);
#[mod_api::__subscriptions]
impl Hooks for Heard {
    fn enchanted_block_loot(&self, _: &dyn LevelHost, event: &mut EnchantedBlockLootEvent<'_>) {
        self.0
            .lock()
            .unwrap()
            .push(event.entity.map(|e| e.id().get()));
    }
}

fn place(
    game: &mut sunrise_gameplay::game::ServerGame<'_>,
    lp: &mut sunrise_gameplay::game::server_side::ServerTurn,
    block: &str,
) {
    let state = game.pack.assets.registry.default_state(block).unwrap();
    lp.common
        .lv
        .world
        .set(POS[0], POS[1], POS[2], state)
        .unwrap();
}
fn projectile(kind: ProjectileKind) -> Projectile {
    Projectile::new(kind, Vec3::ZERO, None)
}

#[test]
#[ignore = "daily"]
fn mob_projectile_block_breaking_obeys_griefing_and_predicates() {
    use sunrise_command::args::GameMode;
    use sunrise_game_data::gamerules::Value;
    use sunrise_gameplay_common::game::creatures::Who;
    with_game(|game| {
        game.with_turn(|game, lp| {
            lp.common
                .lv
                .world
                .chunks
                .insert((0, 0), Arc::new(sunrise_level::chunk::Chunk::empty(0, 0)));
            game.common
                .ui
                .rules
                .set("projectiles_can_break_blocks", Value::Bool(true));
            game.common.ui.rules.set("mob_griefing", Value::Bool(true));
            let mut shot = projectile(ProjectileKind::Snowball);
            shot.owner = Some(Who::Mob(7));
            place(game, lp, "minecraft:chorus_flower");
            game.projectile_breaks_block(lp, 90, &shot, POS);
            assert_eq!(
                lp.common.lv.world.block(POS[0], POS[1], POS[2]),
                game.pack
                    .assets
                    .registry
                    .default_state("minecraft:air")
                    .unwrap()
            );

            game.common
                .ui
                .rules
                .set("projectiles_can_break_blocks", Value::Bool(false));
            place(game, lp, "minecraft:chorus_flower");
            game.projectile_breaks_block(lp, 101, &shot, POS);
            assert_eq!(
                lp.common.lv.world.block(POS[0], POS[1], POS[2]),
                game.pack
                    .assets
                    .registry
                    .default_state("minecraft:chorus_flower")
                    .unwrap()
            );
            game.common
                .ui
                .rules
                .set("projectiles_can_break_blocks", Value::Bool(true));

            game.common.ui.rules.set("mob_griefing", Value::Bool(false));
            place(game, lp, "minecraft:chorus_flower");
            game.projectile_breaks_block(lp, 91, &shot, POS);
            assert_eq!(
                lp.common.lv.world.block(POS[0], POS[1], POS[2]),
                game.pack
                    .assets
                    .registry
                    .default_state("minecraft:chorus_flower")
                    .unwrap()
            );

            let mut arrow = projectile(ProjectileKind::Arrow {
                base_damage: 2.0,
                critical: false,
                effect: None,
            });
            arrow.owner = Some(Who::Mob(7));
            let mut arrow_state = sunrise_sim::entities::arrows::ArrowState::new();
            arrow_state.can_break = Some(
                sunrise_core::nbt::parse_snbt("{blocks:\"minecraft:chorus_flower\"}")
                    .unwrap()
                    .0,
            );
            arrow.arrow = Some(Box::new(arrow_state));
            place(game, lp, "minecraft:chorus_flower");
            game.projectile_breaks_block(lp, 92, &arrow, POS);
            // The fixture's mob owner is not present in the level, so Vanilla
            // resolves it as null: mayInteract allows the hit and can_break
            // supplies the permission.
            assert_eq!(
                lp.common.lv.world.block(POS[0], POS[1], POS[2]),
                game.pack
                    .assets
                    .registry
                    .default_state("minecraft:air")
                    .unwrap()
            );

            game.common.ui.rules.set("mob_griefing", Value::Bool(true));
            arrow.arrow.as_mut().unwrap().can_break = None;
            place(game, lp, "minecraft:chorus_flower");
            game.projectile_breaks_block(lp, 102, &arrow, POS);
            assert_eq!(
                lp.common.lv.world.block(POS[0], POS[1], POS[2]),
                game.pack
                    .assets
                    .registry
                    .default_state("minecraft:air")
                    .unwrap()
            );
            arrow.arrow.as_mut().unwrap().can_break = Some(
                sunrise_core::nbt::parse_snbt("{blocks:\"minecraft:chorus_flower\"}")
                    .unwrap()
                    .0,
            );
            place(game, lp, "minecraft:chorus_flower");
            game.projectile_breaks_block(lp, 93, &arrow, POS);
            assert_eq!(
                lp.common.lv.world.block(POS[0], POS[1], POS[2]),
                game.pack
                    .assets
                    .registry
                    .default_state("minecraft:air")
                    .unwrap()
            );

            arrow.arrow.as_mut().unwrap().can_break = Some(
                sunrise_core::nbt::parse_snbt("{blocks:\"minecraft:decorated_pot\"}")
                    .unwrap()
                    .0,
            );
            game.common.ui.rules.set("mob_griefing", Value::Bool(true));
            place(game, lp, "minecraft:chorus_flower");
            game.projectile_breaks_block(lp, 94, &arrow, POS);
            assert_eq!(
                lp.common.lv.world.block(POS[0], POS[1], POS[2]),
                game.pack
                    .assets
                    .registry
                    .default_state("minecraft:air")
                    .unwrap()
            );

            // An unmatched predicate falls back to the owner's ordinary permission.
            game.common.ui.rules.set("mob_griefing", Value::Bool(false));
            place(game, lp, "minecraft:chorus_flower");
            game.projectile_breaks_block(lp, 95, &arrow, POS);
            assert_eq!(
                lp.common.lv.world.block(POS[0], POS[1], POS[2]),
                game.pack
                    .assets
                    .registry
                    .default_state("minecraft:chorus_flower")
                    .unwrap()
            );

            game.common.ui.rules.set("mob_griefing", Value::Bool(true));
            place(game, lp, "minecraft:chorus_flower");
            game.projectile_breaks_block(lp, 96, &arrow, POS);
            assert_eq!(
                lp.common.lv.world.block(POS[0], POS[1], POS[2]),
                game.pack
                    .assets
                    .registry
                    .default_state("minecraft:air")
                    .unwrap()
            );

            arrow.owner = None;
            arrow.arrow.as_mut().unwrap().can_break = None;
            game.common.level.game_mode = GameMode::Survival.id();
            place(game, lp, "minecraft:chorus_flower");
            game.projectile_breaks_block(lp, 94, &arrow, POS);
            assert_eq!(
                lp.common.lv.world.block(POS[0], POS[1], POS[2]),
                game.pack
                    .assets
                    .registry
                    .default_state("minecraft:air")
                    .unwrap()
            );

            game.common.level.game_mode = GameMode::Adventure.id();
            place(game, lp, "minecraft:chorus_flower");
            game.projectile_breaks_block(lp, 95, &arrow, POS);
            assert_eq!(
                lp.common.lv.world.block(POS[0], POS[1], POS[2]),
                game.pack
                    .assets
                    .registry
                    .default_state("minecraft:chorus_flower")
                    .unwrap()
            );

            arrow.owner = Some(Who::Player);
            lp.common.pl.mode = GameMode::Adventure;
            arrow.arrow.as_mut().unwrap().can_break = None;
            place(game, lp, "minecraft:chorus_flower");
            game.projectile_breaks_block(lp, 97, &arrow, POS);
            assert_eq!(
                lp.common.lv.world.block(POS[0], POS[1], POS[2]),
                game.pack
                    .assets
                    .registry
                    .default_state("minecraft:chorus_flower")
                    .unwrap()
            );

            // Vanilla evaluates a matching explicit predicate before owner-mode rules.
            arrow.arrow.as_mut().unwrap().can_break = Some(
                sunrise_core::nbt::parse_snbt("{blocks:\"minecraft:chorus_flower\"}")
                    .unwrap()
                    .0,
            );
            place(game, lp, "minecraft:chorus_flower");
            game.projectile_breaks_block(lp, 98, &arrow, POS);
            assert_eq!(
                lp.common.lv.world.block(POS[0], POS[1], POS[2]),
                game.pack
                    .assets
                    .registry
                    .default_state("minecraft:air")
                    .unwrap()
            );
            game.common.level.game_mode = GameMode::Survival.id();
            let trident = sunrise_sim::thrown_trident::ThrownTrident::remote(Vec3::ZERO, 0.0, 0.0);
            place(game, lp, "minecraft:icicle");
            game.trident_breaks_block(lp, 99, &trident, 0.6, POS);
            assert_eq!(
                lp.common.lv.world.block(POS[0], POS[1], POS[2]),
                game.pack
                    .assets
                    .registry
                    .default_state("minecraft:icicle")
                    .unwrap()
            );
            game.trident_breaks_block(lp, 100, &trident, 0.600_001, POS);
            assert_eq!(
                lp.common.lv.world.block(POS[0], POS[1], POS[2]),
                game.pack
                    .assets
                    .registry
                    .default_state("minecraft:air")
                    .unwrap()
            );
        });
    });
}

/// `destroyBlock(pos, true, entity)` reaches the listener as `getEntity`:
/// the projectile on a chorus flower or a decorated pot, the villager or
/// ravager on a crop. A speleothem's `destroyBlock(pos, true)` names
/// nobody. Vanilla's tables for those three read no level, so a data pack
/// makes them read one.
#[test]
#[ignore = "daily"]
fn the_entity_destroy_block_names_reaches_the_listener() {
    let table = r#"{"pools":[{"rolls":1,"condition":{"type":"minecraft:table_bonus",
        "enchantment":"minecraft:fortune","chances":[1.0]},
        "entries":[{"type":"minecraft:item","name":"minecraft:stick"}]}]}"#;
    let files: Vec<(String, Vec<Vec<u8>>)> = [
        "chorus_flower",
        "decorated_pot",
        "pointed_dripstone",
        "wheat",
    ]
    .into_iter()
    .map(|block| {
        (
            format!("loot_table/minecraft:blocks/{block}"),
            vec![table.as_bytes().to_vec()],
        )
    })
    .collect();
    with_game(|game| {
        game.with_turn(|game, lp| {
            game.options.dedicated = Some(Vec::new());
            lp.common
                .lv
                .world
                .chunks
                .insert((0, 0), Arc::new(sunrise_level::chunk::Chunk::empty(0, 0)));
            game.install_test_loot_overlay(&files).unwrap();
            let heard = Arc::new(Mutex::new(Vec::new()));
            let mods = vec![ModEntry::new("breaker", Box::new(Heard(heard.clone())))].into();
            with_mods(mods, || {
                let take = || std::mem::take(&mut *heard.lock().unwrap());

                place(game, lp, "minecraft:chorus_flower");
                game.projectile_breaks_block(lp, 77, &projectile(ProjectileKind::Snowball), POS);
                assert_eq!(take(), [Some(77)]);

                place(game, lp, "minecraft:decorated_pot");
                game.projectile_breaks_block(lp, 78, &projectile(ProjectileKind::Egg), POS);
                assert_eq!(take(), [Some(78)]);

                place(game, lp, "minecraft:pointed_dripstone");
                let trident = sunrise_sim::thrown_trident::ThrownTrident::remote(
                    Vec3::new(1.5, 64.5, 1.5),
                    0.0,
                    0.0,
                );
                game.trident_breaks_block(lp, 79, &trident, 1.0, POS);
                assert_eq!(take(), [None]);

                place(game, lp, "minecraft:wheat");
                let harvest = MobEvent::BreakBlock {
                    pos: POS,
                    drop: true,
                    by: None,
                    breaker: Some(80),
                };
                game.handle_mob_events(lp, vec![harvest]).unwrap();
                assert_eq!(take(), [Some(80)]);
            });
        });
    });
}

use sunrise_gameplay_common::game::creatures::ModGameExt1 as _;
