//! Small pointed formations, base patches and contained-water placement.
use super::{
    DecodeError, Object,
    block_feature::FeatureBlockBindings,
    block_predicate::PredicateBlockResolver,
    feature::FeatureWorld,
    number_text, optional,
    placement::{PlacementContext, PlacementQueryError},
    required,
    value_provider::{FloatProvider, IntProvider},
};
use crate::heightmap::HeightmapType;
use crate::registry::BlockStateId;
use std::{collections::BTreeSet, sync::Arc};
use sunrise_core::{
    geometry::Direction,
    random::{InvalidBound, RandomSource},
};
#[derive(Clone, Debug)]
pub struct SpeleothemFeature {
    base: BlockStateId,
    base_states: Arc<BTreeSet<BlockStateId>>, // LOOKUP
    replace: Arc<BTreeSet<BlockStateId>>,     // LOOKUP
    empty_or_water: BTreeSet<BlockStateId>,   // LOOKUP
    // Direction (up/down), thickness (tip/frustum), waterlogged. Unsupported
    // properties remain deferred placement failures, as in the native codec.
    pointed: [[Option<[Option<BlockStateId>; 2]>; 2]; 2],
    chances: [f32; 4],
}

#[derive(Debug)]
pub enum SpeleothemError<E> {
    World(E),
    Query(PlacementQueryError),
    Random(InvalidBound),
    InvalidPointedState,
}
impl<E: std::fmt::Display> std::fmt::Display for SpeleothemError<E> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::World(e) => e.fmt(f),
            Self::Query(e) => e.fmt(f),
            Self::Random(e) => e.fmt(f),
            Self::InvalidPointedState => f.write_str("pointed block lacks required properties"),
        }
    }
}
impl<E: std::error::Error + 'static> std::error::Error for SpeleothemError<E> {}
impl SpeleothemFeature {
    pub fn from_json(json: &str, bindings: &FeatureBlockBindings<'_>) -> Result<Self, DecodeError> {
        let object: Object = serde_json::from_str(json)?;
        let registry = bindings.registry();
        let block = |field| -> Result<BlockStateId, DecodeError> {
            let state = bindings
                .codec
                .decode(required(&object, field)?.get(), false)
                .map_err(|e| DecodeError::Registry(e.to_string()))?;
            registry
                .default_state(&registry.state(state).unwrap().name)
                .ok_or(DecodeError::Field("speleothem block identity"))
        };
        let base = block("base_block")?;
        let point = registry.state(block("pointed_block")?).unwrap();
        let mut pointed = [[None; 2]; 2];
        for (direction, row) in ["up", "down"].into_iter().zip(&mut pointed) {
            for (thickness, entry) in ["tip", "frustum"].into_iter().zip(row) {
                let mut state = point.clone();
                state
                    .properties
                    .insert("vertical_direction".into(), direction.into());
                state
                    .properties
                    .insert("thickness".into(), thickness.into());
                if registry.id(&state).is_some() {
                    *entry = Some([false, true].map(|water| {
                        let mut wet = state.clone();
                        wet.properties
                            .insert("waterlogged".into(), water.to_string());
                        registry.id(&wet)
                    }));
                }
            }
        }
        let mut chances = [0.2, 0.7, 0.5, 0.5];
        for (name, chance) in [
            "chance_of_taller_generation",
            "chance_of_directional_spread",
            "chance_of_spread_radius2",
            "chance_of_spread_radius3",
        ]
        .into_iter()
        .zip(&mut chances)
        {
            if let Some(raw) = optional(&object, name) {
                *chance = number_text(raw)?
                    .parse::<f64>()
                    .map_err(|_| DecodeError::Field("speleothem chance"))?
                    as f32;
                if !(0.0..=1.0).contains(chance) || chance.is_sign_negative() {
                    return Err(DecodeError::Field("speleothem chance"));
                }
            }
        }
        let mut empty_or_water = BTreeSet::from(bindings.air); // LOOKUP
        empty_or_water.extend(
            bindings
                .blocks
                .get("minecraft:water")
                .ok_or(DecodeError::Field("water bindings"))?
                .iter()
                .copied(),
        );
        Ok(Self {
            base,
            base_states: bindings.blocks[&registry.state(base).unwrap().name].clone(),
            replace: bindings
                .predicate_block_set(required(&object, "replaceable_blocks")?.get())?,
            empty_or_water,
            pointed,
            chances,
        })
    }
    fn is_base(&self, state: BlockStateId) -> bool {
        self.base_states.contains(&state) || self.replace.contains(&state)
    }
    fn base_at<W: FeatureWorld>(
        &self,
        world: &mut W,
        p: [i32; 3],
    ) -> Result<(), SpeleothemError<W::Error>> {
        if self
            .replace
            .contains(&world.block(p).map_err(SpeleothemError::World)?)
        {
            world
                .set_block(p, self.base, 2)
                .map_err(SpeleothemError::World)?;
        }
        Ok(())
    }
    pub fn place<W: FeatureWorld + PlacementContext>(
        &self,
        world: &mut W,
        random: &mut impl RandomSource,
        origin: [i32; 3],
    ) -> Result<bool, SpeleothemError<W::Error>> {
        let ceiling = self.is_base(
            world
                .block(offset(origin, [0, 1, 0]))
                .map_err(SpeleothemError::World)?,
        );
        let floor = self.is_base(
            world
                .block(offset(origin, [0, -1, 0]))
                .map_err(SpeleothemError::World)?,
        );
        let direction = match (ceiling, floor) {
            (true, true) => {
                if random.next_boolean() {
                    Direction::Down
                } else {
                    Direction::Up
                }
            }
            (true, false) => Direction::Down,
            (false, true) => Direction::Up,
            (false, false) => return Ok(false),
        };
        let step = direction.normal();
        let base = offset(origin, step.map(|v| -v));
        self.base_at(world, base)?;
        for d in [[0, 0, -1], [1, 0, 0], [0, 0, 1], [-1, 0, 0]] {
            if random.next_float() > self.chances[1] {
                continue;
            }
            let mut p = offset(base, d);
            self.base_at(world, p)?;
            for chance in &self.chances[2..] {
                if random.next_float() > *chance {
                    break;
                }
                let d = Direction::ALL
                    [random.next_int_bound(6).map_err(SpeleothemError::Random)? as usize];
                p = offset(p, d.normal());
                self.base_at(world, p)?;
            }
        }
        let tall = random.next_float() < self.chances[0]
            && self.empty_or_water.contains(
                &world
                    .block(offset(origin, step))
                    .map_err(SpeleothemError::World)?,
            );
        if self.is_base(world.block(base).map_err(SpeleothemError::World)?) {
            let row = &self.pointed[usize::from(direction == Direction::Down)];
            let mut p = origin;
            for thickness in if tall { &[1, 0][..] } else { &[0][..] } {
                let variants = row[*thickness].ok_or(SpeleothemError::InvalidPointedState)?;
                let water = world.water_at(p).map_err(SpeleothemError::Query)?;
                let state =
                    variants[usize::from(water)].ok_or(SpeleothemError::InvalidPointedState)?;
                world
                    .set_block(p, state, 2)
                    .map_err(SpeleothemError::World)?;
                p = offset(p, step);
            }
        }
        Ok(true)
    }
}
fn offset(p: [i32; 3], d: [i32; 3]) -> [i32; 3] {
    std::array::from_fn(|i| p[i].wrapping_add(d[i]))
}

