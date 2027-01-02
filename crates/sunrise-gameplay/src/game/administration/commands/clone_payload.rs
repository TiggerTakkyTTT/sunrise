//! `CloneCommands.clone` between reading the source and copying its block ticks: the order of
//! its writes, and the source block entity's data and components in the placed block's own.
use crate::game::commands::{R, err};
use crate::game::game_server::removes_block_entity_live;
use std::collections::VecDeque;
use sunrise_command::CommandError;
use sunrise_core::{nbt::Tag, position::BlockPos};
use sunrise_game_data::text::Text;
use sunrise_gameplay_common::game::native_hooks::SharedGameExt1 as _;
use sunrise_gameplay_common::{game::GameGameExt1 as _, hoppers::HopperState};
use sunrise_level::{fast_hash::FxHashMap, world::World};
use sunrise_world::{
    level::{LevelAccess as _, flags},
    registry::BlockStateId,
};

/// `CloneBlockInfo`: a block to copy, and the state it replaces.
struct CloneBlock {
    to: [i32; 3],
    state: BlockStateId,
    data: Option<CloneData>,
    /// `previousStateAtDestination`, from before the command's first write.
    previous: BlockStateId,
}

/// The blocks of one `/clone`, in the three lists that go in one after the other: what a block
/// of a later list hangs on is in before it, and what an earlier block's `onPlace` does to a
/// later cell is done before that cell's block is in.
#[derive(Default)]
pub(in crate::game::server_side) struct CloneBlocks {
    /// No block entity, and a solid render or a full collision shape.
    solid: Vec<CloneBlock>,
    with_entity: Vec<CloneBlock>,
    other: Vec<CloneBlock>,
    /// The source cells in the order a move clears them: the last of `other` first.
    clear: VecDeque<[i32; 3]>,
}

impl CloneBlocks {
    /// Every block, in placement order.
    fn iter(&self) -> impl DoubleEndedIterator<Item = &CloneBlock> + Clone {
        (self.solid.iter())
            .chain(&self.with_entity)
            .chain(&self.other)
    }
    /// What the destination holds now, for the notices of the end.
    pub(in crate::game::server_side) fn read_destination(&mut self, world: &World) {
        let lists = [&mut self.solid, &mut self.with_entity, &mut self.other];
        for block in lists.into_iter().flatten() {
            block.previous = world.block(block.to[0], block.to[1], block.to[2]);
        }
    }
}

/// What `/clone` takes from a block entity.
struct CloneData {
    tag: Tag,
    /// Sunrise's own, which no block entity data shows.
    stack_limit: Option<u32>,
    /// A hopper's `TransferCooldown`, which `tag` holds for the vanilla block only.
    hopper_cooldown: Option<i32>,
}

impl CloneBlock {
    fn new(to: [i32; 3], state: BlockStateId, data: Option<CloneData>) -> Self {
        Self {
            to,
            state,
            data,
            previous: state,
        }
    }
}

/// The flags of a placed block; a barrier always goes in with the strict ones.
fn clone_flags(strict: bool) -> i32 {
    let skipped = if strict {
        flags::UPDATE_SKIP_ALL_SIDEEFFECTS
    } else {
        0
    };
    flags::UPDATE_CLIENTS | skipped
}

