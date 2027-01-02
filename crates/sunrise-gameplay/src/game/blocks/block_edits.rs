//! A server mod's bulk block edit (`edit_blocks`): its palette and
//! filters compile to the command matcher, its heights read, and its runs made
//! at once through `World::edit_runs`, with what `fill ... strict` does for
//! the block entities and the watched blocks of each block changed.
use crate::game::ServerGame;
use mod_api::Heightmap;
use mod_api::{BlockEdit, BlockEditError};
use std::sync::Arc;
use sunrise_gameplay_common::game::LevelData;
use sunrise_gameplay_common::game::block_edits_common::Tracked;
#[allow(unused_imports)]
pub(in crate::game) use sunrise_gameplay_common::game::block_edits_common::column_height;
use sunrise_gameplay_common::game::spill_common::mismatched_entity;
use sunrise_gameplay_common::game::transactions::{LevelKey, StrictBlockStep, StrictBlockSteps};
use sunrise_level::{
    block_edit::{BulkPublication, Run},
    containers::BlockEntity,
    fast_hash::{FxHashMap, FxHashSet},
    world::{WatchedWrite, World},
};
use sunrise_world::registry::BlockStateId;

impl ServerGame<'_> {
    /// Make a mod's block edit; how many blocks changed, or why none did.
    /// Every palette entry, filter and run is checked before anything
    /// changes: an invalid typed state or predicate (NBT cannot be represented),
    /// a run naming a palette entry
    /// or filter past the end, or more than 65536 filters, and nothing is
    /// made.
    pub fn apply_block_edit(
        &mut self,
        lp: &mut crate::game::server_side::ServerTurn,
        edit: &BlockEdit,
    ) -> Result<u64, BlockEditError> {
        let sunrise_gameplay_common::game::api_values::block_edit::PreparedBlockEdit {
            palette,
            filters,
        } = sunrise_gameplay_common::game::api_values::block_edit::prepare(edit)?;
        let runs = resolve_runs(edit, &palette, filters.len(), |h, x, z| {
            self.common.edit_height(&lp.common, h, x, z)
        })?;
        // (what the registry, the tags and the facts tell of a state, beside the world being changed)
        self.ensure_stateful_entity_table(lp);
        let stateful = lp.common.lv.world.block_entities.stateful_entities();
        let registry = self.common.pack.assets.registry;
        // (the tags as `block_matches` reads them for commands)
        let world_items = match &self.server.world_tables.0 {
            Some(t) => &t.items,
            None => self.common.res.items(),
        };
        let tags = [&self.common.res.items().block_tags, &world_items.block_tags];
        let facts = self.common.res.facts();
        let level_data = &self.common.level_data;
        let matches = |f: usize, s| filters[f].matches(registry, tags, BlockStateId(s));
        let track = |s| {
            let f = facts.get(BlockStateId(s));
            level_data.sculk_watches(s)
                || f.block_entity
                || stateful.get(s as usize).copied().unwrap_or(false)
                // A declared native factory can own a plain template with no stock entity.
                || sunrise_game_data::block_entity_types::type_for(&f.name).is_some()
                || BlockEntity::for_block(&f.name).is_some()
        };
        let mut steps = StrictBlockSteps::new();
        let key = LevelKey::of(&lp.common.lv);
        let (out, publication) = if let Some(journal) = self.common.transactions.level_mut(key) {
            let (out, publication) = lp.common.lv.world.stage_edit_runs(
                &runs,
                matches,
                track,
                |pos, old, new, clears_group, old_cell| {
                    journal.keep_bulk_block(pos, old);
                    if let Some(cell) = old_cell {
                        journal.keep_connection_cell(pos, cell);
                    }
                    let to = BlockStateId(new);
                    steps
                        .entry(pos)
                        .and_modify(|step| {
                            step.to = to;
                            step.clear_connection_group |= clears_group;
                        })
                        .or_insert(StrictBlockStep {
                            to,
                            created_generation: None,
                            clear_connection_group: clears_group,
                        });
                },
            );
            (out, Some(publication))
        } else {
            (lp.common.lv.world.edit_runs(&runs, matches, track), None)
        };
        // The block entities the new blocks bring, as `native_set_block` makes them (a mod block's own,
        // included).
        let resources = Arc::clone(&self.common.res);
        let facts = resources.facts();
        let behaviours = resources.behaviours();
        let name = |s: u32| facts.get(BlockStateId(s)).name.clone();
        let mut mismatched = Vec::new();
        let outcomes = decide_block_entities(
            &mut (&mut *self, &mut *lp),
            &out.tracked,
            name,
            |old, new| behaviours.keeps_block_entity(BlockStateId(old), BlockStateId(new)),
            |(_, lp), pos, name| lp.common.lv.world.block_entities.fits_at(&pos, name),
            |(game, lp), pos, made, new| {
                let entities = &lp.common.lv.world.block_entities;
                let kind = made.map_or_else(|| entities.type_at(&pos), |e| Some(e.id()));
                mismatched.extend(mismatched_entity(
                    entities,
                    game.common.pack.assets.registry,
                    facts,
                    pos,
                    kind,
                    BlockStateId(new),
                ));
            },
            |(game, lp), state| game.new_block_entity_for_state(lp, BlockStateId(state)),
        );
        if publication.is_some() {
            // Keep the original row, including absence, before the strict writer creates or
            // removes a resident. Keep its drops suppressed just as in an immediate bulk edit.
            for (&(pos, ..), outcome) in out.tracked.iter().zip(&outcomes) {
                if matches!(outcome, Outcome::Replaced(_)) {
                    self.journal_block_entity(lp, pos);
                }
            }
        }
        let (removed, watched) = replace_block_entities(
            &mut lp.common.lv.world,
            &self.common.level_data,
            &out.tracked,
            outcomes,
            publication.as_ref().map(|_| &mut steps),
        );
        if let Some(publication) = publication {
            self.after_commit(
                lp,
                sunrise_gameplay_common::game::transactions::After::BulkBlocks(
                    publication,
                    out.tracked,
                    watched,
                    removed,
                    steps,
                    mismatched,
                ),
            );
        } else {
            for line in mismatched {
                log::warn!("{line}");
            }
            self.flush_retired_block_entities(lp);
            for (pos, old) in removed {
                self.jukebox_removed_by_bulk_edit(lp, pos, old);
            }
        }
        Ok(out.changed)
    }

    /// Tells the mods of the jukeboxes a committed bulk edit replaced.
    pub(in crate::game::server_side) fn publish_bulk_edit(
        &mut self,
        lp: &mut crate::game::server_side::ServerTurn,
        removed: Vec<([i32; 3], BlockStateId)>,
    ) {
        for (pos, old) in removed {
            self.jukebox_removed_by_bulk_edit(lp, pos, old);
        }
    }
}