/// Minecraft 26.4's broad ceiling-and-floor speleothem feature. The cave
/// column is sampled before any feature randomness, then both formations are
/// shaped and embedded before their block columns are written.
#[derive(Clone, Debug)]
pub struct LargeSpeleothemFeature {
    base: BlockStateId,
    base_blocks: Arc<BTreeSet<BlockStateId>>,    // LOOKUP
    replaceable: Arc<BTreeSet<BlockStateId>>,    // LOOKUP
    empty_or_water: Arc<BTreeSet<BlockStateId>>, // LOOKUP
    empty_or_water_or_lava: Arc<BTreeSet<BlockStateId>>, // LOOKUP
    lava_blocks: Arc<BTreeSet<BlockStateId>>,    // LOOKUP
    floor_to_ceiling_search_range: i32,
    column_radius: IntProvider,
    height_scale: FloatProvider,
    max_column_radius_to_cave_height_ratio: f32,
    stalactite_bluntness: FloatProvider,
    stalagmite_bluntness: FloatProvider,
    wind_speed: FloatProvider,
    min_radius_for_wind: i32,
    min_bluntness_for_wind: f32,
}

#[derive(Debug)]
pub enum LargeSpeleothemError<E> {
    World(E),
    Query(PlacementQueryError),
    Provider(super::state_provider::StateProviderError<E>),
    Random(InvalidBound),
}
impl<E: std::fmt::Display> std::fmt::Display for LargeSpeleothemError<E> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::World(e) => e.fmt(f),
            Self::Query(e) => e.fmt(f),
            Self::Provider(e) => e.fmt(f),
            Self::Random(e) => e.fmt(f),
        }
    }
}
impl<E: std::error::Error + 'static> std::error::Error for LargeSpeleothemError<E> {}

