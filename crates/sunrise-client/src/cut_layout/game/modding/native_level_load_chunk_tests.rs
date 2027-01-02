//! `LevelWriteHost::load_chunk` (`Level.getChunk`), and the scheduled ticks of a chunk loaded on
//! demand: vanilla's FULL task registers the chunk's tick containers inside `getChunk`
//! (`LevelChunk.registerTickContainerInLevel`), so a block written right after the load keeps the
//! tick it schedules, and the ticks the chunk was saved with stay.
use mod_api::{
    BlockUpdateFlags, ChunkLoadError, ChunkRef, Hooks, HostTransaction as _, LevelWriteHost,
    ModEntry, ServerHost, TickPriority,
};
use std::{
    cell::{Cell, RefCell},
    sync::Arc,
    time::Duration,
};
use sunrise_core::{
    geometry::Direction,
    position::{BlockPos, ChunkPos},
    ticks::{SavedTick, TickTypeId},
};
use sunrise_gameplay::game::{
    ServerGame,
    journal_level_write::JournalLevelWrite,
    native_entity_refs::tests::with_game,
    server_side::{ServerAt, ServerTurn},
};
use sunrise_gameplay_common::game::{
    Dim, GameGameExt1 as _, mod_api_host::LevelTicks,
    native_entity_refs_common::NativeEntityRefsCommonGameExt1 as _, native_hooks::with_property,
    test_fixtures::run_fresh_cases, transactions::TransactionsGameExt as _,
};
use sunrise_level::{
    chunk::{Chunk, ChunkExtras},
    chunk_streamer::ChunkStreamer,
    testgen::TestTerrain,
};
use sunrise_sim::save::{Persistent, SaveDir, SaveTables};
use sunrise_world::{
    fluid::FluidKind,
    level::{LevelEvent, MovingPiston},
};

const COLUMN: [i32; 2] = [40, -7];
/// A lit lamp beside its redstone block, high above the terrain.
const LAMP: [i32; 3] = [COLUMN[0] * 16 + 5, 200, COLUMN[1] * 16 + 5];
const SOURCE: [i32; 3] = [LAMP[0] + 1, LAMP[1], LAMP[2]];
/// Stone a piston was moving when the chunk was saved.
const MOVING: [i32; 3] = [COLUMN[0] * 16 + 9, 150, COLUMN[1] * 16 + 9];
/// The saved chunks east of `COLUMN`, more than its load brings in with it. Each has a lit lamp and
/// a fence at its west edge and a redstone block at its east edge, beside the next one's lamp.
const ROW: std::ops::RangeInclusive<i32> = COLUMN[0] + 1..=COLUMN[0] + 12;
const EDGE_Z: i32 = COLUMN[1] * 16 + 5;
const LAMP_Y: i32 = 210;
const FENCE_Y: i32 = 220;

thread_local! {
    /// Each `chunk_load` heard: its chunk, and whether it was resident.
    static HEARD: RefCell<Vec<([i32; 2], bool)>> = const { RefCell::new(Vec::new()) };
    /// Whether the `chunk_load` of `COLUMN` runs `write_and_abort`.
    static ABORTS: Cell<bool> = const { Cell::new(false) };
}

struct Loads;
#[mod_api::__subscriptions]
impl Hooks for Loads {
    fn chunk_load(&self, host: &mut dyn ServerHost, event: &mut mod_api::ChunkLoadEvent<'_>) {
        let resident = host
            .level(event.dimension)
            .and_then(|level| host.chunk(level, event.chunk))
            .is_some();
        HEARD.with_borrow_mut(|heard| heard.push((event.chunk, resident)));
        if event.chunk == COLUMN && ABORTS.take() {
            write_and_abort(host, event.dimension);
        }
    }
}