/// The storage bookkeeping of a committed bulk edit, run before any callback: remesh, light, save marks, watched writes and block entity state.
pub(in crate::game::server_side) fn record_bulk_edit(
    world: &mut World,
    publication: BulkPublication,
    tracked: Vec<Tracked>,
    watched: Vec<WatchedWrite>,
    steps: &StrictBlockSteps,
    entity_replaced: impl Fn(&World, (i32, i32, i32)) -> bool,
) {
    world.publish_bulk(publication);
    world.watched_writes.extend(watched);
    for (pos, old, new) in tracked {
        let (entity_old, entity_new) = if entity_replaced(world, pos)
            || steps
                .get(&pos)
                .is_some_and(|step| step.created_generation.is_some())
        {
            let now = world.block(pos.0, pos.1, pos.2).0;
            (now, now)
        } else {
            (old, new)
        };
        world
            .block_entities
            .state_changed(pos, entity_old, entity_new);
    }
}

/// `edit`'s runs as `World::edit_runs` takes them: each palette entry `block`
/// as its state in `palette`, each `y` counted from `height(surface, x, z)`
/// when the run names a heightmap (read before any change, once a column).
/// Err, with nothing resolved, for a run naming a palette entry or a filter
/// past the end, or for more filters than a run can name (65536).
fn resolve_runs(
    edit: &BlockEdit,
    palette: &[u32],
    filters: usize,
    mut height: impl FnMut(Heightmap, i32, i32) -> i32,
) -> Result<Vec<Run>, BlockEditError> {
    let mut heights: FxHashMap<(i32, i32, u8), i32> = FxHashMap::default(); // LOOKUP
    let mut runs = Vec::with_capacity(edit.runs.len());
    for r in &edit.runs {
        let Some(&state) = usize::try_from(r.block).ok().and_then(|b| palette.get(b)) else {
            return Err(BlockEditError::PaletteOutOfRange);
        };
        let only = match r.only {
            None => None,
            Some(f) if (f as usize) < filters => Some(f as usize),
            Some(_) => return Err(BlockEditError::FilterOutOfRange),
        };
        if r.height == 0 {
            continue;
        }
        let base = match r.surface {
            None => i64::from(r.y),
            Some(h) => {
                let top = *heights
                    .entry((r.x, r.z, h as u8))
                    .or_insert_with(|| height(h, r.x, r.z));
                i64::from(top) + i64::from(r.y)
            }
        };
        let clamp = |v: i64| v.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32;
        runs.push(Run {
            x: r.x,
            z: r.z,
            y0: clamp(base),
            y1: clamp(base + i64::from(r.height) - 1),
            state,
            only,
        });
    }
    Ok(runs)
}

/// What one written cell does to the block entity at its position.
enum Outcome {
    Kept,
    /// The one there goes, and the new block's own, if it has one, comes.
    Replaced(Option<BlockEntity>),
}

/// The outcome of each write in `tracked`, in order, as `LevelChunk.setBlockState` decides it
/// from the write's own transition: a position written twice is asked about what its earlier
/// write left. `resident_fits` answers for the block entity in the level before the edit.
/// `mismatched` is told of a write whose block keeps a block entity it is not valid for: the one
/// an earlier write made, or `None` for the level's, if any.
/// Each replacement calls `make`, as vanilla calls `EntityBlock.newBlockEntity` for each (a
/// mod's may number its instances); a state that makes none (stone) is asked once.
fn decide_block_entities<C>(
    cx: &mut C,
    tracked: &[Tracked],
    name: impl Fn(u32) -> Arc<str>,
    keeps_block_entity: impl Fn(u32, u32) -> bool,
    resident_fits: impl Fn(&C, (i32, i32, i32), &str) -> bool,
    mut mismatched: impl FnMut(&C, (i32, i32, i32), Option<&BlockEntity>, u32),
    mut make: impl FnMut(&mut C, u32) -> Option<BlockEntity>,
) -> Vec<Outcome> {
    let mut none: FxHashSet<u32> = FxHashSet::default(); // LOOKUP
    let mut latest: FxHashMap<(i32, i32, i32), usize> = FxHashMap::default(); // LOOKUP
    let mut outcomes: Vec<Outcome> = Vec::with_capacity(tracked.len());
    for &(pos, old, new) in tracked {
        if keeps_block_entity(old, new) {
            let made = match latest.get(&pos).map(|&at| &outcomes[at]) {
                Some(Outcome::Replaced(entity)) => Some(entity.as_ref()),
                _ => None,
            };
            let kept = match made {
                Some(entity) => entity.is_some_and(|e| e.fits(&name(new))),
                None => resident_fits(cx, pos, &name(new)),
            };
            if kept {
                outcomes.push(Outcome::Kept);
                continue;
            }
            // An earlier write that left none leaves nothing to tell of.
            if !matches!(made, Some(None)) {
                mismatched(cx, pos, made.flatten(), new);
            }
        }
        let entity = if none.contains(&new) {
            None
        } else {
            make(cx, new)
        };
        if entity.is_none() {
            none.insert(new);
        }
        latest.insert(pos, outcomes.len());
        outcomes.push(Outcome::Replaced(entity));
    }
    outcomes
}

