//! Minecraft 26.4's branched, water-filled Ice Caves crevasse feature.
use super::{
    DecodeError, Object,
    block_feature::FeatureBlockBindings,
    block_predicate::BlockPredicate,
    feature::{FeatureBlocks, FeatureWorld},
    placement::{PlacementContext, PlacementQueryError},
    required,
    state_provider::{
        BlockStateProvider, StateProviderBindings, StateProviderCatalog, StateProviderError,
    },
    value_provider::IntProvider,
};
use crate::fluid::FluidKind;
use crate::registry::BlockStateId;
use std::collections::{BTreeMap, BTreeSet};
use sunrise_core::random::{InvalidBound, RandomSource};

#[derive(Clone, Debug)]
pub struct CrevasseFeature {
    max_width: i32,
    max_length: i32,
    min_footprint: usize,
    cursor_surface_search_range: i32,
    column_surface_search_range: i32,
    twistiness: f32,
    tapering: f32,
    turn_factor: f32,
    carve_depth: IntProvider,
    fill_depth: IntProvider,
    surface_block: BlockStateProvider,
    fill_block: BlockStateProvider,
    carvable_blocks: BlockPredicate,
    acceptable_barrier: BlockPredicate,
    air_blocks: BTreeSet<BlockStateId>, // LOOKUP
}

#[derive(Debug)]
pub enum CrevasseError<E> {
    World(E),
    Query(PlacementQueryError),
    Provider(StateProviderError<E>),
    Random(InvalidBound),
}
impl<E: std::fmt::Display> std::fmt::Display for CrevasseError<E> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::World(e) => e.fmt(f),
            Self::Query(e) => e.fmt(f),
            Self::Provider(e) => e.fmt(f),
            Self::Random(e) => e.fmt(f),
        }
    }
}
impl<E: std::error::Error + 'static> std::error::Error for CrevasseError<E> {}

#[derive(Clone, Copy, Debug)]
struct CarveColumn {
    surface: [i32; 3],
    original_surface: BlockStateId,
    depth: i32,
}
impl CarveColumn {
    fn bottom_y(self) -> i32 {
        self.surface[1].wrapping_sub(self.depth)
    }
    fn contains_y(self, y: i32) -> bool {
        y >= self.bottom_y() && y <= self.surface[1]
    }
}