impl LargeSpeleothemFeature {
    pub(crate) fn decode(
        json: &str,
        bindings: &FeatureBlockBindings<'_>,
        depth: usize,
        remaining: &mut usize,
    ) -> Result<Self, DecodeError> {
        if depth > 256 || *remaining == 0 {
            return Err(DecodeError::Field(
                "large speleothem depth or provider nodes",
            ));
        }
        *remaining -= 1;
        let object: Object = serde_json::from_str(json)?;
        let float = |name: &'static str, low: f32, high: f32| -> Result<f32, DecodeError> {
            let raw = required(&object, name)?;
            let value = number_text(raw)?
                .parse::<f32>()
                .map_err(|_| DecodeError::Field(name))?;
            if !value.is_finite() || value < low || value > high {
                return Err(DecodeError::Field(name));
            }
            Ok(value)
        };
        let provider = |name: &'static str| -> Result<FloatProvider, DecodeError> {
            let value = FloatProvider::from_json(required(&object, name)?.get())?;
            let [low, high] = value.bounds();
            if !low.is_finite() || !high.is_finite() || low < 0.0 || low > high {
                return Err(DecodeError::Field(name));
            }
            Ok(value)
        };
        let checked_provider = |name: &'static str, low: f32, high: f32| {
            let value = provider(name)?;
            let bounds = value.bounds();
            if bounds[0] < low || bounds[1] > high {
                return Err(DecodeError::Field(name));
            }
            Ok(value)
        };

        let configured_base = bindings
            .codec
            .decode(required(&object, "base_block")?.get(), false)
            .map_err(|e| DecodeError::Registry(e.to_string()))?;
        let base_name = &bindings
            .registry()
            .state(configured_base)
            .ok_or(DecodeError::Field("large speleothem base block"))?
            .name;
        let base = bindings
            .registry()
            .default_state(base_name)
            .ok_or(DecodeError::Field(
                "large speleothem base block default state",
            ))?;
        let base_blocks = bindings
            .block_states(base_name)
            .cloned()
            .ok_or(DecodeError::Field("large speleothem base block states"))?;
        let replaceable =
            bindings.predicate_block_set(required(&object, "replaceable_blocks")?.get())?;
        let mut empty_or_water = BTreeSet::from(bindings.air_states()); // LOOKUP
        empty_or_water.extend(
            bindings
                .block_states("minecraft:water")
                .ok_or(DecodeError::Field("large speleothem water states"))?
                .iter()
                .copied(),
        );
        let lava_blocks = bindings
            .block_states("minecraft:lava")
            .cloned()
            .ok_or(DecodeError::Field("large speleothem lava states"))?;
        let mut empty_or_water_or_lava = empty_or_water.clone(); // LOOKUP
        empty_or_water_or_lava.extend(lava_blocks.iter().copied());

        let column_radius = IntProvider::from_json(required(&object, "column_radius")?.get())?;
        let [radius_min, radius_max] = column_radius.bounds();
        if radius_min < 1 || radius_max > 16 {
            return Err(DecodeError::Field("large speleothem column radius"));
        }
        let height_scale = checked_provider("height_scale", 0.0, 20.0)?;
        let stalactite_bluntness = checked_provider("stalactite_bluntness", 0.1, 10.0)?;
        let stalagmite_bluntness = checked_provider("stalagmite_bluntness", 0.1, 10.0)?;
        let wind_speed = checked_provider("wind_speed", 0.0, 2.0)?;
        let ratio = float("max_column_radius_to_cave_height_ratio", 0.1, 1.0)?;
        let min_radius_for_wind = super::optional(&object, "min_radius_for_wind")
            .map(|raw| super::int_range(raw, "min_radius_for_wind", 0, 100))
            .transpose()?
            .ok_or(DecodeError::Field("min_radius_for_wind"))?;
        let min_bluntness_for_wind = float("min_bluntness_for_wind", 0.0, 5.0)?;
        let floor_to_ceiling_search_range =
            super::optional(&object, "floor_to_ceiling_search_range")
                .map(|raw| super::int_range(raw, "floor_to_ceiling_search_range", 1, 512))
                .transpose()?
                .unwrap_or(30);

        Ok(Self {
            base,
            base_blocks,
            replaceable,
            empty_or_water: Arc::new(empty_or_water),
            empty_or_water_or_lava: Arc::new(empty_or_water_or_lava),
            lava_blocks,
            floor_to_ceiling_search_range,
            column_radius,
            height_scale,
            max_column_radius_to_cave_height_ratio: ratio,
            stalactite_bluntness,
            stalagmite_bluntness,
            wind_speed,
            min_radius_for_wind,
            min_bluntness_for_wind,
        })
    }

    fn is_empty_or_water(&self, state: BlockStateId) -> bool {
        self.empty_or_water.contains(&state)
    }

    fn is_empty_or_water_or_lava(&self, state: BlockStateId) -> bool {
        self.empty_or_water_or_lava.contains(&state)
    }

    fn is_base_or_lava(&self, state: BlockStateId) -> bool {
        self.base_blocks.contains(&state)
            || self.replaceable.contains(&state)
            || self.lava_blocks.contains(&state)
    }

    fn column_edge<W: FeatureWorld + PlacementContext>(
        &self,
        world: &mut W,
        origin: [i32; 3],
        step: i32,
    ) -> Result<Option<i32>, LargeSpeleothemError<W::Error>> {
        let mut y = origin[1];
        for _ in 1..self.floor_to_ceiling_search_range {
            let state = world
                .block([origin[0], y, origin[2]])
                .map_err(LargeSpeleothemError::World)?;
            if !self.is_empty_or_water(state) {
                break;
            }
            y = y.wrapping_add(step);
        }
        let state = world
            .block([origin[0], y, origin[2]])
            .map_err(LargeSpeleothemError::World)?;
        Ok(self.is_base_or_lava(state).then_some(y))
    }

    fn speleothem_height(distance: f64, radius: i32, scale: f64, bluntness: f64) -> f64 {
        let distance = if distance < bluntness {
            bluntness
        } else {
            distance
        };
        let r = distance / f64::from(radius) * 0.384;
        let part1 = 0.75 * sunrise_core::jmath::pow(r, 1.3333333333333333);
        let part2 = sunrise_core::jmath::pow(r, 0.6666666666666666);
        let part3 = 0.3333333333333333 * sunrise_core::jmath::log(r);
        let height = (scale * (part1 - part2 - part3)).max(0.0);
        height / 0.384 * f64::from(radius)
    }

    fn root_inside_stone<W: FeatureWorld + PlacementContext>(
        &self,
        world: &mut W,
        root: &mut [i32; 3],
        pointing_up: bool,
        radius: &mut i32,
        bluntness: f64,
        scale: f64,
        wind: WindOffsetter,
    ) -> Result<bool, LargeSpeleothemError<W::Error>> {
        while *radius > 1 {
            let mut candidate = *root;
            let max_tries = 10.min(Self::speleothem_height(0.0, *radius, scale, bluntness) as i32);
            for _ in 0..max_tries {
                let state = world
                    .block(candidate)
                    .map_err(LargeSpeleothemError::World)?;
                if self.lava_blocks.contains(&state) {
                    return Ok(false);
                }
                if self.circle_mostly_embedded(world, wind.offset(candidate), *radius)? {
                    *root = candidate;
                    return Ok(true);
                }
                candidate[1] = candidate[1].wrapping_add(if pointing_up { -1 } else { 1 });
            }
            *radius /= 2;
        }
        Ok(false)
    }

    fn circle_mostly_embedded<W: FeatureWorld + PlacementContext>(
        &self,
        world: &mut W,
        center: [i32; 3],
        radius: i32,
    ) -> Result<bool, LargeSpeleothemError<W::Error>> {
        let center_state = world.block(center).map_err(LargeSpeleothemError::World)?;
        if self.is_empty_or_water_or_lava(center_state) {
            return Ok(false);
        }
        let increment = 6.0_f32 / radius as f32;
        let mut angle = 0.0_f32;
        while angle < (2.0 * std::f32::consts::PI) {
            let dx = (sunrise_core::mth::cos(f64::from(angle)) * radius as f32) as i32;
            let dz = (sunrise_core::mth::sin(f64::from(angle)) * radius as f32) as i32;
            let state = world
                .block([
                    center[0].wrapping_add(dx),
                    center[1],
                    center[2].wrapping_add(dz),
                ])
                .map_err(LargeSpeleothemError::World)?;
            if self.is_empty_or_water_or_lava(state) {
                return Ok(false);
            }
            angle += increment;
        }
        Ok(true)
    }

    fn place_formation<W: FeatureWorld + PlacementContext>(
        &self,
        world: &mut W,
        random: &mut impl RandomSource,
        root: [i32; 3],
        pointing_up: bool,
        radius: i32,
        bluntness: f64,
        scale: f64,
        wind: WindOffsetter,
    ) -> Result<(), LargeSpeleothemError<W::Error>> {
        for dx in -radius..=radius {
            for dz in -radius..=radius {
                let current_radius = sunrise_core::mth::sqrt((dx * dx + dz * dz) as f32);
                if current_radius > radius as f32 {
                    continue;
                }
                let mut height =
                    Self::speleothem_height(f64::from(current_radius), radius, scale, bluntness)
                        as i32;
                if height <= 0 {
                    continue;
                }
                if random.next_float() < 0.2 {
                    let variation = random.next_float() * (1.0 - 0.8) + 0.8;
                    height = (height as f32 * variation) as i32;
                }
                let mut position = [root[0].wrapping_add(dx), root[1], root[2].wrapping_add(dz)];
                let max_y = if pointing_up {
                    world
                        .height(HeightmapType::WorldSurfaceWg, position[0], position[2])
                        .map_err(LargeSpeleothemError::Query)?
                } else {
                    i32::MAX
                };
                let mut has_been_out_of_stone = false;
                for _ in 0..height {
                    if position[1] >= max_y {
                        break;
                    }
                    let adjusted = wind.offset(position);
                    let state = world.block(adjusted).map_err(LargeSpeleothemError::World)?;
                    if self.is_empty_or_water_or_lava(state) {
                        has_been_out_of_stone = true;
                        world
                            .set_block(adjusted, self.base, 2)
                            .map_err(LargeSpeleothemError::World)?;
                    } else if has_been_out_of_stone
                        && world
                            .state_matches_tag(state, "minecraft:base_stone_overworld")
                            .map_err(LargeSpeleothemError::Query)?
                    {
                        break;
                    }
                    position[1] = position[1].wrapping_add(if pointing_up { 1 } else { -1 });
                }
            }
        }
        Ok(())
    }

    pub fn place<W: FeatureWorld + PlacementContext>(
        &self,
        world: &mut W,
        random: &mut impl RandomSource,
        origin: [i32; 3],
    ) -> Result<bool, LargeSpeleothemError<W::Error>> {
        let origin_state = world.block(origin).map_err(LargeSpeleothemError::World)?;
        if !self.is_empty_or_water(origin_state) {
            return Ok(false);
        }
        // Column.scan queries both directions before it decides whether a full
        // floor-to-ceiling range exists, including when the first edge is absent.
        let ceiling = self.column_edge(world, origin, 1)?;
        let floor = self.column_edge(world, origin, -1)?;
        let (Some(ceiling), Some(floor)) = (ceiling, floor) else {
            return Ok(false);
        };
        let column_height = ceiling.wrapping_sub(floor).wrapping_sub(1);
        if column_height < 4 {
            return Ok(false);
        }

        let [radius_min, radius_bound] = self.column_radius.bounds();
        let max_radius_by_height =
            (column_height as f32 * self.max_column_radius_to_cave_height_ratio) as i32;
        let radius_max = max_radius_by_height.clamp(radius_min, radius_bound);
        let radius = random
            .next_int_between_inclusive(radius_min, radius_max)
            .map_err(LargeSpeleothemError::Random)?;

        let mut stalactite_root = [origin[0], ceiling.wrapping_sub(1), origin[2]];
        let stalactite_bluntness = f64::from(self.stalactite_bluntness.sample(random));
        let stalactite_scale = f64::from(self.height_scale.sample(random));
        let mut stalactite_radius = radius;
        let mut stalagmite_root = [origin[0], floor.wrapping_add(1), origin[2]];
        let stalagmite_bluntness = f64::from(self.stalagmite_bluntness.sample(random));
        let stalagmite_scale = f64::from(self.height_scale.sample(random));
        let mut stalagmite_radius = radius;

        let wind = if stalactite_radius >= self.min_radius_for_wind
            && stalactite_bluntness >= f64::from(self.min_bluntness_for_wind)
            && stalagmite_radius >= self.min_radius_for_wind
            && stalagmite_bluntness >= f64::from(self.min_bluntness_for_wind)
        {
            let speed = self.wind_speed.sample(random);
            let direction = random.next_float() * std::f32::consts::PI;
            WindOffsetter {
                origin_y: origin[1],
                speed: Some([
                    f64::from(sunrise_core::mth::cos(f64::from(direction)) * speed),
                    f64::from(sunrise_core::mth::sin(f64::from(direction)) * speed),
                ]),
                max_offset: 16 - radius,
            }
        } else {
            WindOffsetter::none()
        };

        let stalactite_embedded = self.root_inside_stone(
            world,
            &mut stalactite_root,
            false,
            &mut stalactite_radius,
            stalactite_bluntness,
            stalactite_scale,
            wind,
        )?;
        let stalagmite_embedded = self.root_inside_stone(
            world,
            &mut stalagmite_root,
            true,
            &mut stalagmite_radius,
            stalagmite_bluntness,
            stalagmite_scale,
            wind,
        )?;
        if stalactite_embedded {
            self.place_formation(
                world,
                random,
                stalactite_root,
                false,
                stalactite_radius,
                stalactite_bluntness,
                stalactite_scale,
                wind,
            )?;
        }
        if stalagmite_embedded {
            self.place_formation(
                world,
                random,
                stalagmite_root,
                true,
                stalagmite_radius,
                stalagmite_bluntness,
                stalagmite_scale,
                wind,
            )?;
        }
        Ok(true)
    }
}

#[derive(Clone, Copy, Debug)]
struct WindOffsetter {
    origin_y: i32,
    speed: Option<[f64; 2]>,
    max_offset: i32,
}
impl WindOffsetter {
    fn none() -> Self {
        Self {
            origin_y: 0,
            speed: None,
            max_offset: 0,
        }
    }
    fn offset(self, position: [i32; 3]) -> [i32; 3] {
        let Some([wind_x, wind_z]) = self.speed else {
            return position;
        };
        let dy = self.origin_y.wrapping_sub(position[1]);
        let dx = sunrise_core::mth::floor(wind_x * f64::from(dy))
            .clamp(-self.max_offset, self.max_offset);
        let dz = sunrise_core::mth::floor(wind_z * f64::from(dy))
            .clamp(-self.max_offset, self.max_offset);
        [
            position[0].wrapping_add(dx),
            position[1],
            position[2].wrapping_add(dz),
        ]
    }
}