/// What `fill ... strict` does for the block entities and the watched blocks
/// of `tracked`'s changes: the watched writes recorded, the block entities
/// told of their new state, and each of `outcomes` ([`decide_block_entities`])
/// carried out, a replaced one going as in `place_state`. Returns the jukeboxes
/// that went and the watched writes a staged edit holds back.
fn replace_block_entities(
    world: &mut World,
    level_data: &LevelData,
    tracked: &[Tracked],
    outcomes: Vec<Outcome>,
    mut staged: Option<&mut StrictBlockSteps>,
) -> (Vec<([i32; 3], BlockStateId)>, Vec<WatchedWrite>) {
    let mut jukeboxes = Vec::new();
    let mut watched = Vec::new();
    for (&((x, y, z), old, new), outcome) in tracked.iter().zip(outcomes) {
        let pos = (x, y, z);
        let old_watched = level_data.sculk_watches(old);
        if old_watched || level_data.sculk_watches(new) {
            let write = world.capture_watched_write(pos, old, new, old_watched);
            if staged.is_none() {
                world.watched_writes.push(write);
            } else {
                watched.push(write);
            }
        }
        if staged.is_none() {
            world.block_entities.state_changed(pos, old, new);
        }
        let Outcome::Replaced(entity) = outcome else {
            continue;
        };
        let step = staged.as_deref_mut().and_then(|steps| steps.get_mut(&pos));
        if let Some(BlockEntity::Jukebox(_)) = world.block_entities.remove(&pos) {
            jukeboxes.push(([x, y, z], BlockStateId(old)));
        }
        if step.is_some() {
            world.block_names.remove(&pos);
            world.forget_block_entity_source_unmodified(pos);
        }
        let created_generation = entity.and_then(|entity| {
            world.block_entities.insert(pos, entity);
            world.block_entities.generation(&pos)
        });
        if let Some(step) = step {
            step.created_generation = created_generation;
        }
    }
    (jukeboxes, watched)
}

use sunrise_gameplay_common::game::transactions::TransactionsGameExt as _;

use sunrise_gameplay_common::game::native_hooks::SharedGameExt1 as _;

#[cfg(test)]
mod tests {
    use sunrise_gameplay_common::game::server_side::block_edits::tests::columns_world;

    use sunrise_gameplay_common::game::server_side::block_edits::tests::edit;

    use sunrise_gameplay_common::game::server_side::block_edits::tests::{height, names};

    use sunrise_gameplay_common::game::server_side::block_edits::tests::run;

    use sunrise_gameplay_common::game::server_side::block_edits::tests::world;

    use super::*;
    #[cfg(test)]
    use mod_api::BlockRun;
    use sunrise_gameplay_common::game::SideGame as _;
    use sunrise_gameplay_common::game::block_edits_common::{column_span, fill_column_blocks};
    use sunrise_level::chunk::{Chunk, LevelShape};

    /// An immediate edit's block entity pass over `w`, with `make` naming the block it makes for.
    fn replace(
        w: &mut World,
        tracked: &[Tracked],
        name: impl Fn(u32) -> Arc<str>,
        keeps_block_entity: impl Fn(u32, u32) -> bool,
        make: impl Fn(&str) -> Option<BlockEntity>,
    ) -> (Vec<([i32; 3], BlockStateId)>, Vec<WatchedWrite>) {
        let outcomes = decide_block_entities(
            w,
            tracked,
            &name,
            keeps_block_entity,
            |w, pos, name| w.block_entities.fits_at(&pos, name),
            |_, _, _, _| (),
            |_, state| make(&name(state)),
        );
        replace_block_entities(w, &LevelData::default(), tracked, outcomes, None)
    }

    fn mod_entity(id: String) -> Option<BlockEntity> {
        Some(BlockEntity::Mod(Box::new(
            sunrise_level::containers::ModBlockEntity::new(id, Default::default()),
        )))
    }

