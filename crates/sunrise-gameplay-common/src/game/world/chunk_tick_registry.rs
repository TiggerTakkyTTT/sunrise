//! A loaded chunk's scheduled ticks and the state saved beside them, given to its level
//! (`LevelChunk.registerTickContainerInLevel`), and the chunk loads a level's in-line write
//! host makes (`LevelWriteHost::load_chunk`).
use super::GameLevel;
use super::light_emission::{apply_chunk_light_emission, queue_world_light_check};
use super::piston_carry::restore_moving_piston;
use super::piston_nbt::block_entity_pos;
use crate::hoppers::HopperState;
use mod_api::ChunkLoadError;
use std::{sync::Arc, time::Duration};
use sunrise_core::{
    fast_hash::FxHashMap,
    geometry::Direction,
    nbt::Tag,
    position::{BlockPos, ChunkPos},
    ticks::ChunkTicks,
};
use sunrise_items::{blocks::BlockFacts, items::Items};
use sunrise_level::{
    chunk_streamer::{ChunkStreamer, FullColumn, full_column_ready},
    containers::BlockEntity,
    light::LightTables,
    world::World,
};
use sunrise_sim::{
    save::{float, number, text},
    tick_chunk_membership::TickChunkMembership,
};
use sunrise_world::{
    level::{LevelEvent, MovingPiston, Ticks},
    registry::BlockRegistry,
};

type ChunkKey = (i32, i32);

/// One level's tick containers and the state registered with them, borrowed to take in chunks.
pub struct ChunkTickRegistry<'a> {
    pub world: &'a mut World,
    pub ticks: &'a mut Ticks,
    pub hoppers: &'a mut FxHashMap<(i32, i32, i32), HopperState>, // LOOKUP
    pub membership: &'a mut TickChunkMembership,
    pub facts: &'a BlockFacts,
    pub items: &'a Items,
    pub registry: &'static BlockRegistry,
}

