//! A filled lava cauldron's `LavaCauldronBlock.entityInside` (`LAVA_IGNITE`, then `Entity.lavaHurt`) reaching the entities that check lava on their own: experience orbs, falling blocks, boats and minecarts, through their real ticks. Lava fluid, water, powder snow and fire blocks meet them in the same walk, step by step. The expected values are the ones `tools/command_exec_corpus.py`'s `lava cauldron entity contacts` group reads from a vanilla 26.3 server, except the burn and extinguish sounds, which it cannot hear, the experimental minecarts, which its server cannot turn on, and what mods are told.
use super::{
    ServerGame,
    commands::Target,
    native_entity_refs::tests::{
        bind_local_player, prepare_entity_ticking_neighborhood, run_fresh_cases, with_game_at,
    },
    server_side::ServerTurn,
};
use sunrise_core::{
    geometry::{Aabb, Vec3},
    position::ChunkPos,
    random::{EntityRandom, LegacyRandom, RandomSource as _},
};
use sunrise_gameplay_common::game::{
    boats_common::Boat,
    chat_common::ChatCommonGameExt1 as _,
    minecarts::Minecart,
    native_entity_refs_common::{
        NativeEntityRefsCommonGameExt1 as _, NativeEntityRefsCommonGameExt2 as _,
    },
};
use sunrise_sim::store::{base::EntityBase, entity_store::SyncBits, key::EntityKey};

#[path = "inside_mod_fluid_tests.rs"]
mod inside_mod_fluid_tests;

const CASE: &str = "SUNRISE_LAVA_CAULDRON_CONTACT_CASE";
/// The cauldron's cell: inside the forceloaded chunk, away from the origin.
pub(super) const CAULDRON: [i32; 3] = [12, 64, 12];

