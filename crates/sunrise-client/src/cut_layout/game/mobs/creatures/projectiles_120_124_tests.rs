//! Witness-driven parity tests for projectile gaps #120-#124 against vanilla 26.3.
use serde::Deserialize;
use std::collections::BTreeMap;
use std::path::PathBuf;
use sunrise_core::geometry::Vec3;
use sunrise_core::random::RandomSource;
use sunrise_gameplay_common::game::commands_common::Target;
use sunrise_gameplay_common::game::native_entity_refs_common::NativeEntityRefsCommonGameExt1 as _;
use sunrise_gameplay_common::game::side_ops::player::PlayerSideGameExt as _;
use sunrise_sim::mobs::{MobRead, Who, leash::Holder, mob_read};
use sunrise_sim::projectiles::{Hit, ProjectileKind};
use sunrise_sim::store::{base::EntityBase, column::SlotColumn, key::EntityKey};

type Turn = sunrise_gameplay::game::server_side::ServerTurn;

pub(crate) fn entity_key(lp: &Turn, id: u32) -> Option<EntityKey> {
    lp.common
        .lv
        .store
        .by_id(mod_api::EntityId::new(id)?)?
        .entity_key()
}

pub(crate) fn live<'a, T>(
    lp: &'a Turn,
    column: &'a SlotColumn<T>,
    id: u32,
) -> Option<(&'a EntityBase, &'a T)> {
    let key = entity_key(lp, id)?;
    Some((lp.common.lv.store.base(key)?, column.get(key)?))
}

fn live_mob(lp: &Turn, id: u32) -> Option<MobRead<'_>> {
    let key = entity_key(lp, id)?;
    mob_read(&lp.common.lv.bodies.mobs, &lp.common.lv.store, key)
}

pub(crate) fn newest_id<T>(lp: &Turn, column: &SlotColumn<T>) -> u32 {
    column
        .iter()
        .filter_map(|(key, _)| lp.common.lv.store.base(key))
        .map(|base| base.id.get())
        .max()
        .unwrap()
}

pub(crate) fn seed_entity_random(lp: &mut Turn, id: u32, seed: i64) {
    let key = entity_key(lp, id).unwrap();
    lp.common.lv.store.random_mut(key).unwrap().set_seed(seed);
}

const ICE_BALL_THORNS_SEED: i64 = 76478;

#[derive(Deserialize)]
pub(crate) struct Witness {
    pub(in crate::game) game_version: String,
    pub(in crate::game) proj_seed: i64,
    pub(in crate::game) level_seed: i64,
    pub(in crate::game) gap_120_spectator: Vec<Case120>,
    pub(in crate::game) gap_121_wind_crystal: Vec<Case121>,
    pub(in crate::game) gap_122_trident_enderman: Vec<Case122>,
    pub(in crate::game) gap_123_piercing: Vec<Case123>,
    pub(in crate::game) gap_124_fireworks: Vec<Case124>,
    pub(in crate::game) review_round1: Vec<ReviewCase>,
    pub(in crate::game) ice_ball: Vec<IceBallCase>,
    pub(in crate::game) ice_ball_block: Vec<IceBallBlockCase>,
    pub(in crate::game) ice_ball_direct_impacts: Vec<IceBallDirectImpactCase>,
    pub(in crate::game) ice_ball_player_use: Vec<IceBallPlayerUseCase>,
    pub(in crate::game) ice_ball_dispenser: Vec<IceBallDispenserCase>,
    pub(in crate::game) ice_ball_frostbite_kill: Vec<IceBallFrostbiteKillCase>,
    pub(in crate::game) ice_ball_edge_cases: Vec<IceBallEdgeCase>,
}

#[derive(Deserialize)]
pub(in crate::game) struct IceBallCase {
    pub(in crate::game) speed: f64,
    pub(in crate::game) silent: bool,
    pub(in crate::game) projectile_removed: bool,
    pub(in crate::game) target_health: f32,
    pub(in crate::game) target_velocity_bits: [String; 3],
    pub(in crate::game) game_events: Vec<GameEventSnap>,
    pub(in crate::game) sounds: Vec<String>,
    pub(in crate::game) entity_events: Vec<i8>,
}

#[derive(Deserialize)]
pub(in crate::game) struct IceBallBlockCase {
    pub(in crate::game) silent: bool,
    pub(in crate::game) projectile_removed: bool,
    pub(in crate::game) game_events: Vec<GameEventSnap>,
    pub(in crate::game) sounds: Vec<String>,
    pub(in crate::game) entity_events: Vec<i8>,
}

#[derive(Deserialize)]
pub(in crate::game) struct IceBallDirectImpactCase {
    pub(in crate::game) scenario: String,
    pub(in crate::game) silent: bool,
    pub(in crate::game) target_health_bits: Option<String>,
    pub(in crate::game) target_velocity_bits: Option<[String; 3]>,
    pub(in crate::game) game_events: Vec<GameEventSnap>,
    pub(in crate::game) sounds: Vec<String>,
    pub(in crate::game) sound_details: Vec<SoundDetailCase>,
    pub(in crate::game) entity_events: Vec<i8>,
}

#[derive(Deserialize)]
pub(in crate::game) struct IceBallPlayerUseCase {
    pub(in crate::game) use_succeeded: bool,
    pub(in crate::game) held_count: u32,
    pub(in crate::game) projectile_position_bits: [String; 3],
    pub(in crate::game) projectile_moves_forward: bool,
    pub(in crate::game) sounds: Vec<SoundDetailCase>,
}

#[derive(Deserialize)]
pub(in crate::game) struct IceBallDispenserCase {
    pub(in crate::game) remaining_count: u32,
    pub(in crate::game) projectile_position_bits: [String; 3],
    pub(in crate::game) projectile_moves_forward: bool,
    pub(in crate::game) sounds: Vec<SoundDetailCase>,
    pub(in crate::game) level_events: Vec<LevelEventCase>,
}

#[derive(Deserialize)]
pub(in crate::game) struct IceBallFrostbiteKillCase {
    pub(in crate::game) target_alive: bool,
    pub(in crate::game) target_health: f32,
    pub(in crate::game) projectile_removed: bool,
    pub(in crate::game) advancement_done: bool,
    pub(in crate::game) projectile_entity_events: Vec<i8>,
}

#[derive(Deserialize)]
pub(in crate::game) struct IceBallEdgeCase {
    pub(in crate::game) scenario: String,
    pub(in crate::game) dragon_phase: i32,
    pub(in crate::game) target_health: f32,
    pub(in crate::game) target_velocity_bits: [String; 3],
    pub(in crate::game) player_health: f32,
    pub(in crate::game) shield_damage: u32,
    pub(in crate::game) thorns_armor_damage: Vec<u32>,
    pub(in crate::game) projectile_removed: bool,
    pub(in crate::game) sounds: Vec<String>,
    pub(in crate::game) entity_events: Vec<i8>,
}

#[derive(Deserialize)]
pub(in crate::game) struct SoundDetailCase {
    pub(in crate::game) event: String,
    pub(in crate::game) source: String,
    pub(in crate::game) volume_bits: String,
    pub(in crate::game) pitch_bits: String,
}

#[derive(Deserialize)]
pub(in crate::game) struct LevelEventCase {
    pub(in crate::game) r#type: i32,
    pub(in crate::game) data: i32,
}

#[derive(Deserialize)]
pub(crate) struct GameEventSnap {
    pub(in crate::game) id: String,
    pub(in crate::game) pos_bits: [String; 3],
}

#[derive(Deserialize)]
pub(in crate::game) struct Case120 {
    pub(in crate::game) mode: String,
    pub(in crate::game) projectile: String,
    pub(in crate::game) ticks: Vec<Tick120>,
}

#[derive(Deserialize)]
pub(in crate::game) struct Tick120 {
    pub(in crate::game) tick: usize,
    pub(in crate::game) proj_alive: bool,
    pub(in crate::game) proj_pos_bits: [String; 3],
    pub(in crate::game) proj_vel_bits: [String; 3],
    pub(in crate::game) in_ground: bool,
    pub(in crate::game) player_health: f32,
}

#[derive(Deserialize)]
pub(in crate::game) struct Case121 {
    pub(in crate::game) case: String,
    pub(in crate::game) ticks: Vec<Tick121>,
}

#[derive(Deserialize)]
pub(in crate::game) struct Tick121 {
    pub(in crate::game) tick: usize,
    pub(in crate::game) proj_alive: bool,
    pub(in crate::game) proj_pos_bits: [String; 3],
    pub(in crate::game) proj_vel_bits: [String; 3],
    pub(in crate::game) crystal_alive: bool,
    pub(in crate::game) pig_health: f32,
}

#[derive(Deserialize)]
pub(in crate::game) struct Case122 {
    pub(in crate::game) case: String,
    pub(in crate::game) ticks: Vec<Tick122>,
}

#[derive(Deserialize)]
pub(in crate::game) struct Tick122 {
    pub(in crate::game) tick: usize,
    pub(in crate::game) proj_alive: bool,
    pub(in crate::game) proj_pos_bits: [String; 3],
    pub(in crate::game) proj_vel_bits: [String; 3],
    pub(in crate::game) proj_yaw_bits: String,
    pub(in crate::game) dealt_damage: bool,
    pub(in crate::game) target_health: f32,
    pub(in crate::game) target_teleported: bool,
    pub(in crate::game) behind_pig_health: f32,
    pub(in crate::game) game_events: Vec<GameEventSnap>,
    pub(in crate::game) sounds: Vec<String>,
}

#[derive(Deserialize)]
pub(in crate::game) struct Case123 {
    pub(in crate::game) case: String,
    pub(in crate::game) ticks: Vec<Tick123>,
}

#[derive(Deserialize)]
pub(in crate::game) struct Target123 {
    pub(in crate::game) alive: bool,
    pub(in crate::game) health: f32,
}

#[derive(Deserialize)]
pub(in crate::game) struct Tick123 {
    pub(in crate::game) tick: usize,
    pub(in crate::game) proj_alive: bool,
    pub(in crate::game) proj_pos_bits: [String; 3],
    pub(in crate::game) proj_vel_bits: [String; 3],
    pub(in crate::game) proj_yaw_bits: String,
    pub(in crate::game) in_ground: bool,
    pub(in crate::game) targets: Vec<Target123>,
    pub(in crate::game) two_birds_done: bool,
    pub(in crate::game) arbalistic_done: bool,
    pub(in crate::game) game_events: Vec<GameEventSnap>,
    pub(in crate::game) sounds: Vec<String>,
}

#[derive(Deserialize)]
pub(in crate::game) struct Case124 {
    pub(in crate::game) case: String,
    pub(in crate::game) spawn_y: f64,
    pub(in crate::game) ticks: Vec<Tick124>,
}

#[derive(Deserialize)]
pub(in crate::game) struct Tick124 {
    pub(in crate::game) tick: usize,
    pub(in crate::game) rocket_alive: bool,
    pub(in crate::game) rocket_pos_bits: [String; 3],
    pub(in crate::game) rocket_vel_bits: [String; 3],
    pub(in crate::game) targets_alive: BTreeMap<String, bool>,
    pub(in crate::game) drops: Vec<String>,
    pub(in crate::game) game_events: Vec<GameEventSnap>,
    pub(in crate::game) sounds: Vec<String>,
}

#[derive(Deserialize)]
pub(in crate::game) struct ReviewCase {
    pub(in crate::game) case: String,
    pub(in crate::game) ticks: Vec<ReviewTick>,
}

#[derive(Deserialize)]
pub(in crate::game) struct ReviewTick {
    pub(in crate::game) tick: usize,
    pub(in crate::game) player_health: f32,
    pub(in crate::game) lightning_count: usize,
    pub(in crate::game) xp_orb_count: usize,
    pub(in crate::game) target_power: i32,
    pub(in crate::game) sculk_phase: Option<String>,
    pub(in crate::game) entities: BTreeMap<String, ReviewEntitySnap>,
    pub(in crate::game) drops: Vec<String>,
    pub(in crate::game) game_events: Vec<GameEventSnap>,
    pub(in crate::game) sounds: Vec<String>,
}

#[derive(Deserialize)]
pub(crate) struct ReviewEntitySnap {
    pub(in crate::game) present: bool,
    pub(in crate::game) alive: bool,
    pub(in crate::game) pos_bits: [String; 3],
    pub(in crate::game) vel_bits: [String; 3],
    pub(in crate::game) yaw_bits: String,
    pub(in crate::game) fire_ticks: i32,
    pub(in crate::game) ticks_frozen: i32,
    pub(in crate::game) health: Option<f32>,
    pub(in crate::game) frame_item: Option<String>,
    pub(in crate::game) leashed: Option<bool>,
}

pub(crate) const STAR_FIREWORK_ITEM: &str = r#"{id:"minecraft:firework_rocket",count:1,components:{"minecraft:fireworks":{flight_duration:1,explosions:[{shape:"small_ball",colors:[I;11743532]}]}}}"#;
pub(crate) const PLAIN_FIREWORK_ITEM: &str = r#"{id:"minecraft:firework_rocket",count:1}"#;

pub(crate) fn load_witness() -> Witness {
    let dir = std::env::var_os("SUNRISE_PROJECTILE_WITNESS_DIR").unwrap_or_else(|| {
        panic!(
            "SUNRISE_PROJECTILE_WITNESS_DIR is unset; run tools/test_projectile_targets_parity.py"
        )
    });
    let path = PathBuf::from(dir).join("projectiles_120_124_witness.json");
    let raw = std::fs::read_to_string(&path).unwrap_or_else(|e| {
        panic!(
            "failed to read witness {} (record via tools/test_projectile_targets_parity.py): {e}",
            path.display()
        )
    });
    let witness: Witness = serde_json::from_str(&raw).expect("valid projectile witness JSON");
    witness
}

pub(crate) fn bits(v: f64) -> String {
    format!("{:016x}", v.to_bits())
}

pub(crate) fn fbits(v: f32) -> String {
    format!("{:08x}", v.to_bits())
}

pub(crate) fn vec_bits(v: Vec3) -> [String; 3] {
    [bits(v.x), bits(v.y), bits(v.z)]
}

pub(crate) fn setup_game<'a>(
    resources: &'a mut Option<std::sync::Arc<sunrise_gameplay_common::game::Resources>>,
) -> sunrise_gameplay::game::game_tests::tests::TestServerGame<'a> {
    let mut fixture = sunrise_gameplay::game::game_tests::tests::server_game(resources);
    fixture.game_mut().with_turn(|game, lp| {
        game.options.dedicated = None;
        let mut player =
            sunrise_sim::motion::PlayerMotion::new(game.motion, Vec3::new(4.5, 64.0, 17.5));
        player.client_loaded = true;
        game.hold_console_body(lp, Box::new(player));
        sunrise_gameplay::game::native_entity_refs::tests::bind_local_player(
            game,
            lp,
            1,
            (413u128 << 96) | 1,
        );
        game.hold_console_body(lp, Box::new(player));
        game.level.health = 20.0;
        lp.common.pl.creative = false;
        game.build_registries();
        game.set_allow_commands(true);
        lp.common.load_ticking_neighbourhood(0, 0);
        // The oracle waits for its forced chunk to be ready, including the neighbours
        // that the sculk vibration ticker needs. The fixture uses empty chunk data instead.
        for x in -2..=2 {
            for z in -2..=2 {
                std::sync::Arc::make_mut(lp.common.lv.world.chunks.get_mut(&(x, z)).unwrap()).lit =
                    true;
            }
        }
        // Match vanilla WorldPresets.FLAT: solid ground across the 5x5 neighbourhood for teleports.
        let stone = game
            .pack
            .assets
            .registry
            .default_state("minecraft:stone")
            .unwrap();
        for x in -32..48 {
            for z in -32..48 {
                lp.common.lv.world.set(x, 0, z, stone).unwrap();
            }
        }
        assert!(game.run_command(lp, "forceload add 0 0"));
        assert!(game.run_command(lp, "difficulty normal"));
        if game
            .adv
            .tree
            .find_id("minecraft:adventure/two_birds_one_arrow")
            .is_none()
        {
            assert!(game.run_command(lp, "reload"));
        }
        assert!(
            game.adv
                .tree
                .find_id("minecraft:adventure/two_birds_one_arrow")
                .is_some()
        );
        assert!(
            game.adv
                .tree
                .find_id("minecraft:adventure/arbalistic")
                .is_some()
        );
        for command in [
            "gamerule spawn_mobs false",
            "gamerule advance_time false",
            "gamerule advance_weather false",
            "gamerule mob_griefing true",
            "gamerule mob_drops false",
            "gamerule entity_drops true",
            "gamerule random_tick_speed 0",
        ] {
            let _ = game.run_command(lp, command);
        }
    });
    fixture
}

pub(crate) fn clear_arena(
    game: &mut sunrise_gameplay::game::ServerGame<'_>,
    lp: &mut sunrise_gameplay::game::server_side::ServerTurn,
    backstop_x: i32,
) {
    if game.side_player_vehicle(lp).is_some() {
        game.stop_riding(lp);
    }
    let ids: Vec<u32> = lp
        .common
        .lv
        .store
        .iter_live_bases()
        .map(|(_, base)| base.id.get())
        .collect();
    for id in ids {
        if let Some(entity) = game.entity(lp, id) {
            game.entity_discard(lp, entity);
        }
    }
    crate::game::server_side::creatures_server::projectiles_120_124_tests::clear_others(game, lp);
    let max_x = 14.max(backstop_x + 2);
    let _ = game.run_command(lp, &format!("fill 0 63 0 {max_x} 63 10 minecraft:stone"));
    let _ = game.run_command(lp, &format!("fill 0 64 0 {max_x} 70 10 minecraft:air"));
    let _ = game.run_command(lp, "fill 3 63 16 5 63 18 minecraft:stone");
    let _ = game.run_command(lp, "fill 3 64 16 5 67 18 minecraft:air");
    if backstop_x > 0 {
        let _ = game.run_command(
            lp,
            &format!("fill {backstop_x} 64 2 {backstop_x} 67 6 minecraft:stone"),
        );
    }
    let _ = game.run_command(lp, "gamerule pvp true");
    let _ = game.run_command(lp, "team remove blue");
    let _ = game.run_command(lp, "weather clear 10000");
    lp.common.lv.world.weather.rain_level = (0.0, 0.0);
    lp.common.lv.world.weather.thunder_level = (0.0, 0.0);
    game.set_mode(lp, sunrise_command::args::GameMode::Survival);
    lp.common.pl.yaw = -90.0;
    lp.common.pl.pitch = 0.0;
    if let Some(p) = lp.common.pl.player.as_mut() {
        let _ = p.set_health(20.0, false);
        p.health.invulnerable_time = 0;
        p.health.hurt.cooldown = 0;
        p.health.hurt.last_hurt = 0.0;
        p.health.permanently_invulnerable = false;
        p.client_loaded = true;
        p.fire_ticks = 0;
        p.position = Vec3::new(4.5, 64.0, 17.5);
        p.velocity = Vec3::ZERO;
    }
    let _ = game.run_command(lp, "advancement revoke @s everything");
    game.tick_server(lp, false).unwrap();
}