impl ChunkTickRegistry<'_> {
    /// Registers the chunks the level has not announced yet. Every load, streamed or waited for,
    /// runs this before anything else sees them, as vanilla's FULL task registers a chunk before
    /// it is handed out: a listener whose transaction writes over a saved block entity and then
    /// aborts finds its ticker in place. A chunk registered before is left as it is.
    pub fn admit_loaded(&mut self) {
        for i in 0..self.world.loaded_chunks.len() {
            let (x, z, _) = self.world.loaded_chunks[i];
            if self.world.chunks.contains_key(&(x, z)) && self.membership.admit((x, z)) {
                self.register((x, z));
            }
        }
    }

    /// Register a newly resident chunk with the tick scheduler, with the block and fluid ticks
    /// it was saved with. They are unpacked when the chunk starts ticking
    /// (`start_ticking_chunks`).
    pub fn register(&mut self, key: ChunkKey) {
        let saved = self.world.chunks.get(&key).and_then(|c| c.saved.clone());
        // Load before the first block-entity tick, including while ticks are
        // frozen. The scheduler's maps are authoritative from this point on.
        if let Some(saved) = saved.as_deref() {
            for tag in &saved.block_entities {
                let p = block_entity_pos(tag);
                if text(tag.get("id")).as_deref() == Some("minecraft:comparator")
                    && holds_comparator_entity(self.block_name(p))
                    && let Some(tag) = sunrise_game_data::block_entity_nbt::canonical(tag)
                    && let Some(Tag::Int(output)) = tag.get("OutputSignal")
                {
                    self.ticks
                        .comparator_outputs
                        .insert(BlockPos::new(p[0], p[1], p[2]), *output);
                }
            }
            for (p, tag) in &saved.block_entity_sources {
                if text(tag.get("id")).as_deref() == Some("minecraft:hopper")
                    && self.block_name([p.0, p.1, p.2]) == "minecraft:hopper"
                {
                    self.hoppers.insert(*p, HopperState::load(tag));
                }
            }
        }
        // ChunkAccess.inhabitedTime as saved.
        if let Some(Tag::Long(t)) = saved
            .as_deref()
            .and_then(|s| s.root.get_str("InhabitedTime"))
        {
            self.world.inhabited.insert(key, *t);
        }
        let (blocks, fluids) = saved.as_deref().map_or((Vec::new(), Vec::new()), |s| {
            (s.block_ticks.clone(), s.fluid_ticks.clone())
        });
        let loaded = !blocks.is_empty() || !fluids.is_empty();
        if self
            .ticks
            .add_chunk(
                ChunkPos::new(key.0, key.1),
                ChunkTicks::from_saved(blocks),
                ChunkTicks::from_saved(fluids),
            )
            .is_ok()
            && loaded
        {
            self.membership.wait(key);
        }
        // The saved list is consumed: later saves take the scheduler's ticks.
        if loaded && let Some(c) = self.world.chunks.get_mut(&key) {
            let c = Arc::make_mut(c);
            if let Some(s) = c.saved.as_mut() {
                let s = Arc::make_mut(s);
                s.block_ticks.clear();
                s.fluid_ticks.clear();
            }
        }
        // PistonMovingBlockEntity.loadAdditional: blocks saved mid-move carry
        // on moving; later saves take them from the level (#3310).
        let pistons: Vec<_> = saved.as_deref().map_or_else(Vec::new, |s| {
            s.block_entities
                .iter()
                .filter_map(|tag| self.moving_piston_from_nbt(tag))
                .collect()
        });
        if pistons.is_empty() {
            return;
        }
        for &(pos, piston) in &pistons {
            restore_moving_piston(
                self.facts,
                self.items,
                self.world,
                self.ticks,
                pos,
                piston,
                saved.as_deref(),
            );
        }
        if let Some(c) = self.world.chunks.get_mut(&key) {
            let c = Arc::make_mut(c);
            if let Some(s) = c.saved.as_mut() {
                Arc::make_mut(s).block_entities.retain(|tag| {
                    let at = block_entity_pos(tag);
                    !pistons.iter().any(|(p, _)| [p.x, p.y, p.z] == at)
                });
            }
        }
    }

    fn block_name(&self, [x, y, z]: [i32; 3]) -> &str {
        &self.facts.get(self.world.block(x, y, z)).name
    }

    /// `PistonMovingBlockEntity.loadAdditional`, for a `minecraft:piston`
    /// entity whose block is still a moving piston.
    fn moving_piston_from_nbt(&self, tag: &Tag) -> Option<(BlockPos, MovingPiston)> {
        if text(tag.get("id")).as_deref() != Some("minecraft:piston") {
            return None;
        }
        let [x, y, z] = block_entity_pos(tag);
        if self.block_name([x, y, z]) != "minecraft:moving_piston" {
            return None;
        }
        let moved_state = tag
            .get("blockState")
            .and_then(|t| sunrise_sim::entity_nbt::state_from_nbt(self.registry, t))
            .or_else(|| self.registry.default_state("minecraft:air"))?;
        let direction = usize::try_from(number(tag.get("facing")).unwrap_or(0))
            .ok()
            .and_then(|i| Direction::ALL.get(i).copied())
            .unwrap_or(Direction::Down);
        let progress = float(tag.get("progress")).unwrap_or(0.0) as f32;
        let flag = |k: &str| number(tag.get(k)).unwrap_or(0) != 0;
        Some((
            BlockPos::new(x, y, z),
            MovingPiston {
                moved_state,
                direction,
                extending: flag("extending"),
                source: flag("source"),
                progress,
                progress_o: progress,
                last_ticked: 0,
                death_ticks: 0,
                id: 0,
            },
        ))
    }
}

/// Whether the block entity of `block` is a `ComparatorBlockEntity`, vanilla's own or one a
/// mod's block accepts (`BlockEntityType.isValid`).
pub fn holds_comparator_entity(block: &str) -> bool {
    BlockEntity::type_fits("minecraft:comparator", block)
}

/// What a server level's in-line write host needs to load a chunk of the level.
pub struct LevelChunkLoader<'w> {
    pub streaming: &'w mut ChunkStreamer,
    pub membership: &'w mut TickChunkMembership,
    pub light: &'w LightTables,
}

/// The wait of one in-line load; it ends on every exit, a panic's included.
struct ColumnWait<'a> {
    streaming: &'a mut ChunkStreamer,
    world: &'a mut World,
    chunk: ChunkKey,
}

