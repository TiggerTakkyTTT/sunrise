//! Ore placement with ordered replacement rules and air-exposure checks.
use super::{
    DecodeError, Object,
    block_feature::{BlockReplacements, FeatureBlockBindings, decode_targets},
    density::identifier,
    feature::{FeatureError, FeatureWorld},
    feature_graph::FeatureExecutionError,
    int_range, number_text,
    placement::{PlacementContext, PlacementQueryError},
    required,
};
use crate::heightmap::HeightmapType;
use crate::registry::BlockStateId;
use sunrise_core::{geometry::Direction, random::RandomSource};

#[derive(Clone, Debug)]
pub struct ScatteredOreFeature {
    targets: BlockReplacements,
    size: i32,
    discard: f32,
    air: [BlockStateId; 3],
}
impl ScatteredOreFeature {
    pub fn from_json(json: &str, bindings: &FeatureBlockBindings<'_>) -> Result<Self, DecodeError> {
        Self::decode(json, bindings, 0, &mut 65536)
    }
    pub(crate) fn decode(
        json: &str,
        bindings: &FeatureBlockBindings<'_>,
        depth: usize,
        remaining: &mut usize,
    ) -> Result<Self, DecodeError> {
        let object: Object = serde_json::from_str(json)?;
        let kind = identifier(&serde_json::from_str::<String>(
            required(&object, "type")?.get(),
        )?)?;
        if kind != "minecraft:scattered_ore" {
            return Err(DecodeError::Field("scattered ore type"));
        }
        let targets = decode_targets(&object, bindings, depth, remaining)?;
        let size = int_range(required(&object, "size")?, "ore size", 0, 64)?;
        let discard: f32 = number_text(required(&object, "discard_chance_on_air_exposure")?)?
            .parse()
            .map_err(|_| DecodeError::Field("ore air exposure"))?;
        if !(0.0..=1.0).contains(&discard) || discard.is_sign_negative() {
            return Err(DecodeError::Field("ore air exposure"));
        }
        Ok(Self {
            targets,
            size,
            discard,
            air: bindings.air,
        })
    }
    pub fn place<W: FeatureWorld>(
        &self,
        world: &mut W,
        random: &mut impl RandomSource,
        origin: [i32; 3],
    ) -> Result<bool, FeatureError<W::Error>> {
        let count = random
            .next_int_bound(self.size + 1)
            .map_err(FeatureError::Random)?;
        for attempt in 0..count {
            let spread = attempt.min(7) as f32;
            let position = origin.map(|component| {
                let offset = (random.next_float() - random.next_float()) * spread;
                // Widen before adding 0.5 so a float just below a tie cannot
                // round up during addition. Values are bounded by +/-7.
                let offset = (f64::from(offset) + 0.5).floor() as i32;
                component.wrapping_add(offset)
            });
            let current = world.block(position).map_err(FeatureError::World)?;
            for (rule, state) in &self.targets {
                if !rule
                    .test(current, position, random)
                    .map_err(FeatureError::Failed)?
                {
                    continue;
                }
                let skip_air = self.discard <= 0.0
                    || (self.discard < 1.0 && random.next_float() >= self.discard);
                if !skip_air {
                    let mut exposed = false;
                    for direction in Direction::ALL {
                        let delta = direction.normal();
                        let neighbor = std::array::from_fn(|i| position[i].wrapping_add(delta[i]));
                        if self
                            .air
                            .contains(&world.block(neighbor).map_err(FeatureError::World)?)
                        {
                            exposed = true;
                            break;
                        }
                    }
                    if exposed {
                        break;
                    }
                }
                world
                    .set_block(position, *state, 2)
                    .map_err(FeatureError::World)?;
                break;
            }
        }
        Ok(true)
    }
}

