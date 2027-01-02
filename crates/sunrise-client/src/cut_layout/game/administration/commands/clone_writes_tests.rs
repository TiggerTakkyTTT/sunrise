//! `/clone` counts what it wrote and needs every column of both boxes loaded
//! (`CloneCommands.clone`: `Level.setBlock`'s result is the count, and
//! `Level.hasChunksAt` covers the whole box, not just its corners).
use crate::game::load_resources;
use crate::settings::Settings;
use std::sync::Arc;
use sunrise_core::position::ChunkPos;
use sunrise_gameplay_common::game::Dim;
use sunrise_gameplay_common::game::Options;
#[cfg(test)]
use sunrise_gameplay_common::game::execution_role;
use sunrise_gameplay_common::game::resource_load::Progress;
use sunrise_level::chunk::Chunk;

pub(crate) fn game<'a>(
    resources: &'a mut Option<std::sync::Arc<sunrise_gameplay_common::game::Resources>>,
) -> sunrise_gameplay::game::ServerGame<'a> {
    let root = crate::prepared_test_root::prepared_root(&[]);
    let settings = Settings::default();
    let loaded = load_resources(
        sunrise_assets::resource_source::ResourceRoot::directory(root.clone()),
        Vec::new(),
        None,
        &root,
        &settings,
        std::time::Instant::now(),
        false,
        sunrise_gameplay_common::game::execution_role::ExecutionRole::IntegratedServer,
        &Progress::new(),
        &mut |_, _| unreachable!(),
    )
    .unwrap();
    let mut options = Options::parse(std::iter::empty()).unwrap().unwrap();
    options.resources = root.clone();
    options.execution_role = execution_role::ExecutionRole::IntegratedServer;
    let res = &*resources.insert(loaded.resources);
    let mut game = sunrise_gameplay::game::ServerGame::new(
        res,
        loaded.pack,
        options,
        settings.sim_settings(),
        None,
        crate::game::profile_resolver,
    )
    .unwrap();
    game.build_registries();
    game.set_allow_commands(true);
    game
}

/// Gives the current level the empty chunk at `x, z`, as an opened world has it.
pub(crate) fn load_chunk(
    _game: &mut sunrise_gameplay::game::ServerGame<'_>,
    lp: &mut sunrise_gameplay::game::server_side::ServerTurn,
    x: i32,
    z: i32,
) {
    lp.common
        .lv
        .world
        .chunks
        .insert((x, z), Arc::new(Chunk::empty(x, z)));
    let _ = lp
        .common
        .lv
        .block_ticks
        .add_empty_chunk(ChunkPos::new(x, z));
}

/// Opens `dim`'s level through the same adapter the clone uses, gives it the
/// empty chunk at the origin, and returns to `back`.
pub(crate) fn load_chunk_in(
    game: &mut sunrise_gameplay::game::ServerGame<'_>,
    lp: &mut sunrise_gameplay::game::server_side::ServerTurn,
    dim: Dim,
    back: Dim,
) {
    let _ = (lp.common.lv.dim() != dim && !game.common.options.execution_role.is_client())
        .then_some(lp.common.lv.dim())
        .filter(|_| game.set_root_dim(lp, dim).is_ok());
    assert_eq!(lp.common.lv.dim(), dim, "the level is in place");
    load_chunk(game, lp, 0, 0);
    let _ = (lp.common.lv.dim() != back && !game.common.options.execution_role.is_client())
        .then_some(lp.common.lv.dim())
        .filter(|_| game.set_root_dim(lp, back).is_ok());
    assert_eq!(lp.common.lv.dim(), back, "back in the first level");
}

/// The block at `pos`, by name.
fn block_name(
    game: &sunrise_gameplay::game::ServerGame<'_>,
    lp: &sunrise_gameplay::game::server_side::ServerTurn,
    [x, y, z]: [i32; 3],
) -> std::sync::Arc<str> {
    let state = lp.common.lv.world.block(x, y, z);
    game.common.res.facts().get(state).name.clone()
}

/// How many block ticks wait at `pos`.
fn waiting(lp: &sunrise_gameplay::game::server_side::ServerTurn, [x, y, z]: [i32; 3]) -> usize {
    let at = sunrise_core::position::BlockPos::new(x, y, z);
    let ticks = &lp.common.lv.block_ticks.blocks;
    let queued = ticks.chunk(at.chunk()).unwrap().queued();
    queued.iter().filter(|tick| tick.pos == at).count()
}