    #[test]
    #[ignore = "daily"]
    fn aborted_bulk_replacement_restores_loaned_block_entity_lease() {
        use crate::game::native_entity_refs::tests::with_game;
        use mod_api::BlockUpdateFlags;
        use sunrise_gameplay_common::game::api_values::TryIntoApi as _;
        use sunrise_gameplay_common::game::native_block_entity_read::NativeBlockEntityReadGameExt1 as _;
        use sunrise_gameplay_common::game::native_entity_refs_common::NativeEntityRefsCommonGameExt1 as _;
        use sunrise_items::items::ItemStack;

        with_game(|game| {
            game.with_turn(|game, lp| {
                lp.common
                    .lv
                    .world
                    .chunks
                    .insert((0, 0), Arc::new(Chunk::empty(0, 0)));
                let level = game.level(lp, lp.common.lv.dim().id()).unwrap();
                let state = |name| game.pack.assets.registry.default_state(name).unwrap();
                let (chest, stone, hopper) = (
                    state("minecraft:chest"),
                    state("minecraft:stone"),
                    state("minecraft:hopper"),
                );
                let to_stone = [1, 64, 0];
                let to_hopper = [2, 64, 0];
                let diamond = ItemStack::new("minecraft:diamond", 1);
                for pos in [to_stone, to_hopper] {
                    assert_eq!(
                        level.set_block(
                            &mut game.at(lp),
                            pos,
                            chest.try_into_api().unwrap(),
                            BlockUpdateFlags::NONE
                        ),
                        Ok(true)
                    );
                    lp.common
                        .lv
                        .world
                        .block_entities
                        .get_mut(&(pos[0], pos[1], pos[2]))
                        .unwrap()
                        .slots_mut()[0] = Some(diamond.clone());
                }
                let h1 = game.block_entity(lp, level, to_stone).unwrap();
                let h2 = game.block_entity(lp, level, to_hopper).unwrap();
                let (lease1, entity1) =
                    lp.common.lv.world.block_entities.take(&(1, 64, 0)).unwrap();
                let (lease2, entity2) =
                    lp.common.lv.world.block_entities.take(&(2, 64, 0)).unwrap();

                let edit = BlockEdit {
                    palette: vec![
                        stone.try_into_api().unwrap(),
                        hopper.try_into_api().unwrap(),
                    ],
                    filters: vec![],
                    runs: [(to_stone, 0), (to_hopper, 1)]
                        .into_iter()
                        .map(|([x, y, z], block)| BlockRun {
                            x,
                            y,
                            z,
                            block,
                            height: 1,
                            surface: None,
                            only: None,
                        })
                        .collect(),
                };

                game.storage_scope(lp, |game, lp, _| {
                    game.storage_scope(lp, |game, lp, _| {
                        assert_eq!(level.edit_blocks(&mut game.at(lp), &edit), Ok(2));
                        ((), true)
                    });
                    assert!(game.block_entity(lp, level, to_stone).is_none());
                    assert_ne!(game.block_entity(lp, level, to_hopper), Some(h2));
                    assert!(game.block_entity(lp, level, to_hopper).is_some());
                    ((), false)
                });

                assert_eq!(lp.common.lv.world.block(1, 64, 0), chest);
                assert_eq!(lp.common.lv.world.block(2, 64, 0), chest);
                assert!(lp.common.lv.world.block_entities.put(lease1, entity1));
                assert!(lp.common.lv.world.block_entities.put(lease2, entity2));
                assert_eq!(game.block_entity(lp, level, to_stone), Some(h1));
                assert_eq!(game.block_entity(lp, level, to_hopper), Some(h2));
                for pos in [(1, 64, 0), (2, 64, 0)] {
                    assert_eq!(
                        lp.common.lv.world.block_entities.get(&pos).unwrap().slots()[0],
                        Some(diamond.clone())
                    );
                }

                let (lease, entity) = lp.common.lv.world.block_entities.take(&(1, 64, 0)).unwrap();
                game.storage_scope(lp, |game, lp, _| {
                    assert_eq!(level.edit_blocks(&mut game.at(lp), &edit), Ok(2));
                    ((), true)
                });
                assert!(!lp.common.lv.world.block_entities.put(lease, entity));
                assert_eq!(lp.common.lv.world.block(1, 64, 0), stone);
                assert!(lp.common.lv.world.block_entities.get(&(1, 64, 0)).is_none());
            });
        });
    }

    #[test]
    #[ignore = "daily"]
    fn mixed_bulk_and_ordinary_writes_publish_only_on_outer_commit() {
        use crate::game::native_entity_refs::tests::with_game;
        use mod_api::BlockUpdateFlags;
        use sunrise_gameplay_common::game::api_values::TryIntoApi as _;
        use sunrise_gameplay_common::game::native_block_entity_read::NativeBlockEntityReadGameExt1 as _;
        use sunrise_gameplay_common::game::native_entity_refs_common::NativeEntityRefsCommonGameExt1 as _;

        with_game(|game| {
            game.with_turn(|game, lp| {
                lp.common
                    .lv
                    .world
                    .chunks
                    .insert((0, 0), Arc::new(Chunk::empty(0, 0)));
                lp.common.lv.world.block_log = Some(Vec::new());
                let level = game.level(lp, lp.common.lv.dim().id()).unwrap();
                let state = |name| game.pack.assets.registry.default_state(name).unwrap();
                let (air, stone, chest, dirt) = (
                    state("minecraft:air"),
                    state("minecraft:stone"),
                    state("minecraft:chest"),
                    state("minecraft:dirt"),
                );
                let original = [1, 64, 0];
                let new_holder = [2, 64, 0];
                let ordinary = [3, 64, 0];
                let sync = [4, 64, 0];
                for pos in [original, sync] {
                    assert_eq!(
                        level.set_block(
                            &mut game.at(lp),
                            pos,
                            chest.try_into_api().unwrap(),
                            BlockUpdateFlags::NONE
                        ),
                        Ok(true)
                    );
                }
                let holder = game.block_entity(lp, level, original).unwrap();
                let explicit = game.block_entity(lp, level, sync).unwrap();
                let edit = BlockEdit {
                    palette: vec![stone.try_into_api().unwrap(), chest.try_into_api().unwrap()],
                    filters: vec![],
                    runs: [(original, 0), (new_holder, 1)]
                        .into_iter()
                        .map(|([x, y, z], block)| BlockRun {
                            x,
                            y,
                            z,
                            block,
                            height: 1,
                            surface: None,
                            only: None,
                        })
                        .collect(),
                };
                lp.common.lv.world.modified.clear();
                lp.common.lv.world.dirty_light.clear();
                lp.common.lv.world.block_log.as_mut().unwrap().clear();

                for commit in [false, true] {
                    game.storage_scope(lp, |game, lp, _| {
                        game.storage_scope(lp, |game, lp, _| {
                            assert_eq!(level.edit_blocks(&mut game.at(lp), &edit), Ok(2));
                            ((), true)
                        });
                        assert!(game.block_entity(lp, level, original).is_none());
                        assert!(game.block_entity(lp, level, new_holder).is_some());
                        for pos in [ordinary, original] {
                            assert_eq!(
                                level.set_block(
                                    &mut game.at(lp),
                                    pos,
                                    dirt.try_into_api().unwrap(),
                                    BlockUpdateFlags::CLIENTS
                                ),
                                Ok(true)
                            );
                        }
                        assert!(lp.common.lv.world.bulk_log.is_empty());
                        assert!(lp.common.lv.world.dirty_light.is_empty());
                        assert!(lp.common.lv.world.modified.is_empty());
                        assert!(lp.common.lv.world.block_log.as_ref().unwrap().is_empty());
                        ((), commit)
                    });
                    assert_eq!(
                        lp.common.lv.world.block(1, 64, 0),
                        if commit { dirt } else { chest }
                    );
                    assert_eq!(
                        lp.common.lv.world.block(2, 64, 0),
                        if commit { chest } else { air }
                    );
                    assert_eq!(
                        lp.common.lv.world.block(3, 64, 0),
                        if commit { dirt } else { air }
                    );
                    assert_eq!(
                        game.block_entity(lp, level, original),
                        (!commit).then_some(holder)
                    );
                    assert_eq!(game.block_entity(lp, level, new_holder).is_some(), commit);
                    assert_eq!(lp.common.lv.world.modified.contains(&(0, 0)), commit);
                    assert_eq!(lp.common.lv.world.dirty_light.contains(&(0, 0)), commit);
                    assert_eq!(lp.common.lv.world.bulk_log.contains(&(0, 0)), commit);
                }
                assert_eq!(explicit.sync(&mut game.at(lp)), Ok(()));
                assert!(
                    lp.common
                        .lv
                        .world
                        .block_log
                        .as_ref()
                        .unwrap()
                        .contains(&(4, 64, 0))
                );
            });
        });
    }

