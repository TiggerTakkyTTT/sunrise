//! `SpeleothemBlock` growth (pointed dripstone, sulfur spikes) and
//! `PointedDripstoneBlock` fluid transfer into cauldrons and mud.
use super::{
    LevelAccess, LevelEvent, Sim,
    classes::Class,
    states::BlockId,
    update::{above, below, rel},
};
use crate::{fluid::FluidKind, registry::BlockStateId};
use sunrise_core::{geometry::Direction, position::BlockPos, random::RandomSource};

impl<L: LevelAccess + ?Sized> Sim<'_, L> {
    fn speleothem_tag(&self, state: BlockStateId) -> bool {
        self.b
            .tag("minecraft:speleothems")
            .is_some_and(|tag| self.b.in_set(state, tag))
    }
    fn speleothem_with(&self, state: BlockStateId, direction: Direction) -> bool {
        self.speleothem_tag(state)
            && self.b.table.dir(state, self.b.props.vertical_direction) == Some(direction)
    }
    fn speleothem_is_tip(&self, state: BlockStateId, include_merged: bool) -> bool {
        if !self.speleothem_tag(state) {
            return false;
        }
        let thickness = self.b.table.text(state, self.b.props.thickness);
        thickness == "tip" || (include_merged && thickness == "tip_merge")
    }
    fn is_free_hanging_stalactite(&self, state: BlockStateId) -> bool {
        self.speleothem_with(state, Direction::Down)
            && self.b.table.text(state, self.b.props.thickness) == "tip"
            && !self.b.is_waterlogged(state)
    }
    /// `SpeleothemBlock.findBlockVertical`.
    fn find_block_vertical(
        &self,
        pos: BlockPos,
        up: bool,
        path: impl Fn(&Self, BlockPos, BlockStateId) -> bool,
        target: impl Fn(&Self, BlockStateId) -> bool,
        max_steps: i32,
    ) -> Option<BlockPos> {
        let mut current = pos;
        for _ in 1..max_steps {
            current = if up { above(current) } else { below(current) };
            let state = self.state(current);
            if target(self, state) {
                return Some(current);
            }
            if !self.is_inside_build_height(current.y) || !path(self, current, state) {
                return None;
            }
        }
        None
    }
    fn speleothem_find_tip(
        &self,
        state: BlockStateId,
        pos: BlockPos,
        max: i32,
        include_merged: bool,
    ) -> Option<BlockPos> {
        if self.speleothem_is_tip(state, include_merged) {
            return Some(pos);
        }
        let b = self.b;
        let direction = b
            .table
            .dir(state, b.props.vertical_direction)
            .unwrap_or(Direction::Up);
        let block = b.block(state);
        self.find_block_vertical(
            pos,
            direction == Direction::Up,
            |sim, _, s| {
                sim.b.is_block(s, block)
                    && sim.b.table.dir(s, sim.b.props.vertical_direction) == Some(direction)
            },
            |sim, s| sim.speleothem_is_tip(s, include_merged),
            max,
        )
    }
    /// `IcicleBlock.isStartPos`: a stalactite or stalagmite segment whose anchoring neighbor
    /// is not the same speleothem block.
    fn icicle_is_start_pos(&self, state: BlockStateId, pos: BlockPos) -> bool {
        let block = self.b.block(state);
        (self.speleothem_with(state, Direction::Down)
            && !self.b.is_block(self.above_state(pos), block))
            || (self.speleothem_with(state, Direction::Up)
                && !self.b.is_block(self.below_state(pos), block))
    }

    /// `IcicleBlock.isAboveMeltingBlock`: either 1 or 2 blocks below is in
    /// `#minecraft:melts_icicle_above`.
    fn icicle_is_above_melting_block(&self, pos: BlockPos) -> bool {
        let Some(tag) = self.b.tag("minecraft:melts_icicle_above") else {
            return false;
        };
        let one_below = self.below_state(pos);
        let two_below = self.state(pos.offset(0, -2, 0));
        self.b.in_set(one_below, tag) || self.b.in_set(two_below, tag)
    }

    /// `IcicleBlock.wouldMelt`: water-evaporating dimension, block light > 4, or above a
    /// `#minecraft:melts_icicle_above` block (within 2 blocks below).
    fn icicle_would_melt(&self, pos: BlockPos) -> bool {
        self.level.dimension_type().water_evaporates
            || self.level.block_light(pos) > 4
            || self.icicle_is_above_melting_block(pos)
    }

    /// `SpeleothemBlock.randomTick` (+ `PointedDripstoneBlock.maybeTransferFluid` + `IcicleBlock.randomTick`).
    pub(crate) fn speleothem_random_tick(&mut self, state: BlockStateId, pos: BlockPos) {
        let b = self.b;
        if b.instance_of(state, Class::Icicle)
            && !self.icicle_is_start_pos(state, pos)
            && self.icicle_would_melt(pos)
        {
            let is_stalagmite = self.speleothem_with(state, Direction::Up);
            if !is_stalagmite
                && (!self.speleothem_is_tip(state, true) || b.is_air(self.below_state(pos)))
            {
                self.spawn_falling_stalactite(pos, state);
            } else {
                self.destroy_block(pos, true, 512);
            }
            return;
        }
        if b.instance_of(state, Class::PointedDripstone) {
            let value = self.random().next_float();
            self.dripstone_transfer_fluid(state, pos, value);
        }
        let start = self.speleothem_with(state, Direction::Down)
            && !b.is_block(self.above_state(pos), b.block(state));
        if self.random().next_float() < 0.011_377_778 && start {
            self.speleothem_grow(state, pos);
        }
    }
    fn speleothem_grow(&mut self, state: BlockStateId, pos: BlockPos) {
        let b = self.b;
        let block = b.block(state);
        let data = b.data(state);
        let is_icicle = data.is(Class::Icicle);
        let mut can_grow = data
            .link
            .is_some_and(|grow_on| b.is_block(self.above_state(pos), grow_on));
        if data.is(Class::PointedDripstone) {
            let fluid = b.fluid(self.state(pos.offset(0, 2, 0)));
            can_grow &= fluid.kind() == FluidKind::Water;
        } else if is_icicle {
            can_grow &=
                !self.icicle_would_melt(pos) && self.speleothem_with(state, Direction::Down);
        }
        if !can_grow {
            return;
        }
        let max = if data.is(Class::SulfurSpike) {
            2
        } else if is_icicle {
            4
        } else {
            7
        };
        let Some(tip_pos) = self.speleothem_find_tip(state, pos, max, false) else {
            return;
        };
        let tip = self.state(tip_pos);
        if self.is_free_hanging_stalactite(tip) && self.speleothem_can_tip_grow(block, tip, tip_pos)
        {
            if is_icicle {
                // `IcicleBlock.getNaturalGrowthDirections` is `List.of(Direction.DOWN)`:
                // consume the single-element selection draw and grow downward only.
                let _ = self.random().next_int_bound(1);
                self.speleothem_grow_to(block, tip_pos, Direction::Down);
            } else if self.random().next_boolean() {
                self.speleothem_grow_to(block, tip_pos, Direction::Down);
            } else {
                self.speleothem_grow_stalagmite_below(block, tip_pos);
            }
        }
    }
    fn speleothem_unmerged_tip(
        &self,
        block: BlockId,
        state: BlockStateId,
        direction: Direction,
    ) -> bool {
        self.speleothem_is_tip(state, false)
            && self.b.table.dir(state, self.b.props.vertical_direction) == Some(direction)
            && self.b.is_block(state, block)
    }
    fn speleothem_can_tip_grow(
        &self,
        block: BlockId,
        tip: BlockStateId,
        tip_pos: BlockPos,
    ) -> bool {
        let direction = self
            .b
            .table
            .dir(tip, self.b.props.vertical_direction)
            .unwrap_or(Direction::Up);
        let grow = self.rel_state(tip_pos, direction);
        if self.b.fluid(grow).kind() != FluidKind::Empty {
            false
        } else {
            self.b.is_air(grow) || self.speleothem_unmerged_tip(block, grow, direction.opposite())
        }
    }
    fn speleothem_create(
        &mut self,
        block: BlockId,
        pos: BlockPos,
        direction: Direction,
        thickness: &str,
    ) {
        let b = self.b;
        let state = b
            .table
            .set_dir(b.default_of(block), b.props.vertical_direction, direction);
        let state = b.table.set_text(state, b.props.thickness, thickness);
        let water = self.fluid_at(pos) == crate::fluid::FluidState::WATER
            || self.fluid_at(pos).kind() == FluidKind::Water;
        self.set_block_and_update(pos, b.table.set_bool(state, b.props.waterlogged, water));
    }
    fn speleothem_grow_to(&mut self, block: BlockId, from: BlockPos, direction: Direction) {
        let b = self.b;
        let target = rel(from, direction);
        let existing = self.state(target);
        let allow_merge = !b.data(b.default_of(block)).is(Class::Icicle);
        if allow_merge && self.speleothem_unmerged_tip(block, existing, direction.opposite()) {
            let (stalactite, stalagmite) =
                if b.table.dir(existing, b.props.vertical_direction) == Some(Direction::Up) {
                    (above(target), target)
                } else {
                    (target, below(target))
                };
            self.speleothem_create(block, stalactite, Direction::Down, "tip_merge");
            self.speleothem_create(block, stalagmite, Direction::Up, "tip_merge");
        } else if b.is_air(existing) || b.is_block(existing, b.named.water) {
            self.speleothem_create(block, target, direction, "tip");
        }
    }
    fn speleothem_grow_stalagmite_below(&mut self, block: BlockId, from: BlockPos) {
        let b = self.b;
        let mut pos = from;
        for _ in 0..10 {
            pos = below(pos);
            let state = self.state(pos);
            if b.fluid(state).kind() != FluidKind::Empty {
                return;
            }
            if self.speleothem_unmerged_tip(block, state, Direction::Up)
                && self.speleothem_can_tip_grow(block, state, pos)
            {
                self.speleothem_grow_to(block, pos, Direction::Up);
                return;
            }
            if self.is_valid_speleothem_placement(block, pos, Direction::Up)
                && !self.is_water_at(below(pos))
            {
                self.speleothem_grow_to(block, below(pos), Direction::Up);
                return;
            }
            if b.data(b.default_of(block)).is(Class::PointedDripstone)
                && !self.dripstone_can_drip_through(state)
            {
                return;
            }
        }
    }
    /// `PointedDripstoneBlock.canDripThrough`.
    fn dripstone_can_drip_through(&self, state: BlockStateId) -> bool {
        let b = self.b;
        if b.is_air(state) {
            return true;
        }
        if b.solid_render(state) || b.fluid(state).kind() != FluidKind::Empty {
            return false;
        }
        // REQUIRED_SPACE_TO_DRIP_THROUGH_NON_SOLID_BLOCK = column(4, 0, 16).
        match b.collision_shape(state) {
            None => true,
            Some(shape) => {
                let column = sunrise_core::geometry::VoxelShape::from_box(
                    sunrise_core::geometry::Aabb::new(
                        sunrise_core::geometry::Vec3::new(0.375, 0.0, 0.375),
                        sunrise_core::geometry::Vec3::new(0.625, 1.0, 0.625),
                    ),
                );
                column.is_ok_and(|column| {
                    !column
                        .join_is_not_empty(shape, sunrise_core::geometry::ShapeOp::AND)
                        .unwrap_or(true)
                })
            }
        }
    }
    /// `PointedDripstoneBlock.getFluidAboveStalactite`: (position above the
    /// root, fluid, state there).
    fn dripstone_fluid_above(
        &self,
        state: BlockStateId,
        pos: BlockPos,
    ) -> Option<(BlockPos, FluidKind, BlockStateId)> {
        let b = self.b;
        if !self.speleothem_with(state, Direction::Down) {
            return None;
        }
        let block = b.block(state);
        let direction = Direction::Down;
        let root = self.find_block_vertical(
            pos,
            true,
            |sim, _, s| {
                sim.b.is_block(s, block)
                    && sim.b.table.dir(s, sim.b.props.vertical_direction) == Some(direction)
            },
            |sim, s| !sim.b.is_block(s, block),
            11,
        )?;
        let above_pos = above(root);
        let above_state = self.state(above_pos);
        let fluid = if b.is_block(above_state, b.named.mud)
            && !self.level.dimension_type().water_evaporates
        {
            FluidKind::Water
        } else {
            b.fluid(above_state).kind()
        };
        Some((above_pos, fluid, above_state))
    }
    fn dripstone_transfer_fluid(&mut self, state: BlockStateId, pos: BlockPos, value: f32) {
        let b = self.b;
        if value > 0.175_781_25 {
            return;
        }
        if !self.speleothem_with(state, Direction::Down)
            || b.is_block(self.above_state(pos), b.block(state))
        {
            return;
        }
        let Some((source_pos, fluid, source_state)) = self.dripstone_fluid_above(state, pos) else {
            return;
        };
        let probability = match fluid {
            FluidKind::Water => 0.175_781_25,
            FluidKind::Lava => 0.058_593_75,
            _ => return,
        };
        if value >= probability {
            return;
        }
        let Some(tip) = self.speleothem_find_tip(state, pos, 11, false) else {
            return;
        };
        if b.is_block(source_state, b.named.mud) && fluid == FluidKind::Water {
            self.emit(LevelEvent::BlockEvent {
                pos: source_pos,
                state: source_state,
                kind: "push_entities_up",
            });
            self.set_block_and_update(source_pos, b.default_of(b.named.clay));
            self.game_event(source_pos, "minecraft:block_change");
            self.level_event(1504, tip, 0);
        } else if let Some(cauldron) = self.dripstone_find_cauldron(tip, fluid) {
            self.level_event(1504, tip, 0);
            let delay = 50 + tip.y - cauldron.y;
            let block = b.block(self.state(cauldron));
            self.schedule_tick(cauldron, block, delay);
        }
    }
    fn cauldron_can_receive(&self, state: BlockStateId, fluid: FluidKind) -> bool {
        let b = self.b;
        let data = b.data(state);
        if data.is(Class::Cauldron) {
            true
        } else if data.is(Class::LayeredCauldron) {
            fluid == FluidKind::Water && b.is_block(state, b.named.water_cauldron)
        } else {
            false
        }
    }
    fn dripstone_find_cauldron(&self, tip: BlockPos, fluid: FluidKind) -> Option<BlockPos> {
        self.find_block_vertical(
            tip,
            false,
            |sim, _, s| sim.dripstone_can_drip_through(s),
            |sim, s| sim.cauldron_can_receive(s, fluid),
            11,
        )
    }
    /// `AbstractCauldronBlock.tick`: receive a drip from a stalactite above.
    pub(crate) fn cauldron_tick(&mut self, state: BlockStateId, pos: BlockPos) {
        let b = self.b;
        let Some(tip) = self.find_block_vertical(
            pos,
            true,
            |sim, _, s| sim.dripstone_can_drip_through(s),
            |sim, s| sim.is_free_hanging_stalactite(s),
            11,
        ) else {
            return;
        };
        let tip_state = self.state(tip);
        let fluid = self
            .dripstone_fluid_above(tip_state, tip)
            .map(|(_, f, _)| f)
            .filter(|f| matches!(*f, FluidKind::Water | FluidKind::Lava))
            .unwrap_or(FluidKind::Empty);
        if fluid == FluidKind::Empty || !self.cauldron_can_receive(state, fluid) {
            return;
        }
        let data = b.data(state);
        if data.is(Class::Cauldron) {
            let (next, event) = if fluid == FluidKind::Water {
                (b.named.water_cauldron, 1047)
            } else {
                (b.named.lava_cauldron, 1046)
            };
            let to = if fluid == FluidKind::Water { 1 } else { 3 };
            if !self
                .level
                .allow_cauldron_level_change(pos, 0, to, "dripstone")
            {
                return;
            }
            self.set_block_and_update(pos, b.default_of(next));
            self.game_event(pos, "minecraft:block_change");
            self.level_event(event, pos, 0);
        } else if data.is(Class::LayeredCauldron) {
            let level = b.table.int(state, b.props.level);
            if level < 3 {
                if !self
                    .level
                    .allow_cauldron_level_change(pos, level, level + 1, "dripstone")
                {
                    return;
                }
                self.set_block_and_update(pos, b.table.set_int(state, b.props.level, level + 1));
                self.game_event(pos, "minecraft:block_change");
                self.level_event(1047, pos, 0);
            }
        }
    }
}