#[allow(unused_imports)]
pub(crate) use sunrise_gameplay::game::server_side::commands_server::clone_writes_tests::run;

/// The value `/clone` returned, through `execute store result`.
pub(crate) fn cloned(
    game: &mut sunrise_gameplay::game::ServerGame<'_>,
    lp: &mut sunrise_gameplay::game::server_side::ServerTurn,
    command: &str,
) -> (bool, Option<String>, i32) {
    assert!(game.run_command(lp, "scoreboard players set r h236 -1"));
    let said = run(
        game,
        lp,
        &format!("execute store result score r h236 run {command}"),
    );
    let score = game
        .score
        .board
        .score("r", "h236")
        .map_or(i32::MIN, |s| s.value);
    (said.0, said.1, score)
}

/// The destination reaches one block above the build height, so that write
/// fails: vanilla reports the one block it did write, not the two it copied.
#[test]
#[ignore = "daily"]
fn a_clone_whose_destination_leaves_the_world_counts_only_the_writes_that_landed() {
    let mut resources = None;
    let mut game = game(&mut resources);
    game.with_turn(|game, lp| {
        load_chunk(game, lp, 0, 0);
        assert!(game.run_command(lp, "scoreboard objectives add h236 dummy"));
        assert!(game.run_command(lp, "setblock 0 300 0 stone"));
        assert!(game.run_command(lp, "setblock 0 301 0 stone"));
        assert_eq!(
            cloned(game, lp, "clone 0 300 0 0 301 0 0 319 0"),
            (true, Some("Successfully cloned 1 block(s)".to_owned()), 1),
            "the write at y=320 is outside the build height"
        );
        assert!(
            run(game, lp, "execute if block 0 319 0 stone").0,
            "the block that fits landed"
        );
    });
}

/// The nether's build height ends at y=255 although its chunks hold a taller
/// column: a destination at y=255 writes one block and the y=256 write is
/// refused, so vanilla counts one.
#[test]
#[ignore = "daily"]
fn a_clone_into_the_nether_counts_by_the_nether_build_height() {
    let world = tempfile::tempdir().unwrap();
    let mut resources = None;
    let mut game = game(&mut resources);
    game.server.session.install_fixture_root(world.path());
    game.with_turn(|game, lp| {
        let here = lp.common.lv.dim();
        load_chunk(game, lp, 0, 0);
        load_chunk_in(game, lp, Dim::Nether, here);
        assert!(game.run_command(lp, "scoreboard objectives add h236 dummy"));
        assert!(game.run_command(lp, "setblock 0 300 0 stone"));
        assert!(game.run_command(lp, "setblock 0 301 0 stone"));
        assert_eq!(
            cloned(
                game,
                lp,
                "clone 0 300 0 0 301 0 to minecraft:the_nether 0 255 0"
            ),
            (true, Some("Successfully cloned 1 block(s)".to_owned()), 1),
            "the nether's highest block is y=255"
        );
        assert_eq!(lp.common.lv.dim(), here, "the command's level is back");
        assert!(
            run(
                game,
                lp,
                "execute in minecraft:the_nether if block 0 255 0 stone"
            )
            .0,
            "the block that fits landed in the nether"
        );
        // A corner above the nether's build height is out of the world there:
        // `BlockPosArgument.getLoadedBlockPos` checks `Level.isInWorldBounds`.
        assert_eq!(
            run(
                game,
                lp,
                "clone 0 300 0 0 301 0 to minecraft:the_nether 0 300 0"
            ),
            (
                false,
                Some("That position is out of this world!".to_owned())
            ),
            "the nether's build height ends at y=255"
        );
        assert_eq!(lp.common.lv.dim(), here, "the command's level is back");
    });
}