impl CrevasseFeature {
    pub(crate) fn decode(
        json: &str,
        bindings: &FeatureBlockBindings<'_>,
        depth: usize,
        remaining: &mut usize,
    ) -> Result<Self, DecodeError> {
        if depth > 128 || *remaining == 0 {
            return Err(DecodeError::Field("crevasse depth or feature nodes"));
        }
        *remaining -= 1;
        let object: Object = serde_json::from_str(json)?;
        let int = |name: &'static str, low: i32, high: i32| {
            super::int_range(required(&object, name)?, name, low, high)
        };
        let float = |name: &'static str, low: f32, high: f32| -> Result<f32, DecodeError> {
            let raw = required(&object, name)?;
            let value = super::number_text(raw)?
                .parse::<f32>()
                .map_err(|_| DecodeError::Field(name))?;
            if !value.is_finite() || value < low || value > high {
                return Err(DecodeError::Field(name));
            }
            Ok(value)
        };
        let (state_bindings, catalog, _) = bindings
            .simple_blocks
            .as_ref()
            .ok_or(DecodeError::Field("crevasse provider bindings"))?;
        let carve_depth =
            IntProvider::decode(required(&object, "carve_depth")?, depth + 1, remaining)?;
        let fill_depth =
            IntProvider::decode(required(&object, "fill_depth")?, depth + 1, remaining)?;
        if carve_depth.bounds()[0] < 1 || fill_depth.bounds()[0] < 1 {
            return Err(DecodeError::Field("crevasse positive depth providers"));
        }
        let state_provider = |name: &'static str,
                              bindings: &StateProviderBindings<'_>,
                              catalog: &StateProviderCatalog,
                              remaining: &mut usize| {
            catalog.provider_with_budget(
                required(&object, name)?.get(),
                bindings,
                depth + 1,
                remaining,
            )
        };
        let surface_block = state_provider("surface_block", state_bindings, catalog, remaining)?;
        let fill_block = state_provider("fill_block", state_bindings, catalog, remaining)?;
        let carvable_blocks = BlockPredicate::decode_with_blocks(
            required(&object, "carvable_blocks")?.get(),
            depth + 1,
            remaining,
            Some(bindings),
        )?;
        let acceptable_barrier = BlockPredicate::decode_with_blocks(
            required(&object, "acceptable_barrier")?.get(),
            depth + 1,
            remaining,
            Some(bindings),
        )?;
        Ok(Self {
            max_width: int("max_width", 2, 8)?,
            max_length: int("max_length", 4, 16)?,
            min_footprint: int("min_footprint", 1, 32)? as usize,
            cursor_surface_search_range: int("cursor_surface_search_range", 1, i32::MAX)?,
            column_surface_search_range: int("column_surface_search_range", 1, i32::MAX)?,
            twistiness: float("twistiness", 0.0, 16.0)?,
            tapering: float("tapering", 0.0, 1.0)?,
            turn_factor: float("turn_factor", 0.0, 1.0)?,
            carve_depth,
            fill_depth,
            surface_block,
            fill_block,
            carvable_blocks,
            acceptable_barrier,
            air_blocks: BTreeSet::from(bindings.air_states()), // LOOKUP
        })
    }

    fn carvable<W: FeatureWorld + PlacementContext>(
        &self,
        world: &mut W,
        position: [i32; 3],
    ) -> Result<bool, CrevasseError<W::Error>> {
        self.carvable_blocks
            .test(world, position)
            .map_err(CrevasseError::Query)
    }

    fn find_surface<W: FeatureWorld + PlacementContext>(
        &self,
        world: &mut W,
        center: [i32; 3],
        search_range: i32,
    ) -> Result<Option<([i32; 3], BlockStateId)>, CrevasseError<W::Error>> {
        let mut y = center[1].wrapping_add(search_range / 2);
        let min_y = world
            .min_y()
            .map_err(CrevasseError::Query)?
            .max(y.wrapping_sub(search_range));
        let above = world
            .block([center[0], y.wrapping_add(1), center[2]])
            .map_err(CrevasseError::World)?;
        let mut above_is_air = self.air_blocks.contains(&above);
        while y >= min_y {
            let position = [center[0], y, center[2]];
            let state = world.block(position).map_err(CrevasseError::World)?;
            if self.carvable(world, position)? && above_is_air {
                return Ok(Some((position, state)));
            }
            above_is_air = self.air_blocks.contains(&state);
            y = y.wrapping_sub(1);
        }
        Ok(None)
    }

    fn append_branch<W: FeatureWorld + PlacementContext, R: RandomSource>(
        &self,
        world: &mut W,
        random: &mut R,
        origin: [i32; 3],
        branch_length: i32,
        carve_depth: i32,
        mut yaw: f32,
        columns: &mut BTreeMap<(i32, i32), CarveColumn>, // ORDER: columns are carved x then z.
    ) -> Result<(), CrevasseError<W::Error>> {
        let mut cursor_x = f64::from(origin[0]);
        let mut cursor_z = f64::from(origin[2]);
        let mut previous_surface_y = origin[1];
        let mut yaw_acceleration = 0.0_f32;
        for step in 0..branch_length {
            cursor_x += sunrise_core::jmath::cos(f64::from(yaw));
            cursor_z += sunrise_core::jmath::sin(f64::from(yaw));
            let turn_direction = random.next_gaussian() as f32;
            let turn_magnitude = random.next_float();
            let half_acceleration = yaw_acceleration * 0.5;
            yaw_acceleration =
                half_acceleration + turn_direction * turn_magnitude * self.twistiness;
            yaw += yaw_acceleration * self.turn_factor;

            let block_x = sunrise_core::mth::floor(cursor_x);
            let block_z = sunrise_core::mth::floor(cursor_z);
            let Some((cursor_surface, _)) = self.find_surface(
                world,
                [block_x, previous_surface_y, block_z],
                self.cursor_surface_search_range,
            )?
            else {
                continue;
            };
            let progress = step as f32 / branch_length as f32;
            let taper = 1.0 - progress * self.tapering;
            let radius = (self.max_width as f32 * 0.5 * taper).max(0.5);
            let radius_squared = radius * radius;
            let max_depth = ((carve_depth as f32 * taper) as i32).max(1);
            let expanded_radius = sunrise_core::mth::ceil(f64::from(radius));
            for x in block_x.wrapping_sub(expanded_radius)..=block_x.wrapping_add(expanded_radius) {
                for z in
                    block_z.wrapping_sub(expanded_radius)..=block_z.wrapping_add(expanded_radius)
                {
                    let dx = x.wrapping_sub(block_x);
                    let dz = z.wrapping_sub(block_z);
                    if (dx.wrapping_mul(dx).wrapping_add(dz.wrapping_mul(dz)) as f32)
                        > radius_squared
                    {
                        continue;
                    }
                    if columns.contains_key(&(x, z)) {
                        continue;
                    }
                    let Some((surface, original_surface)) = self.find_surface(
                        world,
                        [x, cursor_surface[1], z],
                        self.column_surface_search_range,
                    )?
                    else {
                        continue;
                    };
                    let mut depth = 1;
                    let mut test_y = surface[1].wrapping_sub(1);
                    while depth < max_depth && self.carvable(world, [x, test_y, z])? {
                        depth += 1;
                        test_y = test_y.wrapping_sub(1);
                    }
                    columns.insert(
                        (x, z),
                        CarveColumn {
                            surface,
                            original_surface,
                            depth: depth - 1,
                        },
                    );
                }
            }
            previous_surface_y = cursor_surface[1];
        }
        Ok(())
    }

    fn has_steep_neighbor(
        columns: &BTreeMap<(i32, i32), CarveColumn>,
        key: (i32, i32),
        column: CarveColumn,
    ) -> bool {
        HORIZONTAL_DIRECTIONS.into_iter().any(|direction| {
            let neighbor = offset_key(key, direction);
            columns.get(&neighbor).is_some_and(|other| {
                column.surface[1]
                    .wrapping_sub(other.surface[1])
                    .wrapping_abs()
                    > 1
            })
        })
    }

    fn remove_disconnected_columns(
        columns: &mut BTreeMap<(i32, i32), CarveColumn>,
        origin: [i32; 3],
    ) {
        let origin_key = (origin[0], origin[2]);
        let Some(&origin_column) = columns.get(&origin_key) else {
            columns.clear();
            return;
        };
        if Self::has_steep_neighbor(columns, origin_key, origin_column) {
            columns.clear();
            return;
        }

        let mut connected = Vec::new();
        let mut processed = BTreeSet::new(); // LOOKUP
        connected.push((origin_key, origin_column));
        processed.insert(origin_key);
        let mut index = 0;
        while index < connected.len() {
            let (key, _) = connected[index];
            index += 1;
            for direction in HORIZONTAL_DIRECTIONS {
                let neighbor_key = offset_key(key, direction);
                let Some(&neighbor) = columns.get(&neighbor_key) else {
                    continue;
                };
                if !processed.contains(&neighbor_key)
                    && !Self::has_steep_neighbor(columns, neighbor_key, neighbor)
                {
                    connected.push((neighbor_key, neighbor));
                    processed.insert(neighbor_key);
                }
            }
        }
        columns.clear();
        columns.extend(connected);
    }

    fn side_fluid<W: FeatureWorld + PlacementContext>(
        world: &mut W,
        position: [i32; 3],
    ) -> Result<bool, CrevasseError<W::Error>> {
        for direction in HORIZONTAL_DIRECTIONS {
            let neighbor = offset(position, direction);
            if world
                .fluid_state(neighbor)
                .map_err(CrevasseError::Query)?
                .kind()
                != FluidKind::Empty
            {
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn same_block<W: PlacementContext>(
        world: &W,
        a: BlockStateId,
        b: BlockStateId,
    ) -> Result<bool, PlacementQueryError> {
        let registry = world
            .block_registry()
            .ok_or(PlacementQueryError::Unavailable)?;
        let a = registry.state(a).ok_or(PlacementQueryError::Unavailable)?;
        let b = registry.state(b).ok_or(PlacementQueryError::Unavailable)?;
        Ok(a.name == b.name)
    }

    fn seal_external_sides<W: FeatureWorld + PlacementContext>(
        &self,
        world: &mut W,
        columns: &BTreeMap<(i32, i32), CarveColumn>,
        column: CarveColumn,
        position: [i32; 3],
        placement_block: BlockStateId,
    ) -> Result<(), CrevasseError<W::Error>> {
        for direction in HORIZONTAL_DIRECTIONS {
            let neighbor_pos = offset(position, direction);
            if self
                .acceptable_barrier
                .test(world, neighbor_pos)
                .map_err(CrevasseError::Query)?
            {
                continue;
            }
            let neighbor_column = columns.get(&(neighbor_pos[0], neighbor_pos[2]));
            if neighbor_column.is_some_and(|neighbor| neighbor.contains_y(position[1])) {
                continue;
            }
            let neighbor_state = world.block(neighbor_pos).map_err(CrevasseError::World)?;
            if !Self::same_block(world, neighbor_state, placement_block)
                .map_err(CrevasseError::Query)?
            {
                world
                    .set_block(neighbor_pos, column.original_surface, 2)
                    .map_err(CrevasseError::World)?;
            }
        }
        Ok(())
    }

    fn seal_filled_bottom<W: FeatureWorld + PlacementContext>(
        &self,
        world: &mut W,
        column: CarveColumn,
        position: [i32; 3],
        fill_state: BlockStateId,
    ) -> Result<(), CrevasseError<W::Error>> {
        let below = [position[0], position[1].wrapping_sub(1), position[2]];
        if !self
            .acceptable_barrier
            .test(world, below)
            .map_err(CrevasseError::Query)?
        {
            let state = world.block(below).map_err(CrevasseError::World)?;
            if !Self::same_block(world, state, fill_state).map_err(CrevasseError::Query)? {
                world
                    .set_block(below, column.original_surface, 2)
                    .map_err(CrevasseError::World)?;
            }
        }
        Ok(())
    }

    fn carve_column<W: FeatureWorld + PlacementContext, R: RandomSource>(
        &self,
        world: &mut W,
        random: &mut R,
        columns: &BTreeMap<(i32, i32), CarveColumn>,
        column: CarveColumn,
        fill_level: i32,
        air: BlockStateId,
    ) -> Result<(), CrevasseError<W::Error>> {
        let bottom_y = column.bottom_y();
        let mut position = column.surface;
        let mut carved_any_block = false;
        while position[1] >= bottom_y {
            let fill_state = self
                .fill_block
                .get_optional_state(world, random, position)
                .map_err(CrevasseError::Provider)?;
            let should_fill = fill_state.is_some() && position[1] <= fill_level;
            if !should_fill && Self::side_fluid(world, position)? {
                break;
            }
            let state = if should_fill {
                fill_state.unwrap()
            } else {
                air
            };
            self.seal_external_sides(world, columns, column, position, state)?;
            world
                .set_block(position, state, 2)
                .map_err(CrevasseError::World)?;
            if should_fill && position[1] == bottom_y {
                self.seal_filled_bottom(world, column, position, state)?;
            }
            carved_any_block = true;
            position[1] = position[1].wrapping_sub(1);
        }
        if carved_any_block
            && let Some(surface) = self
                .surface_block
                .get_optional_state(world, random, column.surface)
                .map_err(CrevasseError::Provider)?
        {
            world
                .set_block(column.surface, surface, 2)
                .map_err(CrevasseError::World)?;
        }
        Ok(())
    }

    pub fn place<W: FeatureWorld + PlacementContext>(
        &self,
        world: &mut W,
        random: &mut impl RandomSource,
        origin: [i32; 3],
        blocks: FeatureBlocks,
    ) -> Result<bool, CrevasseError<W::Error>> {
        let carve_depth = self
            .carve_depth
            .sample(random)
            .map_err(CrevasseError::Random)?;
        if origin[1]
            <= world
                .min_y()
                .map_err(CrevasseError::Query)?
                .wrapping_add(carve_depth)
        {
            return Ok(false);
        }
        let branch_length = self.max_length / 2;
        let yaw = random.next_float() * (std::f64::consts::PI * 2.0) as f32;
        let fill_depth = self
            .fill_depth
            .sample(random)
            .map_err(CrevasseError::Random)?;
        let mut columns = BTreeMap::new(); // ORDER: vanilla carves x, then z.
        for direction in 0..2 {
            self.append_branch(
                world,
                random,
                origin,
                branch_length,
                carve_depth,
                yaw + direction as f32 * std::f64::consts::PI as f32,
                &mut columns,
            )?;
        }
        Self::remove_disconnected_columns(&mut columns, origin);
        if columns.len() < self.min_footprint {
            return Ok(false);
        }
        let lowest_y = columns
            .values()
            .map(|column| column.surface[1])
            .min()
            .expect("a footprint contains a column");
        let fill_level = origin[1]
            .wrapping_sub(fill_depth)
            .min(lowest_y.wrapping_sub(1));
        for column in columns.values().copied() {
            self.carve_column(world, random, &columns, column, fill_level, blocks.air)?;
        }
        Ok(true)
    }
}

const HORIZONTAL_DIRECTIONS: [[i32; 3]; 4] = [[0, 0, -1], [1, 0, 0], [0, 0, 1], [-1, 0, 0]];

fn offset(position: [i32; 3], direction: [i32; 3]) -> [i32; 3] {
    std::array::from_fn(|index| position[index].wrapping_add(direction[index]))
}

fn offset_key(key: (i32, i32), direction: [i32; 3]) -> (i32, i32) {
    (
        key.0.wrapping_add(direction[0]),
        key.1.wrapping_add(direction[2]),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn column(y: i32) -> CarveColumn {
        CarveColumn {
            surface: [0, y, 0],
            original_surface: BlockStateId(1),
            depth: 2,
        }
    }

    #[test]
    fn disconnected_and_steep_columns_are_removed_from_the_footprint() {
        let mut columns = BTreeMap::from([
            ((0, 0), column(10)),
            ((1, 0), column(10)),
            ((8, 8), column(10)),
            ((9, 8), column(13)),
        ]);

        CrevasseFeature::remove_disconnected_columns(&mut columns, [0, 10, 0]);

        assert_eq!(
            columns.keys().copied().collect::<Vec<_>>(),
            [(0, 0), (1, 0)]
        );
    }

    #[test]
    fn a_steep_origin_rejects_the_entire_footprint() {
        let mut columns = BTreeMap::from([((0, 0), column(10)), ((1, 0), column(12))]);

        CrevasseFeature::remove_disconnected_columns(&mut columns, [0, 10, 0]);

        assert!(columns.is_empty());
    }
}