/// Vanilla `minecraft:ore`: an interpolated chain of spheres written straight
/// into chunk sections (BulkSectionAccess), bypassing block update effects.
#[derive(Clone, Debug)]
pub struct OreFeature {
    targets: BlockReplacements,
    size: i32,
    discard: f32,
    air: [BlockStateId; 3],
    /// When no target rule draws from the random source (and there are at
    /// most 32 targets): every Y range the rules test. Which targets match
    /// is then a function of the state and the ranges holding Y.
    heights: Option<Vec<(i32, i32)>>,
}
impl OreFeature {
    pub fn from_json(json: &str, bindings: &FeatureBlockBindings<'_>) -> Result<Self, DecodeError> {
        Self::decode(json, bindings, 0, &mut 65536)
    }
    pub(crate) fn decode(
        json: &str,
        bindings: &FeatureBlockBindings<'_>,
        depth: usize,
        remaining: &mut usize,
    ) -> Result<Self, DecodeError> {
        let object: Object = serde_json::from_str(json)?;
        let kind = identifier(&serde_json::from_str::<String>(
            required(&object, "type")?.get(),
        )?)?;
        if kind != "minecraft:ore" {
            return Err(DecodeError::Field("ore type"));
        }
        let targets = decode_targets(&object, bindings, depth, remaining)?;
        let size = int_range(required(&object, "size")?, "ore size", 0, 64)?;
        let discard: f32 = number_text(required(&object, "discard_chance_on_air_exposure")?)?
            .parse()
            .map_err(|_| DecodeError::Field("ore air exposure"))?;
        if !(0.0..=1.0).contains(&discard) || discard.is_sign_negative() {
            return Err(DecodeError::Field("ore air exposure"));
        }
        let mut heights = Vec::new();
        let pure = targets
            .iter()
            .try_for_each(|(rule, _)| rule.pure_heights(&mut heights));
        let heights =
            (pure.is_some() && targets.len() <= 32 && heights.len() <= 64).then_some(heights);
        Ok(Self {
            targets,
            size,
            discard,
            air: bindings.air,
            heights,
        })
    }
    pub fn place<W: FeatureWorld + PlacementContext>(
        &self,
        world: &mut W,
        random: &mut impl RandomSource,
        origin: [i32; 3],
    ) -> Result<bool, FeatureExecutionError<W::Error>> {
        let dir = random.next_float() * std::f32::consts::PI;
        let spread_xy = self.size as f32 / 8.0;
        let max_radius = ((self.size as f32 / 16.0 * 2.0 + 1.0) / 2.0).ceil() as i32;
        let (ox, oz) = (f64::from(origin[0]), f64::from(origin[2]));
        let spread = f64::from(spread_xy);
        // The blob's ends, needed only once a column under it is found
        // (most attempts high in To The Max's tall range find none).
        let ends = || {
            let (sin, cos) = (
                sunrise_core::jmath::sin(f64::from(dir)),
                sunrise_core::jmath::cos(f64::from(dir)),
            );
            [
                ox + sin * spread,
                ox - sin * spread,
                oz + cos * spread,
                oz - cos * spread,
            ]
        };
        let y0 = f64::from(
            origin[1]
                .wrapping_add(random.next_int_bound(3)?)
                .wrapping_sub(2),
        );
        let y1 = f64::from(
            origin[1]
                .wrapping_add(random.next_int_bound(3)?)
                .wrapping_sub(2),
        );
        let spread_ceil = spread.ceil() as i32;
        let x_start = origin[0].wrapping_sub(spread_ceil).wrapping_sub(max_radius);
        let y_start = origin[1].wrapping_sub(2).wrapping_sub(max_radius);
        let z_start = origin[2].wrapping_sub(spread_ceil).wrapping_sub(max_radius);
        let size_xz = 2 * (spread_ceil + max_radius);
        if let Some(found) = world
            .any_height_at_least(
                HeightmapType::OceanFloorWg,
                [x_start, z_start],
                size_xz.saturating_sub(1),
                y_start,
            )
            .map_err(FeatureExecutionError::Query)?
        {
            return match found {
                true => self.do_place(
                    world,
                    random,
                    ends(),
                    [y0, y1],
                    [x_start, y_start, z_start],
                    size_xz,
                ),
                false => Ok(false),
            };
        }
        for x in 0..size_xz {
            for z in 0..size_xz {
                let (px, pz) = (x_start.wrapping_add(x), z_start.wrapping_add(z));
                let floor = world
                    .height(HeightmapType::OceanFloorWg, px, pz)
                    .map_err(FeatureExecutionError::Query)?;
                if y_start <= floor {
                    return self.do_place(
                        world,
                        random,
                        ends(),
                        [y0, y1],
                        [x_start, y_start, z_start],
                        size_xz,
                    );
                }
            }
        }
        Ok(false)
    }
    #[allow(clippy::too_many_arguments)]
    fn do_place<W: FeatureWorld + PlacementContext>(
        &self,
        world: &mut W,
        random: &mut impl RandomSource,
        ends: [f64; 4],
        ys: [f64; 2],
        start: [i32; 3],
        size_xz: i32,
    ) -> Result<bool, FeatureExecutionError<W::Error>> {
        let mut scratch = world.take_ore_scratch().unwrap_or_default();
        let placed = self.place_blob(world, random, &mut scratch, ends, ys, start, size_xz);
        world.put_ore_scratch(scratch);
        placed
    }
    #[allow(clippy::too_many_arguments)]
    fn place_blob<W: FeatureWorld + PlacementContext>(
        &self,
        world: &mut W,
        random: &mut impl RandomSource,
        OreScratch { data, columns }: &mut OreScratch,
        [x0, x1, z0, z1]: [f64; 4],
        [y0, y1]: [f64; 2],
        [x_start, y_start, z_start]: [i32; 3],
        size_xz: i32,
    ) -> Result<bool, FeatureExecutionError<W::Error>> {
        let size = self.size as usize;
        data.clear();
        data.resize(size, [0f64; 4]);
        for (i, entry) in data.iter_mut().enumerate() {
            let step = i as f32 / self.size as f32;
            let step64 = f64::from(step);
            let xx = x0 + step64 * (x1 - x0);
            let yy = y0 + step64 * (y1 - y0);
            let zz = z0 + step64 * (z1 - z0);
            let ss = random.next_double() * f64::from(self.size) / 16.0;
            let sine = sunrise_core::geometry::trig::sin(f64::from(std::f32::consts::PI * step));
            let r = (f64::from(sine + 1.0) * ss + 1.0) / 2.0;
            *entry = [xx, yy, zz, r];
        }
        for i1 in 0..size.saturating_sub(1) {
            if data[i1][3] <= 0.0 {
                continue;
            }
            for i2 in i1 + 1..size {
                if data[i2][3] <= 0.0 {
                    continue;
                }
                let dx = data[i1][0] - data[i2][0];
                let dy = data[i1][1] - data[i2][1];
                let dz = data[i1][2] - data[i2][2];
                let dr = data[i1][3] - data[i2][3];
                if dr * dr > dx * dx + dy * dy + dz * dz {
                    if dr > 0.0 {
                        data[i2][3] = -1.0;
                    } else {
                        data[i1][3] = -1.0;
                        break;
                    }
                }
            }
        }
        self.place_spheres(
            world,
            random,
            data,
            columns,
            [x_start, y_start, z_start],
            size_xz,
        )
    }