    #[test]
    #[ignore = "daily"]
    fn swapped_dimension_bulk_edits_use_only_their_own_level_journal() {
        use crate::game::native_entity_refs::tests::with_game;
        use mod_api::BlockUpdateFlags;
        use sunrise_gameplay_common::game::native_entity_refs_common::NativeEntityRefsCommonGameExt1 as _;
        use sunrise_gameplay_common::game::{Dim, api_values::TryIntoApi as _};

        with_game(|game| {
            game.with_turn(|game, lp| {
                lp.common
                    .lv
                    .world
                    .chunks
                    .insert((0, 0), Arc::new(Chunk::empty(0, 0)));
                lp.common.lv.world.block_log = Some(Vec::new());
                let state = |name| game.pack.assets.registry.default_state(name).unwrap();
                let (stone, dirt, cobblestone) = (
                    state("minecraft:stone"),
                    state("minecraft:dirt"),
                    state("minecraft:cobblestone"),
                );
                let overworld = game.level(lp, "minecraft:overworld").unwrap();
                assert_eq!(
                    overworld.set_block(
                        &mut game.at(lp),
                        [1, 64, 0],
                        stone.try_into_api().unwrap(),
                        BlockUpdateFlags::NONE
                    ),
                    Ok(true)
                );
                let back = (lp.common.lv.dim() != Dim::Nether
                    && !game.common.options.execution_role.is_client())
                .then_some(lp.common.lv.dim())
                .filter(|_| game.set_root_dim(lp, Dim::Nether).is_ok())
                .expect("entered Nether");
                lp.common
                    .lv
                    .world
                    .chunks
                    .insert((0, 0), Arc::new(Chunk::empty(0, 0)));
                lp.common.lv.world.block_log = Some(Vec::new());
                let nether = game.level(lp, "minecraft:the_nether").unwrap();
                assert_eq!(
                    nether.set_block(
                        &mut game.at(lp),
                        [1, 64, 0],
                        dirt.try_into_api().unwrap(),
                        BlockUpdateFlags::NONE
                    ),
                    Ok(true)
                );
                lp.common.lv.world.modified.clear();
                lp.common.lv.world.dirty_light.clear();
                lp.common.lv.world.bulk_log.clear();
                (lp.common.lv.dim() != back && !game.common.options.execution_role.is_client())
                    .then_some(lp.common.lv.dim())
                    .filter(|_| game.set_root_dim(lp, back).is_ok())
                    .expect("entered back");
                lp.common.lv.world.modified.clear();
                lp.common.lv.world.dirty_light.clear();
                lp.common.lv.world.bulk_log.clear();

                let edit = BlockEdit {
                    palette: vec![cobblestone.try_into_api().unwrap()],
                    filters: vec![],
                    runs: vec![BlockRun {
                        x: 1,
                        y: 64,
                        z: 0,
                        block: 0,
                        height: 1,
                        surface: None,
                        only: None,
                    }],
                };

                game.storage_scope(lp, |game, lp, _| {
                    // The parked nether joins the outer transaction: its edit lands but publishes at the outermost commit.
                    assert_eq!(nether.edit_blocks(&mut game.at(lp), &edit), Ok(1));
                    let back = (lp.common.lv.dim() != Dim::Nether
                        && !game.common.options.execution_role.is_client())
                    .then_some(lp.common.lv.dim())
                    .filter(|_| game.set_root_dim(lp, Dim::Nether).is_ok())
                    .expect("entered Nether");
                    assert_eq!(lp.common.lv.world.block(1, 64, 0), cobblestone);
                    assert!(!lp.common.lv.world.modified.contains(&(0, 0)));
                    assert!(!lp.common.lv.world.bulk_log.contains(&(0, 0)));
                    // The parked overworld still has its own open frame.
                    assert_eq!(overworld.edit_blocks(&mut game.at(lp), &edit), Ok(1));
                    let parked = game
                        .server
                        .levels
                        .0
                        .home(Dim::Overworld)
                        .map(|l| &l.common.world)
                        .unwrap();
                    assert_eq!(parked.block(1, 64, 0), cobblestone);
                    assert!(parked.modified.is_empty());
                    assert!(parked.bulk_log.is_empty());

                    // A committed nested nether transaction merges into the overworld parent and aborts with it.
                    game.storage_scope(lp, |game, lp, _| {
                        let reset = BlockEdit {
                            palette: vec![stone.try_into_api().unwrap()],
                            ..edit
                        };
                        assert_eq!(nether.edit_blocks(&mut game.at(lp), &reset), Ok(1));
                        ((), true)
                    });
                    (lp.common.lv.dim() != back && !game.common.options.execution_role.is_client())
                        .then_some(lp.common.lv.dim())
                        .filter(|_| game.set_root_dim(lp, back).is_ok())
                        .expect("entered back");
                    ((), false)
                });
                assert_eq!(lp.common.lv.world.block(1, 64, 0), stone);
                assert!(lp.common.lv.world.modified.is_empty());
                assert!(lp.common.lv.world.bulk_log.is_empty());
                assert_eq!(
                    game.server
                        .levels
                        .0
                        .home(Dim::Nether)
                        .map(|l| &l.common.world)
                        .unwrap()
                        .block(1, 64, 0),
                    dirt,
                    "the aborted outer transaction rolls back the nested nether commit"
                );
            });
        });
    }