pub(crate) fn player_uuid_nbt(game: &sunrise_gameplay::game::ServerGame<'_>) -> String {
    let arr = game.level.player_uuid.unwrap_or([0, 0, 0, 1]);
    format!("[I;{},{},{},{}]", arr[0], arr[1], arr[2], arr[3])
}

pub(crate) fn adv_done(
    game: &sunrise_gameplay::game::ServerGame<'_>,
    lp: &sunrise_gameplay::game::server_side::ServerTurn,
    id: &str,
) -> bool {
    game.adv
        .tree
        .find_id(id)
        .is_some_and(|idx| lp.common.pl.adv_progress.done(&game.adv.tree.list[idx]))
}

pub(crate) fn step_recording(
    game: &mut sunrise_gameplay::game::ServerGame<'_>,
    lp: &mut sunrise_gameplay::game::server_side::ServerTurn,
) -> (
    Vec<(&'static str, [f64; 3], Option<Who>)>,
    BTreeMap<String, usize>,
) {
    use sunrise_gameplay_common::game::side_ops::events::TEST_POSTED_EVENTS;

    game.start_audio_capture();
    TEST_POSTED_EVENTS.with(|e| *e.borrow_mut() = Some(Vec::new()));
    game.tick_server(lp, false).unwrap();
    let events = TEST_POSTED_EVENTS.with(|e| e.borrow_mut().take().unwrap_or_default());
    let mut sounds = BTreeMap::new();
    for sound in std::mem::take(&mut game.server.pending_sounds) {
        *sounds.entry(sound.event).or_insert(0) += 1;
    }
    for sound in std::mem::take(&mut game.server.bound_sounds) {
        *sounds.entry(sound.name).or_insert(0) += 1;
    }
    game.stop_audio_capture();
    (events, sounds)
}

pub(crate) fn step_recording_with_entity_events(
    game: &mut sunrise_gameplay::game::ServerGame<'_>,
    lp: &mut sunrise_gameplay::game::server_side::ServerTurn,
) -> (
    Vec<(&'static str, [f64; 3], Option<Who>)>,
    BTreeMap<String, usize>,
    Vec<(i32, i8)>,
) {
    let (events, sounds, entity_events, _) = step_recording_with_entity_event_details(game, lp);
    (events, sounds, entity_events)
}

pub(crate) fn step_recording_with_entity_event_details(
    game: &mut sunrise_gameplay::game::ServerGame<'_>,
    lp: &mut sunrise_gameplay::game::server_side::ServerTurn,
) -> (
    Vec<(&'static str, [f64; 3], Option<Who>)>,
    BTreeMap<String, usize>,
    Vec<(i32, i8)>,
    Vec<sunrise_game_data::sound_source::ServerSound>,
) {
    use sunrise_gameplay_common::game::side_ops::events::TEST_POSTED_EVENTS;

    game.start_audio_capture();
    TEST_POSTED_EVENTS.with(|e| *e.borrow_mut() = Some(Vec::new()));
    game.tick_server(lp, false).unwrap();
    let events = TEST_POSTED_EVENTS.with(|e| e.borrow_mut().take().unwrap_or_default());
    let entity_events = std::mem::take(&mut lp.lv.lan_queues.entity_events);
    let sound_details = std::mem::take(&mut game.server.pending_sounds);
    let mut sounds = BTreeMap::new();
    for sound in &sound_details {
        *sounds.entry(sound.event.clone()).or_insert(0) += 1;
    }
    game.stop_audio_capture();
    (events, sounds, entity_events, sound_details)
}

fn sound_details_match(
    got: &[sunrise_game_data::sound_source::ServerSound],
    expected: &[SoundDetailCase],
) -> Result<(), String> {
    if got.len() != expected.len() {
        return Err(format!(
            "sounds expected {} entries got {}",
            expected.len(),
            got.len()
        ));
    }
    for (index, (sound, expected)) in got.iter().zip(expected).enumerate() {
        let source = sunrise_game_data::sound_source::SOUND_SOURCES
            .get(sound.source)
            .copied()
            .unwrap_or("invalid");
        let actual = (
            sound.event.as_str(),
            source,
            fbits(sound.volume),
            fbits(sound.pitch),
        );
        let wanted = (
            expected.event.as_str(),
            expected.source.as_str(),
            expected.volume_bits.as_str(),
            expected.pitch_bits.as_str(),
        );
        if actual.0 != wanted.0
            || actual.1 != wanted.1
            || actual.2 != wanted.2
            || actual.3 != wanted.3
        {
            return Err(format!("sound[{index}] expected {wanted:?} got {actual:?}"));
        }
    }
    Ok(())
}

fn level_events_match(got: &[(i32, i32)], expected: &[LevelEventCase]) -> Result<(), String> {
    let expected: Vec<_> = expected
        .iter()
        .map(|event| (event.r#type, event.data))
        .collect();
    if got == expected {
        Ok(())
    } else {
        Err(format!("level events expected {expected:?} got {got:?}"))
    }
}

pub(crate) fn land_positions_match(
    events: &[(&'static str, [f64; 3], Option<Who>)],
    expected: &[GameEventSnap],
) -> Result<(), String> {
    let exp_lands: Vec<&[String; 3]> = expected
        .iter()
        .filter(|e| e.id == "minecraft:projectile_land")
        .map(|e| &e.pos_bits)
        .collect();
    let got_lands: Vec<[String; 3]> = events
        .iter()
        .filter(|&&(id, _, _)| id == "minecraft:projectile_land")
        .map(|(_, at, _)| [bits(at[0]), bits(at[1]), bits(at[2])])
        .collect();
    if got_lands.len() != exp_lands.len() || got_lands.iter().zip(&exp_lands).any(|(a, e)| a != *e)
    {
        Err(format!(
            "projectile_land pos_bits expected {exp_lands:?} got {got_lands:?}"
        ))
    } else {
        Ok(())
    }
}

#[test]
#[ignore = "run by tools/test_projectile_targets_parity.py with 26.4 resources"]
fn witness_ice_ball_hit_matches_vanilla_26_4() {
    run_witness_ice_ball_hit_matches_vanilla_26_4();
}

pub(crate) fn run_witness_ice_ball_hit_matches_vanilla_26_4() {
    let witness = load_witness();
    assert!(
        witness.game_version.starts_with("26.4"),
        "{}",
        witness.game_version
    );
    let mut resources = None;
    let mut fixture = setup_game(&mut resources);
    let game = fixture.game_mut();
    let mut failures = Vec::new();

    game.with_turn(|game, lp| {
        for case in &witness.ice_ball {
            clear_arena(game, lp, 10);
            assert!(game.common.ui.rules.set(
                "minecraft:random_tick_speed",
                sunrise_game_data::gamerules::Value::Int(0),
            ));
            assert!(game.run_command(
                lp,
                "summon minecraft:pig 3.5 64.5 4.5 {NoAI:1b,NoGravity:1b,Silent:1b}"
            ));
            let target_id = newest_id(lp, &lp.common.lv.bodies.mobs);
            let cmd = format!(
                "summon minecraft:ice_ball 1.5 65.0 4.5 {{Motion:[{}d,0.0d,0.0d],Silent:{}b}}",
                case.speed,
                u8::from(case.silent)
            );
            assert!(game.run_command(lp, &cmd), "{cmd}");
            let projectile_id = newest_id(lp, &lp.common.lv.bodies.projectiles);
            seed_entity_random(lp, projectile_id, witness.proj_seed);
            lp.common.lv.world.random.get_mut().set_seed(witness.level_seed);

            let mut landed = false;
            let mut events = Vec::new();
            let mut sounds = BTreeMap::new();
            let mut entity_events = Vec::new();
            for _ in 0..8 {
                let (tick_events, tick_sounds, tick_entity_events, _) =
                    step_recording_with_entity_event_details(game, lp);
                if live(lp, &lp.common.lv.bodies.projectiles, projectile_id).is_none() {
                    landed = true;
                    events = tick_events;
                    sounds = tick_sounds;
                    entity_events = tick_entity_events
                        .into_iter()
                        .filter_map(|(id, event)| (id == projectile_id as i32).then_some(event))
                        .collect();
                    break;
                }
            }
            let target_health = live_mob(lp, target_id).map_or(0.0, |m| m.synced.health());
            let target_velocity_bits = live(lp, &lp.common.lv.bodies.mobs, target_id)
                .map(|(base, _)| vec_bits(base.velocity))
                .unwrap_or_else(|| vec_bits(Vec3::ZERO));
            if landed != case.projectile_removed {
                failures.push(format!(
                    "speed={}: silent={}: projectile_removed expected {} got {landed}",
                    case.speed, case.silent, case.projectile_removed
                ));
            }
            if target_health.to_bits() != case.target_health.to_bits() {
                failures.push(format!(
                    "speed={}: silent={}: target_health expected {} got {target_health}",
                    case.speed, case.silent, case.target_health
                ));
            }
            if target_velocity_bits != case.target_velocity_bits {
                failures.push(format!(
                    "speed={}: silent={}: target_velocity_bits expected {:?} got {target_velocity_bits:?}",
                    case.speed, case.silent, case.target_velocity_bits
                ));
            }
            if let Err(e) = land_positions_match(&events, &case.game_events) {
                failures.push(format!("speed={}: silent={}: {e}", case.speed, case.silent));
            }
            if entity_events != case.entity_events {
                failures.push(format!(
                    "speed={}: silent={}: entity_events expected {:?} got {entity_events:?}",
                    case.speed, case.silent, case.entity_events
                ));
            }
            let mut got_sounds: Vec<String> = sounds
                .into_iter()
                .flat_map(|(sound, count)| std::iter::repeat_n(sound, count))
                .collect();
            let mut expected_sounds = case.sounds.clone();
            got_sounds.sort();
            expected_sounds.sort();
            if got_sounds != expected_sounds {
                failures.push(format!(
                    "speed={}: silent={}: sounds expected {expected_sounds:?} got {got_sounds:?}",
                    case.speed, case.silent
                ));
            }
            // Full-tick world RNG consumption differs between the two fixtures. The
            // exact hit-sound pitch is checked against vanilla in the direct callback
            // witness below, with the same RNG state at the sound call site.
            assert!(game.common.ui.rules.set(
                "minecraft:random_tick_speed",
                sunrise_game_data::gamerules::Value::Int(3),
            ));
        }
    });
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
#[ignore = "run by tools/test_projectile_targets_parity.py with 26.4 resources"]
fn witness_ice_ball_block_impact_matches_vanilla_26_4() {
    run_witness_ice_ball_block_impact_matches_vanilla_26_4();
}

pub(crate) fn run_witness_ice_ball_block_impact_matches_vanilla_26_4() {
    let witness = load_witness();
    assert!(
        witness.game_version.starts_with("26.4"),
        "{}",
        witness.game_version
    );
    let mut resources = None;
    let mut fixture = setup_game(&mut resources);
    let game = fixture.game_mut();
    let mut failures = Vec::new();

    game.with_turn(|game, lp| {
        for case in &witness.ice_ball_block {
            clear_arena(game, lp, 0);
            assert!(game.common.ui.rules.set(
                "minecraft:random_tick_speed",
                sunrise_game_data::gamerules::Value::Int(0),
            ));
            assert!(game.run_command(lp, "setblock 4 65 4 minecraft:stone"));
            let cmd = format!(
                "summon minecraft:ice_ball 1.5 65.0 4.5 {{Motion:[1.5d,0.0d,0.0d],Silent:{}b}}",
                u8::from(case.silent)
            );
            assert!(game.run_command(lp, &cmd), "{cmd}");
            let projectile_id = newest_id(lp, &lp.common.lv.bodies.projectiles);
            seed_entity_random(lp, projectile_id, witness.proj_seed);
            lp.common
                .lv
                .world
                .random
                .get_mut()
                .set_seed(witness.level_seed);

            let mut landed = false;
            let mut events = Vec::new();
            let mut sounds = BTreeMap::new();
            let mut entity_events = Vec::new();
            for _ in 0..8 {
                let (tick_events, tick_sounds, tick_entity_events, _) =
                    step_recording_with_entity_event_details(game, lp);
                if live(lp, &lp.common.lv.bodies.projectiles, projectile_id).is_none() {
                    landed = true;
                    events = tick_events;
                    sounds = tick_sounds;
                    entity_events = tick_entity_events
                        .into_iter()
                        .filter_map(|(id, event)| (id == projectile_id as i32).then_some(event))
                        .collect();
                    break;
                }
            }
            if landed != case.projectile_removed {
                failures.push(format!(
                    "silent={}: projectile_removed expected {} got {landed}",
                    case.silent, case.projectile_removed
                ));
            }
            if let Err(e) = land_positions_match(&events, &case.game_events) {
                failures.push(format!("silent={}: {e}", case.silent));
            }
            if entity_events != case.entity_events {
                failures.push(format!(
                    "silent={}: entity_events expected {:?} got {entity_events:?}",
                    case.silent, case.entity_events
                ));
            }
            let mut got_sounds: Vec<String> = sounds
                .into_iter()
                .flat_map(|(sound, count)| std::iter::repeat_n(sound, count))
                .collect();
            let mut expected_sounds = case.sounds.clone();
            got_sounds.sort();
            expected_sounds.sort();
            if got_sounds != expected_sounds {
                failures.push(format!(
                    "silent={}: sounds expected {expected_sounds:?} got {got_sounds:?}",
                    case.silent
                ));
            }
            // The direct callback witness below pins event, category, volume and
            // pitch without including unrelated world-tick RNG draws.
            assert!(game.common.ui.rules.set(
                "minecraft:random_tick_speed",
                sunrise_game_data::gamerules::Value::Int(3),
            ));
        }
    });
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
#[ignore = "daily"]
fn witness_ice_ball_direct_impact_matches_vanilla_26_4() {
    run_witness_ice_ball_direct_impact_matches_vanilla_26_4();
}

pub(crate) fn run_witness_ice_ball_direct_impact_matches_vanilla_26_4() {
    use sunrise_gameplay_common::game::side_ops::events::TEST_POSTED_EVENTS;

    let witness = load_witness();
    assert!(
        witness.game_version.starts_with("26.4"),
        "{}",
        witness.game_version
    );
    let mut resources = None;
    let mut fixture = setup_game(&mut resources);
    let game = fixture.game_mut();
    let mut failures = Vec::new();

    game.with_turn(|game, lp| {
        for case in &witness.ice_ball_direct_impacts {
            clear_arena(game, lp, 10);
            assert!(game.common.ui.rules.set(
                "minecraft:random_tick_speed",
                sunrise_game_data::gamerules::Value::Int(0),
            ));

            let (target_id, hit) = match case.scenario.as_str() {
                "entity" => {
                    assert!(game.run_command(
                        lp,
                        "summon minecraft:pig 3.5 65.0 4.5 {NoAI:1b,NoGravity:1b,Silent:1b}"
                    ));
                    let target_id = newest_id(lp, &lp.common.lv.bodies.mobs);
                    let at = Vec3::new(3.5, 65.0, 4.5);
                    (
                        Some(target_id),
                        Hit::Entity {
                            who: Who::Mob(target_id),
                            at,
                        },
                    )
                }
                "block" => {
                    assert!(game.run_command(lp, "setblock 4 65 4 minecraft:stone"));
                    let at = Vec3::new(4.0, 65.0, 4.5);
                    (
                        None,
                        Hit::Block {
                            pos: [4, 65, 4],
                            at,
                            face: [-1, 0, 0],
                        },
                    )
                }
                other => panic!("unexpected Ice Ball direct-impact scenario {other}"),
            };
            let cmd = format!(
                "summon minecraft:ice_ball 1.5 65.0 4.5 {{Motion:[1.5d,0.0d,0.0d],Silent:{}b}}",
                u8::from(case.silent)
            );
            assert!(game.run_command(lp, &cmd), "{cmd}");
            let projectile_id = newest_id(lp, &lp.common.lv.bodies.projectiles);
            let projectile_key = entity_key(lp, projectile_id).unwrap();
            let projectile = live(lp, &lp.common.lv.bodies.projectiles, projectile_id)
                .expect("direct-impact Ice Ball is live")
                .1
                .clone();
            seed_entity_random(lp, projectile_id, witness.proj_seed);
            lp.common
                .lv
                .world
                .random
                .get_mut()
                .set_seed(witness.level_seed);

            lp.lv.lan_queues.entity_events.clear();
            game.server.pending_sounds.clear();
            game.start_audio_capture();
            TEST_POSTED_EVENTS.with(|events| *events.borrow_mut() = Some(Vec::new()));
            game.projectile_hit(lp, projectile_key, &projectile, hit)
                .unwrap();
            let events =
                TEST_POSTED_EVENTS.with(|events| events.borrow_mut().take().unwrap_or_default());
            let entity_events: Vec<i8> = std::mem::take(&mut lp.lv.lan_queues.entity_events)
                .into_iter()
                .filter_map(|(id, event)| (id == projectile_id as i32).then_some(event))
                .collect();
            let sound_details = std::mem::take(&mut game.server.pending_sounds);
            let sounds = sound_details
                .iter()
                .map(|sound| sound.event.clone())
                .collect::<Vec<_>>();
            let target_health_bits = target_id
                .and_then(|id| live_mob(lp, id))
                .map(|mob| fbits(mob.synced.health()));
            let target_velocity_bits = target_id
                .and_then(|id| live(lp, &lp.common.lv.bodies.mobs, id))
                .map(|(base, _)| vec_bits(base.velocity));
            game.stop_audio_capture();

            if let Err(e) = land_positions_match(&events, &case.game_events) {
                failures.push(format!("{} silent={}: {e}", case.scenario, case.silent));
            }
            if entity_events != case.entity_events {
                failures.push(format!(
                    "{} silent={}: entity_events expected {:?} got {entity_events:?}",
                    case.scenario, case.silent, case.entity_events
                ));
            }
            if sounds != case.sounds {
                failures.push(format!(
                    "{} silent={}: sounds expected {:?} got {sounds:?}",
                    case.scenario, case.silent, case.sounds
                ));
            }
            if let Err(e) = sound_details_match(&sound_details, &case.sound_details) {
                failures.push(format!("{} silent={}: {e}", case.scenario, case.silent));
            }
            if target_health_bits != case.target_health_bits {
                failures.push(format!(
                    "{} silent={}: target health bits expected {:?} got {target_health_bits:?}",
                    case.scenario, case.silent, case.target_health_bits
                ));
            }
            if target_velocity_bits != case.target_velocity_bits {
                failures.push(format!(
                    "{} silent={}: target velocity expected {:?} got {target_velocity_bits:?}",
                    case.scenario, case.silent, case.target_velocity_bits
                ));
            }
        }
    });
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
#[ignore = "run by tools/test_projectile_targets_parity.py with 26.4 resources"]
fn witness_ice_ball_player_use_matches_vanilla_26_4() {
    run_witness_ice_ball_player_use_matches_vanilla_26_4();
}

pub(crate) fn run_witness_ice_ball_player_use_matches_vanilla_26_4() {
    let witness = load_witness();
    assert!(
        witness.game_version.starts_with("26.4"),
        "{}",
        witness.game_version
    );
    let mut resources = None;
    let mut fixture = setup_game(&mut resources);
    let game = fixture.game_mut();
    let mut failures = Vec::new();

    game.with_turn(|game, lp| {
        for case in &witness.ice_ball_player_use {
            clear_arena(game, lp, 0);
            lp.common
                .lv
                .world
                .random
                .get_mut()
                .set_seed(witness.level_seed);
            lp.common.pl.yaw = -90.0;
            lp.common.pl.pitch = 0.0;
            if let Some(player) = lp.common.pl.player.as_mut() {
                player.position = Vec3::new(0.5, 64.0, 4.5);
                player.velocity = Vec3::ZERO;
            }
            lp.common.pl.inventory[lp.common.pl.selected] = Some(
                sunrise_items::items::ItemStack::new("minecraft:ice_ball", 2),
            );
            lp.lv.lan_events.clear();
            lp.lv.lan_queues.entity_events.clear();
            game.start_audio_capture();
            let use_succeeded = game.use_item_as_player(lp).is_ok_and(|hand| hand.is_some());
            let sounds = std::mem::take(&mut game.server.pending_sounds);
            game.stop_audio_capture();
            let held_count = lp.common.pl.inventory[lp.common.pl.selected]
                .as_ref()
                .map_or(0, |stack| stack.count);
            let projectile_id = newest_id(lp, &lp.common.lv.bodies.projectiles);
            let projectile = live(lp, &lp.common.lv.bodies.projectiles, projectile_id)
                .expect("player use should add an Ice Ball");
            let position_bits = vec_bits(projectile.0.position());
            let projectile_moves_forward = projectile.0.velocity.x > 0.0;
            if !use_succeeded {
                failures.push("player item use did not succeed".to_owned());
            }
            if case.use_succeeded != use_succeeded {
                failures.push(format!(
                    "use_succeeded expected {} got {use_succeeded}",
                    case.use_succeeded,
                ));
            }
            if held_count != case.held_count {
                failures.push(format!(
                    "held_count expected {} got {held_count}",
                    case.held_count
                ));
            }
            if position_bits != case.projectile_position_bits {
                failures.push(format!(
                    "projectile_position_bits expected {:?} got {position_bits:?}",
                    case.projectile_position_bits
                ));
            }
            if projectile_moves_forward != case.projectile_moves_forward {
                failures.push(format!(
                    "projectile_moves_forward expected {} got {projectile_moves_forward}",
                    case.projectile_moves_forward
                ));
            }
            if let Err(e) = sound_details_match(&sounds, &case.sounds) {
                failures.push(e);
            }
        }
    });
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
#[ignore = "run by tools/test_projectile_targets_parity.py with 26.4 resources"]
fn witness_ice_ball_dispenser_matches_vanilla_26_4() {
    run_witness_ice_ball_dispenser_matches_vanilla_26_4();
}

pub(crate) fn run_witness_ice_ball_dispenser_matches_vanilla_26_4() {
    let witness = load_witness();
    assert!(
        witness.game_version.starts_with("26.4"),
        "{}",
        witness.game_version
    );
    let mut resources = None;
    let mut fixture = setup_game(&mut resources);
    let game = fixture.game_mut();
    let mut failures = Vec::new();

    game.with_turn(|game, lp| {
        for case in &witness.ice_ball_dispenser {
            clear_arena(game, lp, 0);
            lp.common
                .lv
                .world
                .random
                .get_mut()
                .set_seed(witness.level_seed);
            lp.lv.lan_events.clear();
            lp.lv.lan_queues.entity_events.clear();
            game.start_audio_capture();
            let remainder = game
                .dispense_item(
                    lp,
                    (1, 64, 4),
                    sunrise_core::geometry::Direction::East,
                    sunrise_items::items::ItemStack::new("minecraft:ice_ball", 2),
                )
                .expect("Ice Ball dispenser behavior should run");
            let sounds = std::mem::take(&mut game.server.pending_sounds);
            let level_events: Vec<(i32, i32)> = std::mem::take(&mut lp.lv.lan_events)
                .into_iter()
                .map(|event| (event.kind, event.data))
                .collect();
            game.stop_audio_capture();
            let remaining_count = match remainder {
                std::ops::ControlFlow::Continue(Some(stack)) => stack.count,
                other => {
                    failures.push(format!(
                        "dispenser returned unexpected stack result {other:?}"
                    ));
                    0
                }
            };
            let projectile_id = newest_id(lp, &lp.common.lv.bodies.projectiles);
            let projectile = live(lp, &lp.common.lv.bodies.projectiles, projectile_id)
                .expect("dispenser should add an Ice Ball");
            let position_bits = vec_bits(projectile.0.position());
            let projectile_moves_forward = projectile.0.velocity.x > 0.0;
            if remaining_count != case.remaining_count {
                failures.push(format!(
                    "remaining_count expected {} got {remaining_count}",
                    case.remaining_count
                ));
            }
            if position_bits != case.projectile_position_bits {
                failures.push(format!(
                    "dispenser projectile_position_bits expected {:?} got {position_bits:?}",
                    case.projectile_position_bits
                ));
            }
            if projectile_moves_forward != case.projectile_moves_forward {
                failures.push(format!(
                    "dispenser projectile_moves_forward expected {} got {projectile_moves_forward}",
                    case.projectile_moves_forward
                ));
            }
            if let Err(e) = sound_details_match(&sounds, &case.sounds) {
                failures.push(e);
            }
            if let Err(e) = level_events_match(&level_events, &case.level_events) {
                failures.push(e);
            }
        }
    });
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
#[ignore = "run by tools/test_projectile_targets_parity.py with 26.4 resources"]
fn witness_ice_ball_frostbite_kill_and_advancement_match_vanilla_26_4() {
    run_witness_ice_ball_frostbite_kill_and_advancement_match_vanilla_26_4();
}

pub(crate) fn run_witness_ice_ball_frostbite_kill_and_advancement_match_vanilla_26_4() {
    let witness = load_witness();
    assert!(
        witness.game_version.starts_with("26.4"),
        "{}",
        witness.game_version
    );
    let mut resources = None;
    let mut fixture = setup_game(&mut resources);
    let game = fixture.game_mut();
    let mut failures = Vec::new();

    game.with_turn(|game, lp| {
        for case in &witness.ice_ball_frostbite_kill {
            clear_arena(game, lp, 0);
            lp.common.lv.world.random.get_mut().set_seed(witness.level_seed);
            lp.common.pl.yaw = -90.0;
            lp.common.pl.pitch = 0.0;
            let player_position = Vec3::new(0.5, 64.0, 4.5);
            if let Some(player) = lp.common.pl.player.as_mut() {
                player.position = player_position;
                player.velocity = Vec3::ZERO;
                player.yaw = -90.0;
                player.head_yaw = -90.0;
                player.body_yaw = -90.0;
                player.pitch = 0.0;
            }
            // A teleport does not inherit motion from the fixture's previous spawn point.
            game.common.previous_position = player_position;
            assert!(game.run_command(
                lp,
                "summon minecraft:frostbite 3.5 64.0 4.5 {NoAI:1b,NoGravity:1b,Silent:1b,Health:1.0f}"
            ));
            let frostbite_id = newest_id(lp, &lp.common.lv.bodies.mobs);
            lp.common.pl.inventory[lp.common.pl.selected] =
                Some(sunrise_items::items::ItemStack::new("minecraft:ice_ball", 1));
            assert!(game.use_item_as_player(lp).is_ok_and(|hand| hand.is_some()));
            let projectile_id = newest_id(lp, &lp.common.lv.bodies.projectiles);
            let mut entity_events = Vec::new();
            let mut projectile_removed = false;
            for _ in 0..8 {
                let (_, _, tick_entity_events) = step_recording_with_entity_events(game, lp);
                entity_events.extend(
                    tick_entity_events
                        .into_iter()
                        .filter_map(|(id, event)| (id == projectile_id as i32).then_some(event)),
                );
                if live(lp, &lp.common.lv.bodies.projectiles, projectile_id).is_none() {
                    projectile_removed = true;
                    break;
                }
            }
            let target_alive = live_mob(lp, frostbite_id).is_some_and(|mob| mob.synced.alive());
            let target_health = live_mob(lp, frostbite_id).map_or(0.0, |mob| mob.synced.health());
            let advancement_done = adv_done(
                game,
                lp,
                "minecraft:adventure/what_goes_around_comes_around",
            );
            if target_alive != case.target_alive {
                failures.push(format!(
                    "target_alive expected {} got {target_alive}",
                    case.target_alive
                ));
            }
            if target_health.to_bits() != case.target_health.to_bits() {
                failures.push(format!(
                    "target_health expected {} got {target_health}",
                    case.target_health
                ));
            }
            if projectile_removed != case.projectile_removed {
                failures.push(format!(
                    "projectile_removed expected {} got {projectile_removed}",
                    case.projectile_removed
                ));
            }
            if advancement_done != case.advancement_done {
                failures.push(format!(
                    "advancement_done expected {} got {advancement_done}",
                    case.advancement_done
                ));
            }
            if entity_events != case.projectile_entity_events {
                failures.push(format!(
                    "projectile entity events expected {:?} got {entity_events:?}",
                    case.projectile_entity_events
                ));
            }
        }
    });
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
#[ignore = "daily"]
fn witness_ice_ball_combat_edge_cases_match_vanilla_26_4() {
    run_witness_ice_ball_combat_edge_cases_match_vanilla_26_4();
}

pub(crate) fn run_witness_ice_ball_combat_edge_cases_match_vanilla_26_4() {
    let witness = load_witness();
    assert!(
        witness.game_version.starts_with("26.4"),
        "{}",
        witness.game_version
    );
    let mut resources = None;
    let mut fixture = setup_game(&mut resources);
    let game = fixture.game_mut();
    let mut failures = Vec::new();

    game.with_turn(|game, lp| {
        for case in &witness.ice_ball_edge_cases {
            clear_arena(game, lp, 0);
            if case.scenario == "thorns" {
                // This fixture's local player normally has entity id 0 (the
                // no-attacker sentinel), so give the Thorns case a valid id to
                // exercise the vanilla projectile DamageSource owner path.
                lp.common.pl.player.as_mut().unwrap().entity_id = 9_000;
            }
            assert!(game.common.ui.rules.set(
                "minecraft:random_tick_speed",
                sunrise_game_data::gamerules::Value::Int(0),
            ));
            let shield_case = case.scenario == "shield";
            let player_position = if shield_case {
                Vec3::new(3.5, 64.0, 4.5)
            } else {
                Vec3::new(0.5, 64.0, 4.5)
            };
            lp.common.pl.yaw = if shield_case { 90.0 } else { -90.0 };
            lp.common.pl.pitch = 0.0;
            let player_yaw = lp.common.pl.yaw;
            if let Some(player) = lp.common.pl.player.as_mut() {
                player.position = player_position;
                player.velocity = Vec3::ZERO;
                player.yaw = player_yaw;
                player.head_yaw = player_yaw;
                player.body_yaw = player_yaw;
                player.pitch = 0.0;
            }
            game.common.previous_position = player_position;

            if shield_case {
                lp.common.pl.offhand = Some(sunrise_items::items::ItemStack::new(
                    "minecraft:shield",
                    1,
                ));
                lp.common.pl.using = Some((
                    sunrise_gameplay::game::server_side::shield::OFFHAND_SLOT,
                    5,
                ));
            } else {
                lp.common.pl.offhand = None;
                lp.common.pl.using = None;
                let target_cmd = match case.scenario.as_str() {
                    // Hold the no-gravity target in the Ice Ball's eye-height flight path.
                    // Thorns III is the vanilla maximum on each armor piece.
                    "thorns" => r#"summon minecraft:pig 3.5 65.0 4.5 {NoAI:1b,NoGravity:1b,Silent:1b,equipment:{head:{id:"minecraft:iron_helmet",count:1,components:{"minecraft:enchantments":{"minecraft:thorns":3}}},chest:{id:"minecraft:iron_chestplate",count:1,components:{"minecraft:enchantments":{"minecraft:thorns":3}}},legs:{id:"minecraft:iron_leggings",count:1,components:{"minecraft:enchantments":{"minecraft:thorns":3}}},feet:{id:"minecraft:iron_boots",count:1,components:{"minecraft:enchantments":{"minecraft:thorns":3}}}}}"#,
                    "armored_wither" => r#"summon minecraft:wither 3.5 64.0 4.5 {NoAI:1b,NoGravity:1b,Silent:1b,equipment:{chest:{id:"minecraft:netherite_chestplate",count:1}}}"#,
                    "perched_dragon" => "summon minecraft:ender_dragon 3.5 64.0 4.5 {NoAI:1b,NoGravity:1b,DragonPhase:7,Silent:1b}",
                    other => panic!("unexpected Ice Ball edge scenario {other}"),
                };
                assert!(game.run_command(lp, target_cmd), "{target_cmd}");
                lp.common.pl.inventory[lp.common.pl.selected] = Some(
                    sunrise_items::items::ItemStack::new("minecraft:ice_ball", 1),
                );
            }

            lp.lv.lan_events.clear();
            lp.lv.lan_queues.entity_events.clear();
            let projectile_id = if shield_case {
                let command = "summon minecraft:ice_ball 1.5 65.0 4.5 {Motion:[1.5d,0.0d,0.0d]}";
                assert!(game.run_command(lp, command), "{command}");
                newest_id(lp, &lp.common.lv.bodies.projectiles)
            } else {
                assert!(game.use_item_as_player(lp).is_ok_and(|hand| hand.is_some()));
                let id = newest_id(lp, &lp.common.lv.bodies.projectiles);
                game.server.pending_sounds.clear();
                id
            };
            seed_entity_random(lp, projectile_id, witness.proj_seed);
            if case.scenario == "thorns" {
                let projectile = live(lp, &lp.common.lv.bodies.projectiles, projectile_id)
                    .expect("the Thorns scenario has a live Ice Ball");
                assert_eq!(
                    projectile.1.owner,
                    Some(sunrise_game_data::who::Who::Player),
                    "the Ice Ball must retain its player owner for Thorns"
                );
            }
            // The edge witnesses isolate hit behavior. Match the incoming
            // Projectile.getDeltaMovement in the Java oracle instead of
            // comparing knockback after independent owner-throw spread draws.
            let projectile_key = lp
                .common
                .lv
                .store
                .by_id(mod_api::EntityId::new(projectile_id).unwrap())
                .and_then(|entity| entity.entity_key())
                .expect("the edge-case Ice Ball remains in the entity store");
            let mut projectile_base = *lp.common.lv.store.base(projectile_key).unwrap();
            projectile_base.velocity = Vec3::new(1.5, 0.0, 0.0);
            game.commit_base(lp, projectile_key, &projectile_base);
            // Fix the direct Thorns callback's level RNG after fixture setup;
            // ordinary impact pitch is pinned by the direct vanilla callback witness.
            lp.common.lv.world.random.get_mut().set_seed(if case.scenario == "thorns" {
                ICE_BALL_THORNS_SEED
            } else {
                witness.level_seed
            });

            let perched_dragon = case.scenario == "perched_dragon";
            let target_id = if shield_case {
                None
            } else if perched_dragon {
                Some(newest_id(lp, &lp.common.lv.bodies.dragons))
            } else {
                Some(newest_id(lp, &lp.common.lv.bodies.mobs))
            };
            if case.scenario == "thorns" {
                let target = live_mob(lp, target_id.expect("the Thorns target is a mob"))
                    .expect("the Thorns target remains in the entity store");
                let equipment = target.mob.equipment_stacks();
                let thorns_level: u32 = [
                    mod_api::EquipmentSlot::Feet,
                    mod_api::EquipmentSlot::Legs,
                    mod_api::EquipmentSlot::Chest,
                    mod_api::EquipmentSlot::Head,
                ]
                .into_iter()
                .map(|slot| {
                    equipment[slot as usize].as_ref().map_or(0, |stack| {
                        stack
                            .all_enchantments()
                            .iter()
                            .filter(|(id, _)| &**id == "minecraft:thorns")
                            .map(|(_, level)| *level)
                            .sum::<u32>()
                    })
                })
                .sum();
                assert_eq!(
                    thorns_level, 12,
                    "each equipped armor piece carries vanilla maximum Thorns III"
                );
                lp.common
                    .pl
                    .player
                    .as_mut()
                    .expect("the attacker is the local player")
                    .random
                    .set_seed(ICE_BALL_THORNS_SEED);
            }
            let mut projectile_removed = false;
            let mut sounds = BTreeMap::new();
            let mut entity_events = Vec::new();
            if case.scenario == "thorns" {
                // Hit directly after reseeding so random-chance enchantment
                // conditions consume the same isolated level RNG in both games.
                let projectile = live(lp, &lp.common.lv.bodies.projectiles, projectile_id)
                    .expect("the Thorns Ice Ball is still live")
                    .1
                    .clone();
                let target = target_id.expect("the Thorns case has a mob target");
                lp.common.lv.world.random.get_mut().set_seed(ICE_BALL_THORNS_SEED);
                game.projectile_hit(
                    lp,
                    projectile_key,
                    &projectile,
                    Hit::Entity {
                        who: Who::Mob(target),
                        at: Vec3::new(3.5, 65.0, 4.5),
                    },
                )
                .unwrap();
                projectile_removed =
                    live(lp, &lp.common.lv.bodies.projectiles, projectile_id).is_none();
                let sound_details = std::mem::take(&mut game.server.pending_sounds);
                for sound in &sound_details {
                    *sounds.entry(sound.event.clone()).or_insert(0) += 1;
                }
                entity_events = std::mem::take(&mut lp.lv.lan_queues.entity_events)
                    .into_iter()
                    .filter_map(|(id, event)| (id == projectile_id as i32).then_some(event))
                    .collect();
                game.stop_audio_capture();
            } else {
                for _ in 0..8 {
                    let (_, tick_sounds, tick_entity_events, _) =
                        step_recording_with_entity_event_details(game, lp);
                    if live(lp, &lp.common.lv.bodies.projectiles, projectile_id).is_none() {
                        projectile_removed = true;
                        sounds = tick_sounds;
                        entity_events = tick_entity_events
                            .into_iter()
                            .filter_map(|(id, event)| (id == projectile_id as i32).then_some(event))
                            .collect();
                        break;
                    }
                }
            }

            let (target_health, target_velocity_bits, dragon_phase) = if shield_case {
                let player = lp.common.pl.player.as_ref().unwrap();
                (player.health.health(), vec_bits(player.velocity), -1)
            } else if perched_dragon {
                let id = target_id.unwrap();
                let (_, dragon) = live(lp, &lp.common.lv.bodies.dragons, id)
                    .unwrap_or_else(|| panic!("{} dragon disappeared", case.scenario));
                (
                    dragon.health,
                    vec_bits(dragon.velocity),
                    dragon.phase.id(),
                )
            } else {
                let id = target_id.unwrap();
                (
                    live_mob(lp, id).map_or(0.0, |mob| mob.synced.health()),
                    live(lp, &lp.common.lv.bodies.mobs, id)
                        .map(|(base, _)| vec_bits(base.velocity))
                        .unwrap_or_else(|| vec_bits(Vec3::ZERO)),
                    -1,
                )
            };
            let player_health = lp.common.pl.player.as_ref().unwrap().health.health();
            let thorns_armor_damage = if case.scenario == "thorns" {
                let target = live_mob(lp, target_id.unwrap()).expect("the Thorns target remains alive");
                let equipment = target.mob.equipment_stacks();
                [
                    mod_api::EquipmentSlot::Feet,
                    mod_api::EquipmentSlot::Legs,
                    mod_api::EquipmentSlot::Chest,
                    mod_api::EquipmentSlot::Head,
                ]
                .map(|slot| equipment[slot as usize].as_ref().map_or(0, |stack| stack.damage))
                .to_vec()
            } else {
                Vec::new()
            };
            if case.scenario == "thorns" {
                assert!(
                    player_health < 20.0,
                    "the seeded Thorns III hit must damage the player; player_health={player_health}, target_health={target_health}, projectile_removed={projectile_removed}, armor_damage={thorns_armor_damage:?}"
                );
                assert!(
                    thorns_armor_damage.iter().any(|&damage| damage > 0),
                    "a successful Thorns effect damages its armor item"
                );
            }
            let shield_damage = lp
                .common
                .pl
                .offhand
                .as_ref()
                .map_or(0, |stack| stack.damage);
            if target_health.to_bits() != case.target_health.to_bits() {
                failures.push(format!(
                    "{} target_health expected {} got {target_health}",
                    case.scenario, case.target_health
                ));
            }
            if target_velocity_bits != case.target_velocity_bits {
                failures.push(format!(
                    "{} target_velocity_bits expected {:?} got {target_velocity_bits:?}",
                    case.scenario, case.target_velocity_bits
                ));
            }
            if player_health.to_bits() != case.player_health.to_bits() {
                failures.push(format!(
                    "{} player_health expected {} got {player_health}",
                    case.scenario, case.player_health
                ));
            }
            if shield_damage != case.shield_damage {
                failures.push(format!(
                    "{} shield_damage expected {} got {shield_damage}",
                    case.scenario, case.shield_damage
                ));
            }
            if thorns_armor_damage != case.thorns_armor_damage {
                failures.push(format!(
                    "{} thorns_armor_damage expected {:?} got {thorns_armor_damage:?}",
                    case.scenario, case.thorns_armor_damage
                ));
            }
            if projectile_removed != case.projectile_removed {
                failures.push(format!(
                    "{} projectile_removed expected {} got {projectile_removed}",
                    case.scenario, case.projectile_removed
                ));
            }
            if dragon_phase != case.dragon_phase {
                failures.push(format!(
                    "{} dragon_phase expected {} got {dragon_phase}",
                    case.scenario, case.dragon_phase
                ));
            }
            let mut got_sounds: Vec<String> = sounds
                .into_iter()
                .flat_map(|(sound, count)| std::iter::repeat_n(sound, count))
                .collect();
            let mut expected_sounds = case.sounds.clone();
            got_sounds.sort();
            expected_sounds.sort();
            if got_sounds != expected_sounds {
                failures.push(format!(
                    "{} sounds expected {expected_sounds:?} got {got_sounds:?}",
                    case.scenario
                ));
            }
            if entity_events != case.entity_events {
                failures.push(format!(
                    "{} entity_events expected {:?} got {entity_events:?}",
                    case.scenario, case.entity_events
                ));
            }
            assert!(game.common.ui.rules.set(
                "minecraft:random_tick_speed",
                sunrise_game_data::gamerules::Value::Int(3),
            ));
        }
    });
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
#[ignore = "run by tools/test_projectile_targets_parity.py"]
fn witness_spectator_player_120() {
    run_witness_spectator_player_120();
}

pub(crate) fn run_witness_spectator_player_120() {
    let witness = load_witness();
    let mut resources = None;
    let mut fixture = setup_game(&mut resources);
    let game = fixture.game_mut();
    let mut failures = Vec::new();

    game.with_turn(|game, lp| {for case in &witness.gap_120_spectator {
        let label = format!("120 {} x {}", case.mode, case.projectile);
        clear_arena(game, lp, 8);
        lp.common.lv.world.random.get_mut().set_seed(witness.level_seed);
        let mode = if case.mode == "spectator" {
            sunrise_command::args::GameMode::Spectator
        } else {
            sunrise_command::args::GameMode::Survival
        };
        game.set_mode(lp, mode);
        if let Some(p) = lp.common.pl.player.as_mut() {
            let _ = p.set_health(20.0, false);
            p.health.invulnerable_time = 0;
            p.health.hurt.cooldown = 0;
            p.health.hurt.last_hurt = 0.0;
            p.position = Vec3::new(3.5, 64.0, 4.5);
            p.velocity = Vec3::ZERO;
        }
        game.tick_server(lp, false).unwrap();

        let cmd = match case.projectile.as_str() {
            "arrow" => "summon minecraft:arrow 1.5 65.0 4.5 {Motion:[1.0d,0.0d,0.0d],damage:2.0d}",
            "snowball" => "summon minecraft:snowball 1.5 65.0 4.5 {Motion:[1.0d,0.0d,0.0d]}",
            "small_fireball" => {
                "summon minecraft:small_fireball 1.5 65.0 4.5 {Motion:[1.0d,0.0d,0.0d],acceleration_power:0.0d}"
            }
            "wind_charge" => {
                "summon minecraft:wind_charge 1.5 65.0 4.5 {Motion:[1.0d,0.0d,0.0d],acceleration_power:0.0d}"
            }
            "trident" => "summon minecraft:trident 1.5 65.0 4.5 {Motion:[1.0d,0.0d,0.0d]}",
            other => panic!("unexpected projectile {other}"),
        };
        assert!(game.run_command(lp, cmd), "{cmd}");
        let is_trident = case.projectile == "trident";
        let id = if is_trident {
            newest_id(lp, &lp.common.lv.bodies.tridents)
        } else {
            newest_id(lp, &lp.common.lv.bodies.projectiles)
        };
        seed_entity_random(lp, id, witness.proj_seed);

        for exp in &case.ticks {
            game.tick_server(lp, false).unwrap();
            let hp = lp.common.pl.player.as_ref().unwrap().health.health();
            if hp.to_bits() != exp.player_health.to_bits() {
                failures.push(format!(
                    "{label} t={}: player_health expected {} got {hp}",
                    exp.tick, exp.player_health
                ));
                break;
            }
            let (alive, pos, vel, ig) = if is_trident {
                match live(lp, &lp.common.lv.bodies.tridents, id) {
                    Some((base, t)) => (
                        true,
                        Some(base.position()),
                        Some(base.velocity),
                        t.in_ground,
                    ),
                    None => (false, None, None, false),
                }
            } else {
                match live(lp, &lp.common.lv.bodies.projectiles, id) {
                    Some((base, p)) => (
                        true,
                        Some(base.position()),
                        Some(base.velocity),
                        p.arrow.as_ref().is_some_and(|a| a.in_ground),
                    ),
                    None => (false, None, None, false),
                }
            };
            if alive != exp.proj_alive {
                failures.push(format!(
                    "{label} t={}: proj_alive expected {} got {alive}",
                    exp.tick, exp.proj_alive
                ));
                break;
            }
            if let (Some(pos), Some(vel)) = (pos, vel) {
                if vec_bits(pos) != exp.proj_pos_bits {
                    failures.push(format!(
                        "{label} t={}: pos expected {:?} got {:?} ({pos:?})",
                        exp.tick,
                        exp.proj_pos_bits,
                        vec_bits(pos)
                    ));
                    break;
                }
                if vec_bits(vel) != exp.proj_vel_bits {
                    failures.push(format!(
                        "{label} t={}: vel expected {:?} got {:?} ({vel:?})",
                        exp.tick,
                        exp.proj_vel_bits,
                        vec_bits(vel)
                    ));
                    break;
                }
                if ig != exp.in_ground {
                    failures.push(format!(
                        "{label} t={}: in_ground expected {} got {ig}",
                        exp.tick, exp.in_ground
                    ));
                    break;
                }
            }
        }
    }
    assert!(
        failures.is_empty(),
        "gap #120 failures:\n{}",
        failures.join("\n")
    );});
}

#[test]
#[ignore = "run by tools/test_projectile_targets_parity.py"]
fn witness_wind_charge_end_crystal_121() {
    run_witness_wind_charge_end_crystal_121();
}

pub(crate) fn run_witness_wind_charge_end_crystal_121() {
    let witness = load_witness();
    let mut resources = None;
    let mut fixture = setup_game(&mut resources);
    let game = fixture.game_mut();
    let mut failures = Vec::new();

    game.with_turn(|game, lp| {for case in &witness.gap_121_wind_crystal {
        let label = format!("121 {}", case.case);
        clear_arena(game, lp, 9);
        lp.common.lv.world.random.get_mut().set_seed(witness.level_seed);

        assert!(game.run_command(lp, "summon minecraft:end_crystal 4.25 64.0 4.5 {}"));
        let crystal_id = newest_id(lp, &lp.common.lv.bodies.crystals);
        let pig_id = if case.case == "wind_charge_crystal_then_pig" {
            assert!(game.run_command(lp, "summon minecraft:pig 7.5 64.0 4.5 {NoAI:1b,Silent:1b}"));
            Some(newest_id(lp, &lp.common.lv.bodies.mobs))
        } else {
            None
        };
        let cmd = match case.case.as_str() {
            "wind_charge_through_crystal" | "wind_charge_crystal_then_pig" => {
                "summon minecraft:wind_charge 1.5 65.0 4.5 {Motion:[1.0d,0.0d,0.0d],acceleration_power:0.0d}"
            }
            "breeze_wind_charge_through_crystal" => {
                "summon minecraft:breeze_wind_charge 1.5 65.0 4.5 {Motion:[1.0d,0.0d,0.0d],acceleration_power:0.0d}"
            }
            "arrow_hits_crystal" => {
                "summon minecraft:arrow 1.5 65.0 4.5 {Motion:[1.0d,0.0d,0.0d],damage:2.0d}"
            }
            other => panic!("unexpected case {other}"),
        };
        assert!(game.run_command(lp, cmd), "{cmd}");
        let proj_id = newest_id(lp, &lp.common.lv.bodies.projectiles);
        seed_entity_random(lp, proj_id, witness.proj_seed);

        for exp in &case.ticks {
            game.tick_server(lp, false).unwrap();
            let crystal_alive = live(lp, &lp.common.lv.bodies.crystals, crystal_id).is_some();
            if crystal_alive != exp.crystal_alive {
                failures.push(format!(
                    "{label} t={}: crystal_alive expected {} got {crystal_alive}",
                    exp.tick, exp.crystal_alive
                ));
                break;
            }
            if let Some(pid) = pig_id {
                let hp = live_mob(lp, pid).map_or(0.0, |r| r.synced.health());
                if hp.to_bits() != exp.pig_health.to_bits() {
                    failures.push(format!(
                        "{label} t={}: pig_health expected {} got {hp}",
                        exp.tick, exp.pig_health
                    ));
                    break;
                }
            }
            let found = live(lp, &lp.common.lv.bodies.projectiles, proj_id);
            if found.is_some() != exp.proj_alive {
                failures.push(format!(
                    "{label} t={}: proj_alive expected {} got {}",
                    exp.tick,
                    exp.proj_alive,
                    found.is_some()
                ));
                break;
            }
            if let Some((base, _)) = found {
                if vec_bits(base.position()) != exp.proj_pos_bits {
                    failures.push(format!(
                        "{label} t={}: pos expected {:?} got {:?} ({:?})",
                        exp.tick,
                        exp.proj_pos_bits,
                        vec_bits(base.position()),
                        base.position()
                    ));
                    break;
                }
                if vec_bits(base.velocity) != exp.proj_vel_bits {
                    failures.push(format!(
                        "{label} t={}: vel expected {:?} got {:?} ({:?})",
                        exp.tick,
                        exp.proj_vel_bits,
                        vec_bits(base.velocity),
                        base.velocity
                    ));
                    break;
                }
            }
        }
    }
    assert!(
        failures.is_empty(),
        "gap #121 failures:\n{}",
        failures.join("\n")
    );});
}

#[test]
#[ignore = "run by tools/test_projectile_targets_parity.py"]
fn witness_trident_enderman_dodge_122() {
    run_witness_trident_enderman_dodge_122();
}

pub(crate) fn run_witness_trident_enderman_dodge_122() {
    let witness = load_witness();
    let mut resources = None;
    let mut fixture = setup_game(&mut resources);
    let game = fixture.game_mut();
    let mut failures = Vec::new();

    game.with_turn(|game, lp| {for case in &witness.gap_122_trident_enderman {
        let label = format!("122 {}", case.case);
        clear_arena(game, lp, 10);
        lp.common.lv.world.random.get_mut().set_seed(witness.level_seed);

        let target_id = match case.case.as_str() {
            "trident_enderman_in_boat" => {
                assert!(game.run_command(
                    lp, r#"summon minecraft:oak_boat 3.5 64.0 4.5 {Passengers:[{id:"minecraft:enderman",NoAI:1b,Silent:1b}]}"#
                ));
                newest_id(lp, &lp.common.lv.bodies.mobs)
            }
            "trident_invulnerable_pig" => {
                assert!(game.run_command(
                    lp, "summon minecraft:pig 3.5 64.0 4.5 {NoAI:1b,Silent:1b,Invulnerable:1b}"
                ));
                newest_id(lp, &lp.common.lv.bodies.mobs)
            }
            _ => {
                assert!(
                    game.run_command(lp, "summon minecraft:enderman 3.5 64.0 4.5 {NoAI:1b,Silent:1b}")
                );
                newest_id(lp, &lp.common.lv.bodies.mobs)
            }
        };
        let target_pos0 = live(lp, &lp.common.lv.bodies.mobs, target_id)
            .unwrap()
            .0
            .position();
        assert!(game.run_command(lp, "summon minecraft:pig 6.5 64.0 4.5 {NoAI:1b,Silent:1b}"));
        let behind_id = newest_id(lp, &lp.common.lv.bodies.mobs);

        let cmd = if case.case == "trident_owned_enderman" {
            format!(
                "summon minecraft:trident 1.5 65.0 4.5 {{Motion:[1.0d,0.0d,0.0d],Owner:{},LeftOwner:1b}}",
                player_uuid_nbt(&*game)
            )
        } else {
            "summon minecraft:trident 1.5 65.0 4.5 {Motion:[1.0d,0.0d,0.0d]}".to_owned()
        };
        assert!(game.run_command(lp, &cmd), "{cmd}");
        let tr_id = newest_id(lp, &lp.common.lv.bodies.tridents);
        seed_entity_random(lp, tr_id, witness.proj_seed);

        for exp in &case.ticks {
            let (events, sounds) = step_recording(game, lp);
            let t = live(lp, &lp.common.lv.bodies.tridents, tr_id);
            if t.is_some() != exp.proj_alive {
                failures.push(format!(
                    "{label} t={}: alive expected {} got {}",
                    exp.tick,
                    exp.proj_alive,
                    t.is_some()
                ));
                break;
            }
            if let Some((base, t)) = t {
                if vec_bits(base.position()) != exp.proj_pos_bits {
                    failures.push(format!(
                        "{label} t={}: pos expected {:?} got {:?} ({:?})",
                        exp.tick,
                        exp.proj_pos_bits,
                        vec_bits(base.position()),
                        base.position()
                    ));
                    break;
                }
                if vec_bits(base.velocity) != exp.proj_vel_bits {
                    failures.push(format!(
                        "{label} t={}: vel expected {:?} got {:?} ({:?})",
                        exp.tick,
                        exp.proj_vel_bits,
                        vec_bits(base.velocity),
                        base.velocity
                    ));
                    break;
                }
                if t.dealt_damage != exp.dealt_damage {
                    failures.push(format!(
                        "{label} t={}: dealt_damage expected {} got {}",
                        exp.tick, exp.dealt_damage, t.dealt_damage
                    ));
                    break;
                }
                if fbits(t.yaw) != exp.proj_yaw_bits {
                    failures.push(format!(
                        "{label} t={}: yaw expected {} got {} ({})",
                        exp.tick,
                        exp.proj_yaw_bits,
                        fbits(t.yaw),
                        t.yaw
                    ));
                    break;
                }
            }
            let target = live_mob(lp, target_id).unwrap();
            let (target_base, target_hp) = (target.base, target.synced.health());
            if target_hp.to_bits() != exp.target_health.to_bits() {
                failures.push(format!(
                    "{label} t={}: target_health expected {} got {}",
                    exp.tick, exp.target_health, target_hp
                ));
                break;
            }
            let exp_tp = exp
                .game_events
                .iter()
                .filter(|e| e.id == "minecraft:teleport")
                .count();
            let got_tp = events
                .iter()
                .filter(|&&(e, _, _)| e == "minecraft:teleport")
                .count();
            let teleported =
                got_tp > 0 || vec_bits(target_base.position()) != vec_bits(target_pos0);
            if teleported != exp.target_teleported || got_tp != exp_tp {
                failures.push(format!(
                    "{label} t={}: target_teleported expected {} (tp={exp_tp}) got {teleported} (tp={got_tp})",
                    exp.tick, exp.target_teleported
                ));
                break;
            }
            let behind_hp =
                live_mob(lp, behind_id).map_or(0.0, |r| r.synced.health());
            if behind_hp.to_bits() != exp.behind_pig_health.to_bits() {
                failures.push(format!(
                    "{label} t={}: behind_pig_health expected {} got {behind_hp}",
                    exp.tick, exp.behind_pig_health
                ));
                break;
            }
            let exp_hit_snd = exp
                .sounds
                .iter()
                .filter(|s| s.as_str() == "minecraft:item.trident.hit")
                .count();
            let got_hit_snd = sounds
                .get("minecraft:item.trident.hit")
                .copied()
                .unwrap_or(0);
            if got_hit_snd != exp_hit_snd {
                failures.push(format!(
                    "{label} t={}: item.trident.hit count expected {exp_hit_snd} got {got_hit_snd}",
                    exp.tick
                ));
                break;
            }
            if let Err(msg) = land_positions_match(&events, &exp.game_events) {
                failures.push(format!("{label} t={}: {msg}", exp.tick));
                break;
            }
        }
    }

    // Also verify an unowned thrown trident against the unowned Enderman witness.
    let unowned = witness
        .gap_122_trident_enderman
        .iter()
        .find(|c| c.case == "trident_unowned_enderman")
        .unwrap();
    clear_arena(game, lp, 10);
    lp.common.lv.world.random.get_mut().set_seed(witness.level_seed);
    assert!(game.run_command(lp, "summon minecraft:enderman 3.5 64.0 4.5 {NoAI:1b,Silent:1b}"));
    let enderman_id = newest_id(lp, &lp.common.lv.bodies.mobs);
    let enderman_pos0 = live(lp, &lp.common.lv.bodies.mobs, enderman_id)
        .unwrap()
        .0
        .position();
    assert!(game.run_command(lp, "summon minecraft:pig 6.5 64.0 4.5 {NoAI:1b,Silent:1b}"));
    let behind_id = newest_id(lp, &lp.common.lv.bodies.mobs);
    let mob_tr_id = summon_trident_seeded(
        game,
        lp,
        "summon minecraft:trident 1.5 65.0 4.5 {Motion:[1.0d,0.0d,0.0d]}",
        witness.proj_seed,
    );
    for exp in &unowned.ticks {
        let (events, sounds) = step_recording(game, lp);
        let p = live(lp, &lp.common.lv.bodies.tridents, mob_tr_id);
        let Some((p_base, p)) = p else {
            failures.push(format!("122 mob_trident t={}: disappeared", exp.tick));
            break;
        };
        if vec_bits(p_base.position()) != exp.proj_pos_bits
            || vec_bits(p_base.velocity) != exp.proj_vel_bits
            || fbits(p.yaw) != exp.proj_yaw_bits
        {
            failures.push(format!(
                "122 mob_trident t={}: pos/vel/yaw expected {:?}/{:?}/{} got {:?}/{:?}/{}",
                exp.tick,
                exp.proj_pos_bits,
                exp.proj_vel_bits,
                exp.proj_yaw_bits,
                vec_bits(p_base.position()),
                vec_bits(p_base.velocity),
                fbits(p.yaw)
            ));
            break;
        }
        let dd = p.dealt_damage;
        if dd != exp.dealt_damage {
            failures.push(format!(
                "122 mob_trident t={}: dealt_damage expected {} got {dd}",
                exp.tick, exp.dealt_damage
            ));
            break;
        }
        let em = live_mob(lp, enderman_id).unwrap();
        let (em_base, em_hp) = (em.base, em.synced.health());
        let behind_hp =
            live_mob(lp, behind_id).map_or(0.0, |r| r.synced.health());
        let hit_snd = sounds
            .get("minecraft:item.trident.hit")
            .copied()
            .unwrap_or(0);
        let exp_tp = exp
            .game_events
            .iter()
            .filter(|e| e.id == "minecraft:teleport")
            .count();
        let got_tp = events
            .iter()
            .filter(|&&(e, _, _)| e == "minecraft:teleport")
            .count();
        let teleported = got_tp > 0 || vec_bits(em_base.position()) != vec_bits(enderman_pos0);
        if let Err(msg) = land_positions_match(&events, &exp.game_events) {
            failures.push(format!("122 mob_trident t={}: {msg}", exp.tick));
            break;
        }
        if em_hp.to_bits() != exp.target_health.to_bits()
            || teleported != exp.target_teleported
            || behind_hp.to_bits() != exp.behind_pig_health.to_bits()
            || hit_snd != 0
            || got_tp != exp_tp
        {
            failures.push(format!(
                "122 mob_trident t={}: em_hp={} tp={teleported} behind_hp={behind_hp} snd={hit_snd} tp_ev={got_tp}",
                exp.tick, em_hp
            ));
            break;
        }
    }

    assert!(
        failures.is_empty(),
        "gap #122 failures:\n{}",
        failures.join("\n")
    );});
}

#[test]
#[ignore = "run by tools/test_projectile_targets_parity.py"]
fn witness_piercing_arrow_multihit_123() {
    run_witness_piercing_arrow_multihit_123();
}

pub(crate) fn run_witness_piercing_arrow_multihit_123() {
    let witness = load_witness();
    let mut resources = None;
    let mut fixture = setup_game(&mut resources);
    let game = fixture.game_mut();
    let mut failures = Vec::new();
    let xbow = r#"{id:"minecraft:crossbow",count:1}"#;

    game.with_turn(|game, lp| {for case in &witness.gap_123_piercing {
        let label = format!("123 {}", case.case);
        let wall_x = if case.case == "pierce_through_mob_into_wall_same_tick" {
            4
        } else {
            11
        };
        clear_arena(game, lp, wall_x);
        lp.common.lv.world.random.get_mut().set_seed(witness.level_seed);

        let mut tracked_mobs: Vec<(bool, u32)> = Vec::new();
        match case.case.as_str() {
            "pierce_two_mobs_same_tick" => {
                assert!(game.run_command(
                    lp, "summon minecraft:chicken 2.5 64.0 4.5 {NoAI:1b,Silent:1b,Health:1.0f}"
                ));
                tracked_mobs.push((true, newest_id(lp, &lp.common.lv.bodies.mobs)));
                assert!(game.run_command(
                    lp, "summon minecraft:pig 3.8 64.0 4.5 {NoAI:1b,Silent:1b,Health:1.0f}"
                ));
                tracked_mobs.push((true, newest_id(lp, &lp.common.lv.bodies.mobs)));
            }
            "pierce_two_phantoms_two_birds" => {
                assert!(game.run_command(
                    lp, "summon minecraft:phantom 2.5 64.3 4.5 {NoAI:1b,Silent:1b,Health:1.0f}"
                ));
                tracked_mobs.push((true, newest_id(lp, &lp.common.lv.bodies.mobs)));
                assert!(game.run_command(
                    lp, "summon minecraft:phantom 3.8 64.3 4.5 {NoAI:1b,Silent:1b,Health:1.0f}"
                ));
                tracked_mobs.push((true, newest_id(lp, &lp.common.lv.bodies.mobs)));
            }
            "pierce_five_unique_arbalistic" => {
                for (kind, x) in [
                    ("pig", "2.5"),
                    ("cow", "3.5"),
                    ("sheep", "4.5"),
                    ("chicken", "5.8"),
                    ("villager", "7.0"),
                ] {
                    let cmd = format!(
                        "summon minecraft:{kind} {x} 64.0 4.5 {{NoAI:1b,Silent:1b,Health:1.0f}}"
                    );
                    assert!(game.run_command(lp, &cmd), "{cmd}");
                    tracked_mobs.push((true, newest_id(lp, &lp.common.lv.bodies.mobs)));
                }
            }
            "pierce_limit_stops_at_pierce_plus_one" => {
                for x in ["2.5", "3.5", "4.5"] {
                    let cmd = format!(
                        "summon minecraft:pig {x} 64.0 4.5 {{NoAI:1b,Silent:1b,Health:1.0f}}"
                    );
                    assert!(game.run_command(lp, &cmd), "{cmd}");
                    tracked_mobs.push((true, newest_id(lp, &lp.common.lv.bodies.mobs)));
                }
            }
            "pierce_through_mob_into_wall_same_tick" => {
                assert!(game.run_command(
                    lp, "summon minecraft:pig 2.5 64.0 4.5 {NoAI:1b,Silent:1b,Health:1.0f}"
                ));
                tracked_mobs.push((true, newest_id(lp, &lp.common.lv.bodies.mobs)));
            }
            "pierce_hits_falling_block_deflects" => {
                assert!(game.run_command(
                    lp, r#"summon minecraft:falling_block 2.5 65.0 4.5 {BlockState:"minecraft:sand",Time:1,Motion:[0.0d,0.0d,0.0d]}"#
                ));
                tracked_mobs.push((false, newest_id(lp, &lp.common.lv.bodies.falling)));
                assert!(game.run_command(
                    lp, "summon minecraft:zombie 3.8 64.0 4.5 {NoAI:1b,Silent:1b,Health:1.0f}"
                ));
                tracked_mobs.push((true, newest_id(lp, &lp.common.lv.bodies.mobs)));
            }
            "pierce_hits_breeze_deflects" => {
                assert!(
                    game.run_command(lp, "summon minecraft:breeze 2.5 64.0 4.5 {NoAI:1b,Silent:1b}")
                );
                tracked_mobs.push((true, newest_id(lp, &lp.common.lv.bodies.mobs)));
                assert!(game.run_command(
                    lp, "summon minecraft:pig 3.8 64.0 4.5 {NoAI:1b,Silent:1b,Health:1.0f}"
                ));
                tracked_mobs.push((true, newest_id(lp, &lp.common.lv.bodies.mobs)));
            }
            other => panic!("unexpected case {other}"),
        }

        let owner = player_uuid_nbt(&*game);
        let arrow_cmd = match case.case.as_str() {
            "pierce_two_mobs_same_tick"
            | "pierce_two_phantoms_two_birds"
            | "pierce_through_mob_into_wall_same_tick"
            | "pierce_hits_breeze_deflects" => format!(
                "summon minecraft:arrow 1.5 64.5 4.5 {{Motion:[3.0d,0.0d,0.0d],damage:20.0d,PierceLevel:2b,Owner:{owner},LeftOwner:1b,weapon:{xbow}}}"
            ),
            "pierce_five_unique_arbalistic" => format!(
                "summon minecraft:arrow 1.5 64.5 4.5 {{Motion:[3.5d,0.0d,0.0d],damage:20.0d,PierceLevel:4b,Owner:{owner},LeftOwner:1b,weapon:{xbow}}}"
            ),
            "pierce_limit_stops_at_pierce_plus_one" => format!(
                "summon minecraft:arrow 1.5 64.5 4.5 {{Motion:[4.0d,0.0d,0.0d],damage:20.0d,PierceLevel:1b,Owner:{owner},LeftOwner:1b,weapon:{xbow}}}"
            ),
            "pierce_hits_falling_block_deflects" => format!(
                "summon minecraft:arrow 1.5 65.3 4.5 {{Motion:[3.0d,0.0d,0.0d],damage:20.0d,PierceLevel:2b,Owner:{owner},LeftOwner:1b,weapon:{xbow}}}"
            ),
            other => panic!("unexpected case {other}"),
        };
        assert!(game.run_command(lp, &arrow_cmd), "{arrow_cmd}");
        let arrow_id = newest_id(lp, &lp.common.lv.bodies.projectiles);
        seed_entity_random(lp, arrow_id, witness.proj_seed);

        for exp in &case.ticks {
            let (events, sounds) = step_recording(game, lp);
            let found = live(lp, &lp.common.lv.bodies.projectiles, arrow_id);
            if found.is_some() != exp.proj_alive {
                failures.push(format!(
                    "{label} t={}: proj_alive expected {} got {}",
                    exp.tick,
                    exp.proj_alive,
                    found.is_some()
                ));
                break;
            }
            if let Some((base, p)) = found {
                if vec_bits(base.position()) != exp.proj_pos_bits {
                    failures.push(format!(
                        "{label} t={}: pos expected {:?} got {:?} ({:?})",
                        exp.tick,
                        exp.proj_pos_bits,
                        vec_bits(base.position()),
                        base.position()
                    ));
                    break;
                }
                if vec_bits(base.velocity) != exp.proj_vel_bits {
                    failures.push(format!(
                        "{label} t={}: vel expected {:?} got {:?} ({:?})",
                        exp.tick,
                        exp.proj_vel_bits,
                        vec_bits(base.velocity),
                        base.velocity
                    ));
                    break;
                }
                let ig = p.arrow.as_ref().is_some_and(|a| a.in_ground);
                if ig != exp.in_ground {
                    failures.push(format!(
                        "{label} t={}: in_ground expected {} got {ig}",
                        exp.tick, exp.in_ground
                    ));
                    break;
                }
                if fbits(p.yaw) != exp.proj_yaw_bits {
                    failures.push(format!(
                        "{label} t={}: yaw expected {} got {} ({})",
                        exp.tick,
                        exp.proj_yaw_bits,
                        fbits(p.yaw),
                        p.yaw
                    ));
                    break;
                }
            }
            let mut target_err = false;
            for (k, ((is_mob, tid), exp_t)) in tracked_mobs.iter().zip(&exp.targets).enumerate() {
                let (alive, hp) = if *is_mob {
                    match live_mob(lp, *tid) {
                        Some(r) => (r.synced.alive(), r.synced.health()),
                        None => (false, 0.0),
                    }
                } else {
                    (
                        live(lp, &lp.common.lv.bodies.falling, *tid).is_some(),
                        -1.0,
                    )
                };
                if alive != exp_t.alive || hp.to_bits() != exp_t.health.to_bits() {
                    failures.push(format!(
                        "{label} t={} target[{k}]: expected (alive={}, hp={}) got ({alive}, {hp})",
                        exp.tick, exp_t.alive, exp_t.health
                    ));
                    target_err = true;
                    break;
                }
            }
            if target_err {
                break;
            }
            let two_birds = adv_done(&*game, lp, "minecraft:adventure/two_birds_one_arrow");
            if two_birds != exp.two_birds_done {
                failures.push(format!(
                    "{label} t={}: two_birds_one_arrow expected {} got {two_birds}",
                    exp.tick, exp.two_birds_done
                ));
                break;
            }
            let arbalistic = adv_done(&*game, lp, "minecraft:adventure/arbalistic");
            if arbalistic != exp.arbalistic_done {
                failures.push(format!(
                    "{label} t={}: arbalistic expected {} got {arbalistic}",
                    exp.tick, exp.arbalistic_done
                ));
                break;
            }
            if let Err(msg) = land_positions_match(&events, &exp.game_events) {
                failures.push(format!("{label} t={}: {msg}", exp.tick));
                break;
            }
            for snd in [
                "minecraft:entity.arrow.hit",
                "minecraft:entity.breeze.deflect",
            ] {
                let exp_n = exp.sounds.iter().filter(|s| s.as_str() == snd).count();
                let got_n = sounds.get(snd).copied().unwrap_or(0);
                if got_n != exp_n {
                    failures.push(format!(
                        "{label} t={}: {snd} count expected {exp_n} got {got_n}",
                        exp.tick
                    ));
                    target_err = true;
                    break;
                }
            }
            if target_err {
                break;
            }
        }
    }
    assert!(
        failures.is_empty(),
        "gap #123 failures:\n{}",
        failures.join("\n")
    );});
}

#[derive(Clone, Copy)]
pub(crate) enum Target124 {
    Boat(u32),
    Cart(u32),
    Frame(u32),
    Painting(u32),
    Falling(u32),
    Knot(u32),
    Cushion(u32),
    Crystal(u32),
    Tnt(u32),
    Stand(u32),
}

#[test]
#[ignore = "run by tools/test_projectile_targets_parity.py"]
fn witness_firework_rocket_targets_124() {
    run_witness_firework_rocket_targets_124();
}

pub(crate) use crate::game::server_side::creatures_server::projectiles_120_124_tests::run_witness_firework_rocket_targets_124;

#[derive(Clone, Copy)]
pub(crate) enum ReviewTracked {
    Mob(u32),
    Stand(u32),
    Frame(u32),
    Crystal(u32),
    Boat(u32),
    Falling(u32),
    Proj(u32),
    Trident(u32),
    Rocket(u32),
}

pub(crate) fn summon_mob_seeded(
    game: &mut sunrise_gameplay::game::ServerGame<'_>,
    lp: &mut sunrise_gameplay::game::server_side::ServerTurn,
    cmd: &str,
    seed: i64,
) -> u32 {
    assert!(game.run_command(lp, cmd), "{cmd}");
    let id = newest_id(lp, &lp.common.lv.bodies.mobs);
    let key = entity_key(lp, id).unwrap();
    lp.common
        .lv
        .bodies
        .mobs
        .get_mut(key)
        .unwrap()
        .random
        .set_seed(seed);
    id
}

pub(crate) fn summon_proj_seeded(
    game: &mut sunrise_gameplay::game::ServerGame<'_>,
    lp: &mut sunrise_gameplay::game::server_side::ServerTurn,
    cmd: &str,
    seed: i64,
) -> u32 {
    assert!(game.run_command(lp, cmd), "{cmd}");
    let id = newest_id(lp, &lp.common.lv.bodies.projectiles);
    seed_entity_random(lp, id, seed);
    id
}

pub(crate) fn summon_trident_seeded(
    game: &mut sunrise_gameplay::game::ServerGame<'_>,
    lp: &mut sunrise_gameplay::game::server_side::ServerTurn,
    cmd: &str,
    seed: i64,
) -> u32 {
    assert!(game.run_command(lp, cmd), "{cmd}");
    let id = newest_id(lp, &lp.common.lv.bodies.tridents);
    seed_entity_random(lp, id, seed);
    id
}

pub(crate) fn summon_rocket_seeded(
    game: &mut sunrise_gameplay::game::ServerGame<'_>,
    lp: &mut sunrise_gameplay::game::server_side::ServerTurn,
    cmd: &str,
    seed: i64,
) -> u32 {
    assert!(game.run_command(lp, cmd), "{cmd}");
    let id = newest_id(lp, &lp.common.lv.bodies.rockets);
    seed_entity_random(lp, id, seed);
    id
}

pub(crate) fn check_review_entity(
    game: &sunrise_gameplay::game::ServerGame<'_>,
    lp: &sunrise_gameplay::game::server_side::ServerTurn,
    label: &str,
    tick: usize,
    key: &str,
    tracked: ReviewTracked,
    exp: &ReviewEntitySnap,
    failures: &mut Vec<String>,
) -> bool {
    let check_kinematics = |pos: Vec3, vel: Vec3, yaw: Option<f32>, failures: &mut Vec<String>| {
        if vec_bits(pos) != exp.pos_bits {
            failures.push(format!(
                "{label} t={tick} {key}: pos expected {:?} got {:?} ({pos:?})",
                exp.pos_bits,
                vec_bits(pos)
            ));
            return false;
        }
        if vec_bits(vel) != exp.vel_bits {
            failures.push(format!(
                "{label} t={tick} {key}: vel expected {:?} got {:?} ({vel:?})",
                exp.vel_bits,
                vec_bits(vel)
            ));
            return false;
        }
        if let Some(y) = yaw
            && fbits(y) != exp.yaw_bits
        {
            failures.push(format!(
                "{label} t={tick} {key}: yaw expected {} got {} ({y})",
                exp.yaw_bits,
                fbits(y)
            ));
            return false;
        }
        true
    };
    match tracked {
        ReviewTracked::Mob(id) => {
            let live = live_mob(lp, id).filter(|r| !r.base.is_removed());
            let present = live.is_some();
            let alive = live.is_some_and(|r| r.synced.alive());
            if present != exp.present || alive != exp.alive {
                failures.push(format!(
                    "{label} t={tick} {key}: mob present/alive expected {}/{} got {present}/{alive}",
                    exp.present, exp.alive
                ));
                return false;
            }
            if let Some(r) = live {
                let (base, m) = (r.base, r.mob);
                if let Some(exp_hp) = exp.health
                    && r.synced.health().to_bits() != exp_hp.to_bits()
                {
                    failures.push(format!(
                        "{label} t={tick} {key}: health expected {exp_hp} got {}",
                        r.synced.health()
                    ));
                    return false;
                }
                if base.fire_ticks != exp.fire_ticks {
                    failures.push(format!(
                        "{label} t={tick} {key}: fire_ticks expected {} got {}",
                        exp.fire_ticks, base.fire_ticks
                    ));
                    return false;
                }
                if let Some(exp_leashed) = exp.leashed {
                    let leashed = matches!(m.extra.leash, Some(Holder::Knot(_)));
                    if leashed != exp_leashed {
                        failures.push(format!(
                            "{label} t={tick} {key}: leashed expected {exp_leashed} got {leashed}"
                        ));
                        return false;
                    }
                }
                if exp.alive {
                    if label.contains("r18_arrow_knockback_") {
                        // LivingEntity.knockback falls back to unseeded Math.random() when xd^2+zd^2 < 1e-4;
                        // check exact pos, exact vel.y (0.0 vs 0.1 from Punch), and Punch +0.6 X impulse.
                        if vec_bits(base.position()) != exp.pos_bits {
                            failures.push(format!(
                                "{label} t={tick} {key}: pos expected {:?} got {:?}",
                                exp.pos_bits,
                                vec_bits(base.position())
                            ));
                            return false;
                        }
                        if bits(base.velocity.y) != exp.vel_bits[1] {
                            failures.push(format!(
                                "{label} t={tick} {key}: vel.y expected {} got {} ({})",
                                exp.vel_bits[1],
                                bits(base.velocity.y),
                                base.velocity.y
                            ));
                            return false;
                        }
                        let punch_x = if label.contains("above_threshold") {
                            0.6
                        } else {
                            0.0
                        };
                        let base_norm = (base.velocity.x - punch_x).hypot(base.velocity.z);
                        if (base_norm - 0.4).abs() > 1e-6 {
                            failures.push(format!(
                                "{label} t={tick} {key}: base knockback norm expected 0.4 after punch_x={punch_x} got {base_norm} ({:?})",
                                base.velocity
                            ));
                            return false;
                        }
                    } else if !check_kinematics(base.position(), base.velocity, None, failures) {
                        return false;
                    }
                }
            }
        }
        ReviewTracked::Stand(id) => {
            let live = live(lp, &lp.common.lv.bodies.armor_stands, id);
            if live.is_some() != exp.present {
                failures.push(format!(
                    "{label} t={tick} {key}: stand present expected {} got {}",
                    exp.present,
                    live.is_some()
                ));
                return false;
            }
            if let Some((base, a)) = live {
                if let Some(exp_hp) = exp.health
                    && a.health.to_bits() != exp_hp.to_bits()
                {
                    failures.push(format!(
                        "{label} t={tick} {key}: stand health expected {exp_hp} got {}",
                        a.health
                    ));
                    return false;
                }
                if base.fire_ticks != exp.fire_ticks {
                    failures.push(format!(
                        "{label} t={tick} {key}: stand fire_ticks expected {} got {}",
                        exp.fire_ticks, base.fire_ticks
                    ));
                    return false;
                }
                let frozen = sunrise_sim::save::number(
                    game.common
                        .persist_raw(&lp.common, id)
                        .and_then(|t| t.get("TicksFrozen")),
                )
                .unwrap_or(0) as i32;
                if exp.ticks_frozen == 0 && frozen != 0 {
                    failures.push(format!(
                        "{label} t={tick} {key}: stand ticks_frozen expected 0 got {frozen}"
                    ));
                    return false;
                }
            }
        }
        ReviewTracked::Frame(id) => {
            let live = live(lp, &lp.common.lv.bodies.item_frames, id);
            if live.is_some() != exp.present {
                failures.push(format!(
                    "{label} t={tick} {key}: frame present expected {} got {}",
                    exp.present,
                    live.is_some()
                ));
                return false;
            }
            if let Some((_, f)) = live {
                let item = f.item.as_ref().map(|s| s.item.to_string());
                if item != exp.frame_item {
                    failures.push(format!(
                        "{label} t={tick} {key}: frame item expected {:?} got {item:?}",
                        exp.frame_item
                    ));
                    return false;
                }
            }
        }
        ReviewTracked::Crystal(id) => {
            let present = live(lp, &lp.common.lv.bodies.crystals, id).is_some();
            if present != exp.present {
                failures.push(format!(
                    "{label} t={tick} {key}: crystal present expected {} got {present}",
                    exp.present
                ));
                return false;
            }
        }
        ReviewTracked::Boat(id) => {
            let present = live(lp, &lp.common.lv.bodies.boats, id).is_some();
            if present != exp.present {
                failures.push(format!(
                    "{label} t={tick} {key}: boat present expected {} got {present}",
                    exp.present
                ));
                return false;
            }
        }
        ReviewTracked::Falling(id) => {
            let live = live(lp, &lp.common.lv.bodies.falling, id);
            if live.is_some() != exp.present {
                failures.push(format!(
                    "{label} t={tick} {key}: falling present expected {} got {}",
                    exp.present,
                    live.is_some()
                ));
                return false;
            }
            if let Some((base, _)) = live
                && !check_kinematics(base.position(), base.velocity, None, failures)
            {
                return false;
            }
        }
        ReviewTracked::Proj(id) => {
            let live = live(lp, &lp.common.lv.bodies.projectiles, id);
            if live.is_some() != exp.present {
                failures.push(format!(
                    "{label} t={tick} {key}: proj present expected {} got {}",
                    exp.present,
                    live.is_some()
                ));
                return false;
            }
            if let Some((base, p)) = live {
                let check_yaw = !matches!(
                    p.kind,
                    ProjectileKind::SmallFireball
                        | ProjectileKind::LargeFireball { .. }
                        | ProjectileKind::WitherSkull { .. }
                        | ProjectileKind::WindCharge
                        | ProjectileKind::BreezeWindCharge
                        | ProjectileKind::ShulkerBullet { .. }
                );
                if !check_kinematics(
                    base.position(),
                    base.velocity,
                    check_yaw.then_some(p.yaw),
                    failures,
                ) {
                    return false;
                }
            }
        }
        ReviewTracked::Trident(id) => {
            let live = live(lp, &lp.common.lv.bodies.tridents, id);
            if live.is_some() != exp.present {
                failures.push(format!(
                    "{label} t={tick} {key}: trident present expected {} got {}",
                    exp.present,
                    live.is_some()
                ));
                return false;
            }
            if let Some((base, t)) = live
                && !check_kinematics(base.position(), base.velocity, Some(t.yaw), failures)
            {
                return false;
            }
        }
        ReviewTracked::Rocket(id) => {
            let live = live(lp, &lp.common.lv.bodies.rockets, id);
            if live.is_some() != exp.present {
                failures.push(format!(
                    "{label} t={tick} {key}: rocket present expected {} got {}",
                    exp.present,
                    live.is_some()
                ));
                return false;
            }
            if let Some((base, r)) = live
                && !check_kinematics(
                    base.position(),
                    base.velocity,
                    Some(r.rotation[0]),
                    failures,
                )
            {
                return false;
            }
        }
    }
    true
}

#[test]
#[ignore = "run by tools/test_projectile_targets_parity.py"]
fn witness_review_round1_regressions() {
    run_witness_review_round1_regressions();
}

pub(crate) fn run_witness_review_round1_regressions() {
    let witness = load_witness();
    let mut resources = None;
    let mut fixture = setup_game(&mut resources);
    let game = fixture.game_mut();
    let mut failures = Vec::new();
    game.with_turn(|game, lp| {let owner = player_uuid_nbt(&*game);

    for case in &witness.review_round1 {
        let label = format!("review {}", case.case);
        let backstop_x = match case.case.as_str() {
            "r03_pierce_two_crystals" => 16,
            "r05_wind_charge_redirects_fireball"
            | "r06_arrow_skips_boat_copassenger"
            | "r07_firework_margin_tick8" => 12,
            "r12_pierce1_crit_three_zombies" => 11,
            _ => 10,
        };
        clear_arena(game, lp, backstop_x);
        lp.common.lv.world.random.get_mut().set_seed(witness.level_seed);

        let mut tracked: BTreeMap<String, ReviewTracked> = BTreeMap::new();
        let seed = witness.proj_seed;
        match case.case.as_str() {
            "r01_potion_slab_blocks_pig" => {
                assert!(game.run_command(lp, "setblock 3 64 4 minecraft:stone_slab[type=bottom]"));
                tracked.insert(
                    "pig".into(),
                    ReviewTracked::Mob(summon_mob_seeded(
                        game,
                        lp, "summon minecraft:pig 8.5 64.0 4.5 {NoAI:1b,Silent:1b}",
                        seed,
                    )),
                );
                tracked.insert(
                    "potion".into(),
                    ReviewTracked::Proj(summon_proj_seeded(
                        game,
                        lp, r#"summon minecraft:splash_potion 1.5 64.3 4.5 {Motion:[1.0d,0.0d,0.0d],Item:{id:"minecraft:splash_potion",count:1,components:{"minecraft:potion_contents":{potion:"minecraft:harming"}}}}"#,
                        seed,
                    )),
                );
            }
            "r01_exp_bottle_slab_clip" => {
                assert!(game.run_command(lp, "setblock 3 64 4 minecraft:stone_slab[type=bottom]"));
                tracked.insert(
                    "bottle".into(),
                    ReviewTracked::Proj(summon_proj_seeded(
                        game,
                        lp, "summon minecraft:experience_bottle 1.5 64.3 4.5 {Motion:[1.0d,0.0d,0.0d]}",
                        seed,
                    )),
                );
            }
            "r01_potion_thin_frame" => {
                let _ = game.run_command(lp, "fill 4 64 2 4 66 6 minecraft:stone");
                assert!(game.run_command(
                    lp, r#"summon minecraft:item_frame 3.5 64.5 4.5 {block_pos:[I;3,64,4],Facing:4b,Item:{id:"minecraft:diamond",count:1}}"#
                ));
                tracked.insert(
                    "frame".into(),
                    ReviewTracked::Frame(newest_id(lp, &lp.common.lv.bodies.item_frames)),
                );
                tracked.insert(
                    "potion".into(),
                    ReviewTracked::Proj(summon_proj_seeded(
                        game,
                        lp, r#"summon minecraft:splash_potion 1.5 64.5 4.5 {Motion:[3.0d,0.0d,0.0d],Item:{id:"minecraft:splash_potion",count:1,components:{"minecraft:potion_contents":{potion:"minecraft:water"}}}}"#,
                        seed,
                    )),
                );
            }
            "r02_two_arrows_empty_frame" => {
                let _ = game.run_command(lp, "fill 2 64 5 5 66 5 minecraft:stone");
                assert!(game.run_command(
                    lp, "summon minecraft:item_frame 3.5 64.5 4.5 {block_pos:[I;3,64,4],Facing:2b}"
                ));
                tracked.insert(
                    "frame".into(),
                    ReviewTracked::Frame(newest_id(lp, &lp.common.lv.bodies.item_frames)),
                );
                tracked.insert(
                    "pig".into(),
                    ReviewTracked::Mob(summon_mob_seeded(
                        game,
                        lp, "summon minecraft:pig 5.5 64.0 4.54 {NoAI:1b,Silent:1b,Health:10.0f}",
                        seed,
                    )),
                );
                tracked.insert(
                    "arrow1".into(),
                    ReviewTracked::Proj(summon_proj_seeded(
                        game,
                        lp, "summon minecraft:arrow 1.5 64.5 4.96 {Motion:[2.5d,0.0d,0.0d],damage:2.0d}",
                        seed,
                    )),
                );
                tracked.insert(
                    "arrow2".into(),
                    ReviewTracked::Proj(summon_proj_seeded(
                        game,
                        lp, "summon minecraft:arrow 1.5 64.5 4.96 {Motion:[2.5d,0.0d,0.0d],damage:2.0d}",
                        seed,
                    )),
                );
            }
            "r02_rocket_breaks_stand_before_arrow" => {
                assert!(game.run_command(lp, "summon minecraft:armor_stand 4.5 64.0 4.5 {}"));
                tracked.insert(
                    "stand".into(),
                    ReviewTracked::Stand(newest_id(lp, &lp.common.lv.bodies.armor_stands)),
                );
                tracked.insert(
                    "pig".into(),
                    ReviewTracked::Mob(summon_mob_seeded(
                        game,
                        lp, "summon minecraft:pig 7.5 64.0 4.5 {NoAI:1b,Silent:1b,Health:10.0f}",
                        seed,
                    )),
                );
                tracked.insert(
                    "rocket".into(),
                    ReviewTracked::Rocket(summon_rocket_seeded(
                        game,
                        lp,
                        &format!(
                            "summon minecraft:firework_rocket 3.5 64.5 4.5 {{LifeTime:0,ShotAtAngle:1b,Motion:[0.0d,0.0d,0.0d],FireworksItem:{STAR_FIREWORK_ITEM}}}"
                        ),
                        seed,
                    )),
                );
                tracked.insert(
                    "arrow".into(),
                    ReviewTracked::Proj(summon_proj_seeded(
                        game,
                        lp, "summon minecraft:arrow 2.5 64.5 4.5 {Motion:[3.0d,0.0d,0.0d],damage:2.0d}",
                        seed,
                    )),
                );
            }
            "r03_pierce_two_crystals" => {
                assert!(game.run_command(lp, "summon minecraft:end_crystal 3.5 64.0 4.5 {}"));
                tracked.insert(
                    "crystal1".into(),
                    ReviewTracked::Crystal(newest_id(lp, &lp.common.lv.bodies.crystals)),
                );
                assert!(
                    game.run_command(
                        lp, "summon minecraft:end_crystal 10.5 64.0 4.5 {Invulnerable:1b}"
                    )
                );
                tracked.insert(
                    "crystal2".into(),
                    ReviewTracked::Crystal(newest_id(lp, &lp.common.lv.bodies.crystals)),
                );
                tracked.insert(
                    "arrow".into(),
                    ReviewTracked::Proj(summon_proj_seeded(
                        game,
                        lp, "summon minecraft:arrow 1.5 65.0 4.5 {Motion:[9.5d,0.0d,0.0d],PierceLevel:2b,damage:2.0d}",
                        seed,
                    )),
                );
            }
            "r04_tie_stand_before_parrot" | "r04_tie_parrot_before_stand" => {
                if case.case == "r04_tie_stand_before_parrot" {
                    assert!(game.run_command(lp, "summon minecraft:armor_stand 3.5 64.0 4.5 {}"));
                    tracked.insert(
                        "stand".into(),
                        ReviewTracked::Stand(newest_id(lp, &lp.common.lv.bodies.armor_stands)),
                    );
                    tracked.insert(
                        "parrot".into(),
                        ReviewTracked::Mob(summon_mob_seeded(
                            game,
                            lp, "summon minecraft:parrot 3.5 64.0 4.5 {NoAI:1b,Silent:1b,Health:6.0f}",
                            seed,
                        )),
                    );
                } else {
                    tracked.insert(
                        "parrot".into(),
                        ReviewTracked::Mob(summon_mob_seeded(
                            game,
                            lp, "summon minecraft:parrot 3.5 64.0 4.5 {NoAI:1b,Silent:1b,Health:6.0f}",
                            seed,
                        )),
                    );
                    assert!(game.run_command(lp, "summon minecraft:armor_stand 3.5 64.0 4.5 {}"));
                    tracked.insert(
                        "stand".into(),
                        ReviewTracked::Stand(newest_id(lp, &lp.common.lv.bodies.armor_stands)),
                    );
                }
                tracked.insert(
                    "snowball".into(),
                    ReviewTracked::Proj(summon_proj_seeded(
                        game,
                        lp, "summon minecraft:snowball 1.5 64.3 4.5 {Motion:[2.0d,0.0d,0.0d]}",
                        seed,
                    )),
                );
            }
            "r04_arrow_sort_frame_center" => {
                let _ = game.run_command(lp, "fill 4 64 2 4 66 6 minecraft:stone");
                assert!(game.run_command(lp, "summon minecraft:armor_stand 3.74 64.0 4.5 {}"));
                tracked.insert(
                    "stand".into(),
                    ReviewTracked::Stand(newest_id(lp, &lp.common.lv.bodies.armor_stands)),
                );
                assert!(game.run_command(
                    lp, r#"summon minecraft:item_frame 3.5 64.5 4.5 {block_pos:[I;3,64,4],Facing:4b,Item:{id:"minecraft:diamond",count:1}}"#
                ));
                tracked.insert(
                    "frame".into(),
                    ReviewTracked::Frame(newest_id(lp, &lp.common.lv.bodies.item_frames)),
                );
                tracked.insert(
                    "arrow".into(),
                    ReviewTracked::Proj(summon_proj_seeded(
                        game,
                        lp, "summon minecraft:arrow 3.0 64.85 4.5 {Motion:[1.5d,0.0d,0.0d],damage:2.0d}",
                        seed,
                    )),
                );
            }
            "r05_wind_charge_redirects_fireball" => {
                tracked.insert(
                    "fireball".into(),
                    ReviewTracked::Proj(summon_proj_seeded(
                        game,
                        lp, "summon minecraft:fireball 3.5 65.0 4.5 {ExplosionPower:1b,acceleration_power:0.0d,Motion:[0.0d,0.0d,0.0d]}",
                        seed,
                    )),
                );
                tracked.insert(
                    "wind".into(),
                    ReviewTracked::Proj(summon_proj_seeded(
                        game,
                        lp,
                        &format!(
                            "summon minecraft:wind_charge 1.5 65.0 4.5 {{acceleration_power:0.0d,Motion:[1.0d,0.0d,0.0d],Owner:{owner},LeftOwner:1b}}"
                        ),
                        seed,
                    )),
                );
            }
            "r05_arrow_pops_shulker_bullet" => {
                tracked.insert(
                    "bullet".into(),
                    ReviewTracked::Proj(summon_proj_seeded(
                        game,
                        lp, "summon minecraft:shulker_bullet 3.5 65.0 4.5 {Motion:[0.0d,0.0d,0.0d]}",
                        seed,
                    )),
                );
                tracked.insert(
                    "arrow".into(),
                    ReviewTracked::Proj(summon_proj_seeded(
                        game,
                        lp, "summon minecraft:arrow 1.5 65.0 4.5 {Motion:[1.0d,0.0d,0.0d],damage:2.0d}",
                        seed,
                    )),
                );
            }
            "r05_wind_charge_skips_wind_charge" => {
                tracked.insert(
                    "wind1".into(),
                    ReviewTracked::Proj(summon_proj_seeded(
                        game,
                        lp, "summon minecraft:wind_charge 1.5 65.0 4.5 {acceleration_power:0.0d,Motion:[1.0d,0.0d,0.0d]}",
                        seed,
                    )),
                );
                tracked.insert(
                    "wind2".into(),
                    ReviewTracked::Proj(summon_proj_seeded(
                        game,
                        lp, "summon minecraft:wind_charge 4.5 65.0 4.5 {acceleration_power:0.0d,Motion:[-1.0d,0.0d,0.0d]}",
                        seed,
                    )),
                );
            }
            "r06_arrow_skips_boat_copassenger" => {
                assert!(game.run_command(lp, "summon minecraft:oak_boat 2.5 64.0 4.5 {}"));
                let boat_id = newest_id(lp, &lp.common.lv.bodies.boats);
                let copass_id = summon_mob_seeded(
                    game,
                    lp, "summon minecraft:pig 2.5 64.0 4.5 {NoAI:1b,Silent:1b,Health:10.0f}",
                    seed,
                );
                assert!(game.start_riding_target(lp, Target::Player, Target::Boat(boat_id), true));
                assert!(game.start_riding_target(
                    lp, Target::Mob(copass_id),
                    Target::Boat(boat_id),
                    true
                ));
                let outside_id = summon_mob_seeded(
                    game,
                    lp, "summon minecraft:pig 6.5 64.0 4.5 {NoAI:1b,Silent:1b,Health:10.0f}",
                    seed,
                );
                game.tick_server(lp, false).unwrap();
                tracked.insert("boat".into(), ReviewTracked::Boat(boat_id));
                tracked.insert("copassenger".into(), ReviewTracked::Mob(copass_id));
                tracked.insert("outside_pig".into(), ReviewTracked::Mob(outside_id));
                tracked.insert(
                    "arrow".into(),
                    ReviewTracked::Proj(summon_proj_seeded(
                        game,
                        lp,
                        &format!(
                            "summon minecraft:arrow 2.5 64.8 4.5 {{Motion:[2.0d,0.0d,0.0d],damage:2.0d,Owner:{owner},LeftOwner:0b}}"
                        ),
                        seed,
                    )),
                );
            }
            "r07_firework_margin_tick8" => {
                assert!(game.run_command(
                    lp, "summon minecraft:armor_stand 5.7 64.0 5.050000005 {NoGravity:1b}"
                ));
                tracked.insert(
                    "stand".into(),
                    ReviewTracked::Stand(newest_id(lp, &lp.common.lv.bodies.armor_stands)),
                );
                tracked.insert(
                    "rocket".into(),
                    ReviewTracked::Rocket(summon_rocket_seeded(
                        game,
                        lp,
                        &format!(
                            "summon minecraft:firework_rocket 1.5 64.5 4.5 {{LifeTime:20,ShotAtAngle:1b,Motion:[0.5d,0.0d,0.0d],FireworksItem:{STAR_FIREWORK_ITEM}}}"
                        ),
                        seed,
                    )),
                );
            }
            "r07_trident_wall_endpoint" => {
                assert!(game.run_command(lp, "setblock 4 64 4 minecraft:stone"));
                assert!(
                    game.run_command(lp, "summon minecraft:armor_stand 4.25 64.0 4.75 {NoGravity:1b}")
                );
                tracked.insert(
                    "stand".into(),
                    ReviewTracked::Stand(newest_id(lp, &lp.common.lv.bodies.armor_stands)),
                );
                tracked.insert(
                    "trident".into(),
                    ReviewTracked::Trident(summon_trident_seeded(
                        game,
                        lp, "summon minecraft:trident 3.5 64.5 4.5 {Motion:[1.0d,0.0d,0.0d]}",
                        seed,
                    )),
                );
            }
            "r09_pierce0_falling_block_then_zombie" => {
                assert!(game.run_command(
                    lp, r#"summon minecraft:falling_block 2.5 65.0 4.5 {BlockState:"minecraft:sand",Time:1,Motion:[0.0d,0.0d,0.0d]}"#
                ));
                tracked.insert(
                    "falling".into(),
                    ReviewTracked::Falling(newest_id(lp, &lp.common.lv.bodies.falling)),
                );
                tracked.insert(
                    "zombie".into(),
                    ReviewTracked::Mob(summon_mob_seeded(
                        game,
                        lp, "summon minecraft:zombie 3.8 64.0 4.5 {NoAI:1b,Silent:1b,Health:20.0f}",
                        seed,
                    )),
                );
                tracked.insert(
                    "arrow".into(),
                    ReviewTracked::Proj(summon_proj_seeded(
                        game,
                        lp, "summon minecraft:arrow 1.5 65.3 4.5 {Motion:[3.0d,0.0d,0.0d],damage:2.0d,PierceLevel:0b}",
                        seed,
                    )),
                );
            }
            "r10_pierce_pig_then_player" => {
                if let Some(p) = lp.common.pl.player.as_mut() {
                    p.position = Vec3::new(3.8, 64.0, 4.5);
                    p.velocity = Vec3::ZERO;
                }
                game.tick_server(lp, false).unwrap();
                tracked.insert(
                    "pig".into(),
                    ReviewTracked::Mob(summon_mob_seeded(
                        game,
                        lp, "summon minecraft:pig 2.5 64.0 4.5 {NoAI:1b,Silent:1b,Health:10.0f}",
                        seed,
                    )),
                );
                tracked.insert(
                    "arrow".into(),
                    ReviewTracked::Proj(summon_proj_seeded(
                        game,
                        lp, "summon minecraft:arrow 1.5 64.5 4.5 {Motion:[3.0d,0.0d,0.0d],damage:2.0d,PierceLevel:2b}",
                        seed,
                    )),
                );
            }
            "r11_pvp_false_arrow" | "r11_pvp_false_trident" | "r11_team_ff_false_trident" => {
                if case.case.starts_with("r11_pvp_false") {
                    assert!(game.run_command(lp, "gamerule pvp false"));
                } else {
                    assert!(game.run_command(lp, "team add blue"));
                    assert!(game.run_command(lp, "team modify blue friendlyFire false"));
                    assert!(game.run_command(lp, "team join blue @s"));
                }
                if let Some(p) = lp.common.pl.player.as_mut() {
                    p.position = Vec3::new(3.5, 64.0, 4.5);
                    p.velocity = Vec3::ZERO;
                }
                game.tick_server(lp, false).unwrap();
                tracked.insert(
                    "pig".into(),
                    ReviewTracked::Mob(summon_mob_seeded(
                        game,
                        lp, "summon minecraft:pig 6.8 64.0 4.5 {NoAI:1b,Silent:1b,Health:10.0f}",
                        seed,
                    )),
                );
                if case.case.ends_with("_arrow") {
                    tracked.insert(
                        "proj".into(),
                        ReviewTracked::Proj(summon_proj_seeded(
                            game,
                            lp,
                            &format!(
                                "summon minecraft:arrow 1.5 64.5 4.5 {{Motion:[1.5d,0.0d,0.0d],damage:2.0d,Owner:{owner},LeftOwner:1b}}"
                            ),
                            seed,
                        )),
                    );
                } else {
                    tracked.insert(
                        "proj".into(),
                        ReviewTracked::Trident(summon_trident_seeded(
                            game,
                            lp,
                            &format!(
                                "summon minecraft:trident 1.5 64.5 4.5 {{Motion:[1.5d,0.0d,0.0d],Owner:{owner},LeftOwner:1b}}"
                            ),
                            seed,
                        )),
                    );
                }
            }
            "r12_pierce1_crit_three_zombies" => {
                for (k, x) in [("mob0", "2.5"), ("mob1", "3.5"), ("mob2", "4.5")] {
                    tracked.insert(
                        k.into(),
                        ReviewTracked::Mob(summon_mob_seeded(
                            game,
                            lp,
                            &format!(
                                "summon minecraft:zombie {x} 64.0 4.5 {{NoAI:1b,Silent:1b,Health:20.0f}}"
                            ),
                            seed,
                        )),
                    );
                }
                tracked.insert(
                    "arrow".into(),
                    ReviewTracked::Proj(summon_proj_seeded(
                        game,
                        lp, "summon minecraft:arrow 1.5 64.5 4.5 {Motion:[4.0d,0.0d,0.0d],damage:2.0d,crit:1b,PierceLevel:1b}",
                        seed,
                    )),
                );
            }
            "r14_breeze_deflects_firework" => {
                tracked.insert(
                    "breeze".into(),
                    ReviewTracked::Mob(summon_mob_seeded(
                        game,
                        lp, "summon minecraft:breeze 3.5 64.0 4.5 {NoAI:1b,Silent:1b}",
                        seed,
                    )),
                );
                tracked.insert(
                    "rocket".into(),
                    ReviewTracked::Rocket(summon_rocket_seeded(
                        game,
                        lp,
                        &format!(
                            "summon minecraft:firework_rocket 1.5 64.5 4.5 {{LifeTime:20,ShotAtAngle:1b,Motion:[1.0d,0.0d,0.0d],FireworksItem:{STAR_FIREWORK_ITEM}}}"
                        ),
                        seed,
                    )),
                );
            }
            "r14_breeze_deflects_snowball" => {
                tracked.insert(
                    "breeze".into(),
                    ReviewTracked::Mob(summon_mob_seeded(
                        game,
                        lp, "summon minecraft:breeze 3.5 64.0 4.5 {NoAI:1b,Silent:1b}",
                        seed,
                    )),
                );
                tracked.insert(
                    "snowball".into(),
                    ReviewTracked::Proj(summon_proj_seeded(
                        game,
                        lp, "summon minecraft:snowball 1.5 65.0 4.5 {Motion:[1.0d,0.0d,0.0d]}",
                        seed,
                    )),
                );
            }
            "r14_breeze_arrow_no_repeat" => {
                tracked.insert(
                    "breeze".into(),
                    ReviewTracked::Mob(summon_mob_seeded(
                        game,
                        lp, "summon minecraft:breeze 3.5 64.0 4.5 {NoAI:1b,Silent:1b}",
                        seed,
                    )),
                );
                tracked.insert(
                    "arrow".into(),
                    ReviewTracked::Proj(summon_proj_seeded(
                        game,
                        lp, "summon minecraft:arrow 3.1 65.0 4.5 {Motion:[0.2d,0.0d,0.0d],NoGravity:1b}",
                        seed,
                    )),
                );
            }
            "r15_trident_singleton_box_entry" => {
                tracked.insert(
                    "chicken".into(),
                    ReviewTracked::Mob(summon_mob_seeded(
                        game,
                        lp, "summon minecraft:chicken 3.6 64.5 4.5 {NoAI:1b,Silent:1b,NoGravity:1b,Health:4.0f}",
                        seed,
                    )),
                );
                assert!(game.run_command(lp, "summon minecraft:end_crystal 4.2 64.0 4.5 {}"));
                tracked.insert(
                    "crystal".into(),
                    ReviewTracked::Crystal(newest_id(lp, &lp.common.lv.bodies.crystals)),
                );
                tracked.insert(
                    "trident".into(),
                    ReviewTracked::Trident(summon_trident_seeded(
                        game,
                        lp, "summon minecraft:trident 1.5 65.0 4.5 {Motion:[3.0d,0.0d,0.0d]}",
                        seed,
                    )),
                );
            }
            "r16_trident_channeling_stand" => {
                let _ = game.run_command(lp, "weather thunder 1000");
                lp.common.lv.world.weather.rain_level = (1.0, 1.0);
                lp.common.lv.world.weather.thunder_level = (1.0, 1.0);
                game.tick_server(lp, false).unwrap();
                assert!(game.run_command(lp, "summon minecraft:armor_stand 3.5 64.0 4.5 {}"));
                tracked.insert(
                    "stand".into(),
                    ReviewTracked::Stand(newest_id(lp, &lp.common.lv.bodies.armor_stands)),
                );
                tracked.insert(
                    "trident".into(),
                    ReviewTracked::Trident(summon_trident_seeded(
                        game,
                        lp,
                        &format!(
                            r#"summon minecraft:trident 1.5 64.5 4.5 {{Motion:[1.0d,0.0d,0.0d],Owner:{owner},LeftOwner:1b,item:{{id:"minecraft:trident",count:1,components:{{"minecraft:enchantments":{{"minecraft:channeling":1}}}}}}}}"#
                        ),
                        seed,
                    )),
                );
            }
            "r17_invuln_enderman_in_boat_flame_arrow" => {
                assert!(game.run_command(
                    lp, r#"summon minecraft:oak_boat 3.5 64.0 4.5 {Passengers:[{id:"minecraft:enderman",NoAI:1b,Silent:1b,Invulnerable:1b}]}"#
                ));
                let em_id = newest_id(lp, &lp.common.lv.bodies.mobs);
                let em_key = entity_key(lp, em_id).unwrap();
                lp.common.lv.bodies.mobs.get_mut(em_key).unwrap().random.set_seed(seed);
                tracked.insert("enderman".into(), ReviewTracked::Mob(em_id));
                tracked.insert(
                    "arrow".into(),
                    ReviewTracked::Proj(summon_proj_seeded(
                        game,
                        lp, "summon minecraft:arrow 1.5 65.0 4.5 {Motion:[1.0d,0.0d,0.0d],Fire:100s}",
                        seed,
                    )),
                );
            }
            "r18_arrow_knockback_subthreshold" | "r18_arrow_knockback_above_threshold" => {
                tracked.insert(
                    "pig".into(),
                    ReviewTracked::Mob(summon_mob_seeded(
                        game,
                        lp, "summon minecraft:pig 3.5 64.0 4.5 {NoAI:1b,Silent:1b,Health:20.0f}",
                        seed,
                    )),
                );
                let vx = if case.case == "r18_arrow_knockback_subthreshold" {
                    "5.0e-6d"
                } else {
                    "2.0e-5d"
                };
                tracked.insert(
                    "arrow".into(),
                    ReviewTracked::Proj(summon_proj_seeded(
                        game,
                        lp,
                        &format!(
                            r#"summon minecraft:arrow 3.5 65.5 4.5 {{Motion:[{vx},-1.0d,0.0d],damage:1.0d,weapon:{{id:"minecraft:bow",count:1,components:{{"minecraft:enchantments":{{"minecraft:punch":1}}}}}}}}"#
                        ),
                        seed,
                    )),
                );
            }
            "r19_unowned_llama_spit_crystal" => {
                assert!(game.run_command(lp, "summon minecraft:end_crystal 4.25 64.0 4.5 {}"));
                tracked.insert(
                    "crystal".into(),
                    ReviewTracked::Crystal(newest_id(lp, &lp.common.lv.bodies.crystals)),
                );
                tracked.insert(
                    "spit".into(),
                    ReviewTracked::Proj(summon_proj_seeded(
                        game,
                        lp, "summon minecraft:llama_spit 1.5 65.0 4.5 {Motion:[1.0d,0.0d,0.0d]}",
                        seed,
                    )),
                );
            }
            "r19_owned_llama_spit_crystal" => {
                let llama_id = summon_mob_seeded(
                    game,
                    lp, "summon minecraft:llama 0.5 64.0 20.5 {NoAI:1b,NoGravity:1b,Silent:1b}",
                    seed,
                );
                let lu = game.mob_uuid(lp, llama_id);
                let llama_uuid = format!("[I;{},{},{},{}]", lu[0], lu[1], lu[2], lu[3]);
                assert!(game.run_command(lp, "summon minecraft:end_crystal 4.25 64.0 4.5 {}"));
                tracked.insert(
                    "crystal".into(),
                    ReviewTracked::Crystal(newest_id(lp, &lp.common.lv.bodies.crystals)),
                );
                tracked.insert(
                    "spit".into(),
                    ReviewTracked::Proj(summon_proj_seeded(
                        game,
                        lp,
                        &format!(
                            "summon minecraft:llama_spit 1.5 65.0 4.5 {{Motion:[1.0d,0.0d,0.0d],Owner:{llama_uuid},LeftOwner:1b}}"
                        ),
                        seed,
                    )),
                );
            }
            "r19_shulker_bullet_crystal" => {
                assert!(game.run_command(lp, "summon minecraft:end_crystal 4.25 64.0 4.5 {}"));
                tracked.insert(
                    "crystal".into(),
                    ReviewTracked::Crystal(newest_id(lp, &lp.common.lv.bodies.crystals)),
                );
                tracked.insert(
                    "bullet".into(),
                    ReviewTracked::Proj(summon_proj_seeded(
                        game,
                        lp, "summon minecraft:shulker_bullet 1.5 65.0 4.5 {Motion:[1.0d,0.0d,0.0d]}",
                        seed,
                    )),
                );
            }
            "r20_thorns_armor_stand_arrow" => {
                assert!(game.run_command(
                    lp, r#"summon minecraft:armor_stand 3.5 64.0 4.5 {equipment:{chest:{id:"minecraft:iron_chestplate",count:1,components:{"minecraft:enchantments":{"minecraft:thorns":3}}}}}"#
                ));
                tracked.insert(
                    "stand".into(),
                    ReviewTracked::Stand(newest_id(lp, &lp.common.lv.bodies.armor_stands)),
                );
                tracked.insert(
                    "arrow".into(),
                    ReviewTracked::Proj(summon_proj_seeded(
                        game,
                        lp,
                        &format!(
                            "summon minecraft:arrow 1.5 64.5 4.5 {{Motion:[1.0d,0.0d,0.0d],damage:2.0d,Owner:{owner},LeftOwner:1b}}"
                        ),
                        seed,
                    )),
                );
            }
            "r20_large_fireball_thorns_stand" => {
                assert!(game.run_command(
                    lp, r#"summon minecraft:armor_stand 3.5 64.0 4.5 {Invulnerable:1b,equipment:{head:{id:"minecraft:iron_helmet",count:1,components:{"minecraft:enchantments":{"minecraft:thorns":3}}},chest:{id:"minecraft:iron_chestplate",count:1,components:{"minecraft:enchantments":{"minecraft:thorns":3}}},legs:{id:"minecraft:iron_leggings",count:1,components:{"minecraft:enchantments":{"minecraft:thorns":3}}},feet:{id:"minecraft:iron_boots",count:1,components:{"minecraft:enchantments":{"minecraft:thorns":3}}}}}"#
                ));
                tracked.insert(
                    "stand".into(),
                    ReviewTracked::Stand(newest_id(lp, &lp.common.lv.bodies.armor_stands)),
                );
                tracked.insert(
                    "fireball".into(),
                    ReviewTracked::Proj(summon_proj_seeded(
                        game,
                        lp,
                        &format!(
                            "summon minecraft:fireball 1.5 64.5 4.5 {{ExplosionPower:1b,acceleration_power:0.0d,Motion:[1.0d,0.0d,0.0d],Owner:{owner},LeftOwner:1b}}"
                        ),
                        seed,
                    )),
                );
            }
            "r21_frozen_stand_flame_arrow" => {
                assert!(game.run_command(
                    lp, "summon minecraft:armor_stand 3.5 64.0 4.5 {Invulnerable:1b,TicksFrozen:140}"
                ));
                tracked.insert(
                    "stand".into(),
                    ReviewTracked::Stand(newest_id(lp, &lp.common.lv.bodies.armor_stands)),
                );
                tracked.insert(
                    "arrow".into(),
                    ReviewTracked::Proj(summon_proj_seeded(
                        game,
                        lp, "summon minecraft:arrow 1.5 64.5 4.5 {Motion:[1.0d,0.0d,0.0d],Fire:100s}",
                        seed,
                    )),
                );
            }
            "r21_stand_in_fire_neg2" => {
                assert!(game.run_command(lp, "setblock 3 64 4 minecraft:fire"));
                assert!(game.run_command(lp, "summon minecraft:armor_stand 3.5 64.0 4.5 {Fire:-2s}"));
                tracked.insert(
                    "stand".into(),
                    ReviewTracked::Stand(newest_id(lp, &lp.common.lv.bodies.armor_stands)),
                );
            }
            "r23_replacement_knot_drops_old_lead" => {
                assert!(game.run_command(lp, "setblock 3 64 4 minecraft:oak_fence"));
                let pig_a = summon_mob_seeded(
                    game,
                    lp, "summon minecraft:pig 3.5 64.0 6.5 {NoAI:1b,Silent:1b,leash:[I;3,64,4]}",
                    seed,
                );
                game.tick_server(lp, false).unwrap();
                let arrow = summon_proj_seeded(
                    game,
                    lp, "summon minecraft:arrow 1.5 64.6 4.5 {Motion:[2.0d,0.0d,0.0d]}",
                    seed,
                );
                game.tick_server(lp, false).unwrap();
                let pig_b = summon_mob_seeded(
                    game,
                    lp, "summon minecraft:pig 3.5 64.0 2.5 {NoAI:1b,Silent:1b,leash:[I;3,64,4]}",
                    seed,
                );
                tracked.insert("pig_a".into(), ReviewTracked::Mob(pig_a));
                tracked.insert("pig_b".into(), ReviewTracked::Mob(pig_b));
                tracked.insert("arrow".into(), ReviewTracked::Proj(arrow));
            }
            "r25_rocket_first_tick_boat_sound" => {
                assert!(game.run_command(lp, "summon minecraft:oak_boat 3.5 64.0 4.5 {}"));
                tracked.insert(
                    "boat".into(),
                    ReviewTracked::Boat(newest_id(lp, &lp.common.lv.bodies.boats)),
                );
                tracked.insert(
                    "rocket".into(),
                    ReviewTracked::Rocket(summon_rocket_seeded(
                        game,
                        lp,
                        &format!(
                            "summon minecraft:firework_rocket 2.5 64.3 4.5 {{LifeTime:20,ShotAtAngle:1b,Motion:[1.0d,0.0d,0.0d],FireworksItem:{STAR_FIREWORK_ITEM}}}"
                        ),
                        seed,
                    )),
                );
            }
            "r25_rocket_hits_target_block" => {
                assert!(game.run_command(lp, "setblock 4 64 4 minecraft:target"));
                tracked.insert(
                    "rocket".into(),
                    ReviewTracked::Rocket(summon_rocket_seeded(
                        game,
                        lp,
                        &format!(
                            "summon minecraft:firework_rocket 2.5 64.5 4.5 {{LifeTime:20,ShotAtAngle:1b,Motion:[2.0d,0.0d,0.0d],FireworksItem:{PLAIN_FIREWORK_ITEM}}}"
                        ),
                        seed,
                    )),
                );
            }
            "r26_rocket_blast_stand_and_mob" | "r26_rocket_blast_mob_then_stand" => {
                if case.case == "r26_rocket_blast_stand_and_mob" {
                    assert!(game.run_command(lp, "summon minecraft:armor_stand 5.5 64.0 4.5 {}"));
                    tracked.insert(
                        "stand".into(),
                        ReviewTracked::Stand(newest_id(lp, &lp.common.lv.bodies.armor_stands)),
                    );
                    tracked.insert(
                        "pig".into(),
                        ReviewTracked::Mob(summon_mob_seeded(
                            game,
                            lp, "summon minecraft:pig 5.5 64.0 5.5 {NoAI:1b,Silent:1b,Health:20.0f}",
                            seed,
                        )),
                    );
                } else {
                    tracked.insert(
                        "pig".into(),
                        ReviewTracked::Mob(summon_mob_seeded(
                            game,
                            lp, "summon minecraft:pig 5.5 64.0 5.5 {NoAI:1b,Silent:1b,Health:20.0f}",
                            seed,
                        )),
                    );
                    assert!(game.run_command(lp, "summon minecraft:armor_stand 5.5 64.0 4.5 {}"));
                    tracked.insert(
                        "stand".into(),
                        ReviewTracked::Stand(newest_id(lp, &lp.common.lv.bodies.armor_stands)),
                    );
                }
                tracked.insert(
                    "rocket".into(),
                    ReviewTracked::Rocket(summon_rocket_seeded(
                        game,
                        lp,
                        &format!(
                            "summon minecraft:firework_rocket 3.5 64.5 4.5 {{LifeTime:1,ShotAtAngle:1b,Motion:[0.0d,0.0d,0.0d],FireworksItem:{STAR_FIREWORK_ITEM}}}"
                        ),
                        seed,
                    )),
                );
            }
            name if name.starts_with("r27_") => {
                let rest = name.strip_prefix("r27_").unwrap();
                let (block_kind, proj_kind) = rest.split_once('_').unwrap();
                let block_id = if block_kind == "wool" {
                    "minecraft:white_wool"
                } else {
                    "minecraft:stone"
                };
                assert!(game.run_command(lp, &format!("setblock 4 64 4 {block_id}")));
                assert!(game.run_command(lp, "setblock 4 64 6 minecraft:sculk_sensor"));
                game.tick_server(lp, false).unwrap();
                match proj_kind {
                    "arrow" => {
                        tracked.insert(
                            "proj".into(),
                            ReviewTracked::Proj(summon_proj_seeded(
                                game,
                                lp, "summon minecraft:arrow 2.5 64.75 4.5 {Motion:[2.0d,0.0d,0.0d],HasBeenShot:1b}",
                                seed,
                            )),
                        );
                    }
                    "trident" => {
                        tracked.insert(
                            "proj".into(),
                            ReviewTracked::Trident(summon_trident_seeded(
                                game,
                                lp, "summon minecraft:trident 2.5 64.75 4.5 {Motion:[2.0d,0.0d,0.0d],HasBeenShot:1b}",
                                seed,
                            )),
                        );
                    }
                    "snowball" => {
                        tracked.insert(
                            "proj".into(),
                            ReviewTracked::Proj(summon_proj_seeded(
                                game,
                                lp, "summon minecraft:snowball 2.5 64.75 4.5 {Motion:[2.0d,0.0d,0.0d],HasBeenShot:1b}",
                                seed,
                            )),
                        );
                    }
                    "wind_charge" => {
                        tracked.insert(
                            "proj".into(),
                            ReviewTracked::Proj(summon_proj_seeded(
                                game,
                                lp, "summon minecraft:wind_charge 2.5 64.75 4.5 {acceleration_power:0.0d,Motion:[2.0d,0.0d,0.0d],HasBeenShot:1b}",
                                seed,
                            )),
                        );
                    }
                    "small_fireball" => {
                        tracked.insert(
                            "proj".into(),
                            ReviewTracked::Proj(summon_proj_seeded(
                                game,
                                lp, "summon minecraft:small_fireball 2.5 64.75 4.5 {acceleration_power:0.0d,Motion:[2.0d,0.0d,0.0d],HasBeenShot:1b}",
                                seed,
                            )),
                        );
                    }
                    "wither_skull" => {
                        tracked.insert(
                            "proj".into(),
                            ReviewTracked::Proj(summon_proj_seeded(
                                game,
                                lp, "summon minecraft:wither_skull 2.5 64.75 4.5 {acceleration_power:0.0d,Motion:[2.0d,0.0d,0.0d],HasBeenShot:1b}",
                                seed,
                            )),
                        );
                    }
                    "splash_potion" => {
                        tracked.insert(
                            "proj".into(),
                            ReviewTracked::Proj(summon_proj_seeded(
                                game,
                                lp, r#"summon minecraft:splash_potion 2.5 64.75 4.5 {Motion:[2.0d,0.0d,0.0d],HasBeenShot:1b,Item:{id:"minecraft:splash_potion",count:1,components:{"minecraft:potion_contents":{potion:"minecraft:water"}}}}"#,
                                seed,
                            )),
                        );
                    }
                    "firework_rocket" => {
                        tracked.insert(
                            "proj".into(),
                            ReviewTracked::Rocket(summon_rocket_seeded(
                                game,
                                lp,
                                &format!(
                                    "summon minecraft:firework_rocket 2.5 64.75 4.5 {{LifeTime:20,ShotAtAngle:1b,Motion:[2.0d,0.0d,0.0d],HasBeenShot:1b,FireworksItem:{PLAIN_FIREWORK_ITEM}}}"
                                ),
                                seed,
                            )),
                        );
                    }
                    other => panic!("unexpected r27 projectile {other}"),
                }
            }
            other => panic!("unexpected review_round1 case {other}"),
        }

        for exp in &case.ticks {
            let (events, sounds) = step_recording(game, lp);
            let pl_hp = lp.common.pl.player.as_ref().unwrap().health.health();
            if case.case == "r20_large_fireball_thorns_stand" {
                if (exp.player_health < 20.0) != (pl_hp < 20.0) {
                    failures.push(format!(
                        "{label} t={}: thorns player_health expected <20={} got {pl_hp}",
                        exp.tick,
                        exp.player_health < 20.0
                    ));
                    break;
                }
            } else if pl_hp.to_bits() != exp.player_health.to_bits() {
                failures.push(format!(
                    "{label} t={}: player_health expected {} got {pl_hp}",
                    exp.tick, exp.player_health
                ));
                break;
            }
            if lp.common.lv.bodies.bolts.iter().len() != exp.lightning_count {
                failures.push(format!(
                    "{label} t={}: lightning_count expected {} got {}",
                    exp.tick,
                    exp.lightning_count,
                    lp.common.lv.bodies.bolts.iter().len()
                ));
                break;
            }
            if (exp.xp_orb_count > 0) != (lp.common.lv.bodies.orbs.iter().len() != 0) {
                failures.push(format!(
                    "{label} t={}: xp_orb presence expected {} got {}",
                    exp.tick,
                    exp.xp_orb_count,
                    lp.common.lv.bodies.orbs.iter().len()
                ));
                break;
            }
            let target_power = game
                .pack
                .assets
                .registry
                .state(lp.common.lv.world.block(4, 64, 4))
                .and_then(|s| s.properties.get("power"))
                .and_then(|v| v.parse::<i32>().ok())
                .unwrap_or(-1);
            if target_power != exp.target_power {
                failures.push(format!(
                    "{label} t={}: target_power expected {} got {target_power}",
                    exp.tick, exp.target_power
                ));
                break;
            }
            let sculk_phase = game
                .pack
                .assets
                .registry
                .state(lp.common.lv.world.block(4, 64, 6))
                .and_then(|s| s.properties.get("sculk_sensor_phase"))
                .cloned();
            if sculk_phase != exp.sculk_phase {
                failures.push(format!(
                    "{label} t={}: sculk_phase expected {:?} got {sculk_phase:?}",
                    exp.tick, exp.sculk_phase
                ));
                break;
            }
            let mut entity_ok = true;
            for (k, exp_e) in &exp.entities {
                let tr = *tracked
                    .get(k)
                    .unwrap_or_else(|| panic!("{label}: missing {k}"));
                if !check_review_entity(&*game, lp, &label, exp.tick, k, tr, exp_e, &mut failures) {
                    entity_ok = false;
                    break;
                }
            }
            if !entity_ok {
                break;
            }
            if let Err(msg) = land_positions_match(&events, &exp.game_events) {
                failures.push(format!("{label} t={}: {msg}", exp.tick));
                break;
            }
            if case.case == "r19_shulker_bullet_crystal" {
                let exp_has_destroy = exp
                    .game_events
                    .iter()
                    .rposition(|e| e.id == "minecraft:entity_damage")
                    .zip(
                        exp.game_events
                            .iter()
                            .position(|e| e.id == "minecraft:projectile_land"),
                    )
                    .is_some_and(|(d, l)| d > l);
                let got_has_destroy = events
                    .iter()
                    .rposition(|&(id, _, _)| id == "minecraft:entity_damage")
                    .zip(
                        events
                            .iter()
                            .position(|&(id, _, _)| id == "minecraft:projectile_land"),
                    )
                    .is_some_and(|(d, l)| d > l);
                if got_has_destroy != exp_has_destroy {
                    failures.push(format!(
                        "{label} t={}: shulker_bullet destroy entity_damage expected {exp_has_destroy} got {got_has_destroy}",
                        exp.tick
                    ));
                    break;
                }
            }
            if case.case.starts_with("r26_") {
                let exp_order: Vec<&str> = exp
                    .game_events
                    .iter()
                    .map(|e| e.id.as_str())
                    .filter(|&id| id == "minecraft:entity_die" || id == "minecraft:entity_damage")
                    .collect();
                let got_order: Vec<&str> = events
                    .iter()
                    .map(|&(id, _, _)| id)
                    .filter(|&id| id == "minecraft:entity_die" || id == "minecraft:entity_damage")
                    .collect();
                if got_order != exp_order {
                    failures.push(format!(
                        "{label} t={}: blast damage order expected {exp_order:?} got {got_order:?}",
                        exp.tick
                    ));
                    break;
                }
            }
            let mut got_drops: Vec<String> = lp.common.lv.bodies.items
                .iter()
                .map(|(_, d)| d.stack.item.to_string())
                .filter(|item| item != "minecraft:cobblestone")
                .collect();
            got_drops.sort();
            let mut exp_drops: Vec<String> = exp
                .drops
                .iter()
                .filter(|item| item.as_str() != "minecraft:cobblestone")
                .cloned()
                .collect();
            exp_drops.sort();
            if got_drops != exp_drops {
                failures.push(format!(
                    "{label} t={}: drops expected {exp_drops:?} got {got_drops:?}",
                    exp.tick
                ));
                break;
            }
            let mut snd_err = false;
            for snd in [
                "minecraft:entity.arrow.hit",
                "minecraft:item.trident.hit",
                "minecraft:entity.breeze.deflect",
                "minecraft:entity.firework_rocket.launch",
                "minecraft:entity.armor_stand.break",
                "minecraft:enchant.thorns.hit",
            ] {
                let exp_n = exp.sounds.iter().filter(|s| s.as_str() == snd).count();
                let got_n = sounds.get(snd).copied().unwrap_or(0);
                if got_n != exp_n {
                    failures.push(format!(
                        "{label} t={}: {snd} count expected {exp_n} got {got_n}",
                        exp.tick
                    ));
                    snd_err = true;
                    break;
                }
            }
            if snd_err {
                break;
            }
        }
    }

    // Finding #15: also verify an unowned thrown trident selects crystal box entry over chicken center.
    let r15 = witness
        .review_round1
        .iter()
        .find(|c| c.case == "r15_trident_singleton_box_entry")
        .unwrap();
    clear_arena(game, lp, 10);
    lp.common.lv.world.random.get_mut().set_seed(witness.level_seed);
    let _chicken = summon_mob_seeded(
        game,
        lp, "summon minecraft:chicken 3.6 64.5 4.5 {NoAI:1b,Silent:1b,NoGravity:1b,Health:4.0f}",
        witness.proj_seed,
    );
    assert!(game.run_command(lp, "summon minecraft:end_crystal 4.2 64.0 4.5 {}"));
    let crystal_id = newest_id(lp, &lp.common.lv.bodies.crystals);
    let mob_tr_id = summon_trident_seeded(
        game,
        lp,
        "summon minecraft:trident 1.5 65.0 4.5 {Motion:[3.0d,0.0d,0.0d]}",
        witness.proj_seed,
    );
    for exp in &r15.ticks {
        let (events, _) = step_recording(game, lp);
        if let Err(msg) = land_positions_match(&events, &exp.game_events) {
            failures.push(format!("review r15_mob_trident t={}: {msg}", exp.tick));
            break;
        }
        if !check_review_entity(
            &*game,
            lp, "review r15_mob_trident",
            exp.tick,
            "crystal",
            ReviewTracked::Crystal(crystal_id),
            &exp.entities["crystal"],
            &mut failures,
        ) || !check_review_entity(
            &*game,
            lp, "review r15_mob_trident",
            exp.tick,
            "trident",
            ReviewTracked::Trident(mob_tr_id),
            &exp.entities["trident"],
            &mut failures,
        ) {
            break;
        }
    }

    assert!(
        failures.is_empty(),
        "review round-1 witness failures:\n{}",
        failures.join("\n")
    );});
}

use sunrise_gameplay_common::game::chat_common::ChatCommonGameExt1 as _;