    /// Mirrors `OreFeature.doPlace`: collect each sphere's vertical span per
    /// X/Z column, then test the union in global X, Z, Y order. The order is
    /// observable because target rules and air exposure can draw from `random`.
    fn place_spheres<W: FeatureWorld + PlacementContext>(
        &self,
        world: &mut W,
        random: &mut impl RandomSource,
        spheres: &[[f64; 4]],
        columns: &mut Vec<[i32; 2]>,
        [x_start, _y_start, z_start]: [i32; 3],
        size_xz: i32,
    ) -> Result<bool, FeatureExecutionError<W::Error>> {
        let min_y = world.min_y().map_err(FeatureExecutionError::Query)?;
        let max_y = world.max_y().map_err(FeatureExecutionError::Query)?;
        let grid_max_x = x_start.wrapping_add(size_xz).wrapping_sub(1);
        let grid_max_z = z_start.wrapping_add(size_xz).wrapping_sub(1);
        let column_count = (size_xz as usize) * (size_xz as usize);
        columns.clear();
        columns.resize(column_count, [i32::MAX, i32::MIN]);
        let mut touched_min_x = size_xz;
        let mut touched_max_x = -1;
        let mut touched_min_z = size_xz;
        let mut touched_max_z = -1;

        for &[xx, yy, zz, radius] in spheres {
            if radius < 0.0 {
                continue;
            }
            let radius_squared = radius * radius;
            let x_min = sunrise_core::mth::floor(xx - radius).max(x_start);
            let z_min = sunrise_core::mth::floor(zz - radius).max(z_start);
            let x_max = sunrise_core::mth::floor(xx + radius).clamp(x_min, grid_max_x);
            let z_max = sunrise_core::mth::floor(zz + radius).clamp(z_min, grid_max_z);
            touched_min_x = touched_min_x.min(x_min.wrapping_sub(x_start));
            touched_max_x = touched_max_x.max(x_max.wrapping_sub(x_start));
            touched_min_z = touched_min_z.min(z_min.wrapping_sub(z_start));
            touched_max_z = touched_max_z.max(z_max.wrapping_sub(z_start));

            for x in x_min..=x_max {
                let dx = f64::from(x) + 0.5 - xx;
                let remaining_after_x_squared = radius_squared - dx * dx;
                if remaining_after_x_squared <= 0.0 {
                    continue;
                }
                let row_offset = (x.wrapping_sub(x_start) as usize) * size_xz as usize;
                for z in z_min..=z_max {
                    let dz = f64::from(z) + 0.5 - zz;
                    let remaining_squared = remaining_after_x_squared - dz * dz;
                    if remaining_squared <= 0.0 {
                        continue;
                    }
                    let half_span = remaining_squared.sqrt();
                    let y_low = sunrise_core::mth::floor(yy - 0.5 - half_span)
                        .wrapping_add(1)
                        .max(min_y);
                    let y_high = sunrise_core::mth::ceil(yy - 0.5 + half_span)
                        .wrapping_sub(1)
                        .min(max_y);
                    if y_low <= y_high {
                        let column = &mut columns[row_offset + z.wrapping_sub(z_start) as usize];
                        column[0] = column[0].min(y_low);
                        column[1] = column[1].max(y_high);
                    }
                }
            }
        }

        let mut placed = 0;
        let mut matches = TargetMemo::default();
        for grid_x in touched_min_x..=touched_max_x {
            let x = x_start.wrapping_add(grid_x);
            let row_offset = grid_x as usize * size_xz as usize;
            for grid_z in touched_min_z..=touched_max_z {
                let column = columns[row_offset + grid_z as usize];
                let [y_min, y_max] = column;
                if y_min == i32::MAX {
                    continue;
                }
                let z = z_start.wrapping_add(grid_z);
                let first = [x, y_min, z];
                let can_write_whole_column = world
                    .ensure_can_write(first)
                    .map_err(FeatureExecutionError::Query)?
                    && (y_max == y_min
                        || world
                            .ensure_can_write([x, y_max, z])
                            .map_err(FeatureExecutionError::Query)?);
                for y in y_min..=y_max {
                    let position = [x, y, z];
                    if !can_write_whole_column
                        && !world
                            .ensure_can_write(position)
                            .map_err(FeatureExecutionError::Query)?
                    {
                        continue;
                    }
                    let Some(state) = world
                        .section_block(position)
                        .map_err(FeatureExecutionError::Query)?
                    else {
                        continue;
                    };
                    let matched = match &self.heights {
                        Some(heights) => {
                            let ranges =
                                heights.iter().enumerate().fold(0u64, |m, (i, &(lo, hi))| {
                                    m | u64::from(lo <= y && y <= hi) << i
                                });
                            matches.get(state, ranges, || {
                                self.targets
                                    .iter()
                                    .enumerate()
                                    .fold(0u32, |m, (i, (rule, _))| {
                                        // `self.heights.is_some()` only when `pure_heights`
                                        // succeeded, which excludes `Node::Mod` (infallible).
                                        let hit = rule
                                            .test(state, position, random)
                                            .expect("pure rule test cannot fail");
                                        m | u32::from(hit) << i
                                    })
                            })
                        }
                        None => u32::MAX,
                    };
                    for (i, (rule, target)) in self.targets.iter().enumerate() {
                        if self.heights.is_some() {
                            if matched >> i & 1 == 0 {
                                continue;
                            }
                        } else if !rule.test(state, position, random).map_err(|e| {
                            FeatureExecutionError::Query(PlacementQueryError::Failed(e))
                        })? {
                            continue;
                        }
                        if !skip_air_check(random, self.discard) {
                            let mut exposed = false;
                            for direction in Direction::ALL {
                                let n = direction.normal();
                                let neighbor_position =
                                    std::array::from_fn(|i| position[i].wrapping_add(n[i]));
                                let neighbor = world
                                    .section_block(neighbor_position)
                                    .map_err(FeatureExecutionError::Query)?
                                    .unwrap_or(self.air[0]);
                                if self.air.contains(&neighbor) {
                                    exposed = true;
                                    break;
                                }
                            }
                            if exposed {
                                break;
                            }
                        }
                        world
                            .set_section_block(position, *target)
                            .map_err(FeatureExecutionError::Query)?;
                        placed += 1;
                        break;
                    }
                }
            }
        }
        Ok(placed > 0)
    }
}
/// The buffers `OreFeature` placement refills on every use, kept by a [`FeatureWorld`] between placements.
#[derive(Default)]
pub struct OreScratch {
    data: Vec<[f64; 4]>,
    columns: Vec<[i32; 2]>,
}
impl OreScratch {
    /// Empties the buffers, keeping their capacity.
    pub fn clear(&mut self) {
        self.data.clear();
        self.columns.clear();
    }
    /// Frees the buffers' memory.
    pub fn release(&mut self) {
        *self = Self::default();
    }
}
/// Recent (state, Y ranges) -> matching targets of a pure-rule ore.
#[derive(Default)]
struct TargetMemo {
    entries: [(u32, u64, u32); 8],
    len: usize,
    next: usize,
}
impl TargetMemo {
    fn get(&mut self, state: BlockStateId, ranges: u64, compute: impl FnOnce() -> u32) -> u32 {
        let key = (state.0, ranges);
        if let Some(e) = self.entries[..self.len].iter().find(|e| (e.0, e.1) == key) {
            return e.2;
        }
        let value = compute();
        self.entries[self.next] = (key.0, key.1, value);
        self.next = (self.next + 1) % self.entries.len();
        self.len = (self.len + 1).min(self.entries.len());
        value
    }
}
fn skip_air_check(random: &mut impl RandomSource, discard: f32) -> bool {
    if discard <= 0.0 {
        true
    } else if discard >= 1.0 {
        false
    } else {
        random.next_float() >= discard
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{registry::BlockRegistry, worldgen::anchor::WorldGenerationContext};
    use std::collections::{BTreeMap, BTreeSet};
    use sunrise_core::{nbt::Tag, random::LegacyRandom};

    /// Stone up to y 20 with scattered cave air, air above; logs every section write in order.
    struct OreWorld {
        written: BTreeMap<[i32; 3], BlockStateId>,
        log: Vec<([i32; 3], BlockStateId)>,
        scratch: Option<OreScratch>,
    }
    impl OreWorld {
        fn state(&self, [x, y, z]: [i32; 3]) -> BlockStateId {
            if let Some(&state) = self.written.get(&[x, y, z]) {
                return state;
            }
            let hole = (x.wrapping_mul(73) ^ y.wrapping_mul(19) ^ z.wrapping_mul(41)).rem_euclid(9);
            BlockStateId(u32::from(y <= 20 && hole != 0))
        }
    }
    impl FeatureWorld for OreWorld {
        type Error = ();
        fn block(&mut self, p: [i32; 3]) -> Result<BlockStateId, ()> {
            Ok(self.state(p))
        }
        fn set_block(&mut self, p: [i32; 3], state: BlockStateId, _: i32) -> Result<bool, ()> {
            self.written.insert(p, state);
            Ok(true)
        }
        fn take_ore_scratch(&mut self) -> Option<OreScratch> {
            self.scratch.take()
        }
        fn put_ore_scratch(&mut self, scratch: OreScratch) {
            assert!(self.scratch.is_none());
            self.scratch = Some(scratch);
        }
    }
    impl PlacementContext for OreWorld {
        fn generation(&self) -> WorldGenerationContext {
            WorldGenerationContext::new(-64, 384, 63)
        }
        fn min_y(&mut self) -> Result<i32, PlacementQueryError> {
            Ok(-64)
        }
        fn max_y(&mut self) -> Result<i32, PlacementQueryError> {
            Ok(319)
        }
        fn height(&mut self, _: HeightmapType, _: i32, _: i32) -> Result<i32, PlacementQueryError> {
            Ok(64)
        }
        fn block_state(&mut self, p: [i32; 3]) -> Result<BlockStateId, PlacementQueryError> {
            Ok(self.state(p))
        }
        fn set_section_block(
            &mut self,
            p: [i32; 3],
            state: BlockStateId,
        ) -> Result<(), PlacementQueryError> {
            self.written.insert(p, state);
            self.log.push((p, state));
            Ok(())
        }
    }

    /// Placements through one reused scratch, first filled with junk, write what fresh buffers write.
    #[test]
    fn reused_ore_scratch_places_as_fresh_buffers_do() {
        let state = |id: &str| Tag::compound([("id", Tag::String(id.into()))]);
        let names = [
            "minecraft:air",
            "minecraft:stone",
            "minecraft:dirt",
            "minecraft:cave_air",
            "minecraft:void_air",
        ];
        let registry = BlockRegistry::from_nbt(&Tag::compound([
            ("DataVersion", Tag::Int(crate::DATA_VERSION)),
            (
                "states",
                Tag::List(names.iter().map(|&n| state(n)).collect()),
            ),
            (
                "defaults",
                Tag::compound(
                    names
                        .iter()
                        .enumerate()
                        .map(|(i, n)| (*n, Tag::Int(i as i32))),
                ),
            ),
        ]))
        .unwrap();
        let bindings = FeatureBlockBindings::new(&registry, BTreeSet::new()).unwrap();
        let ores: Vec<OreFeature> = [(4, "0.0"), (20, "0.5"), (64, "1.0"), (9, "0.25")]
            .into_iter()
            .map(|(size, discard)| {
                let json = format!(
                    r#"{{"type":"minecraft:ore","size":{size},"discard_chance_on_air_exposure":{discard},"targets":[{{"target":{{"predicate_type":"minecraft:random_block_match","block":"minecraft:stone","probability":0.8}},"state":{{"id":"minecraft:dirt"}}}}]}}"#
                );
                OreFeature::from_json(&json, &bindings).unwrap()
            })
            .collect();
        let junk = OreScratch {
            data: vec![[9.0; 4]; 300],
            columns: vec![[i32::MIN; 2]; 5000],
        };
        let world = |scratch| OreWorld {
            written: BTreeMap::new(),
            log: Vec::new(),
            scratch,
        };
        let mut reused = world(Some(junk));
        let mut fresh = world(None);
        let (mut a, mut b) = (LegacyRandom::new(42), LegacyRandom::new(42));
        let mut placed = 0;
        for i in 0..400 {
            let ore = &ores[i % ores.len()];
            let origin = [
                i as i32 * 5 % 97 - 48,
                i as i32 * 7 % 80 - 60,
                i as i32 * 3 % 61 - 30,
            ];
            let got = ore.place(&mut reused, &mut a, origin).unwrap();
            assert_eq!(got, ore.place(&mut fresh, &mut b, origin).unwrap(), "{i}");
            assert!(reused.scratch.is_some());
            // Dropping what the fresh world got back makes its next placement start from empty buffers.
            fresh.scratch = None;
            placed += usize::from(got);
        }
        assert!(placed > 50, "only {placed} placements wrote");
        assert_eq!(reused.log, fresh.log);
        assert_eq!(a.next_long(), b.next_long());
        let mut scratch = reused.scratch.take().unwrap();
        scratch.clear();
        assert!(scratch.data.is_empty() && scratch.columns.is_empty());
        assert!(scratch.data.capacity() > 0);
        scratch.release();
        assert_eq!(scratch.columns.capacity(), 0);
    }

    #[test]
    fn discard_checks_follow_vanillas_global_x_z_y_order() {
        let state = |id: &str| Tag::compound([("id", Tag::String(id.into()))]);
        let names = [
            "minecraft:air",
            "minecraft:stone",
            "minecraft:dirt",
            "minecraft:cave_air",
            "minecraft:void_air",
        ];
        let registry = BlockRegistry::from_nbt(&Tag::compound([
            ("DataVersion", Tag::Int(crate::DATA_VERSION)),
            (
                "states",
                Tag::List(names.iter().map(|&n| state(n)).collect()),
            ),
            (
                "defaults",
                Tag::compound(
                    names
                        .iter()
                        .enumerate()
                        .map(|(i, n)| (*n, Tag::Int(i as i32))),
                ),
            ),
        ]))
        .unwrap();
        let bindings = FeatureBlockBindings::new(&registry, BTreeSet::new()).unwrap();
        let ore = OreFeature::from_json(
            r#"{"type":"minecraft:ore","discard_chance_on_air_exposure":0.5,"size":8,"targets":[{"state":{"id":"minecraft:dirt"},"target":{"predicate_type":"minecraft:block_match","block":"minecraft:stone"}}]}"#,
            &bindings,
        )
        .unwrap();
        let mut world = OreWorld {
            written: BTreeMap::new(),
            log: Vec::new(),
            scratch: None,
        };
        let mut scratch = OreScratch::default();
        let mut random = LegacyRandom::new(42);

        assert!(
            ore.place_spheres(
                &mut world,
                &mut random,
                &[[0.0, 10.0, 0.0, 0.9]],
                &mut scratch.columns,
                [-3, 6, -3],
                6,
            )
            .unwrap()
        );
        assert_eq!(
            world.log,
            [
                ([-1, 9, -1], BlockStateId(2)),
                ([-1, 10, -1], BlockStateId(2)),
                ([-1, 9, 0], BlockStateId(2)),
                ([-1, 10, 0], BlockStateId(2)),
                ([0, 10, -1], BlockStateId(2)),
            ]
        );
        assert_eq!(random.next_long(), -5_391_787_952_107_853_122);
    }

    #[test]
    fn discarded_first_matching_target_stops_before_overlapping_target() {
        let state = |id: &str| Tag::compound([("id", Tag::String(id.into()))]);
        let names = [
            "minecraft:air",
            "minecraft:stone",
            "minecraft:dirt",
            "minecraft:cave_air",
            "minecraft:void_air",
            "minecraft:deepslate_coal_ore",
        ];
        let registry = BlockRegistry::from_nbt(&Tag::compound([
            ("DataVersion", Tag::Int(crate::DATA_VERSION)),
            (
                "states",
                Tag::List(names.iter().map(|&n| state(n)).collect()),
            ),
            (
                "defaults",
                Tag::compound(
                    names
                        .iter()
                        .enumerate()
                        .map(|(i, n)| (*n, Tag::Int(i as i32))),
                ),
            ),
        ]))
        .unwrap();
        let bindings = FeatureBlockBindings::new(&registry, BTreeSet::new()).unwrap();
        let ore = OreFeature::from_json(
            r#"{"type":"minecraft:ore","discard_chance_on_air_exposure":0.5,"size":8,"targets":[{"state":{"id":"minecraft:dirt"},"target":{"predicate_type":"minecraft:block_match","block":"minecraft:stone"}},{"state":{"id":"minecraft:deepslate_coal_ore"},"target":{"predicate_type":"minecraft:block_match","block":"minecraft:stone"}}]}"#,
            &bindings,
        )
        .unwrap();
        let mut world = OreWorld {
            written: BTreeMap::new(),
            log: Vec::new(),
            scratch: None,
        };
        let mut columns = Vec::new();
        let mut random = LegacyRandom::new(4096);

        assert!(
            !ore.place_spheres(
                &mut world,
                &mut random,
                &[[0.5, 20.5, 0.5, 0.9]],
                &mut columns,
                [0, 18, 0],
                1,
            )
            .unwrap()
        );
        assert!(
            world.log.is_empty(),
            "a discarded target must not fall through"
        );
        assert_eq!(world.state([0, 20, 0]), BlockStateId(1));
        // Seed 4096 gives a first float below 0.5 and a second above it. Vanilla
        // consumes only the first: the matching target loop ends after discard.
        assert_eq!(random.next_long(), -2_297_027_267_632_269_370);
    }

    #[test]
    fn scattered_ore_discarded_first_matching_target_stops_before_overlapping_target() {
        let state = |id: &str| Tag::compound([("id", Tag::String(id.into()))]);
        let names = [
            "minecraft:air",
            "minecraft:stone",
            "minecraft:dirt",
            "minecraft:cave_air",
            "minecraft:void_air",
            "minecraft:deepslate_coal_ore",
        ];
        let registry = BlockRegistry::from_nbt(&Tag::compound([
            ("DataVersion", Tag::Int(crate::DATA_VERSION)),
            (
                "states",
                Tag::List(names.iter().map(|&n| state(n)).collect()),
            ),
            (
                "defaults",
                Tag::compound(
                    names
                        .iter()
                        .enumerate()
                        .map(|(i, n)| (*n, Tag::Int(i as i32))),
                ),
            ),
        ]))
        .unwrap();
        let bindings = FeatureBlockBindings::new(&registry, BTreeSet::new()).unwrap();
        let scattered = ScatteredOreFeature::from_json(
            r#"{"type":"minecraft:scattered_ore","discard_chance_on_air_exposure":1.0,"size":4,"targets":[{"state":{"id":"minecraft:dirt"},"target":{"predicate_type":"minecraft:block_match","block":"minecraft:stone"}},{"state":{"id":"minecraft:deepslate_coal_ore"},"target":{"predicate_type":"minecraft:block_match","block":"minecraft:stone"}}]}"#,
            &bindings,
        )
        .unwrap();
        // Every block at y == 20 is stone and adjacent to air at y == 21.
        let mut world = OreWorld {
            written: BTreeMap::new(),
            log: Vec::new(),
            scratch: None,
        };
        let mut random = LegacyRandom::new(12345);
        assert!(
            scattered
                .place(&mut world, &mut random, [0, 20, 0])
                .unwrap()
        );
        assert!(
            !world.written.values().any(|&id| id == BlockStateId(5)),
            "later overlapping target must not run after air-exposure rejection"
        );

        // Partial discard chance: verify RNG consumption stops after first matching
        // target rejects on air exposure (size 1, origin at [0, 20, 0] -> attempt 0
        // always targets origin [0, 20, 0] with spread 0).
        let partial = ScatteredOreFeature::from_json(
            r#"{"type":"minecraft:scattered_ore","discard_chance_on_air_exposure":0.5,"size":1,"targets":[{"state":{"id":"minecraft:dirt"},"target":{"predicate_type":"minecraft:block_match","block":"minecraft:stone"}},{"state":{"id":"minecraft:deepslate_coal_ore"},"target":{"predicate_type":"minecraft:block_match","block":"minecraft:stone"}}]}"#,
            &bindings,
        )
        .unwrap();
        // Find a seed where count == 1 and the air-exposure float is < 0.5.
        let seed = (0..10_000i64)
            .find(|&s| {
                let mut r = LegacyRandom::new(s);
                if r.next_int_bound(2).unwrap() != 1 {
                    return false;
                }
                for _ in 0..6 {
                    let _ = r.next_float();
                }
                r.next_float() < 0.5
            })
            .unwrap();
        let mut expected_rng = LegacyRandom::new(seed);
        let _ = expected_rng.next_int_bound(2).unwrap();
        for _ in 0..6 {
            let _ = expected_rng.next_float();
        }
        let _ = expected_rng.next_float();
        let expected_next = expected_rng.next_long();

        let mut world = OreWorld {
            written: BTreeMap::new(),
            log: Vec::new(),
            scratch: None,
        };
        let mut random = LegacyRandom::new(seed);
        assert!(partial.place(&mut world, &mut random, [0, 20, 0]).unwrap());
        assert!(
            world.written.is_empty(),
            "discarded first matching target must not fall through to second target"
        );
        assert_eq!(random.next_long(), expected_next);
    }

    #[test]
    fn ore_height_check_excludes_outer_size_xz_edge() {
        // Vanilla 26.4 `OreFeature.place` queries `anyHeightMatches` on
        // `[xStart, xStart + sizeXZ - 1] x [zStart, zStart + sizeXZ - 1]`.
        // A tall column solely at `xStart + sizeXZ` must NOT trigger `doPlace`
        // or consume its per-sphere RNG draws.
        let state = |id: &str| Tag::compound([("id", Tag::String(id.into()))]);
        let names = [
            "minecraft:air",
            "minecraft:stone",
            "minecraft:dirt",
            "minecraft:cave_air",
            "minecraft:void_air",
        ];
        let registry = BlockRegistry::from_nbt(&Tag::compound([
            ("DataVersion", Tag::Int(crate::DATA_VERSION)),
            (
                "states",
                Tag::List(names.iter().map(|&n| state(n)).collect()),
            ),
            (
                "defaults",
                Tag::compound(
                    names
                        .iter()
                        .enumerate()
                        .map(|(i, n)| (*n, Tag::Int(i as i32))),
                ),
            ),
        ]))
        .unwrap();
        let bindings = FeatureBlockBindings::new(&registry, BTreeSet::new()).unwrap();
        let ore = OreFeature::from_json(
            r#"{"type":"minecraft:ore","discard_chance_on_air_exposure":0.0,"size":17,"targets":[{"state":{"id":"minecraft:dirt"},"target":{"predicate_type":"minecraft:block_match","block":"minecraft:stone"}}]}"#,
            &bindings,
        )
        .unwrap();
        let origin = [0, 80, 0];
        let spread_ceil = (17.0f32 / 8.0).ceil() as i32; // 3
        let max_radius = ((17.0f32 / 16.0 * 2.0 + 1.0) / 2.0).ceil() as i32; // 2
        let x_start = origin[0] - spread_ceil - max_radius; // -5
        let size_xz = 2 * (spread_ceil + max_radius); // 10
        let outer_x = x_start + size_xz; // +5 (excluded in Vanilla 26.4)

        struct EdgeHeightWorld {
            outer_x: i32,
            seen_any_size: Option<i32>,
        }
        impl FeatureWorld for EdgeHeightWorld {
            type Error = ();
            fn block(&mut self, _: [i32; 3]) -> Result<BlockStateId, ()> {
                Ok(BlockStateId(1))
            }
            fn set_block(&mut self, _: [i32; 3], _: BlockStateId, _: i32) -> Result<bool, ()> {
                Ok(true)
            }
        }
        impl PlacementContext for EdgeHeightWorld {
            fn generation(&self) -> crate::worldgen::anchor::WorldGenerationContext {
                crate::worldgen::anchor::WorldGenerationContext::new(-64, 384, 63)
            }
            fn min_y(&mut self) -> Result<i32, PlacementQueryError> {
                Ok(-64)
            }
            fn height(
                &mut self,
                _: HeightmapType,
                x: i32,
                _: i32,
            ) -> Result<i32, PlacementQueryError> {
                Ok(if x == self.outer_x { 100 } else { 60 })
            }
            fn any_height_at_least(
                &mut self,
                _: HeightmapType,
                _: [i32; 2],
                size: i32,
                _: i32,
            ) -> Result<Option<bool>, PlacementQueryError> {
                self.seen_any_size = Some(size);
                Ok(None)
            }
        }

        let mut world = EdgeHeightWorld {
            outer_x,
            seen_any_size: None,
        };
        let mut random = LegacyRandom::new(42);
        let mut expected = LegacyRandom::new(42);
        let _ = expected.next_float();
        let _ = expected.next_int_bound(3).unwrap();
        let _ = expected.next_int_bound(3).unwrap();

        assert!(!ore.place(&mut world, &mut random, origin).unwrap());
        assert_eq!(world.seen_any_size, Some(size_xz - 1));
        assert_eq!(
            random.next_long(),
            expected.next_long(),
            "rejected ore attempt must not advance RNG into doPlace"
        );
    }
}