    #[test]
    fn runs_naming_entries_past_the_end_are_refused_whole() {
        let palette = [1, 0];
        let ok = resolve_runs(&edit(vec![run(1, Some(0))]), &palette, 1, |_, _, _| 0).unwrap();
        assert_eq!(
            ok,
            [Run {
                x: 1,
                z: 2,
                y0: 3,
                y1: 6,
                state: 0,
                only: Some(0),
            }]
        );
        // a bad run after a good one: nothing at all, and no height read
        let mut asked = 0;
        let mut bad = |runs| {
            resolve_runs(&edit(runs), &palette, 1, |_, _, _| {
                asked += 1;
                0
            })
        };
        assert_eq!(
            bad(vec![run(0, None), run(2, None)]),
            Err(BlockEditError::PaletteOutOfRange)
        );
        assert_eq!(
            bad(vec![run(0, None), run(u32::MAX, None)]),
            Err(BlockEditError::PaletteOutOfRange)
        );
        assert_eq!(
            bad(vec![run(0, Some(1))]),
            Err(BlockEditError::FilterOutOfRange)
        );
        assert_eq!(
            bad(vec![run(0, Some(u32::MAX))]),
            Err(BlockEditError::FilterOutOfRange)
        );
        assert_eq!(asked, 0);
    }

    #[test]
    fn a_run_counts_from_its_heightmap_read_once_a_column() {
        let mut r = run(0, None);
        r.surface = Some(Heightmap::OceanFloor);
        r.y = -2;
        let mut asked = Vec::new();
        let runs = resolve_runs(&edit(vec![r, r]), &[7], 0, |h, x, z| {
            asked.push((h, x, z));
            70
        })
        .unwrap();
        assert_eq!(asked, [(Heightmap::OceanFloor, 1, 2)]);
        assert_eq!((runs[0].y0, runs[0].y1, runs[0].state), (68, 71, 7));
        assert_eq!(runs[1], runs[0]);
        // a run far past the world's height clamps rather than wraps
        let mut high = run(0, None);
        high.y = i32::MAX;
        high.height = u32::MAX;
        let runs = resolve_runs(&edit(vec![high]), &[7], 0, |_, _, _| 0).unwrap();
        assert_eq!((runs[0].y0, runs[0].y1), (i32::MAX, i32::MAX));
    }

    #[test]
    fn a_chest_replaced_by_stone_loses_its_block_entity() {
        let mut w = world();
        w.set(1, 5, 1, BlockStateId(2)).unwrap();
        let chest = BlockEntity::for_block("minecraft:chest").expect("a chest's");
        w.block_entities.insert((1, 5, 1), chest);
        let out = w.edit_runs(
            &[Run {
                x: 1,
                z: 1,
                y0: 4,
                y1: 6,
                state: 1,
                only: None,
            }],
            |_, _| true,
            |s| s == 2,
        );
        assert_eq!(out.tracked, [((1, 5, 1), 2, 1)]);
        let (replaced, watched) = replace(
            &mut w,
            &out.tracked,
            names,
            |old, new| names(old) == names(new),
            BlockEntity::for_block,
        );
        assert!(replaced.is_empty(), "only a jukebox ends a song");
        assert!(watched.is_empty());
        assert!(w.block_entities.get(&(1, 5, 1)).is_none());
        assert_eq!(w.block(1, 5, 1).0, 1);
    }

    /// `JukeboxBlockEntity.setRemoved` alone ends a song (level event 1011).
    #[test]
    fn only_a_replaced_jukebox_ends_its_song() {
        let mut w = world();
        w.set(1, 5, 1, BlockStateId(2)).unwrap();
        w.set(1, 6, 1, BlockStateId(3)).unwrap();
        let jukebox = BlockEntity::for_block("minecraft:jukebox").expect("a jukebox's");
        w.block_entities.insert((1, 5, 1), jukebox);
        let (songs, _) = replace(
            &mut w,
            &[((1, 5, 1), 2, 1), ((1, 6, 1), 3, 1)],
            names,
            |old, new| names(old) == names(new),
            BlockEntity::for_block,
        );
        assert_eq!(songs, [([1, 5, 1], BlockStateId(2))]);
    }

    #[test]
    fn a_block_entitys_published_shapes_go_with_it_when_its_block_changes() {
        let mut w = world();
        w.set(1, 5, 1, BlockStateId(3)).unwrap();
        let mut press = sunrise_level::containers::ModBlockEntity::new(
            "machines:press".into(),
            Default::default(),
        );
        press.set_shapes(Some(Arc::new(
            sunrise_level::containers::PublishedShapes::new(mod_api::BlockEntityShapes {
                outline: vec![],
                collision: vec![[0.0, 0.0, 0.0, 1.0, 0.5, 1.0]],
            })
            .unwrap(),
        )));
        w.block_entities
            .insert((1, 5, 1), BlockEntity::Mod(Box::new(press)));
        // Another block, of the same entity type or none: the entity is made again, bare.
        let out = w.edit_runs(
            &[Run {
                x: 1,
                z: 1,
                y0: 5,
                y1: 5,
                state: 1,
                only: None,
            }],
            |_, _| true,
            |s| s == 3,
        );
        let made = |n: &str| {
            (n == "machines:press").then(|| {
                BlockEntity::Mod(Box::new(sunrise_level::containers::ModBlockEntity::new(
                    "machines:press".into(),
                    Default::default(),
                )))
            })
        };
        replace(
            &mut w,
            &out.tracked,
            names,
            |old, new| names(old) == names(new),
            made,
        );
        assert!(w.block_entities.get(&(1, 5, 1)).is_none());
    }