/// The corners' columns are loaded, a column a box spans is not: vanilla
/// refuses the clone (`Level.hasChunksAt` walks every column of both boxes).
#[test]
#[ignore = "daily"]
fn a_clone_refuses_a_box_that_spans_an_unloaded_column() {
    let mut resources = None;
    let mut game = game(&mut resources);
    game.with_turn(|game, lp| {
        load_chunk(game, lp, 0, 0);
        load_chunk(game, lp, 2, 0);
        assert!(game.run_command(lp, "scoreboard objectives add h236 dummy"));
        for (command, what) in [
            ("clone 0 100 0 32 100 0 0 200 0", "the source box"),
            ("clone 0 100 0 1 100 0 15 200 0", "the destination box"),
        ] {
            assert_eq!(
                run(game, lp, command),
                (false, Some("That position is not loaded".to_owned())),
                "{what} spans column 1, which is not loaded"
            );
            assert!(
                run(game, lp, "execute if block 0 200 0 air").0,
                "{what}: nothing was cloned"
            );
        }
        // The same boxes with the column they span loaded clone every block.
        load_chunk(game, lp, 1, 0);
        assert!(game.run_command(lp, "fill 0 100 0 32 100 0 stone"));
        assert_eq!(
            cloned(game, lp, "clone 0 100 0 32 100 0 0 200 0"),
            (true, Some("Successfully cloned 33 block(s)".to_owned()), 33)
        );
        assert!(run(game, lp, "execute if block 32 200 0 stone").0);
        assert_eq!(
            cloned(game, lp, "clone 0 100 0 1 100 0 15 200 0"),
            (true, Some("Successfully cloned 2 block(s)".to_owned()), 2)
        );
        assert!(run(game, lp, "execute if block 16 200 0 stone").0);
    });
}

/// `/clone` copies a container's `lock` alongside its custom name across
/// normal, `masked`, `force`, and `move` modes, updating the stored block
/// entity coordinates, and cloning an unlocked chest clears an existing lock.
#[test]
#[ignore = "daily"]
fn a_clone_preserves_container_lock_and_custom_name_across_modes() {
    use sunrise_core::nbt::Tag;
    use sunrise_gameplay::game::native_entity_refs::tests::with_game;

    with_game(|srv| {
        srv.with_turn(|srv, lp| {
            srv.build_registries();
            srv.set_allow_commands(true);
            load_chunk(srv, lp, 0, 0);
            assert!(srv.run_command(
                lp,
                r#"setblock 0 200 0 chest{CustomName:"Larder",lock:{items:"minecraft:stick"}}"#
            ));
            let expected_lock = lp
                .common
                .lv
                .world
                .block_lock((0, 200, 0))
                .expect("source lock present")
                .clone();

            let check_locked = |srv: &mut sunrise_gameplay::game::ServerGame<'_>,
                                lp: &mut sunrise_gameplay::game::server_side::ServerTurn,
                                key: (i32, i32, i32),
                                label: &str| {
                assert_eq!(
                    lp.common.lv.world.block_names.get(&key),
                    Some(&Tag::String("Larder".into())),
                    "{label}: CustomName"
                );
                assert_eq!(
                    lp.common.lv.world.block_lock(key),
                    Some(&expected_lock),
                    "{label}: lock matches"
                );
                let source = lp
                    .common
                    .lv
                    .world
                    .block_entity_extras(key)
                    .source
                    .expect("source tag present");
                assert_eq!(source.get("x"), Some(&Tag::Int(key.0)), "{label}: source x");
                assert_eq!(source.get("y"), Some(&Tag::Int(key.1)), "{label}: source y");
                assert_eq!(source.get("z"), Some(&Tag::Int(key.2)), "{label}: source z");
                let (ok, msg) = run(
                    srv,
                    lp,
                    &format!("data get block {} {} {} lock", key.0, key.1, key.2),
                );
                assert!(ok, "{label}: data get lock failed: {msg:?}");
            };

            check_locked(srv, lp, (0, 200, 0), "source");

            // Normal replace clone
            assert!(srv.run_command(lp, "clone 0 200 0 0 200 0 0 202 0"));
            check_locked(srv, lp, (0, 202, 0), "replace");

            // Masked clone
            assert!(srv.run_command(lp, "clone 0 200 0 0 200 0 0 204 0 masked"));
            check_locked(srv, lp, (0, 204, 0), "masked");

            // Force clone
            assert!(srv.run_command(lp, "clone 0 200 0 0 200 0 0 206 0 replace force"));
            check_locked(srv, lp, (0, 206, 0), "force");

            // Move clone preserves lock at destination and clears source
            assert!(srv.run_command(lp, "clone 0 200 0 0 200 0 0 208 0 replace move"));
            check_locked(srv, lp, (0, 208, 0), "move");
            assert!(
                lp.common.lv.world.block_lock((0, 200, 0)).is_none(),
                "move cleared source lock"
            );

            // Cloning an unlocked chest over a locked chest clears the old lock
            assert!(srv.run_command(lp, "setblock 2 200 0 chest"));
            assert!(srv.run_command(lp, "clone 2 200 0 2 200 0 0 202 0"));
            assert!(
                lp.common.lv.world.block_lock((0, 202, 0)).is_none(),
                "unlocked chest overwrote old lock"
            );
            assert!(
                !run(srv, lp, "data get block 0 202 0 lock").0,
                "overwritten chest has no lock in data get"
            );
        });
    });
}

