use crate::game::ServerGame;
use crate::game::native_entity_refs::tests::with_game_role;
use crate::game::server_side::ServerTurn;
use std::path::Path;
use sunrise_core::position::BlockPos;
use sunrise_core::prepared_test_support::{SERVER_INPUTS, WORLDGEN_INPUTS};
use sunrise_gameplay_common::execution_role::ExecutionRole;
use sunrise_java_properties::Properties;
use sunrise_server_files::properties::{ServerProperties, SystemEntropy};
use sunrise_sim::save::Level;

const IMPROVEMENTS: &str = "minecart_improvements";
const OTHER_FEATURE_PACKS: [&str; 2] = ["redstone_experiments", "trade_rebalance"];

/// Opens and saves the world at `dir` as a dedicated start with these properties does.
fn start(dir: &Path, properties: &[(&str, &str)], check: impl FnOnce(&ServerGame<'_>)) {
    start_with(dir, properties, false, |game, _| check(game));
}

fn start_with(
    dir: &Path,
    properties: &[(&str, &str)],
    safe_mode: bool,
    check: impl FnOnce(&mut ServerGame<'_>, &mut ServerTurn),
) {
    let mut file = Properties::default();
    file.put("level-seed", "1".into());
    for (key, value) in properties {
        file.put(key, (*value).into());
    }
    let props = ServerProperties::new(file, &mut SystemEntropy::default()).unwrap();
    let root = crate::prepared_test_root::prepared_root(&[SERVER_INPUTS, WORLDGEN_INPUTS]);
    with_game_role(root, ExecutionRole::DedicatedServer, |game| {
        game.with_turn(|game, lp| {
            let new_world = game.prepare_world_metadata(lp, dir, &props, true).unwrap();
            let request = game
                .world_request(dir, "world", &props, new_world, safe_mode)
                .unwrap();
            game.load_world(lp, request).unwrap();
            check(game, lp);
            game.save_game_with(lp, true).unwrap();
        });
    });
}

/// `level.dat`'s enabled packs, disabled packs and feature flags.
fn saved(dir: &Path) -> (Vec<String>, Vec<String>, Vec<String>) {
    let level = Level::read(dir).unwrap();
    let (enabled, disabled) = level.data_packs.clone().unwrap();
    (enabled, disabled, level.enabled_features.to_vec())
}

fn world_pack(dir: &Path, name: &str) {
    let pack = dir.join("datapacks").join(name);
    std::fs::create_dir_all(&pack).unwrap();
    std::fs::write(
        pack.join("pack.mcmeta"),
        r#"{"pack":{"description":"fixture","min_format":[121,0],"max_format":[121,0]}}"#,
    )
    .unwrap();
}

#[test]
#[ignore = "daily"]
fn initial_enabled_packs_turns_an_experiment_on_in_a_new_world() {
    let scratch = tempfile::tempdir().unwrap();
    let dir = scratch.path().join("world");
    std::fs::create_dir_all(&dir).unwrap();
    let packs = [("initial-enabled-packs", "vanilla,minecart_improvements")];
    start(&dir, &packs, |game| {
        assert_eq!(game.server.fns.0.enabled, ["vanilla", IMPROVEMENTS]);
        assert_eq!(
            game.common.level.enabled_features.to_vec(),
            ["minecraft:minecart_improvements", "minecraft:vanilla"]
        );
        assert!(game.common.ui.rules.get("max_minecart_speed").is_some());
    });
    let (enabled, disabled, features) = saved(&dir);
    assert_eq!(enabled, ["vanilla", IMPROVEMENTS]);
    assert_eq!(disabled, OTHER_FEATURE_PACKS);
    assert_eq!(
        features,
        ["minecraft:minecart_improvements", "minecraft:vanilla"]
    );
    start(&dir, &[], |game| {
        assert_eq!(game.server.fns.0.enabled, ["vanilla", IMPROVEMENTS]);
    });
}

#[test]
#[ignore = "daily"]
fn initial_disabled_packs_leaves_a_world_pack_off_in_a_new_world() {
    let scratch = tempfile::tempdir().unwrap();
    let dir = scratch.path().join("world");
    world_pack(&dir, "kept");
    world_pack(&dir, "off");
    let packs = [("initial-disabled-packs", "file/off")];
    start(&dir, &packs, |game| {
        assert_eq!(game.server.fns.0.enabled, ["vanilla", "file/kept"]);
        assert!(!game.server.cmds.0.vanilla_disabled);
        assert!(game.common.ui.rules.get("max_minecart_speed").is_none());
    });
    let (enabled, disabled, features) = saved(&dir);
    assert_eq!(enabled, ["vanilla", "file/kept"]);
    assert_eq!(
        disabled,
        [
            "file/off",
            IMPROVEMENTS,
            "redstone_experiments",
            "trade_rebalance"
        ]
    );
    assert_eq!(features, ["minecraft:vanilla"]);
}

#[test]
#[ignore = "daily"]
fn an_existing_world_keeps_its_packs_whatever_the_properties_say() {
    let scratch = tempfile::tempdir().unwrap();
    let dir = scratch.path().join("world");
    world_pack(&dir, "kept");
    start(&dir, &[], |_| {});
    let before = saved(&dir);
    let changed = [
        ("initial-enabled-packs", "vanilla,minecart_improvements"),
        ("initial-disabled-packs", "file/kept"),
    ];
    start(&dir, &changed, |game| {
        assert_eq!(game.server.fns.0.enabled, ["vanilla", "file/kept"]);
        assert_eq!(
            game.common.level.enabled_features.to_vec(),
            ["minecraft:vanilla"]
        );
    });
    assert_eq!(saved(&dir), before);
}

/// What `/loot spawn` rolls from dirt's table in a new world started with `initial-enabled-packs`.
fn dirt_loot(packs: &str) -> (Vec<String>, Vec<String>) {
    let scratch = tempfile::tempdir().unwrap();
    let dir = scratch.path().join("world");
    world_pack(&dir, "custom");
    let tables = dir.join("datapacks/custom/data/minecraft/loot_table/blocks");
    std::fs::create_dir_all(&tables).unwrap();
    std::fs::write(
        tables.join("dirt.json"),
        r#"{"pools":[{"rolls":1,"entries":[{"type":"minecraft:item","name":"minecraft:diamond"}]}]}"#,
    )
    .unwrap();
    let file = [("initial-enabled-packs", packs)];
    let mut result = (Vec::new(), Vec::new());
    start_with(&dir, &file, false, |game, lp| {
        game.set_allow_commands(true);
        lp.common.lv.world.chunks.insert(
            (0, 0),
            std::sync::Arc::new(sunrise_level::chunk::Chunk::empty(0, 0)),
        );
        lp.common
            .lv
            .block_ticks
            .add_empty_chunk(BlockPos::new(0, 0, 0).chunk())
            .unwrap();
        assert!(game.run_command(lp, "loot spawn 8 200 8 loot minecraft:blocks/dirt"));
        result.0 = game.server.fns.0.enabled.clone();
        result.1 = lp
            .common
            .lv
            .bodies
            .items
            .iter()
            .map(|(_, drop)| drop.stack.item.to_string())
            .collect();
    });
    result
}

#[test]
#[ignore = "daily"]
fn a_pack_listed_before_vanilla_stays_below_it_at_runtime() {
    let (enabled, drops) = dirt_loot("vanilla,file/custom");
    assert_eq!(enabled, ["vanilla", "file/custom"]);
    assert_eq!(drops, ["minecraft:diamond"]);
    let (enabled, drops) = dirt_loot("file/custom,vanilla");
    assert_eq!(enabled, ["file/custom", "vanilla"]);
    assert_eq!(drops, ["minecraft:dirt"]);
}

#[test]
#[ignore = "daily"]
fn safe_mode_reads_neither_initial_list_for_a_new_world() {
    let scratch = tempfile::tempdir().unwrap();
    let dir = scratch.path().join("world");
    std::fs::create_dir_all(&dir).unwrap();
    let packs = [("initial-enabled-packs", "vanilla,minecart_improvements")];
    start_with(&dir, &packs, true, |game, _| {
        assert_eq!(game.server.fns.0.enabled, ["vanilla"]);
        assert_eq!(
            game.common.level.enabled_features.to_vec(),
            ["minecraft:vanilla"]
        );
        let settings = std::fs::read(dir.join("datapacks.json")).unwrap();
        assert_eq!(
            serde_json::from_slice::<serde_json::Value>(&settings).unwrap(),
            serde_json::json!({"enabled": ["vanilla"], "disabled": []})
        );
    });
    let (enabled, disabled, features) = saved(&dir);
    assert_eq!(enabled, ["vanilla"]);
    assert!(disabled.is_empty(), "{disabled:?}");
    assert_eq!(features, ["minecraft:vanilla"]);
    start(&dir, &packs, |game| {
        assert_eq!(game.server.fns.0.enabled, ["vanilla"]);
        assert!(game.common.ui.rules.get("max_minecart_speed").is_none());
    });
    let (enabled, _, features) = saved(&dir);
    assert_eq!(enabled, ["vanilla"]);
    assert_eq!(features, ["minecraft:vanilla"]);
}