    #[test]
    fn a_new_block_gets_the_block_entity_made_for_it() {
        let mut w = world();
        let out = w.edit_runs(
            &[Run {
                x: 3,
                z: 3,
                y0: 10,
                y1: 10,
                state: 3,
                only: None,
            }],
            |_, _| true,
            |s| s == 3,
        );
        // a mod block's, as `Game::new_block_entity` makes it
        let made = |n: &str| {
            (n == "machines:press").then(|| {
                BlockEntity::Mod(Box::new(sunrise_level::containers::ModBlockEntity::new(
                    "machines:press".into(),
                    Default::default(),
                )))
            })
        };
        replace(
            &mut w,
            &out.tracked,
            names,
            |old, new| names(old) == names(new),
            made,
        );
        assert!(matches!(
            w.block_entities.get(&(3, 10, 3)),
            Some(BlockEntity::Mod(e)) if e.id() == "machines:press"
        ));
    }

    /// `LevelChunk.setBlockState` keeps an entity only while
    /// `BlockEntity.isValidBlockState` holds: a stale one goes for the
    /// block's own (a sculk listener spilled under a same-name write), and
    /// a fitting one survives a same-name write (a chest's items stay).
    #[test]
    fn a_kept_block_entity_must_fit_its_block() {
        let sculk = BlockEntity::for_block("minecraft:sculk_sensor").expect("a sensor's");
        let chest = BlockEntity::for_block("minecraft:chest").expect("a chest's");
        assert!(!sculk.fits("minecraft:stone"));
        assert!(chest.fits("minecraft:chest"));
        // a 27-slot container never fits a hopper's five
        assert!(!chest.fits("minecraft:hopper"));

        let mut w = world();
        w.set(1, 5, 1, BlockStateId(2)).unwrap();
        w.block_entities.insert((1, 5, 1), sculk);
        let out = w.edit_runs(
            &[Run {
                x: 1,
                z: 1,
                y0: 5,
                y1: 5,
                state: 4,
                only: None,
            }],
            |_, _| true,
            |_| true,
        );
        assert_eq!(out.tracked, [((1, 5, 1), 2, 4)]);
        replace(
            &mut w,
            &out.tracked,
            names,
            |old, new| names(old) == names(new),
            BlockEntity::for_block,
        );
        assert!(
            matches!(
                w.block_entities.get(&(1, 5, 1)),
                Some(BlockEntity::Chest(_))
            ),
            "the chest's own entity replaces the spilled sculk one"
        );

        w.set(2, 5, 1, BlockStateId(2)).unwrap();
        w.block_entities.insert((2, 5, 1), chest);
        let out = w.edit_runs(
            &[Run {
                x: 2,
                z: 1,
                y0: 5,
                y1: 5,
                state: 4,
                only: None,
            }],
            |_, _| true,
            |_| true,
        );
        assert_eq!(out.tracked, [((2, 5, 1), 2, 4)]);
        replace(
            &mut w,
            &out.tracked,
            names,
            |old, new| names(old) == names(new),
            BlockEntity::for_block,
        );
        assert!(matches!(
            w.block_entities.get(&(2, 5, 1)),
            Some(BlockEntity::Chest(_))
        ));

        // When `keeps_block_entity` allows the cross-block transition and the existing entity fits,
        // `replace_block_entities` preserves it intact (including its items).
        let mut kept_slots = vec![None; 27];
        kept_slots[0] = Some(sunrise_items::items::ItemStack::new("minecraft:diamond", 5));
        w.set(3, 5, 1, BlockStateId(2)).unwrap();
        w.block_entities
            .insert((3, 5, 1), BlockEntity::Chest(kept_slots.clone().into()));
        let out = w.edit_runs(
            &[Run {
                x: 3,
                z: 1,
                y0: 5,
                y1: 5,
                state: 4,
                only: None,
            }],
            |_, _| true,
            |_| true,
        );
        let other_names = |s: u32| -> Arc<str> {
            match s {
                2 => "minecraft:copper_chest".into(),
                4 => "minecraft:exposed_copper_chest".into(),
                _ => names(s),
            }
        };
        let (replaced, _) = replace(
            &mut w,
            &out.tracked,
            other_names,
            |old, new| old == 2 && new == 4,
            BlockEntity::for_block,
        );
        assert_eq!(
            w.block_entities.get(&(3, 5, 1)).unwrap().slots()[0],
            kept_slots[0],
            "kept cross-block transition preserves existing block entity inventory"
        );
        assert!(replaced.is_empty(), "a kept block entity is not replaced");
    }

    #[test]
    fn each_heightmap_has_its_own_height() {
        let w = columns_world();
        assert_eq!(height(&w, Heightmap::WorldSurface, 1, 1), 65);
        assert_eq!(height(&w, Heightmap::MotionBlocking, 1, 1), 65);
        assert_eq!(height(&w, Heightmap::MotionBlockingNoLeaves, 1, 1), 63);
        assert_eq!(height(&w, Heightmap::OceanFloor, 1, 1), 65);
        assert_eq!(height(&w, Heightmap::OceanFloor, 2, 2), 63);
        assert_eq!(height(&w, Heightmap::MotionBlockingNoLeaves, 2, 2), 65);
        // an empty column, and one not loaded: the bottom
        assert_eq!(height(&w, Heightmap::OceanFloor, 5, 5), -64);
        assert_eq!(height(&w, Heightmap::WorldSurface, 100, 100), -64);
    }

    #[test]
    fn column_blocks_read_air_past_the_column() {
        let w = columns_world();
        let chunk = w.chunks.get(&(0, 0)).unwrap();
        let mut out = Vec::new();
        fill_column_blocks(w.air, chunk, w.shape, 1, 1, 65, 2, 3, &mut out);
        fill_column_blocks(w.air, chunk, w.shape, 3, 3, 319, 2, 3, &mut out);
        let read: Vec<u32> = out.iter().map(|s| s.0).collect();
        // (`names` calls state 2 a chest: here it stands for leaves)
        let (leaves, stone, air) = (2, 1, 0);
        assert_eq!(
            read,
            [
                leaves, leaves, air, air, air, // (1, 1) from 63
                air, air, stone, air, air, // (3, 3) from 317: stone at 319, nothing over 319
            ]
        );
    }