impl Drop for ColumnWait<'_> {
    fn drop(&mut self) {
        self.streaming.end_full_column(self.world, self.chunk);
    }
}

impl GameLevel<'_> {
    /// `LevelWriteHost::load_chunk` for a hook that holds the level's write host: the load of
    /// `LevelRef::load_chunk`, with the chunk's ticks registered before it returns. The level is
    /// lent to the hook, so what asks other mods waits: the `chunk_load` listeners for
    /// `LevelEvent::ChunksLoaded`, which runs when the write that runs the hook is done, and the
    /// `light_emission` of `dynamic_light` blocks for the next light update, which finds a check
    /// of each queued; their state lights the chunk until then.
    pub(in crate::game) fn native_load_chunk(
        &mut self,
        ticks: &mut Ticks,
        [x, z]: [i32; 2],
    ) -> Result<(), ChunkLoadError> {
        let chunk = (x, z);
        let Some(loader) = self
            .chunk_loader
            .as_mut()
            .filter(|_| self.native_authoritative)
        else {
            return Err(ChunkLoadError::Unloaded);
        };
        // Each pump relights, which takes the queued checks unasked: they are queued after it.
        let mut checks = Vec::new();
        let loaded = match loader.streaming.begin_full_column(self.world, chunk) {
            FullColumn::Ready => Ok(()),
            FullColumn::Refused => return Err(ChunkLoadError::Unloaded),
            FullColumn::Failed => return Err(ChunkLoadError::Failed),
            FullColumn::Pending => {
                let wait = ColumnWait {
                    streaming: &mut *loader.streaming,
                    world: &mut *self.world,
                    chunk,
                };
                loop {
                    edited_dynamic_cells(wait.world, loader.light, &mut checks);
                    let alive = wait.streaming.pump_column(wait.world);
                    light_by_state(wait.world, loader.light, &mut checks);
                    if full_column_ready(wait.world, chunk) {
                        break Ok(());
                    }
                    if wait.streaming.full_column_failed(chunk) {
                        break Err(ChunkLoadError::Failed);
                    }
                    if !alive {
                        break Err(ChunkLoadError::Unloaded);
                    }
                    wait.streaming.wait(Duration::from_millis(5));
                }
            }
        };
        for pos in checks {
            queue_world_light_check(self.world, pos);
        }
        ChunkTickRegistry {
            world: self.world,
            ticks,
            hoppers: self.positions.hoppers,
            membership: loader.membership,
            facts: self.facts,
            items: self.items,
            registry: self.registry,
        }
        .admit_loaded();
        if !self.world.loaded_chunks.is_empty() && !self.events.contains(&LevelEvent::ChunksLoaded)
        {
            self.events.push(LevelEvent::ChunksLoaded);
        }
        loaded
    }
}

/// Adds the `dynamic_light` blocks among the edits the next relight takes to `checks`.
fn edited_dynamic_cells(world: &World, light: &LightTables, checks: &mut Vec<[i32; 3]>) {
    if !light.any_dynamic() {
        return;
    }
    checks.extend(
        world
            .light_edits
            .iter()
            .map(|&((x, y, z), _, _)| [x, y, z])
            .filter(|&[x, y, z]| light.is_dynamic(world.block(x, y, z).0)),
    );
}

/// Lets the light job of each column just brought in run with its `dynamic_light` blocks at their
/// state's own light, and adds each of them to `checks`, whose parts the next update asks.
fn light_by_state(world: &mut World, light: &LightTables, checks: &mut Vec<[i32; 3]>) {
    if !light.any_dynamic() {
        return;
    }
    for i in 0..world.loaded_chunks.len() {
        let (x, z, _) = world.loaded_chunks[i];
        let Some(chunk) = world.chunks.get(&(x, z)).filter(|c| c.dynamic_pending) else {
            continue;
        };
        let cells = light.dynamic_cells(chunk, |_| true);
        apply_chunk_light_emission(world, (x, z), true, Default::default());
        checks.extend(cells.into_iter().map(|(_, pos, _)| pos));
    }
}