/// A server level with a filled lava cauldron at [`CAULDRON`] and its chunk entity-ticking. The fixture has no player for an orb to follow.
pub(super) fn with_cauldron(test: impl FnOnce(&mut ServerGame<'_>)) {
    let root = crate::prepared_test_root::prepared_root(&[
        sunrise_core::prepared_test_support::SERVER_INPUTS,
        sunrise_core::prepared_test_support::WORLDGEN_INPUTS,
    ]);
    with_cauldron_in(root, test);
}

/// [`with_cauldron`] over the prepared data in `root`.
fn with_cauldron_in(root: std::path::PathBuf, test: impl FnOnce(&mut ServerGame<'_>)) {
    with_game_at(root, |game| {
        game.options.dedicated = Some(Vec::new());
        game.with_turn(|game, lp| {
            prepare_entity_ticking_neighborhood(game, lp, ChunkPos::new(0, 0));
            game.build_registries();
            assert!(game.as_console(lp, |g, lp| g.run_command(lp, "forceload add 0 0")));
            game.sync_tick_chunks(lp);
            assert!(game.entity_ticking_area(lp)(CAULDRON[0], CAULDRON[2]));
            assert!(!lp.common.pl.player.is_some());
            let [x, y, z] = CAULDRON;
            let command = format!("setblock {x} {y} {z} minecraft:lava_cauldron");
            assert!(game.as_console(lp, |g, lp| g.run_command(lp, &command)));
            game.server.next_entity = 100;
        });
        test(game);
    });
}

/// The store key of the entity `id`.
fn entity_key(lp: &ServerTurn, id: u32) -> EntityKey {
    let id = mod_api::EntityId::new(id).unwrap();
    lp.common.lv.store.by_id(id).unwrap().entity_key().unwrap()
}

/// The store's base of the entity `key`.
fn base_of(lp: &ServerTurn, key: EntityKey) -> &EntityBase {
    lp.common.lv.store.base(key).unwrap()
}

/// Whether the entity `key` is in the level and not removed.
fn live(lp: &ServerTurn, key: EntityKey) -> bool {
    lp.common
        .lv
        .store
        .base(key)
        .is_some_and(|base| !base.is_removed())
}

/// The boats in the level, in the order they were added.
fn boats(lp: &ServerTurn) -> Vec<EntityKey> {
    let column = &lp.common.lv.bodies.boats;
    let keys = column.iter().map(|(key, _)| key);
    keys.filter(|&key| live(lp, key)).collect()
}

/// The minecarts in the level, in the order they were added.
fn carts(lp: &ServerTurn) -> Vec<EntityKey> {
    let column = &lp.common.lv.bodies.carts;
    let keys = column.iter().map(|(key, _)| key);
    keys.filter(|&key| live(lp, key)).collect()
}

/// The experience orbs in the level, in the order they were added.
fn orbs(lp: &ServerTurn) -> Vec<EntityKey> {
    let column = &lp.common.lv.bodies.orbs;
    let keys = column.iter().map(|(key, _)| key);
    keys.filter(|&key| live(lp, key)).collect()
}

/// The falling blocks in the level, in the order they were added.
fn falling(lp: &ServerTurn) -> Vec<EntityKey> {
    let column = &lp.common.lv.bodies.falling;
    let keys = column.iter().map(|(key, _)| key);
    keys.filter(|&key| live(lp, key)).collect()
}

/// The `n`th boat's body.
fn boat_body(lp: &ServerTurn, n: usize) -> &Boat {
    lp.common.lv.bodies.boats.get(boats(lp)[n]).unwrap()
}

/// The `n`th boat's base.
fn boat_base(lp: &ServerTurn, n: usize) -> &EntityBase {
    base_of(lp, boats(lp)[n])
}

/// The `n`th boat's box where it stands.
fn boat_bounds(lp: &ServerTurn, n: usize) -> Aabb {
    boat_body(lp, n).bounds_at(boat_base(lp, n).position())
}

/// The `n`th minecart's body.
fn cart_body(lp: &ServerTurn, n: usize) -> &Minecart {
    lp.common.lv.bodies.carts.get(carts(lp)[n]).unwrap()
}

/// The `n`th minecart's base.
fn cart_base(lp: &ServerTurn, n: usize) -> &EntityBase {
    base_of(lp, carts(lp)[n])
}

/// The `n`th minecart's box where it stands.
fn cart_bounds(lp: &ServerTurn, n: usize) -> Aabb {
    cart_body(lp, n).bounds_at(cart_base(lp, n).position())
}

/// The first orb's health and fire ticks.
fn orb_state(lp: &ServerTurn) -> (i32, i32) {
    let key = orbs(lp)[0];
    let orb = lp.common.lv.bodies.orbs.get(key).unwrap();
    (orb.health, base_of(lp, key).fire_ticks)
}

/// The state of the first orb's own random (`Entity.random`).
fn orb_random(lp: &mut ServerTurn) -> u64 {
    let key = orbs(lp)[0];
    lp.common.lv.store.random_mut(key).unwrap().state()
}

/// The first falling block's fire ticks and whether its velocity is due to be sent.
fn falling_state(lp: &ServerTurn) -> (i32, bool) {
    let block = lp.common.lv.bodies.falling.get(falling(lp)[0]).unwrap();
    (
        block.fire_ticks,
        block.sync_delta.contains(SyncBits::VELOCITY),
    )
}

/// The level's walk over its entities, where orbs and falling blocks tick.
fn entity_walk(game: &mut ServerGame<'_>, lp: &mut ServerTurn) {
    game.tick_entities_walk(lp, true).unwrap();
}

/// Each boat's own tick, in order.
fn tick_boats(game: &mut ServerGame<'_>, lp: &mut ServerTurn) {
    for key in boats(lp) {
        game.tick_boat_body(lp, key).unwrap();
    }
}

#[test]
#[ignore = "daily"]
fn a_boat_splashes_on_water_entry_with_its_controllers_motion() {
    with_cauldron(|game| {
        game.with_turn(|game, lp| {
            for command in [
                "fill 4 99 6 12 99 10 minecraft:stone",
                "setblock 8 100 8 minecraft:water[level=1]",
                "setblock 9 100 8 minecraft:water[level=2]",
                "summon minecraft:oak_boat 6.5 100 8.5 {NoGravity:1b}",
            ] {
                assert!(game.as_console(lp, |g, lp| g.run_command(lp, command)));
            }
            let boat = boats(lp)[0];
            let id = boat_base(lp, 0).id.get();
            let dry = Vec3::new(6.5, 100.0, 8.5);
            let wet = Vec3::new(8.5, 100.0, 8.5);
            for (controller, expected) in [(false, 0.0_f32), (true, 0.089999996_f32)] {
                game.put_body_position(lp, boat, dry);
                game.put_body_velocity(lp, boat, Vec3::ZERO);
                if controller {
                    drive(game, lp, id);
                    game.for_player(lp, Target::Guest(1), |_, lp| {
                        lp.common.pl.player.as_mut().unwrap().velocity = Vec3::new(0.0, -0.1, 0.0);
                    })
                    .unwrap();
                }
                game.start_audio_capture();
                tick_boats(game, lp);
                game.put_body_position(lp, boat, wet);
                tick_boats(game, lp);
                tick_boats(game, lp);
                let sounds = std::mem::take(&mut game.server.pending_sounds);
                game.stop_audio_capture();
                let volumes: Vec<_> = sounds
                    .iter()
                    .filter(|sound| sound.event == "minecraft:entity.generic.splash")
                    .map(|sound| sound.volume)
                    .collect();
                assert_eq!(volumes, [expected], "controller={controller}");
            }
        });
    });
}

/// Each minecart's own tick, in order.
fn tick_carts(game: &mut ServerGame<'_>, lp: &mut ServerTurn) {
    for key in carts(lp) {
        game.tick_cart_body(lp, key).unwrap();
    }
}

/// Host a LAN game with one loaded guest (connection 1) that drives `boat`.
fn drive(game: &mut ServerGame<'_>, lp: &mut ServerTurn, boat: u32) {
    use sunrise_gameplay_common::game::server_side::native_item_places::tests::guest;
    host_lan(game, lp);
    let at = base_of(lp, entity_key(lp, boat)).position();
    let mut driver = guest(1);
    driver.entity_id = 10_001;
    driver.dimension = lp.common.lv.dim().id().to_owned();
    driver.loaded = true;
    driver.loading = false;
    driver.load_timeout = 0;
    driver.player = sunrise_sim::lan::PlayerSlab::allocate(
        &mut game.server.players,
        sunrise_sim::lan::ActorIdentity {
            conn: driver.conn,
            uuid: driver.uuid,
            entity_id: driver.entity_id,
            fake: driver.is_fake(),
            name: driver.name.as_str().into(),
        },
    )
    .unwrap();
    game.server
        .players
        .get_mut(driver.player)
        .unwrap()
        .body_parts()
        .seed([at.x, at.y, at.z]);
    let mut host = game.server.lan.take().unwrap();
    host.hub.guests.push(driver, &mut game.server.players);
    game.server.lan = Some(host);
    assert!(game.start_riding_target(lp, Target::Guest(1), Target::Boat(boat), true));
    let host = game.server.lan.as_mut().unwrap();
    let index = host.hub.guests.connection_index(1).unwrap();
    host.hub
        .guests
        .update(index, |g| g.awaiting_teleport = None);
}

/// The guest on connection `conn` gets out of its vehicle.
fn unseat(game: &mut ServerGame<'_>, lp: &mut ServerTurn, conn: u32) {
    game.for_player(lp, Target::Guest(conn), |game, lp| game.stop_riding(lp))
        .unwrap();
}

/// Open the level to LAN, which a mod's command service needs.
pub(super) fn host_lan(game: &mut ServerGame<'_>, lp: &mut ServerTurn) {
    use crate::game::server_side::lan::LanSettings;
    use sunrise_sim::lan::{NetConfig, hub::HubConfig};
    game.lan_host(
        lp,
        LanSettings {
            port: 0,
            guest_commands: false,
            force_game_mode: false,
        },
        NetConfig {
            listen: false,
            announce: false,
            ..NetConfig::lan(0, String::new(), 1)
        },
        HubConfig {
            default_game_mode: 0,
            guest_commands: false,
            force_game_mode: false,
            hardcore: false,
            view_distance: 2,
            simulation_distance: 2,
            allow_flight: false,
            seed: 0,
            max_players: 1,
            integrated: false,
            levels: Default::default(),
            level_seeds: Default::default(),
        },
    )
    .unwrap();
}

/// A `NoGravity` boat in the cauldron that a guest's packet lifts clear of it.
fn lift_driven_boat(game: &mut ServerGame<'_>, lp: &mut ServerTurn) {
    summon(game, lp, "minecraft:oak_boat", 64.5, "{NoGravity:1b}");
    let boat = boat_base(lp, 0).id.get();
    drive(game, lp, boat);
    let at = boat_base(lp, 0).position();
    game.guest_move_vehicle(
        lp,
        1,
        &sunrise_protocol::packets::play::MoveVehicleRequest {
            position: [at.x, 65.2, at.z],
            yaw: 0.0,
            pitch: 0.0,
            on_ground: false,
        },
    );
    assert!(
        boat_bounds(lp, 0).min_position().y > 65.0,
        "{:?}",
        boat_base(lp, 0).position()
    );
}

/// Summon `kind` at `y` in the middle of the cauldron's cell.
pub(super) fn summon(
    game: &mut ServerGame<'_>,
    lp: &mut ServerTurn,
    kind: &str,
    y: f64,
    nbt: &str,
) {
    let [x, _, z] = CAULDRON.map(f64::from);
    game.summon_with_nbt(lp, kind, [x + 0.5, y, z + 0.5], nbt)
        .unwrap()
        .unwrap_or_else(|| panic!("summon {kind}"));
}

/// Rain over chunk (0, 0), whose biome is made plains, so `Level.isRainingAt` holds under the open sky.
fn rain_over_the_level(game: &mut ServerGame<'_>, lp: &mut ServerTurn) {
    game.install_live_features();
    let plains = world_biomes!(game).id("minecraft:plains");
    let world = &mut lp.common.lv.world;
    let quarts = world.layout().height() / 4;
    let chunk = std::sync::Arc::make_mut(world.chunks.get_mut(&(0, 0)).unwrap());
    for (qx, qy, qz) in (0..4)
        .flat_map(|x| (0..quarts).map(move |y| (x, y)))
        .flat_map(|(x, y)| (0..4).map(move |z| (x, y, z)))
    {
        chunk.set_biome_cell(qx, qy, qz, plains);
    }
    world.weather.set_levels(1.0, 0.0);
}

/// Run `tick` with the server's sounds captured; how many `event` sounds it played.
fn heard(
    game: &mut ServerGame<'_>,
    lp: &mut ServerTurn,
    event: &str,
    tick: impl FnOnce(&mut ServerGame<'_>, &mut ServerTurn),
) -> usize {
    game.start_audio_capture();
    tick(game, lp);
    let sounds = std::mem::take(&mut game.server.pending_sounds);
    game.stop_audio_capture();
    sounds.iter().filter(|sound| sound.event == event).count()
}

/// Run `tick` with the server's sounds captured; the burn sounds it played.
fn burns(
    game: &mut ServerGame<'_>,
    lp: &mut ServerTurn,
    tick: impl FnOnce(&mut ServerGame<'_>, &mut ServerTurn),
) -> usize {
    heard(game, lp, "minecraft:entity.generic.burn", tick)
}

/// Run `tick` with the server's sounds captured; how many burn and extinguish sounds it played.
fn burns_and_extinguishes(
    game: &mut ServerGame<'_>,
    lp: &mut ServerTurn,
    tick: impl FnOnce(&mut ServerGame<'_>, &mut ServerTurn),
) -> (usize, usize) {
    game.start_audio_capture();
    tick(game, lp);
    let sounds = std::mem::take(&mut game.server.pending_sounds);
    game.stop_audio_capture();
    let count = |event: &str| sounds.iter().filter(|sound| sound.event == event).count();
    (
        count("minecraft:entity.generic.burn"),
        count("minecraft:entity.generic.extinguish_fire"),
    )
}

/// Put `block` where the cauldron is.
fn replace_cauldron(game: &mut ServerGame<'_>, lp: &mut ServerTurn, block: &str) {
    let [x, y, z] = CAULDRON;
    let command = format!("setblock {x} {y} {z} {block}");
    assert!(game.as_console(lp, |g, lp| g.run_command(lp, &command)));
}

/// A minecart saved burning (`Fire:300s`) on the floor where the cauldron was, in `block`; then one tick: its fire and the extinguish sounds.
fn burning_cart_in(game: &mut ServerGame<'_>, lp: &mut ServerTurn, block: &str) -> (i32, usize) {
    replace_cauldron(game, lp, block);
    summon(game, lp, "minecraft:minecart", 64.0, "{Fire:300s}");
    assert_eq!(cart_body(lp, 0).fire_ticks, 300);
    let extinguished = heard(
        game,
        lp,
        "minecraft:entity.generic.extinguish_fire",
        tick_carts,
    );
    (cart_body(lp, 0).fire_ticks, extinguished)
}

/// Turn on the `minecart_improvements` experiment (`NewMinecartBehavior`).
pub(super) fn with_new_minecarts(game: &mut ServerGame<'_>) {
    let mut features = game.level.enabled_features.to_vec();
    features.push("minecraft:minecart_improvements".into());
    game.level.enabled_features = features.into();
    game.ui.rules =
        sunrise_game_data::gamerules::GameRules::with_features(&game.level.enabled_features);
}

/// A mod that cancels every vehicle's damage (`native_vehicle_damage`).
struct CancelVehicleDamage;

#[mod_api::__subscriptions]
impl mod_api::Hooks for CancelVehicleDamage {
    fn vehicle_damage(
        &self,
        _: &mut dyn mod_api::ServerHost,
        _: &mut mod_api::VehicleDamageEvent<'_>,
    ) -> mod_api::Flow {
        mod_api::Flow::Cancel
    }
}

/// Whether [`KillBirchBoats`] has run its command.
static BIRCH_BOATS_KILLED: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

/// A mod whose first `vehicle_damage` kills every birch boat; `cancel` cancels every vehicle's damage.
struct KillBirchBoats {
    cancel: bool,
}

#[mod_api::__subscriptions]
impl mod_api::Hooks for KillBirchBoats {
    fn vehicle_damage(
        &self,
        host: &mut dyn mod_api::ServerHost,
        _: &mut mod_api::VehicleDamageEvent<'_>,
    ) -> mod_api::Flow {
        if !BIRCH_BOATS_KILLED.swap(true, std::sync::atomic::Ordering::SeqCst) {
            assert!(
                host.commands()
                    .run_command("kill @e[type=minecraft:birch_boat]")
            );
        }
        if self.cancel {
            mod_api::Flow::Cancel
        } else {
            mod_api::Flow::Continue
        }
    }
}

/// Whether [`RemoveHurtBoat`]'s next `vehicle_damage` removes the entities at the cauldron.
static REMOVE_HURT_BOAT: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// A mod that cancels every vehicle's damage; while [`REMOVE_HURT_BOAT`] is set, the first one also removes (`entity_remove`) what is at the cauldron.
struct RemoveHurtBoat;

#[mod_api::__subscriptions]
impl mod_api::Hooks for RemoveHurtBoat {
    fn vehicle_damage(
        &self,
        host: &mut dyn mod_api::ServerHost,
        _: &mut mod_api::VehicleDamageEvent<'_>,
    ) -> mod_api::Flow {
        if REMOVE_HURT_BOAT.swap(false, std::sync::atomic::Ordering::SeqCst) {
            let level = host.level("minecraft:overworld").unwrap();
            let [x, y, z] = CAULDRON.map(f64::from);
            let mut found = Vec::new();
            let _ = level
                .visit_entities_in(host, [x, y, z], [x + 1.0, y + 1.0, z + 1.0], &mut |e| {
                    found.push(e);
                    std::ops::ControlFlow::Continue(())
                })
                .unwrap();
            assert_eq!(found.len(), 1);
            assert!(found[0].remove(host, mod_api::RemovalReason::Discarded));
        }
        mod_api::Flow::Cancel
    }
}

/// The entity type whose every entity [`KillOnBlockChange`]'s next `block_change` game event kills.
static KILL_ON_BLOCK_CHANGE: std::sync::Mutex<Option<&str>> = std::sync::Mutex::new(None);

/// A mod that, while [`KILL_ON_BLOCK_CHANGE`] names a type, kills its entities at the first `block_change` game event it hears.
struct KillOnBlockChange;

#[mod_api::__subscriptions]
impl mod_api::Hooks for KillOnBlockChange {
    fn vanilla_game_event(
        &self,
        host: &mut dyn mod_api::ServerHost,
        event: &mut mod_api::VanillaGameEventEvent<'_>,
    ) -> mod_api::Flow {
        let heard: &str = event.event;
        if heard == "minecraft:block_change"
            && let Some(kind) = KILL_ON_BLOCK_CHANGE.lock().unwrap().take()
        {
            assert!(
                host.commands()
                    .run_command(&format!("kill @e[type={kind}]"))
            );
        }
        mod_api::Flow::Continue
    }
}

/// A mod that cancels every `entity_move`, which skips the move.
struct CancelEntityMoves;

#[mod_api::__subscriptions]
impl mod_api::Hooks for CancelEntityMoves {
    fn entity_move(
        &self,
        _: &dyn mod_api::LoopContext,
        _: &mut mod_api::EntityMoveEvent<'_>,
    ) -> mod_api::Flow {
        mod_api::Flow::Cancel
    }
}

/// A mod that kills every birch boat at the first `block_destroy` game event it hears.
struct KillBirchBoatsOnBlockDestroy;

#[mod_api::__subscriptions]
impl mod_api::Hooks for KillBirchBoatsOnBlockDestroy {
    fn vanilla_game_event(
        &self,
        host: &mut dyn mod_api::ServerHost,
        event: &mut mod_api::VanillaGameEventEvent<'_>,
    ) -> mod_api::Flow {
        let heard: &str = event.event;
        if heard == "minecraft:block_destroy"
            && !BIRCH_BOATS_KILLED.swap(true, std::sync::atomic::Ordering::SeqCst)
        {
            assert!(
                host.commands()
                    .run_command("kill @e[type=minecraft:birch_boat]")
            );
        }
        mod_api::Flow::Continue
    }
}

/// Summon a birch boat away from the cauldron, for [`KillBirchBoats`] to kill.
fn summon_birch_boat(game: &mut ServerGame<'_>, lp: &mut ServerTurn) {
    let [x, _, z] = CAULDRON.map(f64::from);
    let birch = [x - 4.5, 64.0, z + 0.5];
    game.summon_with_nbt(lp, "minecraft:birch_boat", birch, "{NoGravity:1b}")
        .unwrap()
        .expect("summon the birch boat");
}

/// A boat saved burning on a burn tick (`Fire:20s`), drifting east away from the cauldron.
fn summon_burning_boat(game: &mut ServerGame<'_>, lp: &mut ServerTurn) -> f64 {
    let [x, _, z] = CAULDRON.map(f64::from);
    let nbt = "{Fire:20s,NoGravity:1b,Motion:[0.5d,0.0d,0.0d]}";
    game.summon_with_nbt(lp, "minecraft:oak_boat", [x + 4.5, 64.0, z + 0.5], nbt)
        .unwrap()
        .expect("summon the burning boat");
    let last = boats(lp).len() - 1;
    assert_eq!(boat_base(lp, last).fire_ticks, 20);
    boat_base(lp, last).position().x
}

/// A guest's boat at a stone face, 100 moves logged, asked a block into it: its log and start.
fn full_log_boat_moved_into_stone(
    game: &mut ServerGame<'_>,
    lp: &mut ServerTurn,
) -> (Vec<sunrise_sim::entities::Movement>, Vec3) {
    let [x, y, z] = CAULDRON;
    replace_cauldron(game, lp, "minecraft:air");
    set_block(game, lp, [x + 1, y + 1, z], "minecraft:stone");
    let [fx, _, fz] = CAULDRON.map(f64::from);
    game.summon_with_nbt(
        lp,
        "minecraft:oak_boat",
        [fx + 0.3125, 64.5, fz + 0.5],
        "{NoGravity:1b}",
    )
    .unwrap()
    .expect("summon the boat");
    let boat = boat_base(lp, 0).id.get();
    drive(game, lp, boat);
    let log: Vec<_> = (0..100)
        .map(|k| {
            let from = Vec3::new(f64::from(k), 70.0, 0.0);
            sunrise_sim::entities::Movement {
                from,
                to: from.add_vector(Vec3::new(1.0, 0.0, 0.0)),
                wanted: Some(Vec3::new(1.0, 0.0, 0.0)),
            }
        })
        .collect();
    let key = boats(lp)[0];
    lp.common
        .lv
        .bodies
        .boats
        .get_mut(key)
        .unwrap()
        .recorded_moves = log.clone();
    let at = boat_base(lp, 0).position();
    game.guest_move_vehicle(
        lp,
        1,
        &sunrise_protocol::packets::play::MoveVehicleRequest {
            position: [at.x + 1.0, 65.2, at.z],
            yaw: 0.0,
            pitch: 0.0,
            on_ground: false,
        },
    );
    assert_eq!(boat_base(lp, 0).position(), at, "the move is put back");
    (log, at)
}

/// The entities a mod was told `entity_tick_post` for, in order.
static TOLD_POST: std::sync::Mutex<Vec<u32>> = std::sync::Mutex::new(Vec::new());

/// A mod that writes down each `entity_tick_post` it is told.
struct ToldPost;

#[mod_api::__subscriptions]
impl mod_api::Hooks for ToldPost {
    fn entity_tick_post(
        &self,
        _: mod_api::HostSide<'_>,
        event: &mut mod_api::EntityTickPostEvent<'_>,
    ) {
        TOLD_POST.lock().unwrap().push(event.entity);
    }
}

/// Put `block` at `at`, which may hold it already (`/setblock` then fails).
fn reset_block(game: &mut ServerGame<'_>, lp: &mut ServerTurn, [x, y, z]: [i32; 3], block: &str) {
    let command = format!("setblock {x} {y} {z} {block}");
    let _ = game.as_console(lp, |g, lp| g.run_command(lp, &command));
}

/// Put `block` at `at`.
fn set_block(game: &mut ServerGame<'_>, lp: &mut ServerTurn, [x, y, z]: [i32; 3], block: &str) {
    let command = format!("setblock {x} {y} {z} {block}");
    assert!(game.as_console(lp, |g, lp| g.run_command(lp, &command)));
}

/// Run `tick` with the server's sounds captured; the extinguish sounds it played.
fn extinguishes(
    game: &mut ServerGame<'_>,
    lp: &mut ServerTurn,
    tick: impl FnOnce(&mut ServerGame<'_>, &mut ServerTurn),
) -> usize {
    heard(game, lp, "minecraft:entity.generic.extinguish_fire", tick)
}

/// The block at `at`, with its level.
fn block_with_level(game: &ServerGame<'_>, lp: &ServerTurn, [x, y, z]: [i32; 3]) -> String {
    let state = lp.common.lv.world.block(x, y, z);
    let state = game.pack.assets.registry.state(state).unwrap();
    match state.properties.get("level") {
        Some(level) => format!("{}[level={level}]", state.name),
        None => state.name.clone(),
    }
}

/// The block at [`CAULDRON`], with its level.
fn cauldron(game: &ServerGame<'_>, lp: &ServerTurn) -> String {
    block_with_level(game, lp, CAULDRON)
}

/// The dropped items in the level.
fn items(lp: &ServerTurn) -> usize {
    let column = &lp.common.lv.bodies.items;
    column.iter().filter(|&(key, _)| live(lp, key)).count()
}

/// Kills every entity of `kind` and sweeps the removals.
fn kill_all(game: &mut ServerGame<'_>, lp: &mut ServerTurn, kind: &str) {
    let command = format!("kill @e[type={kind}]");
    let _ = game.as_console(lp, |g, lp| g.run_command(lp, &command));
    game.native_removals_flush(lp);
}

/// Run `tick` in the level, as a served turn does.
fn in_level(
    game: &mut ServerGame<'_>,
    lp: &mut ServerTurn,
    tick: impl FnOnce(&mut ServerGame<'_>, &mut ServerTurn),
) {
    let dim = lp.common.lv.dim().id();
    let thread = sunrise_sim::parallel::TickThread::mint();
    sunrise_sim::block_contact::in_level(thread, Some(dim), || tick(game, lp));
}

/// Run `tick` in the level; what the [`ToldInside`] part was told.
fn told(
    game: &mut ServerGame<'_>,
    lp: &mut ServerTurn,
    tick: impl FnOnce(&mut ServerGame<'_>, &mut ServerTurn),
) -> Vec<(i32, String)> {
    TOLD_INSIDE.lock().unwrap().clear();
    in_level(game, lp, tick);
    std::mem::take(&mut *TOLD_INSIDE.lock().unwrap())
}

/// What each kind's part is told: the entity's id and type, per call.
static TOLD_INSIDE: std::sync::Mutex<Vec<(i32, String)>> = std::sync::Mutex::new(Vec::new());

/// A part on the lava cauldron that writes down each `entity_inside` it is told.
struct ToldInside;

#[mod_api::sunrise_part]
impl mod_api::BlockPart for ToldInside {
    fn entity_inside(
        &self,
        _: &mut dyn mod_api::LevelRandomHost,
        event: &mut mod_api::EntityInsideEvent<'_>,
    ) {
        TOLD_INSIDE
            .lock()
            .unwrap()
            .push((event.entity, event.kind.to_owned()));
    }
}

#[mod_api::__subscriptions]
impl mod_api::Hooks for ToldInside {
    fn register(&self, r: &mut dyn mod_api::Registrar, _: &mod_api::RegistrationContext) {
        let key = r.block_key("minecraft:lava_cauldron");
        r.block_part(key, ToldInside);
    }
}

/// Run `tick` in the level; what the [`HurtInside`] part's callbacks wrote down.
fn hurt_inside(
    game: &mut ServerGame<'_>,
    lp: &mut ServerTurn,
    tick: impl FnOnce(&mut ServerGame<'_>, &mut ServerTurn),
) -> Vec<String> {
    HURT_INSIDE.lock().unwrap().clear();
    in_level(game, lp, tick);
    std::mem::take(&mut *HURT_INSIDE.lock().unwrap())
}

/// What the [`HurtInside`] part's callbacks wrote down, in the order they ran.
static HURT_INSIDE: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

/// A part on the water cauldron: one callback hurts the entity hard, a later one only writes down that it ran.
struct HurtInside;

#[mod_api::sunrise_part]
impl mod_api::BlockPart for HurtInside {
    fn entity_inside(
        &self,
        _: &mut dyn mod_api::LevelRandomHost,
        event: &mut mod_api::EntityInsideEvent<'_>,
    ) {
        event.run_before(mod_api::InsideEffect::Freeze, |view| {
            let hurt = view.hurt("minecraft:generic", 1000.0);
            let line = format!("{} hurt {hurt}, alive {}", view.kind(), view.is_alive());
            HURT_INSIDE.lock().unwrap().push(line);
        });
        event.run_after(mod_api::InsideEffect::Extinguish, |view| {
            let line = format!("{} after", view.kind());
            HURT_INSIDE.lock().unwrap().push(line);
        });
    }
}

#[mod_api::__subscriptions]
impl mod_api::Hooks for HurtInside {
    fn register(&self, r: &mut dyn mod_api::Registrar, _: &mod_api::RegistrationContext) {
        let key = r.block_key("minecraft:water_cauldron");
        r.block_part(key, HurtInside);
    }
}

/// What each `make_stuck_in_block` of the [`StickInside`] part answered.
static STICK_INSIDE: std::sync::Mutex<Vec<bool>> = std::sync::Mutex::new(Vec::new());

/// A part on the water cauldron whose callback makes the entity stuck, first with a multiplier that isn't finite.
struct StickInside;

#[mod_api::sunrise_part]
impl mod_api::BlockPart for StickInside {
    fn entity_inside(
        &self,
        _: &mut dyn mod_api::LevelRandomHost,
        event: &mut mod_api::EntityInsideEvent<'_>,
    ) {
        event.run_before(mod_api::InsideEffect::Extinguish, |view| {
            for multiplier in [[f64::NAN, 0.5, 0.5], [0.25, 0.5, 0.75]] {
                let stuck = view.make_stuck_in_block(multiplier);
                STICK_INSIDE.lock().unwrap().push(stuck);
            }
        });
    }
}

#[mod_api::__subscriptions]
impl mod_api::Hooks for StickInside {
    fn register(&self, r: &mut dyn mod_api::Registrar, _: &mod_api::RegistrationContext) {
        let key = r.block_key("minecraft:water_cauldron");
        r.block_part(key, StickInside);
    }
}

/// Whether [`HurtAfterBreak`]'s next `block_destroy` game event kills the falling blocks.
static KILL_ON_BREAK: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// How often [`HurtAfterBreak`] was asked whether a falling block refuses its part's hurt.
static BREAK_HURT_ASKS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// A part on the water cauldron whose callback breaks the cauldron, then hurts the entity; the break kills the falling blocks while [`KILL_ON_BREAK`] is set.
struct HurtAfterBreak;

#[mod_api::sunrise_part]
impl mod_api::BlockPart for HurtAfterBreak {
    fn entity_inside(
        &self,
        _: &mut dyn mod_api::LevelRandomHost,
        event: &mut mod_api::EntityInsideEvent<'_>,
    ) {
        event.run_before(mod_api::InsideEffect::Extinguish, |view| {
            assert!(view.destroy_block(CAULDRON, false));
            assert!(!view.hurt("minecraft:generic", 1.0));
        });
    }
}

#[mod_api::__subscriptions]
impl mod_api::Hooks for HurtAfterBreak {
    fn register(&self, r: &mut dyn mod_api::Registrar, _: &mod_api::RegistrationContext) {
        let key = r.block_key("minecraft:water_cauldron");
        r.block_part(key, HurtAfterBreak);
    }
    fn vanilla_game_event(
        &self,
        host: &mut dyn mod_api::ServerHost,
        event: &mut mod_api::VanillaGameEventEvent<'_>,
    ) -> mod_api::Flow {
        let heard: &str = event.event;
        if heard == "minecraft:block_destroy"
            && KILL_ON_BREAK.swap(false, std::sync::atomic::Ordering::SeqCst)
        {
            assert!(
                host.commands()
                    .run_command("kill @e[type=minecraft:falling_block]")
            );
        }
        mod_api::Flow::Continue
    }
    fn entity_invulnerability_check(
        &self,
        _: mod_api::LevelSide<'_>,
        event: &mut mod_api::EntityInvulnerabilityCheckEvent<'_>,
    ) {
        if event.kind == "minecraft:falling_block"
            && event.source.damage_type == "minecraft:generic"
        {
            BREAK_HURT_ASKS.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        }
    }
}

/// A mod that puts the oak boats' fire out when a plate is pressed (`block_activate`).
struct DouseOnPress;

#[mod_api::__subscriptions]
impl mod_api::Hooks for DouseOnPress {
    fn vanilla_game_event(
        &self,
        host: &mut dyn mod_api::ServerHost,
        event: &mut mod_api::VanillaGameEventEvent<'_>,
    ) -> mod_api::Flow {
        let heard: &str = event.event;
        if heard == "minecraft:block_activate" {
            assert!(
                host.commands()
                    .run_command("data merge entity @e[type=minecraft:oak_boat,limit=1] {Fire:0s}")
            );
        }
        mod_api::Flow::Continue
    }
}

/// An `entity_size` answer that widens an entity of the size `vanilla` to three blocks.
fn three_wide(vanilla: [f32; 3]) -> Option<sunrise_sim::pose::SizeAnswer> {
    Some(sunrise_sim::pose::SizeAnswer {
        pose: mod_api::Pose::Standing,
        vanilla,
        size: Some([3.0, vanilla[1], vanilla[2]]),
    })
}

/// The effects one walk of a half-block cube over `moves` queues, as its `applyAndClear` runs them, in order.
fn walk_log(
    game: &mut ServerGame<'_>,
    lp: &mut ServerTurn,
    moves: &[sunrise_sim::entities::Movement],
) -> Vec<&'static str> {
    let mut effects =
        game.block_effects_walk(lp, (0, "minecraft:oak_boat"), moves, half_block, 0.0);
    let mut log = WalkLog(Vec::new());
    effects.apply_and_clear(&mut log);
    log.0
}

/// An entity that is always alive and burning, and writes down what the walk's flush asks of it.
struct WalkLog(Vec<&'static str>);

impl mod_api::InsideEntityAccess for WalkLog {
    fn id(&self) -> u32 {
        0
    }
    fn kind(&self) -> &str {
        "minecraft:oak_boat"
    }
    fn is_alive(&self) -> bool {
        true
    }
    fn position(&self) -> [f64; 3] {
        [0.0; 3]
    }
    fn bounding_box(&self) -> [[f64; 3]; 2] {
        [[0.0; 3]; 2]
    }
    fn delta_movement(&self) -> [f64; 3] {
        [0.0; 3]
    }
    fn fire_ticks(&self) -> i32 {
        1
    }
    fn is_on_fire(&self) -> bool {
        true
    }
    fn fall_distance(&self) -> f64 {
        0.0
    }
    fn block_state(&self, _: [i32; 3]) -> Option<mod_api::BlockState> {
        None
    }
    fn push(&mut self, _: [f64; 3]) -> bool {
        false
    }
    fn set_delta_movement(&mut self, _: [f64; 3]) -> bool {
        false
    }
    fn make_stuck_in_block(&mut self, _: [f64; 3]) -> bool {
        false
    }
    fn reset_fall_distance(&mut self) {}
    fn set_remaining_fire_ticks(&mut self, _: i32) {}
    fn add_effect(&mut self, _: mod_api::EffectKey, _: i32, _: u8) -> bool {
        false
    }
    fn hurt_with_source(
        &mut self,
        _: &str,
        _: f32,
        _: Option<mod_api::EntityRef>,
        _: Option<mod_api::EntityRef>,
    ) -> bool {
        false
    }
    fn lava_hurt(&mut self) -> bool {
        false
    }
    fn set_block(&mut self, _: [i32; 3], _: mod_api::BlockState) -> bool {
        false
    }
    fn destroy_block(&mut self, _: [i32; 3], _: bool) -> bool {
        false
    }
    fn apply_effect(&mut self, effect: mod_api::InsideEffect) {
        use mod_api::InsideEffect as Effect;
        self.0.push(match effect {
            Effect::Freeze => "Freeze",
            Effect::ClearFreeze => "ClearFreeze",
            Effect::FireIgnite => "FireIgnite",
            Effect::LavaIgnite => "LavaIgnite",
            Effect::Extinguish => "Extinguish",
        });
    }
    fn apply_builtin(&mut self, action: mod_api::__private::BuiltinInsideAction) {
        use mod_api::__private::BuiltinInsideAction as Action;
        self.0.push(match action {
            Action::FireHurt(_) => "FireHurt",
            Action::LavaHurt => "LavaHurt",
            Action::PowderSnowMelt(_) => "PowderSnowMelt",
            Action::LayeredCauldronExtinguish { .. } => "LayeredCauldronExtinguish",
        });
    }
}

/// A half-block cube standing at `at`, for walks over hand-placed cells.
fn half_block(at: Vec3) -> Aabb {
    Aabb::new(
        at.subtract(Vec3::new(0.25, 0.0, 0.25)),
        at.add_vector(Vec3::new(0.25, 0.5, 0.25)),
    )
}

#[test]
#[ignore = "daily"]
fn a_lava_cauldron_burns_orbs_falling_blocks_boats_and_minecarts() {
    if run_fresh_cases(
        "game::lava_cauldron_contact_tests::a_lava_cauldron_burns_orbs_falling_blocks_boats_and_minecarts",
        CASE,
        &[
            "orb",
            "falling_block",
            "boat",
            "minecart",
            "invulnerable_orb",
            "invulnerable_boat",
            "invulnerable_minecart",
            "rising_boat",
            "rising_invulnerable_boat",
            "driven_boat_leaving_the_cauldron",
            "driven_boat_teleported_after_its_move",
            "boat_left_by_its_driver_after_its_move",
            "driven_boat_blocked_after_its_move",
            "boat_after_a_hook_removes_an_earlier_one",
            "later_boat_after_a_hook_removes_two_before_it",
            "burning_boat_spared_after_a_hook_removes_an_earlier_one",
            "driven_burning_boat_spared_after_a_hook_removes_an_earlier_one",
            "burning_boat_put_out_after_a_melt_hook_removes_an_earlier_one",
            "driven_boat_full_log_blocked_move",
            "driven_boat_full_log_cancelled_move",
            "ridden_boat",
            "rising_minecart",
            "rising_new_minecart",
            "silent_orb",
            "silent_boat",
            "silent_minecart",
            "burning_minecart",
            "burning_minecart_in_water",
            "burning_minecart_in_powder_snow",
            "cancelled_boat",
            "cancelled_minecart",
            "frozen_boat_between_cauldrons",
            "frozen_boat_on_fire",
            "told_minecart",
            "boat_from_water_into_lava",
            "new_minecart_from_water_into_lava",
            "minecart_relit_by_its_own_lava_check",
            "burning_boats_and_minecarts_in_rain",
            "minecarts_lit_and_hurt_by_fire_blocks",
            "minecart_broken_in_lava_still_burns",
            "tnt_minecart_draws_from_its_own_random",
            "walk_steps_across_axes",
            "walk_keeps_a_visited_cell",
            "invulnerable_falling_block",
            "burning_orb_in_a_water_cauldron",
            "burning_falling_block_in_a_water_cauldron",
            "burning_boat_in_a_water_cauldron",
            "burning_minecart_in_a_water_cauldron",
            "burning_orb_in_a_powder_snow_cauldron",
            "burning_falling_block_in_a_powder_snow_cauldron",
            "burning_boat_in_a_powder_snow_cauldron",
            "burning_minecart_in_a_powder_snow_cauldron",
            "unlit_boat_in_a_water_cauldron",
            "orb_falling_block_boat_and_minecart_told_to_a_part",
            "orb_falling_block_boat_and_minecart_hurt_by_a_part_callback",
            "boat_removed_by_a_hook_in_its_first_pass",
            "falling_block_killed_by_a_hook_as_it_lands",
            "falling_block_and_minecart_killed_by_a_hook_between_two_cauldrons",
            "falling_block_killed_by_a_hook_before_its_portal",
            "falling_block_made_invulnerable_by_a_mod",
            "orb_stuck_by_a_part_callback",
            "resized_orb_and_falling_block_beside_the_cauldron",
            "falling_block_hurt_by_a_part_after_a_hook_killed_it",
            "burning_boat_put_out_by_a_hook_as_it_presses_a_plate",
        ],
    ) {
        return;
    }
    let case = std::env::var(CASE).unwrap_or_default();
    let run = || {
        with_cauldron(|game| {
            game.with_turn(|game, lp| match case.as_str() {
                // An orb on the floor: lit and hurt 4, then the next `baseTick` burn discards it.
                "orb" => {
                    summon(game, lp, "minecraft:experience_orb", 64.25, "{Value:1}");
                    assert_eq!(burns(game, lp, entity_walk), 1);
                    assert_eq!(orb_state(lp), (1, 300));
                    assert_eq!(burns(game, lp, entity_walk), 0);
                    assert!(orbs(lp).is_empty(), "the burn discards the orb");
                }
                // A hanging falling block: lit for 300; `hurtServer` only marks it hurt.
                "falling_block" => {
                    let nbt = r#"{BlockState:{Name:"minecraft:sand"},Time:1,NoGravity:1b}"#;
                    summon(game, lp, "minecraft:falling_block", 64.5, nbt);
                    assert!(!falling_state(lp).1);
                    assert_eq!(burns(game, lp, entity_walk), 0);
                    assert_eq!(falling(lp).len(), 1);
                    assert_eq!(falling_state(lp), (300, true));
                }
                // A boat's two passes each hurt it for 40, with the burn sound; the second breaks it.
                "boat" => {
                    summon(game, lp, "minecraft:oak_boat", 64.25, "{}");
                    assert_eq!(burns(game, lp, tick_boats), 2);
                    assert!(boats(lp).is_empty(), "the lava breaks the boat");
                }
                // A cart's two passes a tick (after `move`, then in its tick): the second breaks it.
                "minecart" => {
                    summon(game, lp, "minecraft:minecart", 64.25, "{}");
                    assert_eq!(burns(game, lp, tick_carts), 2);
                    assert!(carts(lp).is_empty(), "the lava breaks the cart");
                }
                // `Invulnerable` orb: no hurt or sound, but lit; burnt to 299, then relit to 300. A refused `lavaHurt` draws no pitch from its own random.
                "invulnerable_orb" => {
                    summon(
                        game,
                        lp,
                        "minecraft:experience_orb",
                        64.25,
                        "{Value:1,Invulnerable:1b}",
                    );
                    for _ in 0..2 {
                        let random = orb_random(lp);
                        assert_eq!(burns(game, lp, entity_walk), 0);
                        assert_eq!(orb_state(lp), (5, 300));
                        assert_eq!(orb_random(lp), random, "no burn pitch drawn");
                    }
                }
                // Invulnerable boat: lit, no burn sound; the first pass thaws it, with its sound.
                "invulnerable_boat" => {
                    summon(
                        game,
                        lp,
                        "minecraft:oak_boat",
                        64.25,
                        "{Invulnerable:1b,TicksFrozen:100}",
                    );
                    assert_eq!(boat_body(lp, 0).ticks_frozen, 100);
                    for thaws in [1, 0] {
                        let heard = burns_and_extinguishes(game, lp, tick_boats);
                        assert_eq!(heard, (0, thaws));
                        let boat = boat_body(lp, 0);
                        assert_eq!((boat.damage, boat_base(lp, 0).fire_ticks), (0.0, 300));
                        assert_eq!(boat.ticks_frozen, 0);
                    }
                }
                // A cart has no `baseTick`: its fire stays at 300.
                "invulnerable_minecart" => {
                    summon(
                        game,
                        lp,
                        "minecraft:minecart",
                        64.25,
                        "{Invulnerable:1b,TicksFrozen:100}",
                    );
                    assert_eq!(cart_body(lp, 0).ticks_frozen, 100);
                    for thaws in [1, 0] {
                        let heard = burns_and_extinguishes(game, lp, tick_carts);
                        assert_eq!(heard, (0, thaws));
                        let cart = cart_body(lp, 0);
                        assert_eq!((cart.damage, cart.fire_ticks), (0.0, 300));
                        assert_eq!(cart.ticks_frozen, 0);
                    }
                }
                // A boat rising out ends above the cauldron, but both passes sweep from inside it.
                "rising_boat" => {
                    let nbt = "{NoGravity:1b,Motion:[0.0d,0.6d,0.0d]}";
                    summon(game, lp, "minecraft:oak_boat", 64.5, nbt);
                    assert_eq!(burns(game, lp, tick_boats), 2);
                    assert!(boats(lp).is_empty(), "the swept lava breaks the boat");
                }
                // The same move, hurts refused: the box ends clear (top at 65), the sweep still lit it.
                "rising_invulnerable_boat" => {
                    let nbt = "{NoGravity:1b,Invulnerable:1b,Motion:[0.0d,0.6d,0.0d]}";
                    summon(game, lp, "minecraft:oak_boat", 64.5, nbt);
                    assert_eq!(burns(game, lp, tick_boats), 0);
                    assert!(
                        boat_bounds(lp, 0).min_position().y > 65.0,
                        "{:?}",
                        boat_base(lp, 0).position()
                    );
                    assert_eq!(boat_base(lp, 0).fire_ticks, 300);
                }
                // A guest's packet lifts its boat out: the first pass sweeps that move, one hurt.
                "driven_boat_leaving_the_cauldron" => {
                    lift_driven_boat(game, lp);
                    assert_eq!(burns(game, lp, tick_boats), 1);
                    assert_eq!(boat_base(lp, 0).fire_ticks, 300);
                }
                // A teleport after that move drops it (`clearMovementThisTick`): no contact.
                "driven_boat_teleported_after_its_move" => {
                    lift_driven_boat(game, lp);
                    let [x, _, z] = CAULDRON;
                    let command = format!("tp @e[type=minecraft:oak_boat] {} 66 {}", x + 3, z);
                    assert!(game.as_console(lp, |g, lp| g.run_command(lp, &command)));
                    assert_eq!(burns(game, lp, tick_boats), 0);
                    assert_eq!(boat_base(lp, 0).fire_ticks, 0);
                }
                // A driver who gets out leaves the move recorded for the boat's own pass.
                "boat_left_by_its_driver_after_its_move" => {
                    lift_driven_boat(game, lp);
                    unseat(game, lp, 1);
                    assert_eq!(burns(game, lp, tick_boats), 1);
                    assert_eq!(boat_base(lp, 0).fire_ticks, 300);
                }
                // A rejected move blocked outright drops the accepted one (`removeLatestMovementRecording`).
                "driven_boat_blocked_after_its_move" => {
                    let [x, y, z] = CAULDRON;
                    set_block(game, lp, [x + 1, y + 1, z], "minecraft:stone");
                    let [fx, _, fz] = CAULDRON.map(f64::from);
                    // The boat's box (1.375 wide) ends at the stone's face, x + 1.
                    game.summon_with_nbt(
                        lp,
                        "minecraft:oak_boat",
                        [fx + 0.3125, 64.5, fz + 0.5],
                        "{NoGravity:1b}",
                    )
                    .unwrap()
                    .expect("summon the boat");
                    let boat = boat_base(lp, 0).id.get();
                    drive(game, lp, boat);
                    let at = boat_base(lp, 0).position();
                    let request = |x: f64| sunrise_protocol::packets::play::MoveVehicleRequest {
                        position: [x, 65.2, at.z],
                        yaw: 0.0,
                        pitch: 0.0,
                        on_ground: false,
                    };
                    game.guest_move_vehicle(lp, 1, &request(at.x));
                    assert_eq!(boat_body(lp, 0).recorded_moves.len(), 1);
                    game.guest_move_vehicle(lp, 1, &request(at.x + 1.0));
                    let back = Vec3::new(at.x, 65.2, at.z);
                    assert_eq!(boat_base(lp, 0).position(), back, "the move is put back");
                    let moves = &boat_body(lp, 0).recorded_moves;
                    assert!(moves.is_empty(), "{moves:?}");
                    assert_eq!(burns(game, lp, tick_boats), 0);
                    assert_eq!(boat_base(lp, 0).fire_ticks, 0);
                }
                // A hook in the first hurt kills an earlier boat: the passes find the burning one again.
                "boat_after_a_hook_removes_an_earlier_one" => {
                    host_lan(game, lp);
                    summon_birch_boat(game, lp);
                    summon(game, lp, "minecraft:oak_boat", 64.25, "{}");
                    assert_eq!(boats(lp).len(), 2);
                    assert_eq!(burns(game, lp, tick_boats), 2);
                    assert!(BIRCH_BOATS_KILLED.load(std::sync::atomic::Ordering::SeqCst));
                    assert!(boats(lp).is_empty(), "{:?}", boats(lp).len());
                }
                // The hook kills the first boat and the lava breaks the second: the third still ticks.
                "later_boat_after_a_hook_removes_two_before_it" => {
                    host_lan(game, lp);
                    summon_birch_boat(game, lp);
                    summon(game, lp, "minecraft:oak_boat", 64.25, "{}");
                    let from = summon_burning_boat(game, lp);
                    assert_eq!(boats(lp).len(), 3);
                    assert_eq!(burns(game, lp, tick_boats), 2);
                    assert!(BIRCH_BOATS_KILLED.load(std::sync::atomic::Ordering::SeqCst));
                    assert_eq!(boats(lp).len(), 1);
                    assert_eq!(boat_body(lp, 0).entity_type(), "minecraft:oak_boat");
                    let b = boat_base(lp, 0);
                    assert_eq!(b.fire_ticks, 19, "its fire burns down");
                    assert!(b.position().x > from, "it moves: {:?}", b.position());
                }
                // The fire's hurt: the hook kills the earlier boat and cancels it; the tick goes on.
                "burning_boat_spared_after_a_hook_removes_an_earlier_one" => {
                    host_lan(game, lp);
                    summon_birch_boat(game, lp);
                    let from = summon_burning_boat(game, lp);
                    tick_boats(game, lp);
                    assert!(BIRCH_BOATS_KILLED.load(std::sync::atomic::Ordering::SeqCst));
                    assert_eq!(boats(lp).len(), 1);
                    let b = boat_base(lp, 0);
                    assert_eq!((boat_body(lp, 0).damage, b.fire_ticks), (0.0, 19));
                    assert!(b.position().x > from, "it moves: {:?}", b.position());
                }
                // The same for a guest's boat: it stays where its driver left it, burning down.
                "driven_burning_boat_spared_after_a_hook_removes_an_earlier_one" => {
                    summon_birch_boat(game, lp);
                    let from = summon_burning_boat(game, lp);
                    let boat = boat_base(lp, 1).id.get();
                    drive(game, lp, boat);
                    tick_boats(game, lp);
                    assert!(BIRCH_BOATS_KILLED.load(std::sync::atomic::Ordering::SeqCst));
                    assert_eq!(boats(lp).len(), 1);
                    let b = boat_base(lp, 0);
                    let damage = boat_body(lp, 0).damage;
                    assert_eq!((b.id.get(), damage, b.fire_ticks), (boat, 0.0, 19));
                    assert_eq!(b.position().x, from);
                }
                // `vehicle rain`: rain puts a burning boat and minecart out under the open sky, not under a roof.
                "burning_boats_and_minecarts_in_rain" => {
                    rain_over_the_level(game, lp);
                    let at = |n: usize, roofed: bool| {
                        (2.0 + 3.0 * n as f64, if roofed { 8.5 } else { 2.5 })
                    };
                    for (n, kind) in ["minecraft:oak_boat", "minecraft:minecart"]
                        .into_iter()
                        .enumerate()
                    {
                        for roofed in [false, true] {
                            let (x, z) = at(n, roofed);
                            if roofed {
                                set_block(game, lp, [x as i32, 202, z as i32], "minecraft:stone");
                            }
                            let nbt = "{Fire:300s,Invulnerable:1b,NoGravity:1b}";
                            game.summon_with_nbt(lp, kind, [x, 200.0, z], nbt)
                                .unwrap()
                                .expect("summon the vehicle");
                        }
                    }
                    tick_boats(game, lp);
                    tick_carts(game, lp);
                    let fire = |lp: &ServerTurn, roofed: bool| {
                        let z = at(0, roofed).1;
                        let boat = boats(lp)
                            .into_iter()
                            .find(|&key| base_of(lp, key).position().z == z);
                        let cart = carts(lp)
                            .into_iter()
                            .find(|&key| base_of(lp, key).position().z == z);
                        let cart = lp.common.lv.bodies.carts.get(cart.unwrap()).unwrap();
                        (base_of(lp, boat.unwrap()).fire_ticks, cart.fire_ticks)
                    };
                    assert_eq!(fire(lp, false), (0, 0), "the rain puts both out");
                    assert_eq!(fire(lp, true), (299, 300), "the roof keeps both burning");
                }
                // `cart fire block`: a fire block lights a cart (a cooldown counts up), thaws it and burns it to breaking.
                "minecarts_lit_and_hurt_by_fire_blocks" => {
                    let nbt = [
                        "{}",
                        "{Fire:-5s}",
                        "{Invulnerable:1b,TicksFrozen:100}",
                        "{Fire:0s}",
                    ];
                    for (n, nbt) in nbt.into_iter().enumerate() {
                        let x = 2 + 3 * n as i32;
                        set_block(game, lp, [x, 199, 2], "minecraft:stone");
                        set_block(game, lp, [x, 200, 2], "minecraft:fire");
                        game.summon_with_nbt(
                            lp,
                            "minecraft:minecart",
                            [f64::from(x) + 0.5, 200.0, 2.5],
                            nbt,
                        )
                        .unwrap()
                        .expect("summon the minecart");
                    }
                    let state = |lp: &ServerTurn| {
                        let mut rows: Vec<_> = carts(lp)
                            .into_iter()
                            .map(|key| {
                                let c = lp.common.lv.bodies.carts.get(key).unwrap();
                                (base_of(lp, key).position().x, c.fire_ticks, c.ticks_frozen)
                            })
                            .collect();
                        rows.sort_by(|a, b| a.0.total_cmp(&b.0));
                        rows.into_iter()
                            .map(|(_, fire, frozen)| (fire, frozen))
                            .collect::<Vec<_>>()
                    };
                    tick_carts(game, lp);
                    assert_eq!(
                        state(lp),
                        [(160, 0), (-3, 0), (160, 0), (160, 0)],
                        "lit, counted up, thawed"
                    );
                    tick_carts(game, lp);
                    assert_eq!(state(lp), [(160, 0), (-1, 0), (160, 0), (160, 0)]);
                    tick_carts(game, lp);
                    assert_eq!(
                        state(lp),
                        [(160, 0)],
                        "the fire hurts broke the vulnerable carts"
                    );
                }
                // The burning boat melts powder snow; a hook kills the earlier boat; the snow still puts it out.
                "burning_boat_put_out_after_a_melt_hook_removes_an_earlier_one" => {
                    host_lan(game, lp);
                    summon_birch_boat(game, lp);
                    replace_cauldron(game, lp, "minecraft:powder_snow");
                    summon(
                        game,
                        lp,
                        "minecraft:oak_boat",
                        64.0,
                        "{Fire:100s,Invulnerable:1b,NoGravity:1b}",
                    );
                    let oak = boat_base(lp, 1).id.get();
                    let event = "minecraft:entity.generic.extinguish_fire";
                    let put_out = heard(game, lp, event, tick_boats);
                    assert!(BIRCH_BOATS_KILLED.load(std::sync::atomic::Ordering::SeqCst));
                    assert_eq!(boats(lp).len(), 1);
                    let b = boat_base(lp, 0);
                    assert_eq!((b.id.get(), b.fire_ticks), (oak, 0));
                    assert_eq!(put_out, 1);
                    let [x, y, z] = CAULDRON;
                    let state = lp.common.lv.world.block(x, y, z);
                    assert_eq!(&*game.res.facts().get(state).name, "minecraft:air");
                }
                // A move `vehicle.move` made, put back: logged (the first two merge at cap), dropped.
                "driven_boat_full_log_blocked_move" => {
                    let (before, _) = full_log_boat_moved_into_stone(game, lp);
                    let log = &boat_body(lp, 0).recorded_moves;
                    assert_eq!(log.len(), 99);
                    let merged = sunrise_sim::entities::Movement {
                        from: before[0].from,
                        to: before[1].to,
                        wanted: None,
                    };
                    assert_eq!(log[0], merged);
                    assert_eq!(log[1..], before[2..]);
                }
                // A move a mod cancels skips `vehicle.move`: the full log stays as it was.
                "driven_boat_full_log_cancelled_move" => {
                    let (before, _) = full_log_boat_moved_into_stone(game, lp);
                    assert_eq!(boat_body(lp, 0).recorded_moves, before);
                }
                // The host player's boat meets the lava too: two passes break it, the player gets off.
                "ridden_boat" => {
                    summon(game, lp, "minecraft:oak_boat", 64.25, "{}");
                    let (id, at) = (boat_base(lp, 0).id.get(), boat_base(lp, 0).position());
                    let mut player = sunrise_sim::motion::PlayerMotion::new(game.motion, at);
                    player.entity_id = 511;
                    game.hold_console_body(lp, Box::new(player));
                    bind_local_player(game, lp, 511, 511);
                    assert!(game.start_riding_target(lp, Target::Player, Target::Boat(id), true));
                    assert_eq!(burns(game, lp, tick_boats), 2);
                    assert!(boats(lp).is_empty(), "the lava breaks the boat");
                    assert_eq!(game.native_vehicle_id(lp, Target::Player), None);
                }
                // `OldMinecartBehavior` looks only where the cart is: rising out, it never meets it.
                "rising_minecart" => {
                    let nbt = "{NoGravity:1b,Motion:[0.0d,0.6d,0.0d]}";
                    summon(game, lp, "minecraft:minecart", 64.5, nbt);
                    assert_eq!(burns(game, lp, tick_carts), 0);
                    assert!(
                        cart_bounds(lp, 0).min_position().y > 65.0,
                        "{:?}",
                        cart_base(lp, 0).position()
                    );
                    let cart = cart_body(lp, 0);
                    assert_eq!((cart.damage, cart.fire_ticks), (0.0, 0));
                }
                // `NewMinecartBehavior` sweeps twice from inside the cauldron: two hurts break it.
                "rising_new_minecart" => {
                    with_new_minecarts(game);
                    let nbt = "{NoGravity:1b,Motion:[0.0d,0.6d,0.0d]}";
                    summon(game, lp, "minecraft:minecart", 64.5, nbt);
                    assert_eq!(burns(game, lp, tick_carts), 2);
                    assert!(carts(lp).is_empty(), "the swept lava breaks the cart");
                }
                // `Silent`: `lavaHurt` plays nothing, but the hurts land.
                "silent_orb" => {
                    summon(
                        game,
                        lp,
                        "minecraft:experience_orb",
                        64.25,
                        "{Value:1,Silent:1b}",
                    );
                    assert_eq!(burns(game, lp, entity_walk), 0);
                    assert_eq!(orb_state(lp), (1, 300));
                }
                // The thaw's extinguish sound has no `Silent` check.
                "silent_boat" => {
                    summon(
                        game,
                        lp,
                        "minecraft:oak_boat",
                        64.25,
                        "{Silent:1b,TicksFrozen:100}",
                    );
                    let heard = burns_and_extinguishes(game, lp, tick_boats);
                    assert_eq!(heard, (0, 1));
                    assert!(boats(lp).is_empty(), "the lava breaks the boat");
                }
                "silent_minecart" => {
                    summon(
                        game,
                        lp,
                        "minecraft:minecart",
                        64.25,
                        "{Silent:1b,TicksFrozen:100}",
                    );
                    let heard = burns_and_extinguishes(game, lp, tick_carts);
                    assert_eq!(heard, (0, 1));
                    assert!(carts(lp).is_empty(), "the lava breaks the cart");
                }
                // A cart runs no `Entity.baseTick`: nothing burns its fire down.
                "burning_minecart" => {
                    for _ in 0..2 {
                        let (fire, extinguished) = if carts(lp).is_empty() {
                            burning_cart_in(game, lp, "minecraft:air")
                        } else {
                            let event = "minecraft:entity.generic.extinguish_fire";
                            let extinguished = heard(game, lp, event, tick_carts);
                            (cart_body(lp, 0).fire_ticks, extinguished)
                        };
                        assert_eq!((fire, extinguished), (300, 0));
                    }
                }
                // `WaterFluid.entityInside`'s `EXTINGUISH` puts it out, with the sound.
                "burning_minecart_in_water" => {
                    assert_eq!(burning_cart_in(game, lp, "minecraft:water"), (0, 1));
                }
                // A burning cart melts the powder snow (`mob_griefing`), then EXTINGUISH puts it out.
                "burning_minecart_in_powder_snow" => {
                    assert_eq!(burning_cart_in(game, lp, "minecraft:powder_snow"), (0, 1));
                    let [x, y, z] = CAULDRON;
                    let state = lp.common.lv.world.block(x, y, z);
                    assert_eq!(&*game.res.facts().get(state).name, "minecraft:air");
                }
                // A mod cancels each hurt: no burn sound, but LAVA_IGNITE still lights the boat.
                "cancelled_boat" => {
                    summon(game, lp, "minecraft:oak_boat", 64.25, "{}");
                    assert_eq!(burns(game, lp, tick_boats), 0);
                    let boat = boat_body(lp, 0);
                    assert_eq!((boat.damage, boat_base(lp, 0).fire_ticks), (0.0, 300));
                }
                "cancelled_minecart" => {
                    summon(game, lp, "minecraft:minecart", 64.25, "{}");
                    assert_eq!(burns(game, lp, tick_carts), 0);
                    let cart = cart_body(lp, 0);
                    assert_eq!((cart.damage, cart.fire_ticks), (0.0, 300));
                }
                // A frozen boat between two cauldrons: thawed, broken, then the extinguish sound.
                "frozen_boat_between_cauldrons" => {
                    let [x, y, z] = CAULDRON;
                    let command = format!("setblock {} {y} {z} minecraft:lava_cauldron", x + 1);
                    assert!(game.as_console(lp, |g, lp| g.run_command(lp, &command)));
                    let at = [f64::from(x + 1), 64.25, f64::from(z) + 0.5];
                    game.summon_with_nbt(lp, "minecraft:oak_boat", at, "{TicksFrozen:100}")
                        .unwrap()
                        .expect("summon the boat");
                    let heard = burns_and_extinguishes(game, lp, tick_boats);
                    assert_eq!(heard, (2, 1));
                    assert!(boats(lp).is_empty(), "the lava breaks the boat");
                }
                // Fire thaws it too (CLEAR_FREEZE) with the extinguish sound; `inFire` is refused.
                "frozen_boat_on_fire" => {
                    // Fire needs a floor to stay; the fixture's chunks are empty.
                    let [x, y, z] = CAULDRON;
                    let command = format!("setblock {x} {} {z} minecraft:stone", y - 1);
                    assert!(game.as_console(lp, |g, lp| g.run_command(lp, &command)));
                    replace_cauldron(game, lp, "minecraft:fire");
                    let state = lp.common.lv.world.block(x, y, z);
                    assert_eq!(&*game.res.facts().get(state).name, "minecraft:fire");
                    summon(
                        game,
                        lp,
                        "minecraft:oak_boat",
                        64.0,
                        "{Invulnerable:1b,TicksFrozen:100}",
                    );
                    let heard = burns_and_extinguishes(game, lp, tick_boats);
                    assert_eq!(heard, (0, 1));
                    let boat = boat_body(lp, 0);
                    assert_eq!((boat.damage, boat.ticks_frozen), (0.0, 0));
                    assert_eq!(boat_base(lp, 0).fire_ticks, 160);
                }
                // A cart the lava breaks still reaches `entity_tick_post`, as removed entities do.
                "told_minecart" => {
                    summon(game, lp, "minecraft:minecart", 64.25, "{}");
                    let id = cart_base(lp, 0).id.get();
                    entity_walk(game, lp);
                    assert!(carts(lp).is_empty(), "the lava breaks the cart");
                    assert_eq!(*TOLD_POST.lock().unwrap(), [id]);
                }
                // Steps apply in order: water's EXTINGUISH, then lava's LAVA_IGNITE, so it ends lit.
                "boat_from_water_into_lava" => {
                    let [x, y, z] = CAULDRON;
                    set_block(game, lp, [x, y, z], "minecraft:water");
                    set_block(game, lp, [x + 2, y, z], "minecraft:lava");
                    let nbt = "{Invulnerable:1b,NoGravity:1b,Motion:[1.5d,0.0d,0.0d]}";
                    summon(game, lp, "minecraft:oak_boat", 64.0, nbt);
                    for fire in [0, 300] {
                        tick_boats(game, lp);
                        assert_eq!(boat_base(lp, 0).fire_ticks, fire);
                    }
                    assert!(
                        boat_bounds(lp, 0).max_position().x > f64::from(x + 2),
                        "{:?}",
                        boat_base(lp, 0).position()
                    );
                }
                // The same order for a `NewMinecartBehavior` cart falling from water into lava.
                "new_minecart_from_water_into_lava" => {
                    with_new_minecarts(game);
                    let [x, y, z] = CAULDRON;
                    set_block(game, lp, [x, y - 1, z], "minecraft:stone");
                    set_block(game, lp, [x, y, z], "minecraft:lava");
                    set_block(game, lp, [x, y + 2, z], "minecraft:water");
                    let nbt = "{Invulnerable:1b,Motion:[0.0d,-1.5d,0.0d]}";
                    summon(game, lp, "minecraft:minecart", 66.0, nbt);
                    tick_carts(game, lp);
                    let at = cart_base(lp, 0).position();
                    assert!(at.y < f64::from(y) + 0.888, "{at:?}");
                    assert_eq!(cart_body(lp, 0).fire_ticks, 300);
                }
                // Between powder snow and lava: each pass lights, then douses; its own check relights.
                "minecart_relit_by_its_own_lava_check" => {
                    let [x, y, z] = CAULDRON;
                    replace_cauldron(game, lp, "minecraft:air");
                    set_block(game, lp, [x, y - 1, z], "minecraft:stone");
                    set_block(game, lp, [x + 1, y - 1, z], "minecraft:stone");
                    let at = [f64::from(x + 1), f64::from(y), f64::from(z) + 0.5];
                    game.summon_with_nbt(lp, "minecraft:minecart", at, "{Invulnerable:1b}")
                        .unwrap()
                        .unwrap();
                    tick_carts(game, lp);
                    assert_eq!(cart_body(lp, 0).fire_ticks, 0);
                    assert!(game.as_console(lp, |g, lp| {
                        g.run_command(lp, "gamerule mob_griefing false")
                    }));
                    set_block(game, lp, [x, y, z], "minecraft:powder_snow");
                    set_block(game, lp, [x + 1, y, z], "minecraft:lava");
                    tick_carts(game, lp);
                    let cart = cart_body(lp, 0);
                    assert_eq!((cart.fire_ticks, cart.ticks_frozen), (300, 0));
                }
                // Lava breaks the cart in its second pass; its own check still burns: three sounds.
                "minecart_broken_in_lava_still_burns" => {
                    let [x, y, z] = CAULDRON;
                    replace_cauldron(game, lp, "minecraft:air");
                    set_block(game, lp, [x, y - 1, z], "minecraft:stone");
                    summon(game, lp, "minecraft:minecart", f64::from(y), "{}");
                    tick_carts(game, lp);
                    set_block(game, lp, [x, y, z], "minecraft:lava");
                    assert_eq!(burns(game, lp, tick_carts), 3);
                    assert!(carts(lp).is_empty());
                }
                // A TNT cart's first `lavaHurt` primes its fuse from its random; its tick counts it down.
                "tnt_minecart_draws_from_its_own_random" => {
                    summon(
                        game,
                        lp,
                        "minecraft:tnt_minecart",
                        f64::from(CAULDRON[1]) + 0.25,
                        "{}",
                    );
                    let key = carts(lp)[0];
                    // A seed for fuse 25 (`nextInt(20) + nextInt(20)`); fuse 0 explodes on priming.
                    let seeded = EntityRandom::own(LegacyRandom::new(7643));
                    *lp.common.lv.store.random_mut(key).unwrap() = seeded;
                    let mut random = lp.common.lv.store.random_mut(key).unwrap().clone();
                    assert_eq!(burns(game, lp, tick_carts), 2);
                    let fuse =
                        random.next_int_bound(20).unwrap() + random.next_int_bound(20).unwrap();
                    assert_eq!(fuse, 25);
                    let _ = random.next_float();
                    let _ = random.next_float();
                    assert_eq!(cart_body(lp, 0).fuse, fuse - 1);
                    let own = lp.common.lv.store.random_mut(key).unwrap();
                    assert_eq!(own.clone().next_int(), random.next_int());
                }
                // Up through snow and stone, then east into lava: snow and lava stay in separate steps.
                "walk_steps_across_axes" => {
                    let [x, y, z] = CAULDRON;
                    replace_cauldron(game, lp, "minecraft:air");
                    set_block(game, lp, [x, y + 1, z], "minecraft:powder_snow");
                    set_block(game, lp, [x, y + 2, z], "minecraft:stone");
                    set_block(game, lp, [x + 1, y + 2, z], "minecraft:lava");
                    let from =
                        Vec3::new(f64::from(x) + 0.5, f64::from(y) + 0.25, f64::from(z) + 0.5);
                    let delta = Vec3::new(1.0, 2.0, 0.0);
                    let movement = sunrise_sim::entities::Movement {
                        from,
                        to: from.add_vector(delta),
                        wanted: Some(delta),
                    };
                    // In one step the lava's CLEAR_FREEZE and LAVA_IGNITE would come before the snow's EXTINGUISH.
                    assert_eq!(
                        walk_log(game, lp, &[movement]),
                        [
                            "Freeze",
                            "PowderSnowMelt",
                            "Extinguish",
                            "ClearFreeze",
                            "LavaIgnite",
                            "LavaHurt"
                        ]
                    );
                }
                // A cell a move entered stays visited: the next move down into that water misses it.
                "walk_keeps_a_visited_cell" => {
                    let [x, y, z] = CAULDRON;
                    replace_cauldron(game, lp, "minecraft:water");
                    let at = |up: f64| {
                        Vec3::new(f64::from(x) + 0.5, f64::from(y) + up, f64::from(z) + 0.5)
                    };
                    let moves = [(1.2, 0.95), (0.95, 0.5)].map(|(from, to)| {
                        sunrise_sim::entities::Movement {
                            from: at(from),
                            to: at(to),
                            wanted: None,
                        }
                    });
                    assert_eq!(walk_log(game, lp, &moves), [] as [&str; 0]);
                    // The second move alone does meet it.
                    assert_eq!(walk_log(game, lp, &moves[1..]), ["Extinguish"]);
                }
                // `isInvulnerableToBase` refuses the lava's hurt: not marked hurt, but lit.
                "invulnerable_falling_block" => {
                    let nbt = r#"{BlockState:{Name:"minecraft:sand"},Time:1,NoGravity:1b,Invulnerable:1b}"#;
                    summon(game, lp, "minecraft:falling_block", 64.5, nbt);
                    entity_walk(game, lp);
                    assert_eq!(falling_state(lp), (300, false));
                }
                // The cauldron's `runBefore(EXTINGUISH)` lowers it a level, then EXTINGUISH puts the entity out, with the sound.
                "burning_orb_in_a_water_cauldron" => {
                    replace_cauldron(game, lp, "minecraft:water_cauldron[level=3]");
                    let nbt = "{Value:1,Fire:300s}";
                    summon(game, lp, "minecraft:experience_orb", 64.25, nbt);
                    assert_eq!(extinguishes(game, lp, entity_walk), 1);
                    assert_eq!(orb_state(lp).1, 0);
                    assert_eq!(cauldron(game, lp), "minecraft:water_cauldron[level=2]");
                }
                "burning_falling_block_in_a_water_cauldron" => {
                    replace_cauldron(game, lp, "minecraft:water_cauldron[level=3]");
                    let nbt = r#"{BlockState:{Name:"minecraft:sand"},Time:1,NoGravity:1b,Fire:300s}"#;
                    summon(game, lp, "minecraft:falling_block", 64.5, nbt);
                    assert_eq!(extinguishes(game, lp, entity_walk), 1);
                    assert_eq!(falling_state(lp).0, 0);
                    assert_eq!(cauldron(game, lp), "minecraft:water_cauldron[level=2]");
                }
                // The first pass puts it out; the second finds it unlit and leaves the cauldron be.
                "burning_boat_in_a_water_cauldron" => {
                    replace_cauldron(game, lp, "minecraft:water_cauldron[level=3]");
                    summon(game, lp, "minecraft:oak_boat", 64.25, "{Fire:300s}");
                    assert_eq!(extinguishes(game, lp, tick_boats), 1);
                    assert_eq!(boat_base(lp, 0).fire_ticks, 0);
                    assert_eq!(cauldron(game, lp), "minecraft:water_cauldron[level=2]");
                }
                "burning_minecart_in_a_water_cauldron" => {
                    replace_cauldron(game, lp, "minecraft:water_cauldron[level=3]");
                    summon(game, lp, "minecraft:minecart", 64.25, "{Fire:300s}");
                    assert_eq!(extinguishes(game, lp, tick_carts), 1);
                    assert_eq!(cart_body(lp, 0).fire_ticks, 0);
                    assert_eq!(cauldron(game, lp), "minecraft:water_cauldron[level=2]");
                }
                // A powder snow cauldron becomes a water cauldron a level lower.
                "burning_orb_in_a_powder_snow_cauldron" => {
                    replace_cauldron(game, lp, "minecraft:powder_snow_cauldron[level=3]");
                    let nbt = "{Value:1,Fire:300s}";
                    summon(game, lp, "minecraft:experience_orb", 64.25, nbt);
                    assert_eq!(extinguishes(game, lp, entity_walk), 1);
                    assert_eq!(orb_state(lp).1, 0);
                    assert_eq!(cauldron(game, lp), "minecraft:water_cauldron[level=2]");
                }
                "burning_falling_block_in_a_powder_snow_cauldron" => {
                    replace_cauldron(game, lp, "minecraft:powder_snow_cauldron[level=3]");
                    let nbt = r#"{BlockState:{Name:"minecraft:sand"},Time:1,NoGravity:1b,Fire:300s}"#;
                    summon(game, lp, "minecraft:falling_block", 64.5, nbt);
                    assert_eq!(extinguishes(game, lp, entity_walk), 1);
                    assert_eq!(falling_state(lp).0, 0);
                    assert_eq!(cauldron(game, lp), "minecraft:water_cauldron[level=2]");
                }
                "burning_boat_in_a_powder_snow_cauldron" => {
                    replace_cauldron(game, lp, "minecraft:powder_snow_cauldron[level=3]");
                    summon(game, lp, "minecraft:oak_boat", 64.25, "{Fire:300s}");
                    assert_eq!(extinguishes(game, lp, tick_boats), 1);
                    assert_eq!(boat_base(lp, 0).fire_ticks, 0);
                    assert_eq!(cauldron(game, lp), "minecraft:water_cauldron[level=2]");
                }
                "burning_minecart_in_a_powder_snow_cauldron" => {
                    replace_cauldron(game, lp, "minecraft:powder_snow_cauldron[level=3]");
                    summon(game, lp, "minecraft:minecart", 64.25, "{Fire:300s}");
                    assert_eq!(extinguishes(game, lp, tick_carts), 1);
                    assert_eq!(cart_body(lp, 0).fire_ticks, 0);
                    assert_eq!(cauldron(game, lp), "minecraft:water_cauldron[level=2]");
                }
                // An entity not on fire leaves the water alone, and hears nothing.
                "unlit_boat_in_a_water_cauldron" => {
                    replace_cauldron(game, lp, "minecraft:water_cauldron[level=3]");
                    summon(game, lp, "minecraft:oak_boat", 64.25, "{}");
                    assert_eq!(extinguishes(game, lp, tick_boats), 0);
                    assert_eq!(cauldron(game, lp), "minecraft:water_cauldron[level=3]");
                }
                // A part on the lava cauldron is told about each kind, by its id and type; `Invulnerable` keeps them all there.
                "orb_falling_block_boat_and_minecart_told_to_a_part" => {
                    let nbt = "{Value:1,Invulnerable:1b}";
                    summon(game, lp, "minecraft:experience_orb", 64.25, nbt);
                    let orb = base_of(lp, orbs(lp)[0]).id.get() as i32;
                    let heard = told(game, lp, entity_walk);
                    assert!(heard.contains(&(orb, "minecraft:experience_orb".into())));
                    kill_all(game, lp, "minecraft:experience_orb");
                    let nbt = r#"{BlockState:{Name:"minecraft:sand"},Time:1,NoGravity:1b,Invulnerable:1b}"#;
                    summon(game, lp, "minecraft:falling_block", 64.5, nbt);
                    let block = base_of(lp, falling(lp)[0]).id.get() as i32;
                    assert_eq!(
                        told(game, lp, entity_walk),
                        [(block, "minecraft:falling_block".into())]
                    );
                    kill_all(game, lp, "minecraft:falling_block");
                    summon(game, lp, "minecraft:oak_boat", 64.25, "{Invulnerable:1b}");
                    let boat = boat_base(lp, 0).id.get() as i32;
                    let heard = told(game, lp, tick_boats);
                    assert!(!heard.is_empty());
                    let all_boat = heard.iter().all(|t| *t == (boat, "minecraft:oak_boat".into()));
                    assert!(all_boat, "{heard:?}");
                    kill_all(game, lp, "minecraft:oak_boat");
                    summon(game, lp, "minecraft:minecart", 64.25, "{Invulnerable:1b}");
                    let cart = cart_base(lp, 0).id.get() as i32;
                    let heard = told(game, lp, tick_carts);
                    assert!(!heard.is_empty());
                    let all_cart = heard.iter().all(|t| *t == (cart, "minecraft:minecart".into()));
                    assert!(all_cart, "{heard:?}");
                }
                // A part's callback hurts each kind through its view; a hurt that kills stops the flush before the later callback.
                "orb_falling_block_boat_and_minecart_hurt_by_a_part_callback" => {
                    replace_cauldron(game, lp, "minecraft:water_cauldron[level=3]");
                    summon(game, lp, "minecraft:experience_orb", 64.25, "{Value:1}");
                    assert_eq!(
                        hurt_inside(game, lp, entity_walk),
                        ["minecraft:experience_orb hurt true, alive false"]
                    );
                    let nbt = r#"{BlockState:{Name:"minecraft:sand"},Time:1,NoGravity:1b}"#;
                    summon(game, lp, "minecraft:falling_block", 64.5, nbt);
                    assert_eq!(
                        hurt_inside(game, lp, entity_walk),
                        [
                            "minecraft:falling_block hurt false, alive true",
                            "minecraft:falling_block after"
                        ]
                    );
                    kill_all(game, lp, "minecraft:falling_block");
                    summon(game, lp, "minecraft:oak_boat", 64.25, "{}");
                    assert_eq!(
                        hurt_inside(game, lp, tick_boats),
                        ["minecraft:oak_boat hurt true, alive false"]
                    );
                    summon(game, lp, "minecraft:minecart", 64.25, "{}");
                    assert_eq!(
                        hurt_inside(game, lp, tick_carts),
                        ["minecraft:minecart hurt true, alive false"]
                    );
                }
                // The lava's hurt in the first pass runs a hook that removes the boat: `isAffectedByBlocks` skips the second pass, whose walk tells the part nothing.
                "boat_removed_by_a_hook_in_its_first_pass" => {
                    host_lan(game, lp);
                    summon(game, lp, "minecraft:oak_boat", 64.25, "{}");
                    let both = told(game, lp, tick_boats).len();
                    kill_all(game, lp, "minecraft:oak_boat");
                    summon(game, lp, "minecraft:oak_boat", 64.25, "{}");
                    REMOVE_HURT_BOAT.store(true, std::sync::atomic::Ordering::SeqCst);
                    let first = told(game, lp, tick_boats).len();
                    assert!(!REMOVE_HURT_BOAT.load(std::sync::atomic::Ordering::SeqCst));
                    assert_eq!((both, first), (2, 1));
                    game.native_removals_flush(lp);
                    assert!(boats(lp).is_empty());
                }
                // The cauldron's lowering in the pass runs a hook that kills the block, which lands in the same tick: `isAlive()` keeps it from dropping, though one left alive drops.
                "falling_block_killed_by_a_hook_as_it_lands" => {
                    host_lan(game, lp);
                    let nbt = r#"{BlockState:{Name:"minecraft:sand"},Time:1,Fire:300s}"#;
                    let mut landings = Vec::new();
                    for kill in [false, true] {
                        replace_cauldron(game, lp, "minecraft:water_cauldron[level=3]");
                        summon(game, lp, "minecraft:falling_block", 64.26, nbt);
                        *KILL_ON_BLOCK_CHANGE.lock().unwrap() =
                            kill.then_some("minecraft:falling_block");
                        entity_walk(game, lp);
                        game.native_removals_flush(lp);
                        landings.push((falling(lp).len(), items(lp), cauldron(game, lp)));
                        kill_all(game, lp, "minecraft:item");
                    }
                    let lowered = "minecraft:water_cauldron[level=2]".to_owned();
                    assert_eq!(landings, [(0, 1, lowered.clone()), (0, 0, lowered)]);
                }
                // A burning block or cart across two full water cauldrons lowers both; one a hook kills at the first lowering lowers no other (`applyAndClear` stops at a dead entity).
                "falling_block_and_minecart_killed_by_a_hook_between_two_cauldrons" => {
                    host_lan(game, lp);
                    let [x, y, z] = CAULDRON;
                    let both = [[x, y, z], [x + 1, y, z]];
                    let at = |y| [f64::from(x) + 1.0, y, f64::from(z) + 0.5];
                    let mut lowered = Vec::new();
                    for (kind, y, nbt) in [
                        (
                            "minecraft:falling_block",
                            64.26,
                            r#"{BlockState:{Name:"minecraft:sand"},Time:1,Fire:300s}"#,
                        ),
                        ("minecraft:minecart", 64.0, "{Fire:300s}"),
                    ] {
                        for kill in [false, true] {
                            for pos in both {
                                reset_block(game, lp, pos, "minecraft:water_cauldron[level=3]");
                            }
                            game.summon_with_nbt(lp, kind, at(y), nbt)
                                .unwrap()
                                .expect("summon");
                            *KILL_ON_BLOCK_CHANGE.lock().unwrap() = kill.then_some(kind);
                            if kind == "minecraft:minecart" {
                                tick_carts(game, lp);
                            } else {
                                entity_walk(game, lp);
                            }
                            game.native_removals_flush(lp);
                            let level_2 = "minecraft:water_cauldron[level=2]";
                            let count = both
                                .iter()
                                .filter(|&&pos| block_with_level(game, lp, pos) == level_2)
                                .count();
                            lowered.push((kind, kill, count));
                            kill_all(game, lp, "!minecraft:player");
                        }
                    }
                    assert_eq!(
                        lowered,
                        [
                            ("minecraft:falling_block", false, 2),
                            ("minecraft:falling_block", true, 1),
                            ("minecraft:minecart", false, 2),
                            ("minecraft:minecart", true, 1),
                        ]
                    );
                }
                // A burning block falls into a water cauldron beside a nether portal: alive it records its crossing, but one a hook kills at the cauldron's lowering does not (`canUsePortal`'s `isAlive()`).
                "falling_block_killed_by_a_hook_before_its_portal" => {
                    host_lan(game, lp);
                    let [x, y, z] = CAULDRON;
                    let nbt = r#"{BlockState:{Name:"minecraft:sand"},Time:1,Fire:300s}"#;
                    let mut travelled = Vec::new();
                    for kill in [false, true] {
                        reset_block(game, lp, [x + 1, y, z], "minecraft:nether_portal[axis=z]");
                        reset_block(game, lp, [x, y, z], "minecraft:water_cauldron[level=3]");
                        game.server.portals.pending.clear();
                        let at = [f64::from(x) + 1.0, 64.26, f64::from(z) + 0.5];
                        game.summon_with_nbt(lp, "minecraft:falling_block", at, nbt)
                            .unwrap()
                            .expect("summon");
                        *KILL_ON_BLOCK_CHANGE.lock().unwrap() =
                            kill.then_some("minecraft:falling_block");
                        entity_walk(game, lp);
                        game.native_removals_flush(lp);
                        travelled.push((
                            game.server.portals.pending.len(),
                            falling(lp).len(),
                            cauldron(game, lp),
                        ));
                        kill_all(game, lp, "!minecraft:player");
                        game.server.portals.pending.clear();
                    }
                    let lowered = "minecraft:water_cauldron[level=2]".to_owned();
                    assert_eq!(travelled, [(1, 1, lowered.clone()), (0, 0, lowered)]);
                }
                // A mod's `set_invulnerable` writes only the store's flag: it decides over the `Invulnerable` the block was loaded with, both ways.
                "falling_block_made_invulnerable_by_a_mod" => {
                    for (loaded, set) in [("0b", true), ("1b", false)] {
                        let nbt = format!(
                            r#"{{BlockState:{{Name:"minecraft:sand"}},Time:1,NoGravity:1b,Invulnerable:{loaded}}}"#
                        );
                        summon(game, lp, "minecraft:falling_block", 64.5, &nbt);
                        let id = base_of(lp, falling(lp)[0]).id.get();
                        let block = game.entity(lp, id).unwrap();
                        assert!(game.entity_set_invulnerable(lp, block, set));
                        entity_walk(game, lp);
                        assert_eq!(falling_state(lp), (300, !set));
                        kill_all(game, lp, "minecraft:falling_block");
                    }
                }
                // `Entity.makeStuckInBlock` from a part's callback: the multiplier waits for the orb's next move, and its fall starts over.
                "orb_stuck_by_a_part_callback" => {
                    replace_cauldron(game, lp, "minecraft:water_cauldron[level=3]");
                    let nbt = "{Value:1,NoGravity:1b,fall_distance:2.0d}";
                    summon(game, lp, "minecraft:experience_orb", 64.25, nbt);
                    STICK_INSIDE.lock().unwrap().clear();
                    in_level(game, lp, entity_walk);
                    assert_eq!(*STICK_INSIDE.lock().unwrap(), [false, true]);
                    let key = orbs(lp)[0];
                    let orb = lp.common.lv.bodies.orbs.get(key).unwrap();
                    assert_eq!(orb.stuck, Vec3::new(0.25, 0.5, 0.75));
                    assert_eq!(base_of(lp, key).fall_distance, 0.0);
                }
                // The walk takes the box an `entity_size` listener answered: three blocks wide, each reaches the lava from the next block, and the orb a tripwire there.
                "resized_orb_and_falling_block_beside_the_cauldron" => {
                    let [x, y, z] = CAULDRON;
                    let beside = |y| [f64::from(x) + 1.55, y, f64::from(z) + 0.5];
                    let orb = "{Value:1,NoGravity:1b}";
                    let sand = r#"{BlockState:{Name:"minecraft:sand"},Time:1,NoGravity:1b}"#;
                    for wide in [false, true] {
                        let fire = if wide { 300 } else { 0 };
                        // The cauldron pushes the wide orb out, so the tripwire gets one of its own.
                        for (block, height) in [
                            ("minecraft:lava_cauldron", 64.3),
                            ("minecraft:tripwire", 64.05),
                        ] {
                            reset_block(game, lp, [x, y, z], block);
                            let idle = lp.common.lv.world.block(x, y, z);
                            game.summon_with_nbt(lp, "minecraft:experience_orb", beside(height), orb)
                                .unwrap()
                                .expect("summon the orb");
                            let key = orbs(lp)[0];
                            let body = lp.common.lv.bodies.orbs.get_mut(key).unwrap();
                            body.size_answer =
                                three_wide(sunrise_sim::entities::ExperienceOrb::DIMENSIONS)
                                    .filter(|_| wide);
                            entity_walk(game, lp);
                            if block == "minecraft:tripwire" {
                                let pressed = lp.common.lv.world.block(x, y, z) != idle;
                                assert_eq!(pressed, wide, "tripwire");
                            } else {
                                assert_eq!(orb_state(lp).1, fire, "orb, wide {wide}");
                            }
                            kill_all(game, lp, "minecraft:experience_orb");
                        }
                        reset_block(game, lp, [x, y, z], "minecraft:lava_cauldron");
                        game.summon_with_nbt(lp, "minecraft:falling_block", beside(64.4), sand)
                            .unwrap()
                            .expect("summon the falling block");
                        let key = falling(lp)[0];
                        let body = lp.common.lv.bodies.falling.get_mut(key).unwrap();
                        body.size_answer = three_wide([0.98, 0.98, 0.833_000_06]).filter(|_| wide);
                        entity_walk(game, lp);
                        assert_eq!(falling_state(lp).0, fire, "falling block, wide {wide}");
                        kill_all(game, lp, "minecraft:falling_block");
                    }
                }
                // A hook kills the block inside a part's callback: the callback's hurt after that is refused before any mod is asked (`isInvulnerableToBase`'s `isRemoved()`).
                "falling_block_hurt_by_a_part_after_a_hook_killed_it" => {
                    use std::sync::atomic::Ordering::SeqCst;
                    host_lan(game, lp);
                    let nbt = r#"{BlockState:{Name:"minecraft:sand"},Time:1,NoGravity:1b}"#;
                    for kill in [false, true] {
                        reset_block(game, lp, CAULDRON, "minecraft:water_cauldron[level=3]");
                        summon(game, lp, "minecraft:falling_block", 64.5, nbt);
                        BREAK_HURT_ASKS.store(0, SeqCst);
                        KILL_ON_BREAK.store(kill, SeqCst);
                        in_level(game, lp, entity_walk);
                        assert_eq!(cauldron(game, lp), "minecraft:air", "the callback ran");
                        assert_eq!(BREAK_HURT_ASKS.load(SeqCst), usize::from(!kill));
                        game.native_removals_flush(lp);
                        assert_eq!(falling(lp).len(), usize::from(!kill));
                        kill_all(game, lp, "minecraft:falling_block");
                    }
                }
                // `wasOnFire` is read before `checkInsideBlocks` presses the plate: a hook that puts the boat out at the press still leaves the pass its extinguish sound.
                "burning_boat_put_out_by_a_hook_as_it_presses_a_plate" => {
                    host_lan(game, lp);
                    replace_cauldron(game, lp, "minecraft:oak_pressure_plate");
                    let [x, y, z] = CAULDRON;
                    let idle = lp.common.lv.world.block(x, y, z);
                    summon(game, lp, "minecraft:oak_boat", 64.0, "{Fire:300s}");
                    assert_eq!(extinguishes(game, lp, tick_boats), 1);
                    assert_ne!(lp.common.lv.world.block(x, y, z), idle, "pressed");
                    assert_eq!(boat_base(lp, 0).fire_ticks, 0);
                }
                case => panic!("unknown case {case:?}"),
            })
        })
    };
    if case.starts_with("cancelled_") {
        let mods: mod_api::Mods = vec![mod_api::ModEntry::new(
            "cancel_vehicle_damage",
            Box::new(CancelVehicleDamage),
        )]
        .into();
        mod_platform::testing::with_mods(mods, run);
    } else if matches!(
        case.as_str(),
        "boat_after_a_hook_removes_an_earlier_one"
            | "later_boat_after_a_hook_removes_two_before_it"
    ) || case.ends_with("_spared_after_a_hook_removes_an_earlier_one")
    {
        let cancel = case.contains("_spared_");
        let mods: mod_api::Mods = vec![mod_api::ModEntry::new(
            "kill_birch_boats",
            Box::new(KillBirchBoats { cancel }),
        )]
        .into();
        mod_platform::testing::with_mods(mods, run);
    } else if case == "burning_boat_put_out_after_a_melt_hook_removes_an_earlier_one" {
        let mods: mod_api::Mods = vec![mod_api::ModEntry::new(
            "kill_birch_boats_on_block_destroy",
            Box::new(KillBirchBoatsOnBlockDestroy),
        )]
        .into();
        mod_platform::testing::with_mods(mods, run);
    } else if case == "boat_removed_by_a_hook_in_its_first_pass" {
        let mods: mod_api::Mods = vec![
            mod_api::ModEntry::new("remove_hurt_boat", Box::new(RemoveHurtBoat)),
            mod_api::ModEntry::new("told_inside", Box::new(ToldInside)),
        ]
        .into();
        mod_platform::testing::with_mods(mods.clone(), || {
            sunrise_gameplay_common::game::api_values::install_parts(&mods).unwrap();
            sunrise_gameplay_common::game::native_hooks::install_block_contact_hooks();
            run();
        });
    } else if case.starts_with("falling_block_killed_by_a_hook_")
        || case == "falling_block_and_minecart_killed_by_a_hook_between_two_cauldrons"
    {
        let mods: mod_api::Mods = vec![mod_api::ModEntry::new(
            "kill_on_block_change",
            Box::new(KillOnBlockChange),
        )]
        .into();
        mod_platform::testing::with_mods(mods, run);
    } else if case == "driven_boat_full_log_cancelled_move" {
        let mods: mod_api::Mods = vec![mod_api::ModEntry::new(
            "cancel_entity_moves",
            Box::new(CancelEntityMoves),
        )]
        .into();
        mod_platform::testing::with_mods(mods, run);
    } else if case == "orb_falling_block_boat_and_minecart_told_to_a_part" {
        let mods: mod_api::Mods =
            vec![mod_api::ModEntry::new("told_inside", Box::new(ToldInside))].into();
        mod_platform::testing::with_mods(mods.clone(), || {
            sunrise_gameplay_common::game::api_values::install_parts(&mods).unwrap();
            sunrise_gameplay_common::game::native_hooks::install_block_contact_hooks();
            run();
        });
    } else if case == "orb_falling_block_boat_and_minecart_hurt_by_a_part_callback" {
        let mods: mod_api::Mods =
            vec![mod_api::ModEntry::new("hurt_inside", Box::new(HurtInside))].into();
        mod_platform::testing::with_mods(mods.clone(), || {
            sunrise_gameplay_common::game::api_values::install_parts(&mods).unwrap();
            sunrise_gameplay_common::game::native_hooks::install_block_contact_hooks();
            run();
        });
    } else if case == "orb_stuck_by_a_part_callback" {
        let mods: mod_api::Mods = vec![mod_api::ModEntry::new(
            "stick_inside",
            Box::new(StickInside),
        )]
        .into();
        mod_platform::testing::with_mods(mods.clone(), || {
            sunrise_gameplay_common::game::api_values::install_parts(&mods).unwrap();
            sunrise_gameplay_common::game::native_hooks::install_block_contact_hooks();
            run();
        });
    } else if case == "falling_block_hurt_by_a_part_after_a_hook_killed_it" {
        let mods: mod_api::Mods = vec![mod_api::ModEntry::new(
            "hurt_after_break",
            Box::new(HurtAfterBreak),
        )]
        .into();
        mod_platform::testing::with_mods(mods.clone(), || {
            sunrise_gameplay_common::game::api_values::install_parts(&mods).unwrap();
            sunrise_gameplay_common::game::native_hooks::install_block_contact_hooks();
            run();
        });
    } else if case == "burning_boat_put_out_by_a_hook_as_it_presses_a_plate" {
        let mods: mod_api::Mods = vec![mod_api::ModEntry::new(
            "douse_on_press",
            Box::new(DouseOnPress),
        )]
        .into();
        mod_platform::testing::with_mods(mods, run);
    } else if case == "told_minecart" {
        let mods: mod_api::Mods =
            vec![mod_api::ModEntry::new("told_post", Box::new(ToldPost))].into();
        mod_platform::testing::with_mods(mods, run);
    } else {
        run();
    }
}