    /// The Nether's build range is 0..256 inside storage padded to the overworld's: a column
    /// there starts at 0, reads air outside its range, and spans at most 256 rows.
    #[test]
    fn a_shorter_level_bounds_columns_by_its_own_range() {
        let mut w = columns_world();
        w.shape = LevelShape::NETHER;
        assert_eq!(height(&w, Heightmap::OceanFloor, 5, 5), 0);
        assert_eq!(height(&w, Heightmap::WorldSurface, 100, 100), 0);
        let chunk = w.chunks.get(&(0, 0)).unwrap();
        let mut out = Vec::new();
        // Rows -2..=2: the two below the level read air, the rest are the stone below 60.
        fill_column_blocks(w.air, chunk, w.shape, 1, 1, 1, 3, 2, &mut out);
        let read: Vec<u32> = out.iter().map(|s| s.0).collect();
        assert_eq!(read, [0, 0, 1, 1, 1]);
        assert_eq!(column_span(0, 256, w.shape.height), Some(256));
        assert_eq!(column_span(0, 257, w.shape.height), None);
    }

    #[test]
    fn column_span_matches_level_height_only() {
        assert_eq!(column_span(200, 184, 384), Some(384));
        assert_eq!(column_span(200, 185, 384), None);
        assert_eq!(column_span(0, 0, 384), None);
        assert_eq!(column_span(u32::MAX, 1, 4064), None);
    }

    #[test]
    fn each_new_block_gets_its_own_block_entity() {
        // a mod's constructor numbering its instances; stone makes none
        let written = |states: &[u32]| -> Vec<Tracked> {
            (0..)
                .zip(states)
                .map(|(x, &new)| ((x, 5, 1), 0, new))
                .collect()
        };
        let mut calls = Vec::new();
        let made = decide_block_entities(
            &mut (),
            &written(&[3, 1, 3, 1]),
            names,
            |_, _| false,
            |_, _, _| unreachable!("nothing is kept"),
            |_, _, _, _| unreachable!("nothing is kept"),
            |_, state| {
                calls.push(state);
                (state == 3)
                    .then(|| mod_entity(format!("press-{}", calls.len())))
                    .flatten()
            },
        );
        let ids: Vec<Option<&str>> = made
            .iter()
            .map(|outcome| match outcome {
                Outcome::Replaced(entity) => entity.as_ref().map(BlockEntity::id),
                Outcome::Kept => unreachable!("nothing is kept"),
            })
            .collect();
        assert_eq!(ids, [Some("press-1"), None, Some("press-3"), None]);
        assert_eq!(calls, [3, 1, 3]);
    }

    /// `LevelChunk.setBlockState` settles each write before the next: a position written twice
    /// keeps what its first write made, and the cells after it still get their own.
    #[test]
    fn a_position_written_twice_leaves_the_later_cells_their_own_block_entities() {
        let names = |s: u32| -> Arc<str> {
            match s {
                0 => "minecraft:stone",
                1 => "minecraft:copper_chest",
                2 => "minecraft:exposed_copper_chest",
                _ => "minecraft:hopper",
            }
            .into()
        };
        let copper = |s| matches!(s, 1 | 2);
        let keeps = |old, new| old == new || (copper(old) && copper(new));
        let (a, b) = ((1, 5, 1), (2, 5, 1));
        let entity = |w: &World, pos| {
            let entity = w.block_entities.get(&pos).expect("a block entity");
            (entity.id().to_owned(), entity.slots().len())
        };
        let mut w = world();
        replace(
            &mut w,
            &[(a, 0, 1), (a, 1, 2), (b, 0, 3)],
            names,
            keeps,
            BlockEntity::for_block,
        );
        assert_eq!(entity(&w, a), ("minecraft:chest".to_owned(), 27));
        assert_eq!(entity(&w, b), ("minecraft:hopper".to_owned(), 5));

        // One that goes in between is not kept by the write after it, resident or not.
        let kept = w.block_entities.generation(&a);
        replace(
            &mut w,
            &[(a, 2, 1), (b, 3, 0), (b, 0, 3)],
            names,
            keeps,
            BlockEntity::for_block,
        );
        assert_eq!(w.block_entities.generation(&a), kept);
        replace(
            &mut w,
            &[(a, 1, 0), (a, 0, 2), (b, 3, 1)],
            names,
            keeps,
            BlockEntity::for_block,
        );
        assert_ne!(w.block_entities.generation(&a), kept);
        assert_eq!(entity(&w, a), ("minecraft:chest".to_owned(), 27));
        assert_eq!(entity(&w, b), ("minecraft:chest".to_owned(), 27));
    }

    #[test]
    fn null_factories_are_cached_per_state_not_per_block_name() {
        // One block can create no BE in one state and a BE in another.
        // A cached null for the first state must not suppress the second.
        let mut calls = Vec::new();
        let made = decide_block_entities(
            &mut (),
            &[7, 8, 7, 8].map(|new| ((new as i32, 5, 1), 0, new)),
            |_| "machines:heater".into(),
            |_, _| false,
            |_, _, _| unreachable!("nothing is kept"),
            |_, _, _, _| unreachable!("nothing is kept"),
            |_, state| {
                calls.push(state);
                (state == 8)
                    .then(|| mod_entity("machines:heater".into()))
                    .flatten()
            },
        );
        assert_eq!(calls, [7, 8, 8]);
        let made: Vec<bool> = made
            .iter()
            .map(|outcome| matches!(outcome, Outcome::Replaced(Some(_))))
            .collect();
        assert_eq!(made, [false, true, false, true]);
    }
}