/// The solid blocks are in before a block that hangs on one, whichever way it hangs: the blocks
/// placed around it do not break it. Read off Java 26.3's own server.
#[test]
#[ignore = "daily"]
fn a_clone_places_what_a_block_hangs_on_first() {
    let mut resources = None;
    let mut game = game(&mut resources);
    game.with_turn(|game, lp| {
        load_chunk(game, lp, 0, 0);
        for (row, (block, mode)) in (0..).zip([
            ("vine[south=true]", ""),
            ("vine[south=true]", " replace move"),
            ("wall_torch[facing=north]", ""),
            ("ladder[facing=north]", " strict"),
        ]) {
            let y = 200 + 3 * row;
            for command in [
                format!("setblock 3 {y} 6 stone"),
                format!("setblock 4 {y} 5 stone"),
                format!("setblock 3 {y} 5 {block}"),
                format!("clone 3 {y} 5 4 {y} 6 8 {y} 5{mode}"),
                format!("execute if block 8 {y} 5 {block}"),
                format!("execute if block 8 {y} 6 stone"),
                format!("execute if block 9 {y} 5 stone"),
            ] {
                assert!(run(game, lp, &command).0, "{block}{mode}: {command}");
            }
        }
        assert_eq!(lp.common.lv.bodies.items.iter().len(), 0);
    });
}

/// A `move` onto part of its own source: the notices of the end name the block that was at each
/// destination before the source was cleared, so a lever, a wire or a powered rail that went away
/// there tells the blocks around its support (`affectNeighborsAfterRemoval`). A lamp left lit with
/// no power, under that support, shows it. Read off Java 26.3's own server.
#[test]
#[ignore = "daily"]
fn an_overlapping_move_tells_neighbours_of_the_block_that_was_there() {
    let mut resources = None;
    let mut game = game(&mut resources);
    game.with_turn(|game, lp| {
        load_chunk(game, lp, 0, 0);
        for (row, (block, mode, told)) in (0..).zip([
            ("lever[face=floor,powered=true]", "", true),
            ("lever[face=floor,powered=true]", " strict", false),
            ("redstone_wire", "", true),
            ("detector_rail[powered=true]", "", true),
            ("rail", "", false),
            ("stone", "", false),
        ]) {
            let y = 200 + 5 * row;
            for command in [
                format!("setblock 2 {} 5 stone", y + 1),
                format!("setblock 3 {} 5 stone", y + 1),
                format!("setblock 3 {y} 5 redstone_lamp[lit=true] strict"),
                format!("setblock 3 {} 5 {block} strict", y + 2),
                format!("setblock 4 {} 5 gold_block", y + 2),
            ] {
                assert!(game.run_command(lp, &command), "{command}");
            }
            assert_eq!(waiting(lp, [3, y, 5]), 0, "{block}{mode}: nothing told yet");
            let top = y + 2;
            let clone = format!("clone 3 {top} 5 4 {top} 5 2 {top} 5{mode} replace move");
            assert!(game.run_command(lp, &clone), "{clone}");
            let id = block.split('[').next().unwrap();
            assert_eq!(
                &*block_name(game, lp, [2, top, 5]),
                format!("minecraft:{id}"),
                "{block}{mode}"
            );
            assert_eq!(&*block_name(game, lp, [3, top, 5]), "minecraft:gold_block");
            assert_eq!(&*block_name(game, lp, [4, top, 5]), "minecraft:air");
            let ticks = usize::from(told);
            assert_eq!(waiting(lp, [3, y, 5]), ticks, "{block}{mode}");
        }
    });
}