impl crate::game::ServerGame<'_> {
    /// Adds the block at `from` to the list `CloneCommands` puts it in.
    pub(in crate::game::server_side) fn collect_clone_block(
        &mut self,
        lp: &mut crate::game::server_side::ServerTurn,
        blocks: &mut CloneBlocks,
        from: [i32; 3],
        to: [i32; 3],
    ) {
        self.ensure_stateful_entity_table(lp);
        let state = lp.common.lv.world.block(from[0], from[1], from[2]);
        let entities = &lp.common.lv.world.block_entities;
        let entityless = entities.entityless(state.0)
            && !self.common.res.facts().get(state).block_entity
            && !entities.contains_key(&(from[0], from[1], from[2]))
            && lp.common.lv.block_ticks.moving_pistons.is_empty();
        let data = (!entityless).then(|| self.clone_data(lp, from)).flatten();
        // `getBlockEntity` makes the one a block should have and does not, which a factory that
        // reads the state may answer with none.
        let has_entity = data.is_some()
            || !(lp.common.lv.world.block_entities).stateful_entity(state.0)
                && self.common.res.facts().get(state).block_entity
            || self.new_block_entity_for_state(lp, state).is_some();
        let facts = self.common.res.facts().get(state);
        let list = if has_entity {
            &mut blocks.with_entity
        } else if facts.solid_render || facts.full_collision {
            &mut blocks.solid
        } else {
            blocks.clear.push_front(from);
            blocks.other.push(CloneBlock::new(to, state, None));
            return;
        };
        list.push(CloneBlock::new(to, state, data));
        blocks.clear.push_back(from);
    }
    /// A move's source: every block a barrier first, then air.
    pub(in crate::game::server_side) fn clear_clone_source(
        &mut self,
        lp: &mut crate::game::server_side::ServerTurn,
        blocks: &CloneBlocks,
        strict: bool,
    ) -> R<()> {
        let air = lp.common.lv.world.air;
        let cells = blocks.clear.iter().map(|&from| (from, air));
        if self.only_stores_clone(lp, cells.clone())? {
            self.store_clone_blocks(lp, cells)?;
            return Ok(());
        }
        self.set_clone_barriers(lp, blocks.clear.iter().copied())?;
        let flags = if strict {
            clone_flags(strict)
        } else {
            flags::UPDATE_ALL
        };
        self.set_clone_blocks(lp, cells, flags)?;
        Ok(())
    }
    /// Places the blocks and tells their neighbours; how many `Level.setBlock` calls placed one.
    pub(in crate::game::server_side) fn place_clone_blocks(
        &mut self,
        lp: &mut crate::game::server_side::ServerTurn,
        mut blocks: CloneBlocks,
        strict: bool,
    ) -> R<i32> {
        if blocks.with_entity.is_empty() {
            let placed = blocks.iter().map(|block| (block.to, block.state));
            let replaced = blocks.iter().map(|block| (block.to, block.previous));
            if self.only_stores_clone(lp, placed.clone().chain(replaced))? {
                return self.store_clone_blocks(lp, placed);
            }
        }
        let flags = clone_flags(strict);
        self.set_clone_barriers(lp, blocks.iter().rev().map(|block| block.to))?;
        let count = self.set_clone_blocks(
            lp,
            blocks.iter().map(|block| (block.to, block.state)),
            flags,
        )?;
        for block in &mut blocks.with_entity {
            if let Some(data) = block.data.take() {
                self.load_clone_data(lp, block.to, data);
            }
            // A block `onPlace` turned into another is replaced, and drops what it holds.
            self.process_clone_events(lp)?;
            let [x, y, z] = block.to;
            if lp.common.lv.world.block(x, y, z) != block.state {
                self.set_clone_blocks(lp, std::iter::once((block.to, block.state)), flags)?;
            }
        }
        if !strict {
            let mut blocks = blocks.iter().rev().peekable();
            while blocks.peek().is_some() {
                self.with_level(lp, |b, level, ticks| {
                    for block in blocks.by_ref() {
                        let [x, y, z] = block.to;
                        let at = BlockPos::new(x, y, z);
                        b.update_neighbours_on_block_set(level, ticks, at, block.previous);
                        if level.has_unsettled_effects() {
                            break;
                        }
                    }
                });
                self.process_clone_events(lp)?;
            }
        }
        Ok(count)
    }
    /// Whether writing `cells` only stores blocks: the states they name, the ones they replace and
    /// every cell beside them leave the barriers unseen, and the updates unanswered.
    fn only_stores_clone(
        &mut self,
        lp: &mut crate::game::server_side::ServerTurn,
        cells: impl Iterator<Item = ([i32; 3], BlockStateId)>,
    ) -> R<bool> {
        let barrier = self.clone_barrier()?;
        Ok(self.with_level(lp, |b, level, _| {
            if level.redstone_experiments() {
                return false;
            }
            let mut known = FxHashMap::from_iter([(barrier, b.only_stored(level, barrier))]); // LOOKUP
            let mut only_stored =
                |state| *(known.entry(state)).or_insert_with(|| b.only_stored(level, state));
            let (mut lo, mut hi) = ([i32::MAX; 3], [i32::MIN; 3]);
            for (pos, state) in cells {
                if !only_stored(state) {
                    return false;
                }
                for axis in 0..3 {
                    lo[axis] = lo[axis].min(pos[axis] - 1);
                    hi[axis] = hi[axis].max(pos[axis] + 1);
                }
            }
            if lo[1] > hi[1] {
                return true;
            }
            const EDGE: i32 = 30_000_000;
            let world = &*level.world;
            lo[1] >= level.min_y()
                && hi[1] < level.max_y()
                && lo[0].min(lo[2]) >= -EDGE
                && hi[0].max(hi[2]) < EDGE
                && only_stored(barrier)
                && (!world.may_hold(lo, hi, |state| !only_stored(state))
                    || (lo[0]..=hi[0]).all(|x| {
                        (lo[2]..=hi[2]).all(|z| {
                            let column = world.chunk_at(x >> 4, z >> 4);
                            (lo[1]..=hi[1])
                                .all(|y| only_stored(world.block_with_chunk(x, y, z, column)))
                        })
                    }))
        }))
    }
    /// The barriers and the blocks over them in one write a cell, for `only_stores_clone` cells;
    /// how many `Level.setBlock` calls placed one.
    fn store_clone_blocks(
        &mut self,
        lp: &mut crate::game::server_side::ServerTurn,
        cells: impl Iterator<Item = ([i32; 3], BlockStateId)> + Clone,
    ) -> R<i32> {
        let barrier = self.clone_barrier()?;
        self.sculk_prepare(lp);
        for (pos, _) in cells.clone() {
            self.drop_block_entity(lp, pos);
        }
        let count = self.with_level(lp, |_, level, _| {
            let mut count = 0;
            for (pos, state) in cells {
                let stored = level
                    .world
                    .replace_through(pos, barrier, state, level.sculk_watched);
                let Ok(previous) = stored else {
                    continue;
                };
                if state != barrier || previous != barrier {
                    level.send_block_updated(BlockPos::new(pos[0], pos[1], pos[2]));
                }
                count += i32::from(state != barrier);
            }
            count
        });
        self.process_clone_events(lp)?;
        Ok(count)
    }
    fn clone_barrier(&self) -> R<BlockStateId> {
        let registry = self.common.pack.assets.registry;
        (registry.default_state("minecraft:barrier"))
            .ok_or_else(|| err("commands.clone.failed", &[]))
    }
    /// Makes every cell a barrier with no side effect, its block entity gone and nothing dropped.
    fn set_clone_barriers(
        &mut self,
        lp: &mut crate::game::server_side::ServerTurn,
        cells: impl Iterator<Item = [i32; 3]>,
    ) -> R<()> {
        let barrier = self.clone_barrier()?;
        self.ensure_stateful_entity_table(lp);
        self.sculk_prepare(lp);
        let cells: Vec<_> = cells.collect();
        for &pos in &cells {
            self.drop_block_entity(lp, pos);
        }
        self.with_level(lp, |b, level, ticks| {
            for [x, y, z] in cells {
                b.set_block(
                    level,
                    ticks,
                    BlockPos::new(x, y, z),
                    barrier,
                    clone_flags(true),
                );
            }
        });
        self.process_clone_events(lp)
    }
    /// `Level.setBlock` on each cell in order, with the new block's own block entity in place
    /// after it; how many placed one. One level serves every write until one leaves something
    /// to settle with the server at hand, which happens before the next.
    fn set_clone_blocks(
        &mut self,
        lp: &mut crate::game::server_side::ServerTurn,
        cells: impl Iterator<Item = ([i32; 3], BlockStateId)>,
        flags: i32,
    ) -> R<i32> {
        self.sculk_prepare(lp);
        let mut cells = cells.peekable();
        let mut count = 0;
        while cells.peek().is_some() {
            let last = self.with_level(lp, |b, level, ticks| {
                let mut last = None;
                while let Some((pos, state)) = cells.next_if(|&(pos, state)| {
                    !removes_block_entity_live(b, level.facts, level.world, pos, state, flags)
                }) {
                    let [x, y, z] = pos;
                    let previous = level.world.block(x, y, z);
                    let changed = b.set_block(level, ticks, BlockPos::new(x, y, z), state, flags);
                    let landed = level.world.block(x, y, z);
                    if !level.world.block_entities.entityless(landed.0) {
                        level.finish_native_block(pos, previous, state, changed);
                    }
                    count += i32::from(changed);
                    last = Some(pos);
                    let sculk = level.sculk_watched.get(landed.0 as usize) == Some(&true);
                    if sculk || level.has_unsettled_effects() {
                        break;
                    }
                }
                last
            });
            let pos = match last {
                Some(pos) => pos,
                None => {
                    let Some((pos, state)) = cells.next() else {
                        break;
                    };
                    count += i32::from(self.set_block_live(lp, pos, state, flags, true));
                    pos
                }
            };
            self.process_clone_events(lp)?;
            let landed = lp.common.lv.world.block(pos[0], pos[1], pos[2]);
            self.sculk_place_entity(lp, landed);
        }
        Ok(count)
    }
    fn process_clone_events(&mut self, lp: &mut crate::game::server_side::ServerTurn) -> R<()> {
        self.server_process_level_events(lp)
            .map_err(|e| CommandError::new(Text::literal(e.to_string())))
    }
    fn clone_data(
        &self,
        lp: &crate::game::server_side::ServerTurn,
        pos: [i32; 3],
    ) -> Option<CloneData> {
        let key = (pos[0], pos[1], pos[2]);
        Some(CloneData {
            tag: self.block_entity_nbt(lp, pos)?,
            stack_limit: lp.common.lv.world.container_stack_limit(key),
            hopper_cooldown: (self.is_hopper(lp, pos)).then(|| self.hopper_cooldown(lp, key)),
        })
    }
    fn is_hopper(&self, lp: &crate::game::server_side::ServerTurn, pos: [i32; 3]) -> bool {
        let name = self.common.data_block_name(&lp.common, pos);
        sunrise_game_data::block_entity_types::factory_block(&name) == "minecraft:hopper"
    }
    /// `loadCustomOnly`, then `setComponents`, on the block entity of the block now at `pos`.
    fn load_clone_data(
        &mut self,
        lp: &mut crate::game::server_side::ServerTurn,
        pos: [i32; 3],
        data: CloneData,
    ) {
        let key = (pos[0], pos[1], pos[2]);
        let CloneData {
            tag,
            stack_limit,
            hopper_cooldown,
        } = data;
        self.load_block_entity_tag(lp, pos, tag);
        if let Some(cooldown) = hopper_cooldown
            && self.is_hopper(lp, pos)
        {
            (lp.lv.hoppers).insert(key, HopperState::with_cooldown(cooldown));
        }
        let world = &mut lp.common.lv.world;
        if let Some(limit) = stack_limit
            && world.block_entities.contains_key(&key)
        {
            world.set_container_stack_limit(key, limit);
        }
    }
}
