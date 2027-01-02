//! Gravity blocks: `FallingBlock.tick`, `FallingBlockEntity.fall` and the
//! landing branch of `FallingBlockEntity.tick`. The falling entity itself
//! (motion, collision, entity damage) is simulated by the caller.
use super::{Behaviours, LevelAccess, LevelEvent, Sim, Ticks, classes::Class, update::below};
use crate::{fluid::FluidKind, registry::BlockStateId};
use sunrise_core::{geometry::Direction, position::BlockPos};

/// Outcome of [`Behaviours::falling_block_landed`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Landing {
    /// The block was placed at the position (concrete powder may have
    /// solidified); discard the entity.
    Placed(BlockStateId),
    /// The block could not be placed: discard the entity and, if the entity
    /// drops items, run `Fallable.onBrokenAfterFall` (the anvil's level event
    /// 1029) and spawn the block's item from the entity's position (vanilla
    /// `spawnAtLocation`).
    Broken,
    /// The landing position holds a moving piston: keep falling.
    Continue,
}

impl<L: LevelAccess + ?Sized> Sim<'_, L> {
    /// `FallingBlockEntity.fall`.
    pub(crate) fn falling_block_fall(
        &mut self,
        pos: BlockPos,
        state: BlockStateId,
        hurt_per_distance: Option<f32>,
    ) {
        let b = self.b;
        let carried = b
            .table
            .with_bool(state, b.props.waterlogged, false)
            .unwrap_or(state);
        let legacy = b.legacy_block(b.fluid(state));
        // Before the write: what the write drops takes the seeds and ids after this one's.
        let entity = self.level.construct_entity();
        self.set_block_and_update(pos, legacy);
        self.emit(LevelEvent::FallingBlock {
            pos,
            state: carried,
            hurt_per_distance,
            entity,
        });
    }
    /// `FallingBlock.tick` (and `SpeleothemBlock`'s falling stalactites).
    pub(crate) fn falling_block_tick(&mut self, pos: BlockPos, state: BlockStateId) {
        if self.is_free(self.below_state(pos)) && pos.y >= self.level.min_y() {
            self.falling_block_fall(pos, state, None);
        }
    }
    /// `SpeleothemBlock.spawnFallingStalactite`.
    pub(crate) fn spawn_falling_stalactite(&mut self, pos: BlockPos, state: BlockStateId) {
        let b = self.b;
        let p = b.props;
        let is_stalactite = |s: BlockStateId| {
            b.tag("minecraft:speleothems")
                .is_some_and(|tag| b.in_set(s, tag))
                && b.table.dir(s, p.vertical_direction) == Some(Direction::Down)
        };
        let mut fall_pos = pos;
        let mut fall_state = state;
        while is_stalactite(fall_state) {
            let thickness = b.table.text(fall_state, p.thickness);
            let tip = thickness == "tip" || thickness == "tip_merge";
            let damage = tip.then_some((1 + pos.y - fall_pos.y).max(6) as f32);
            self.falling_block_fall(fall_pos, fall_state, damage);
            if tip {
                break;
            }
            fall_pos = below(fall_pos);
            fall_state = self.state(fall_pos);
        }
    }
}

/// `DirectionalPlaceContext(level, pos, DOWN, ItemStack.EMPTY, UP)`:
/// the replacement context `FallingBlockEntity.tick` passes to `BlockState.canBeReplaced`.
/// Its `replace_clicked` is only a seed: `Sim::directional_can_place` asks the level.
pub(crate) fn landing_replace_context(pos: BlockPos) -> super::place::PlacementContext {
    super::place::PlacementContext {
        pos,
        hit_pos: pos,
        face: Direction::Up,
        hit: sunrise_core::geometry::Vec3::new(
            f64::from(pos.x) + 0.5,
            f64::from(pos.y),
            f64::from(pos.z) + 0.5,
        ),
        inside: false,
        source: super::place::PlacementSource::Directional {
            direction: Direction::Down,
        },
        item: String::new(),
        replace_clicked: true,
    }
}

impl Behaviours {
    /// Whether the block of `state` lands as soon as it meets water, off the ground too.
    pub fn is_concrete_powder(&self, state: BlockStateId) -> bool {
        self.instance_of(state, Class::ConcretePowder)
    }
    /// Whether the fluid of `state` is in the water tag: what concrete powder meets.
    pub fn holds_water(&self, state: BlockStateId) -> bool {
        self.is_water_fluid(self.fluid(state).kind())
    }
    /// The landing branch of `FallingBlockEntity.tick`, called by the caller's
    /// falling-block entity once it is on the ground (or stuck in water as
    /// concrete powder). `state` is the carried block state.
    pub fn falling_block_landed<L: LevelAccess + ?Sized>(
        &self,
        level: &mut L,
        ticks: &mut Ticks,
        pos: BlockPos,
        state: BlockStateId,
        stuck_in_water: bool,
    ) -> Landing {
        let mut sim = self.sim(level, ticks);
        let current = sim.state(pos);
        if self.is_block(current, self.named.moving_piston) {
            return Landing::Continue;
        }
        let concrete = self.instance_of(state, Class::ConcretePowder);
        // `current.canBeReplaced(context)` with the context clicking `pos` itself is exactly
        // `DirectionalPlaceContext.canPlace()`. An empty hand never asks a slab or snow
        // layer for `replacingClickedOnBlock`, so it always has an answer.
        let ctx = landing_replace_context(pos);
        let may_replace = sim.directional_can_place(&ctx) == Ok(true);
        let would_continue = sim.is_free(sim.below_state(pos)) && (!concrete || !stuck_in_water);
        let would_survive =
            sim.while_landing(pos, state, |sim| sim.can_survive(state, pos)) && !would_continue;
        if !(may_replace && would_survive) {
            return Landing::Broken;
        }
        let mut placed = state;
        // FallingBlockEntity checks the still-water fluid, rather than the
        // water tag it uses to find concrete-powder contact.
        if self.table.has(placed, self.props.waterlogged)
            && sim.fluid_at(pos).kind() == FluidKind::Water
        {
            placed = self.table.set_bool(placed, self.props.waterlogged, true);
        }
        if !sim.set_block_and_update(pos, placed) {
            return Landing::Broken;
        }
        // Fallable.onLand
        if concrete {
            if (self.holds_water(current) || sim.concrete_touches_liquid(pos))
                && let Some(solid) = self.data(state).link
            {
                sim.set_block_and_update(pos, self.default_of(solid));
            }
        } else if self.instance_of(state, Class::Anvil) {
            sim.level_event(1031, pos, 0);
        }
        Landing::Placed(sim.state(pos))
    }
}