/// A `move` sets its source to air with a full `Level.setBlock`, so the blocks beside it hear of
/// it, unless it is `strict`. Read off Java 26.3's own server.
#[test]
#[ignore = "daily"]
fn a_move_tells_the_neighbours_of_its_source() {
    let mut resources = None;
    let mut game = game(&mut resources);
    game.with_turn(|game, lp| {
        load_chunk(game, lp, 0, 0);
        for (y, mode, told) in [(200, "", 1), (210, " strict", 0)] {
            let top = y + 1;
            for command in [
                format!("setblock 3 {y} 5 redstone_lamp[lit=true] strict"),
                format!("setblock 3 {top} 5 stone strict"),
                format!("clone 3 {top} 5 3 {top} 5 8 {top} 5{mode} replace move"),
            ] {
                assert!(game.run_command(lp, &command), "{command}");
            }
            assert_eq!(&*block_name(game, lp, [3, top, 5]), "minecraft:air");
            assert_eq!(&*block_name(game, lp, [8, top, 5]), "minecraft:stone");
            assert_eq!(waiting(lp, [3, y, 5]), told, "{mode}");
        }
    });
}

/// Air cloned over air is still written, over the barrier the command puts there first, so an
/// observer facing any cell of the destination hears its block come back, unless it is `strict`.
/// Read off Java 26.3's own server.
#[test]
#[ignore = "daily"]
fn an_observer_sees_air_cloned_over_air() {
    let mut resources = None;
    let mut game = game(&mut resources);
    game.with_turn(|game, lp| {
        load_chunk(game, lp, 0, 0);
        for (y, mode, told) in [(200, "", 1), (210, " strict", 0)] {
            let top = y + 1;
            for x in [2, 5] {
                let observer = format!("setblock {x} {y} 5 observer[facing=up] strict");
                assert!(game.run_command(lp, &observer));
            }
            let clone = format!("clone 0 220 4 7 221 7 0 {top} 4{mode}");
            assert_eq!(
                run(game, lp, &clone),
                (true, Some("Successfully cloned 64 block(s)".to_owned()))
            );
            for x in [2, 5] {
                assert_eq!(waiting(lp, [x, y, 5]), told, "observer at {x}{mode}");
            }
        }
    });
}

/// A clone nothing watches stores each cell once. A torch beside the destination puts the barriers
/// in too, and the two leave the same blocks, count and written cells behind.
#[test]
#[ignore = "daily"]
fn an_unwatched_clone_leaves_what_a_watched_one_does() {
    let mut resources = None;
    let mut game = game(&mut resources);
    game.with_turn(|game, lp| {
        load_chunk(game, lp, 0, 0);
        assert!(game.run_command(lp, "scoreboard objectives add h236 dummy"));
        for mode in ["", " strict", " replace move", " strict replace move"] {
            let mut runs = [false, true].map(|watched| {
                for command in [
                    "fill 0 200 0 15 212 15 stone strict",
                    "fill 0 200 0 15 212 15 air strict",
                    "fill 1 201 1 4 202 4 stone strict",
                    "fill 2 201 1 2 204 4 oak_log[axis=x] strict",
                    "setblock 4 203 4 barrier strict",
                    "fill 3 203 1 3 203 4 grass_block strict",
                    "fill 8 201 8 11 201 11 stone strict",
                    "setblock 9 202 8 iron_ore strict",
                    "setblock 7 200 9 stone strict",
                ] {
                    assert!(game.run_command(lp, command), "{command}");
                }
                if watched {
                    assert!(game.run_command(lp, "setblock 7 201 9 torch strict"));
                }
                lp.common.lv.world.modified.clear();
                lp.common.lv.world.path_writes = Some(Vec::new());
                let before = lp.common.lv.world.revision;
                let said = cloned(game, lp, &format!("clone 1 201 1 4 204 4 8 201 8{mode}"));
                let world = &mut lp.common.lv.world;
                let writes = world.revision - before;
                let mut written: Vec<_> = (world.path_writes.take().unwrap().iter())
                    .map(|write| write.0)
                    .collect();
                written.sort_unstable();
                written.dedup();
                let blocks: Vec<_> = (0..16 * 16 * 13)
                    .map(|i| [i % 16, 200 + i / 256, i / 16 % 16])
                    .filter(|&at| at != [7, 201, 9])
                    .map(|[x, y, z]| world.block(x, y, z))
                    .collect();
                let modified = world.modified.contains(&(0, 0));
                (writes, (said, written, blocks, modified))
            });
            let [(quiet_writes, quiet), (watched_writes, watched)] = &mut runs;
            assert_eq!(quiet, watched, "{mode}");
            assert_eq!(
                quiet.0.2, 63,
                "{mode}: a barrier over a barrier is no write"
            );
            assert!(quiet.3, "{mode}");
            assert!(*quiet_writes < *watched_writes, "{mode}");
        }
    });
}