/// Schedules a tick in `COLUMN`, then takes its moving block away in a transaction that loads the
/// next chunk and aborts.
fn write_and_abort(host: &mut dyn ServerHost, dimension: &str) {
    let level = host.level(dimension).unwrap();
    let stone = mod_api::__private::block_key("minecraft:stone").unwrap();
    assert_eq!(
        level.schedule_block_tick(host, LAMP, stone, 4, TickPriority::Normal),
        Ok(true)
    );
    let air = host.block_state_id("minecraft:air").unwrap();
    let aborted = host.transaction(|host, _| {
        assert_eq!(
            level.set_block(host, MOVING, air, BlockUpdateFlags::CLIENTS),
            Ok(true)
        );
        assert_eq!(level.load_chunk(host, [COLUMN[0] + 1, COLUMN[1]]), Ok(()));
        Err::<(), ()>(())
    });
    assert!(aborted.is_err());
}

fn heard() -> Vec<([i32; 2], bool)> {
    HEARD.with_borrow_mut(std::mem::take)
}

fn chunk_pos() -> ChunkPos {
    ChunkPos::new(COLUMN[0], COLUMN[1])
}

fn at([x, y, z]: [i32; 3]) -> BlockPos {
    BlockPos::new(x, y, z)
}

/// A server level that streams from a save holding `COLUMN`: the lamp, its source, one saved
/// water tick, delay 7, and the moving piston, and the chunks of `ROW`.
fn with_saved_lamp(name: &str, test: impl FnOnce(&mut ServerGame<'_>, &mut ServerTurn, SavedTick)) {
    // The fixture publishes process-wide worldgen tables: a child process of its own.
    if run_fresh_cases(
        &format!("cut_layout::game::native_level_load_chunk_tests::{name}"),
        "SUNRISE_LEVEL_WRITE_LOAD_CHUNK_CHILD",
        &["load_chunk"],
    ) {
        return;
    }
    let mods: mod_api::Mods = vec![ModEntry::new("loads", Box::new(Loads))].into();
    mod_platform::testing::with_mods(mods, || {
        with_game(|game| {
            game.with_turn(|game, lp| {
                game.options.headless = true;
                let dir = tempfile::tempdir().unwrap();
                game.server.session.install_fixture_root(dir.path());
                let registry = game.pack.assets.registry;
                let biomes = game.res.biomes();
                let save = Arc::new(SaveDir::new(
                    game.server.session.fixture_root_path().clone(),
                    lp.common.lv.world.shape,
                    Some(game.res.shared_items()),
                ));
                // A save writes no ticks without its tables.
                let _ = save
                    .tables
                    .set(Arc::new(SaveTables::new(&game.pack.assets)));
                let lamp = registry.default_state("minecraft:redstone_lamp").unwrap();
                let lit = with_property(registry, lamp, "lit", "true").unwrap();
                let source = registry.default_state("minecraft:redstone_block").unwrap();
                let water = SavedTick {
                    kind: TickTypeId(FluidKind::Water.tick_id()),
                    pos: at([LAMP[0], 100, LAMP[2]]),
                    delay: 7,
                    priority: sunrise_core::ticks::TickPriority::Normal,
                };
                let mut chunk =
                    Chunk::with_layout(COLUMN[0], COLUMN[1], lp.common.lv.world.layout());
                chunk.set(LAMP[0] & 15, LAMP[1], LAMP[2] & 15, lit.0);
                chunk.set(SOURCE[0] & 15, SOURCE[1], SOURCE[2] & 15, source.0);
                let moving = registry.default_state("minecraft:moving_piston").unwrap();
                chunk.set(MOVING[0] & 15, MOVING[1], MOVING[2] & 15, moving.0);
                let piston = MovingPiston {
                    moved_state: registry.default_state("minecraft:stone").unwrap(),
                    direction: Direction::East,
                    extending: true,
                    source: false,
                    progress: 0.5,
                    progress_o: 0.5,
                    last_ticked: 0,
                    death_ticks: 0,
                    id: 0,
                };
                chunk.saved = Some(Arc::new(ChunkExtras {
                    fluid_ticks: vec![water],
                    block_entities: vec![game.moving_piston_to_nbt(at(MOVING), &piston)],
                    ..Default::default()
                }));
                let fence = registry.default_state("minecraft:oak_fence").unwrap();
                let mut chunks = vec![Arc::new(chunk)];
                for x in ROW {
                    let mut next = Chunk::with_layout(x, COLUMN[1], lp.common.lv.world.layout());
                    next.set(0, LAMP_Y, EDGE_Z & 15, lit.0);
                    next.set(0, FENCE_Y, EDGE_Z & 15, fence.0);
                    next.set(15, LAMP_Y, EDGE_Z & 15, source.0);
                    chunks.push(Arc::new(next));
                }
                save.save(&chunks, registry, biomes).unwrap();
                let mut streaming = ChunkStreamer::new(
                    Arc::new(Persistent {
                        inner: Arc::new(TestTerrain::new(registry, biomes).unwrap()),
                        save: save.clone(),
                        registry: game.pack.assets.clone(),
                        biomes: biomes.clone(),
                    }),
                    game.pack.chunk_context.clone(),
                    1,
                );
                streaming.radius = 0;
                lp.lv.save.0 = save;
                lp.lv.streaming = streaming;
                test(game, lp, water);
            });
        });
    });
}

/// Runs `f` with the write host a block's level hook holds.
fn in_hook<R>(
    game: &mut ServerGame<'_>,
    lp: &mut ServerTurn,
    f: impl FnOnce(&mut dyn LevelWriteHost) -> R,
) -> R {
    game.with_level(lp, |_, level, ticks| f(&mut LevelTicks::new(level, ticks)))
}

/// The queued turn-off ticks of the lamp at `lamp`.
fn ticks_at(lp: &ServerTurn, lamp: [i32; 3]) -> usize {
    lp.common
        .lv
        .block_ticks
        .blocks
        .chunk(at(lamp).chunk())
        .map_or(0, |ticks| {
            ticks.queued().iter().filter(|t| t.pos == at(lamp)).count()
        })
}

fn lamp_ticks(lp: &ServerTurn) -> usize {
    ticks_at(lp, LAMP)
}

fn lamp_lit(game: &ServerGame<'_>, lp: &ServerTurn) -> bool {
    let state = lp.common.lv.world.block(LAMP[0], LAMP[1], LAMP[2]);
    let state = game.pack.assets.registry.state(state).unwrap();
    assert_eq!(&*state.name, "minecraft:redstone_lamp");
    state.properties.get("lit").unwrap() == "true"
}

/// Two ticks with the loaded area changed: the load's ticket expires and the chunk unloads.
fn unload(game: &mut ServerGame<'_>, lp: &mut ServerTurn) {
    for radius in [1, 0] {
        lp.lv.streaming.radius = radius;
        game.tick_server(lp, false).unwrap();
    }
    assert!(
        !lp.common
            .lv
            .world
            .chunks
            .contains_key(&(COLUMN[0], COLUMN[1]))
    );
}

#[test]
#[ignore = "daily"]
fn a_lamp_unpowered_right_after_a_level_hook_loads_its_chunk_keeps_its_tick() {
    with_saved_lamp(
        "a_lamp_unpowered_right_after_a_level_hook_loads_its_chunk_keeps_its_tick",
        |game, lp, water| {
            in_hook(game, lp, |level| {
                let air = level.block_state_id("minecraft:air").unwrap();
                let flags = BlockUpdateFlags::NEIGHBORS | BlockUpdateFlags::CLIENTS;
                assert!(!level.is_loaded(LAMP));
                assert!(!level.set_block(SOURCE, air, flags), "nothing to write yet");
                assert_eq!(level.load_chunk(COLUMN), Ok(()));
                assert!(level.is_loaded(LAMP));
                assert!(level.set_block(SOURCE, air, flags));
            });
            assert_eq!(lamp_ticks(lp), 1, "the lamp's turn-off, 4 ticks on");
            assert!(heard().is_empty(), "the level is still the hook's");
            assert!(
                lp.common
                    .lv
                    .level_events
                    .contains(&LevelEvent::ChunksLoaded)
            );
            game.server_process_level_events(lp).unwrap();
            assert!(heard().contains(&(COLUMN, true)), "chunk_load, resident");

            // The tick's own registration finds the chunk registered.
            game.sync_tick_chunks(lp);
            assert_eq!(lamp_ticks(lp), 1);
            let time = game.level_data.game_time;
            let fluids = lp.common.lv.block_ticks.fluids.chunk(chunk_pos()).unwrap();
            assert_eq!(fluids.pack(time), [water], "the saved tick, once");

            // Unloaded before it ever ticked: both ticks are saved with it and come back.
            unload(game, lp);
            assert!(lp.common.lv.block_ticks.blocks.chunk(chunk_pos()).is_none());
            assert_eq!(in_hook(game, lp, |level| level.load_chunk(COLUMN)), Ok(()));
            assert!(lamp_lit(game, lp));
            let time = game.level_data.game_time;
            let blocks = lp.common.lv.block_ticks.blocks.chunk(chunk_pos()).unwrap();
            let saved = blocks.pack(time);
            assert_eq!(saved.len(), 1);
            assert_eq!(
                (saved[0].pos, saved[0].delay),
                (at(LAMP), 3),
                "the clock moved on once before the chunk was saved"
            );
            let fluids = lp.common.lv.block_ticks.fluids.chunk(chunk_pos()).unwrap();
            assert_eq!(fluids.pack(time), [water]);

            // Once the chunk ticks, the lamp goes out.
            let level = game.level(lp, lp.common.lv.dim().id()).unwrap();
            assert!(game.chunk_set_forced(lp, ChunkRef::new(level, COLUMN), true));
            for _ in 0..10 {
                game.tick_server(lp, false).unwrap();
            }
            assert!(!lamp_lit(game, lp));
        },
    );
}

/// Loads `COLUMN`, then runs `change` with the x of the first block past the chunks that came in,
/// and `test` once the chunk of that block, which `change` wrote beside, is loaded.
fn write_beside_an_unloaded_chunk(
    name: &str,
    change: impl FnOnce(&mut dyn LevelWriteHost, i32) -> bool,
    test: impl FnOnce(&mut ServerGame<'_>, &mut ServerTurn, i32),
) {
    with_saved_lamp(name, |game, lp, _| {
        assert_eq!(in_hook(game, lp, |level| level.load_chunk(COLUMN)), Ok(()));
        game.server_process_level_events(lp).unwrap();
        heard();
        let out = in_hook(game, lp, |level| {
            let out = ROW
                .map(|chunk| chunk * 16)
                .find(|&x| !level.is_loaded([x, LAMP_Y, EDGE_Z]))
                .expect("a chunk of the row past the load");
            assert!(
                out > *ROW.start() * 16,
                "the write is in a chunk of the row"
            );
            assert!(change(level, out));
            assert!(
                level.is_loaded([out, LAMP_Y, EDGE_Z]),
                "the update loaded it"
            );
            out
        });
        test(game, lp, out);
    });
}

#[test]
#[ignore = "daily"]
fn a_neighbour_update_loads_the_unloaded_chunk_it_reaches() {
    write_beside_an_unloaded_chunk(
        "a_neighbour_update_loads_the_unloaded_chunk_it_reaches",
        |level, out| {
            let air = level.block_state_id("minecraft:air").unwrap();
            let flags = BlockUpdateFlags::NEIGHBORS | BlockUpdateFlags::KNOWN_SHAPE;
            level.set_block([out - 1, LAMP_Y, EDGE_Z], air, flags)
        },
        |game, lp, out| {
            let lamp = [out, LAMP_Y, EDGE_Z];
            assert_eq!(ticks_at(lp, lamp), 1, "the lamp's turn-off");
            game.server_process_level_events(lp).unwrap();
            assert!(heard().contains(&([out >> 4, COLUMN[1]], true)), "resident");
        },
    );
}

#[test]
#[ignore = "daily"]
fn a_shape_update_loads_the_unloaded_chunk_it_reaches() {
    write_beside_an_unloaded_chunk(
        "a_shape_update_loads_the_unloaded_chunk_it_reaches",
        |level, out| {
            let stone = level.block_state_id("minecraft:stone").unwrap();
            level.set_block([out - 1, FENCE_Y, EDGE_Z], stone, BlockUpdateFlags::CLIENTS)
        },
        |game, lp, out| {
            let fence = lp.common.lv.world.block(out, FENCE_Y, EDGE_Z);
            let fence = game.pack.assets.registry.state(fence).unwrap();
            assert_eq!(fence.properties.get("west").unwrap(), "true");
        },
    );
}

#[test]
#[ignore = "daily"]
fn a_level_hook_load_answers_as_the_level_handle_does() {
    with_saved_lamp(
        "a_level_hook_load_answers_as_the_level_handle_does",
        |game, lp, _| {
            // The first chunks past `ChunkPos.isValid`, on x and on z.
            for pos in [[2_097_062, 0], [0, -2_097_062]] {
                assert_eq!(
                    in_hook(game, lp, |level| level.load_chunk(pos)),
                    Err(ChunkLoadError::Unloaded)
                );
            }
            lp.lv.streaming.paused = true;
            assert_eq!(
                in_hook(game, lp, |level| level.load_chunk(COLUMN)),
                Err(ChunkLoadError::Unloaded),
                "generation is paused"
            );
            lp.lv.streaming.paused = false;
            let refused = game.with_level(lp, |_, level, ticks| {
                level.native_authoritative = false;
                LevelTicks::new(level, ticks).load_chunk(COLUMN)
            });
            assert_eq!(refused, Err(ChunkLoadError::Unloaded), "not the server's");
            assert!(lp.common.lv.level_events.is_empty());

            assert_eq!(in_hook(game, lp, |level| level.load_chunk(COLUMN)), Ok(()));
            game.server_process_level_events(lp).unwrap();
            heard();
            let chunks = lp.common.lv.world.chunks.len();
            assert_eq!(
                in_hook(game, lp, |level| level.load_chunk(COLUMN)),
                Ok(()),
                "already full"
            );
            assert_eq!(lp.common.lv.world.chunks.len(), chunks);
            assert!(lp.common.lv.level_events.is_empty(), "nothing came in");
        },
    );
}

#[test]
#[ignore = "daily"]
fn a_level_handle_schedules_in_the_chunk_it_just_loaded_in_place_or_parked() {
    with_saved_lamp(
        "a_level_handle_schedules_in_the_chunk_it_just_loaded_in_place_or_parked",
        |game, lp, water| {
            let back = lp.common.lv.dim();
            let level = game.level(lp, back.id()).unwrap();
            let stone = mod_api::__private::block_key("minecraft:stone").unwrap();
            let schedule = |game: &mut ServerGame<'_>, lp: &mut ServerTurn, level| {
                let level: mod_api::LevelRef = level;
                let host: &mut dyn ServerHost = &mut ServerAt { g: game, lp };
                assert_eq!(level.load_chunk(host, COLUMN), Ok(()));
                level.schedule_block_tick(host, LAMP, stone, 4, TickPriority::Normal)
            };
            assert_eq!(schedule(game, lp, level), Ok(true));
            assert_eq!(lamp_ticks(lp), 1);
            let time = game.level_data.game_time;
            let fluids = lp.common.lv.block_ticks.fluids.chunk(chunk_pos()).unwrap();
            assert_eq!(fluids.pack(time), [water]);

            // A parked level takes the tick without being put in place.
            let other = if back == Dim::Nether {
                Dim::End
            } else {
                Dim::Nether
            };
            game.set_root_dim(lp, other).unwrap();
            lp.lv.streaming.paused = false;
            game.set_root_dim(lp, back).unwrap();
            let parked = game.level(lp, other.id()).unwrap();
            assert_eq!(schedule(game, lp, parked), Ok(true));
            assert_eq!(lp.common.lv.dim(), back);
            game.set_root_dim(lp, other).unwrap();
            game.sync_tick_chunks(lp);
            assert_eq!(lamp_ticks(lp), 1, "registered once, in the parked level");
        },
    );
}

#[test]
#[ignore = "daily"]
fn a_transaction_loads_a_chunk_and_commits_the_tick_it_schedules_there() {
    with_saved_lamp(
        "a_transaction_loads_a_chunk_and_commits_the_tick_it_schedules_there",
        |game, lp, _| {
            let level = game.level(lp, lp.common.lv.dim().id()).unwrap();
            let stone = mod_api::__private::block_key("minecraft:stone").unwrap();
            for commit in [false, true] {
                game.storage_scope(lp, |game, lp, _| {
                    let mut writer = JournalLevelWrite::new(lp, game, level).unwrap();
                    let host: &mut dyn LevelWriteHost = &mut writer;
                    assert_eq!(host.load_chunk(COLUMN), Ok(()));
                    assert!(host.schedule_block_tick(LAMP, stone, 4));
                    ((), commit)
                });
                assert_eq!(lamp_ticks(lp), usize::from(commit));
                assert!(
                    lp.common
                        .lv
                        .world
                        .chunks
                        .contains_key(&(COLUMN[0], COLUMN[1])),
                    "an abort keeps the chunk"
                );
            }
            assert!(heard().contains(&(COLUMN, true)), "heard during the call");
        },
    );
}

/// Loads `COLUMN` with `load` under a `chunk_load` listener that runs `write_and_abort`: the tick
/// it scheduled is kept, and the moving piston it put back moves on and lands.
fn an_aborting_listener_keeps_the_chunks_ticks(
    name: &str,
    load: impl FnOnce(&mut ServerGame<'_>, &mut ServerTurn),
) {
    with_saved_lamp(name, |game, lp, _| {
        ABORTS.set(true);
        load(game, lp);
        assert!(!ABORTS.get() && heard().contains(&(COLUMN, true)));
        assert_eq!(lamp_ticks(lp), 1, "scheduled by the listener");
        let block = |game: &ServerGame<'_>, lp: &ServerTurn| {
            let state = lp.common.lv.world.block(MOVING[0], MOVING[1], MOVING[2]);
            let state = game.pack.assets.registry.state(state).unwrap();
            state.name.to_string()
        };
        assert_eq!(block(game, lp), "minecraft:moving_piston", "put back");
        let pistons = &lp.common.lv.block_ticks.moving_pistons;
        let here = pistons.iter().filter(|(pos, _)| *pos == at(MOVING));
        assert_eq!(here.count(), 1, "one ticker");

        let level = game.level(lp, lp.common.lv.dim().id()).unwrap();
        game.chunk_set_forced(lp, ChunkRef::new(level, COLUMN), true);
        for _ in 0..10 {
            game.tick_server(lp, false).unwrap();
        }
        assert_eq!(block(game, lp), "minecraft:stone", "landed");
    });
}

#[test]
#[ignore = "daily"]
fn an_aborting_listener_of_a_streamed_chunk_keeps_its_moving_piston() {
    an_aborting_listener_keeps_the_chunks_ticks(
        "an_aborting_listener_of_a_streamed_chunk_keeps_its_moving_piston",
        |game, lp| {
            let level = game.level(lp, lp.common.lv.dim().id()).unwrap();
            assert!(game.chunk_set_forced(lp, ChunkRef::new(level, COLUMN), true));
            for _ in 0..2_000 {
                game.server_update_world(lp);
                if (lp.common.lv.world.chunks).contains_key(&(COLUMN[0], COLUMN[1])) {
                    return;
                }
                lp.lv.streaming.wait(Duration::from_millis(5));
            }
            panic!("the forced chunk never streamed in");
        },
    );
}

#[test]
#[ignore = "daily"]
fn an_aborting_listener_of_a_chunk_waited_for_keeps_its_moving_piston() {
    an_aborting_listener_keeps_the_chunks_ticks(
        "an_aborting_listener_of_a_chunk_waited_for_keeps_its_moving_piston",
        |game, lp| {
            let level = game.level(lp, lp.common.lv.dim().id()).unwrap();
            let host: &mut dyn ServerHost = &mut ServerAt { g: game, lp };
            assert_eq!(level.load_chunk(host, COLUMN), Ok(()));
        },
    );
}