#[cfg(test)]
mod icicle_tests {
    use super::super::{
        DimensionFacts, LevelAccess, LevelEvent, Ticks,
        tests::{TestLevel, fixture},
    };
    use crate::chunk::BlockState;
    use crate::registry::BlockStateId;
    use sunrise_core::{position::BlockPos, random::LevelRandom};

    fn resolve_state(name: &str, props: &[(&str, &str)]) -> BlockStateId {
        let f = fixture();
        f.registry
            .resolve(&BlockState {
                name: format!("minecraft:{name}"),
                properties: props
                    .iter()
                    .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
                    .collect(),
            })
            .unwrap_or_else(|_| panic!("missing state minecraft:{name} {props:?}"))
    }

    struct DimOverrideLevel<'a> {
        inner: &'a mut TestLevel,
        dim: DimensionFacts,
    }

    impl super::super::BlockEntityNeighbors for DimOverrideLevel<'_> {}

    impl LevelAccess for DimOverrideLevel<'_> {
        fn block_state(&self, pos: BlockPos) -> BlockStateId {
            self.inner.block_state(pos)
        }
        fn set_raw(&mut self, pos: BlockPos, state: BlockStateId) -> Option<BlockStateId> {
            self.inner.set_raw(pos, state)
        }
        fn is_loaded(&self, pos: BlockPos) -> bool {
            self.inner.is_loaded(pos)
        }
        fn random(&mut self) -> &mut LevelRandom {
            self.inner.random()
        }
        fn game_time(&self) -> i64 {
            self.inner.game_time()
        }
        fn block_light(&self, pos: BlockPos) -> i32 {
            self.inner.block_light(pos)
        }
        fn dimension_type(&self) -> &DimensionFacts {
            &self.dim
        }
        fn emit(&mut self, event: LevelEvent) {
            self.inner.emit(event);
        }
    }

    #[test]
    #[ignore = "daily"]
    fn icicle_grows_downward_only_up_to_four_without_tip_merge() {
        let f = fixture();
        let b = &f.behaviours;
        let packed_ice = resolve_state("packed_ice", &[]);
        let down_tip = resolve_state(
            "icicle",
            &[
                ("vertical_direction", "down"),
                ("thickness", "tip"),
                ("waterlogged", "false"),
            ],
        );
        let up_tip = resolve_state(
            "icicle",
            &[
                ("vertical_direction", "up"),
                ("thickness", "tip"),
                ("waterlogged", "false"),
            ],
        );

        let mut level = TestLevel::new(b);
        let mut ticks = Ticks::default();
        let ceiling = BlockPos::new(0, 70, 0);
        let root = BlockPos::new(0, 69, 0);
        let floor = BlockPos::new(0, 62, 0);
        level.set_raw(ceiling, packed_ice);
        level.set_raw(root, down_tip);
        // Solid floor below: pointed dripstone would sometimes grow a stalagmite here,
        // but icicles only grow downward (`getNaturalGrowthDirections == [DOWN]`).
        level.set_raw(floor, packed_ice);

        for _ in 0..8 {
            let root_state = level.block_state(root);
            b.sim(&mut level, &mut ticks)
                .speleothem_grow(root_state, root);
        }

        // `MAX_GROWING_LENGTH = 4`: `findTip` searches `1..4` steps from root, so a stalactite
        // up to 4 blocks long grows one more segment (y = 69..=65, final length 5) and stops before y = 64.
        let icicle_block = b.block(down_tip);
        for y in [69, 68, 67, 66, 65] {
            let s = level.block_state(BlockPos::new(0, y, 0));
            assert!(
                b.is_block(s, icicle_block),
                "expected icicle segment at y={y}"
            );
        }
        assert_eq!(level.block_state(BlockPos::new(0, 64, 0)), b.air());
        // No stalagmite ever spawned on the floor below.
        assert_eq!(level.block_state(BlockPos::new(0, 63, 0)), b.air());

        // No tip merge: place an upward icicle tip directly below a 1-block hanging icicle.
        let mut merge_level = TestLevel::new(b);
        let m_ceiling = BlockPos::new(4, 70, 0);
        let m_root = BlockPos::new(4, 69, 0);
        let m_up = BlockPos::new(4, 68, 0);
        let m_floor = BlockPos::new(4, 67, 0);
        merge_level.set_raw(m_ceiling, packed_ice);
        merge_level.set_raw(m_root, down_tip);
        merge_level.set_raw(m_up, up_tip);
        merge_level.set_raw(m_floor, packed_ice);
        b.sim(&mut merge_level, &mut ticks)
            .speleothem_grow(down_tip, m_root);
        assert_eq!(
            b.table
                .text(merge_level.block_state(m_root), b.props.thickness),
            "tip",
            "icicle downward tip must not merge"
        );
        assert_eq!(
            b.table
                .text(merge_level.block_state(m_up), b.props.thickness),
            "tip",
            "icicle upward tip must not merge"
        );
    }

    #[test]
    #[ignore = "daily"]
    fn icicle_melts_and_falls_on_water_evaporates_light_and_melting_block() {
        let f = fixture();
        let b = &f.behaviours;
        let packed_ice = resolve_state("packed_ice", &[]);
        let magma = resolve_state("magma_block", &[]);
        let down_frustum = resolve_state(
            "icicle",
            &[
                ("vertical_direction", "down"),
                ("thickness", "frustum"),
                ("waterlogged", "false"),
            ],
        );
        let down_tip = resolve_state(
            "icicle",
            &[
                ("vertical_direction", "down"),
                ("thickness", "tip"),
                ("waterlogged", "false"),
            ],
        );
        let up_frustum = resolve_state(
            "icicle",
            &[
                ("vertical_direction", "up"),
                ("thickness", "frustum"),
                ("waterlogged", "false"),
            ],
        );
        let up_tip = resolve_state(
            "icicle",
            &[
                ("vertical_direction", "up"),
                ("thickness", "tip"),
                ("waterlogged", "false"),
            ],
        );

        let setup_hanging = |x: i32| {
            let mut level = TestLevel::new(b);
            level.set_raw(BlockPos::new(x, 70, 0), packed_ice);
            level.set_raw(BlockPos::new(x, 69, 0), down_frustum);
            level.set_raw(BlockPos::new(x, 68, 0), down_tip);
            level
        };

        // 1) Block light == 4 does NOT melt; block light > 4 melts non-start tip into a falling stalactite with damage >= 6.0.
        let mut level = setup_hanging(0);
        let mut ticks = Ticks::default();
        let tip_pos = BlockPos::new(0, 68, 0);
        let root_pos = BlockPos::new(0, 69, 0);
        level.block_light.insert(tip_pos, 4);
        b.sim(&mut level, &mut ticks)
            .speleothem_random_tick(down_tip, tip_pos);
        assert_eq!(level.block_state(tip_pos), down_tip);

        // Root (start pos) does NOT melt even at light 15.
        level.block_light.insert(root_pos, 15);
        b.sim(&mut level, &mut ticks)
            .speleothem_random_tick(down_frustum, root_pos);
        assert_eq!(level.block_state(root_pos), down_frustum);

        // Non-start tip melts at light 5 and spawns FallingBlock with stalactite hurt_per_distance >= 6.0.
        level.events.clear();
        level.block_light.insert(tip_pos, 5);
        b.sim(&mut level, &mut ticks)
            .speleothem_random_tick(down_tip, tip_pos);
        assert_eq!(level.block_state(tip_pos), b.air());
        assert!(level.events.iter().any(|e| matches!(
            e,
            LevelEvent::FallingBlock {
                pos,
                state,
                hurt_per_distance: Some(d),
            } if *pos == tip_pos && *state == down_tip && *d >= 6.0
        )));

        // 2) water_evaporates melts non-start stalactite into FallingBlock.
        let mut evap_base = setup_hanging(2);
        let evap_tip = BlockPos::new(2, 68, 0);
        let mut dim = evap_base.dimension_type().clone();
        dim.water_evaporates = true;
        let mut evap = DimOverrideLevel {
            inner: &mut evap_base,
            dim,
        };
        b.sim(&mut evap, &mut ticks)
            .speleothem_random_tick(down_tip, evap_tip);
        assert_eq!(evap_base.block_state(evap_tip), b.air());
        assert!(evap_base.events.iter().any(|e| matches!(
            e,
            LevelEvent::FallingBlock {
                pos,
                hurt_per_distance: Some(d),
                ..
            } if *pos == evap_tip && *d >= 6.0
        )));

        // 3) #minecraft:melts_icicle_above (magma_block) 1 or 2 blocks below melts; 3 blocks below does not.
        for (offset, should_melt) in [(-3_i32, false), (-2, true), (-1, true)] {
            let mut mlevel = setup_hanging(6 + offset.abs());
            let mtip = BlockPos::new(6 + offset.abs(), 68, 0);
            mlevel.set_raw(mtip.offset(0, offset, 0), magma);
            b.sim(&mut mlevel, &mut ticks)
                .speleothem_random_tick(down_tip, mtip);
            if should_melt {
                assert_eq!(
                    mlevel.block_state(mtip),
                    b.air(),
                    "expected melt with magma at offset {offset}"
                );
            } else {
                assert_eq!(
                    mlevel.block_state(mtip),
                    down_tip,
                    "expected no melt with magma at offset {offset}"
                );
            }
        }

        // 4) Non-start stalagmite destroys in place rather than spawning FallingBlock.
        let mut stag = TestLevel::new(b);
        let s_floor = BlockPos::new(12, 64, 0);
        let s_root = BlockPos::new(12, 65, 0);
        let s_tip = BlockPos::new(12, 66, 0);
        stag.set_raw(s_floor, packed_ice);
        stag.set_raw(s_root, up_frustum);
        stag.set_raw(s_tip, up_tip);
        stag.block_light.insert(s_tip, 10);
        b.sim(&mut stag, &mut ticks)
            .speleothem_random_tick(up_tip, s_tip);
        assert_eq!(stag.block_state(s_tip), b.air());
        assert!(
            !stag
                .events
                .iter()
                .any(|e| matches!(e, LevelEvent::FallingBlock { .. }))
        );
    }
}