/// With `redstone_experiments` enabled, Java 26.3's `Level.updateNeighborsAt` calls
/// `ExperimentalRedstoneUtils.initialOrientation`, drawing once (`nextInt(48)`) from the level
/// random per cell regardless of block kind: once per destination cell for a plain `/clone`, and
/// once per cleared source cell plus once per destination cell for `/clone ... move`.
#[test]
#[ignore = "daily"]
fn a_clone_draws_for_redstone_experiments_on_plain_stone() {
    use sunrise_core::random::RandomSource as _;
    let mut resources = None;
    let mut game = game(&mut resources);
    game.common.level.enabled_features = [
        "minecraft:vanilla".to_owned(),
        "minecraft:redstone_experiments".to_owned(),
    ]
    .into();
    game.with_turn(|game, lp| {
        load_chunk(game, lp, 0, 0);
        assert!(game.run_command(lp, "scoreboard objectives add h236 dummy"));
        assert!(game.run_command(lp, "fill 1 201 1 2 202 2 stone strict"));
        for (command, draws) in [
            ("clone 1 201 1 2 202 2 8 201 8", 8),
            ("clone 1 201 1 2 202 2 8 205 8 replace move", 16),
        ] {
            lp.common.lv.world.random.get_mut().set_seed(173);
            let mut expected = lp.common.lv.world.random.get().clone();
            for _ in 0..draws {
                expected.next_int_bound(48).unwrap();
            }
            assert_eq!(
                cloned(game, lp, command),
                (true, Some("Successfully cloned 8 block(s)".to_owned()), 8),
                "{command}"
            );
            assert_eq!(
                lp.common.lv.world.random.get().state(),
                expected.state(),
                "{command}: expected {draws} initialOrientation draws"
            );
        }
    });
}

/// With `redstone_experiments` off, plain stone `/clone` and `/clone ... move` take the fast path
/// (one write per cell) and leave the level random untouched, matching Java 26.3.
#[test]
#[ignore = "daily"]
fn a_clone_fast_path_keeps_level_random_when_redstone_experiments_is_off() {
    use sunrise_core::random::RandomSource as _;
    let mut resources = None;
    let mut game = game(&mut resources);
    assert!(!game.common.level.enabled_features.redstone_experiments());
    game.with_turn(|game, lp| {
        load_chunk(game, lp, 0, 0);
        assert!(game.run_command(lp, "scoreboard objectives add h236 dummy"));
        assert!(game.run_command(lp, "fill 1 201 1 2 202 2 stone strict"));
        for (command, fast_writes) in [
            ("clone 1 201 1 2 202 2 8 201 8", 8),
            ("clone 1 201 1 2 202 2 8 205 8 replace move", 16),
        ] {
            lp.common.lv.world.random.get_mut().set_seed(173);
            let expected = lp.common.lv.world.random.get().state();
            let before_rev = lp.common.lv.world.revision;
            assert_eq!(
                cloned(game, lp, command),
                (true, Some("Successfully cloned 8 block(s)".to_owned()), 8),
                "{command}"
            );
            assert_eq!(
                lp.common.lv.world.random.get().state(),
                expected,
                "{command}: level random must stay unchanged"
            );
            assert_eq!(
                lp.common.lv.world.revision - before_rev,
                fast_writes,
                "{command}: fast path writes each cell once"
            );
        }
    });
}

use sunrise_gameplay_common::game::chat_common::ChatCommonGameExt1 as _;
