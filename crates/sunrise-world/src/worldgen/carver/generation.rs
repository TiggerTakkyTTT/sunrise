//! Biome-selected neighboring carvers and their per-entry legacy seeds.
use super::{CanyonCarver, CarverError, CaveCarver};
use crate::worldgen::{
    DecodeError, Object, anchor::WorldGenerationContext, density::identifier, required,
    tags::TagDefinitions,
};
use std::{collections::BTreeMap, sync::Arc};
use sunrise_core::{
    carving::{CarverOutput, CarvingMask, CarvingMaskError},
    position::ChunkPos,
    random::{LegacyRandom, RandomSource},
};

#[derive(Clone, Debug)]
pub enum WorldCarver {
    Cave(CaveCarver),
    Canyon(CanyonCarver),
}
impl WorldCarver {
    pub fn from_json(json: &str) -> Result<Self, DecodeError> {
        let object: Object = serde_json::from_str(json)?;
        match identifier(&serde_json::from_str::<String>(
            required(&object, "type")?.get(),
        )?)?
        .as_str()
        {
            "minecraft:cave" => Ok(Self::Cave(CaveCarver::from_json(json)?)),
            "minecraft:canyon" => Ok(Self::Canyon(CanyonCarver::from_json(json)?)),
            _ => Err(DecodeError::Field("world carver type")),
        }
    }
    pub fn is_start_chunk(&self, random: &mut impl RandomSource) -> bool {
        match self {
            Self::Cave(c) => c.is_start_chunk(random),
            Self::Canyon(c) => c.is_start_chunk(random),
        }
    }
    pub fn carve<O: CarverOutput>(
        &self,
        context: WorldGenerationContext,
        random: &mut impl RandomSource,
        target: ChunkPos,
        origin: ChunkPos,
        output: &mut O,
    ) -> Result<bool, CarverError<O::Error>> {
        match self {
            Self::Cave(c) => c.carve(context, random, target, origin, output),
            Self::Canyon(c) => c.carve(context, random, target, origin, output),
        }
    }
}
/// Immutable carver holders and their bound tags.
pub struct CarverCatalog {
    definitions: BTreeMap<String, Arc<WorldCarver>>, // LOOKUP
    tags: BTreeMap<String, Vec<String>>,             // LOOKUP
}
impl CarverCatalog {
    pub fn from_json(definitions: &BTreeMap<String, String>) -> Result<Self, DecodeError> {
        let mut result = BTreeMap::new(); // LOOKUP
        // ORDER-FREE: sorted keys
        for (name, json) in definitions {
            let name = identifier(name)?;
            if result
                .insert(name, Arc::new(WorldCarver::from_json(json)?))
                .is_some()
            {
                return Err(DecodeError::Field("duplicate carver name"));
            }
        }
        Ok(Self {
            definitions: result,
            tags: BTreeMap::new(),
        })
    }

    pub(crate) fn with_tags(mut self, definitions: &TagDefinitions) -> Self {
        let bound = definitions.bind(|id, _| self.contains(id).then(|| id.to_owned()));
        for (tag, missing) in bound.missing {
            log::warn!("carver tag {tag} has missing entries: {missing:?}");
        }
        self.tags = bound.tags;
        self
    }

    /// Direct reads of the accepted immutable registry, shared with generic level lookups.
    pub(crate) fn contains(&self, id: &str) -> bool {
        self.definitions.contains_key(id)
    }
    pub(crate) fn names(&self) -> impl Iterator<Item = &str> {
        self.definitions.keys().map(String::as_str) // ORDER-FREE: sorted keys
    }
    pub fn decode_set(&self, json: &str) -> Result<Vec<Arc<WorldCarver>>, DecodeError> {
        use crate::holder_set::{StringLookup, resolve_with_inline};
        let value = serde_json::from_str(json)?;
        let lookup = StringLookup {
            what: "carver",
            ids: Some(&|| self.definitions.keys().cloned().collect()), // ORDER-FREE: sorted keys
            entry: &|id| {
                let id = identifier(id).map_err(|error| error.to_string())?;
                self.contains(&id)
                    .then(|| vec![id.clone()])
                    .ok_or_else(|| format!("unknown carver {id}"))
            },
            tag: &|tag| {
                let tag =
                    crate::worldgen::tags::identifier(tag).map_err(|error| error.to_string())?;
                self.tags
                    .get(&tag)
                    .cloned()
                    .ok_or_else(|| format!("unknown carver tag {tag}"))
            },
            defined_tag: Some(&|tag| {
                let tag = match crate::worldgen::tags::identifier(tag) {
                    Ok(tag) => tag,
                    Err(error) => return Some(Err(error.to_string())),
                };
                self.tags.get(&tag).cloned().map(Ok)
            }),
        };
        let direct = std::cell::RefCell::new(BTreeMap::new()); // LOOKUP
        let holders = resolve_with_inline(&value, &lookup, false, &|holder| {
            let json = holder.to_string();
            let mut direct = direct.borrow_mut();
            if let std::collections::btree_map::Entry::Vacant(entry) = direct.entry(json.clone()) {
                let carver =
                    WorldCarver::from_json(entry.key()).map_err(|error| error.to_string())?;
                entry.insert(Arc::new(carver));
            }
            Ok(json)
        })?;
        let direct = direct.into_inner();
        Ok(holders
            .iter()
            .map(|id| {
                self.definitions
                    .get(id)
                    .unwrap_or_else(|| &direct[id])
                    .clone()
            })
            .collect())
    }
}

#[derive(Debug)]
pub enum MaskGenerationError<E> {
    Source(E),
    Mask(CarvingMaskError),
    Carver(CarverError<CarvingMaskError>),
}
impl<E: std::fmt::Display> std::fmt::Display for MaskGenerationError<E> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Source(e) => e.fmt(f),
            Self::Mask(e) => e.fmt(f),
            Self::Carver(e) => e.fmt(f),
        }
    }
}
impl<E: std::error::Error + 'static> std::error::Error for MaskGenerationError<E> {}

/// Build the union mask from a 17×17 origin neighborhood, X then Z. The provider
/// selects each origin's ordered biome carvers using its uncached biome resolver
/// at the origin's minimum quart X/Z and quart Y=0. Repeated entries keep their
/// individual ordinal seeds. The caller applies a successfully returned mask.
pub fn generate_carving_mask<'a, E>(
    world_seed: i64,
    target: ChunkPos,
    context: WorldGenerationContext,
    upgrading: bool,
    carvers: impl FnMut(ChunkPos) -> Result<&'a [Arc<WorldCarver>], E>,
) -> Result<CarvingMask, MaskGenerationError<E>> {
    generate_carving_mask_for_height(
        world_seed,
        target,
        context,
        context.min_y,
        context.height,
        upgrading,
        carvers,
    )
}
/// [`generate_carving_mask`] clamped to both `context` (noise settings) and the
/// chunk's build height (`NoiseBasedChunkGenerator`: `Math.max(verticalAnchorContext.minY(),
/// heightAccessor.getMinY()) + 1` to `Math.min(verticalAnchorContext.maxY(),
/// heightAccessor.getMaxY()) - protectedBlocksOnTop`).
pub fn generate_carving_mask_for_height<'a, E>(
    world_seed: i64,
    target: ChunkPos,
    context: WorldGenerationContext,
    chunk_min_y: i32,
    chunk_height: i32,
    upgrading: bool,
    carvers: impl FnMut(ChunkPos) -> Result<&'a [Arc<WorldCarver>], E>,
) -> Result<CarvingMask, MaskGenerationError<E>> {
    let (min, max) = mask_bounds_for_height(context, chunk_min_y, chunk_height, upgrading);
    let mut mask = CarvingMask::new(min, max).map_err(MaskGenerationError::Mask)?;
    carve_mask(&mut mask, world_seed, target, context, carvers)?;
    Ok(mask)
}
/// [`generate_carving_mask`] into a reused mask: a held mask is reset in place, keeping its words.
pub fn generate_carving_mask_into<'a, E>(
    mask: &mut Option<CarvingMask>,
    world_seed: i64,
    target: ChunkPos,
    context: WorldGenerationContext,
    upgrading: bool,
    carvers: impl FnMut(ChunkPos) -> Result<&'a [Arc<WorldCarver>], E>,
) -> Result<(), MaskGenerationError<E>> {
    generate_carving_mask_into_for_height(
        mask,
        world_seed,
        target,
        context,
        context.min_y,
        context.height,
        upgrading,
        carvers,
    )
}
/// [`generate_carving_mask_for_height`] into a reused mask: a held mask is reset in place, keeping its words.
#[allow(clippy::too_many_arguments)]
pub fn generate_carving_mask_into_for_height<'a, E>(
    mask: &mut Option<CarvingMask>,
    world_seed: i64,
    target: ChunkPos,
    context: WorldGenerationContext,
    chunk_min_y: i32,
    chunk_height: i32,
    upgrading: bool,
    carvers: impl FnMut(ChunkPos) -> Result<&'a [Arc<WorldCarver>], E>,
) -> Result<(), MaskGenerationError<E>> {
    let (min, max) = mask_bounds_for_height(context, chunk_min_y, chunk_height, upgrading);
    let mask = match mask {
        Some(mask) => {
            mask.reset(min, max).map_err(MaskGenerationError::Mask)?;
            mask
        }
        None => mask.insert(CarvingMask::new(min, max).map_err(MaskGenerationError::Mask)?),
    };
    carve_mask(mask, world_seed, target, context, carvers)
}
fn mask_bounds_for_height(
    context: WorldGenerationContext,
    chunk_min_y: i32,
    chunk_height: i32,
    upgrading: bool,
) -> (i32, i32) {
    let min = context.min_y.max(chunk_min_y).wrapping_add(1);
    let context_max = context.min_y.wrapping_add(context.height).wrapping_sub(1);
    let chunk_max = chunk_min_y.wrapping_add(chunk_height).wrapping_sub(1);
    let max = context_max
        .min(chunk_max)
        .wrapping_sub(if upgrading { 0 } else { 7 });
    (min, max)
}
fn carve_mask<'a, E>(
    mask: &mut CarvingMask,
    world_seed: i64,
    target: ChunkPos,
    context: WorldGenerationContext,
    mut carvers: impl FnMut(ChunkPos) -> Result<&'a [Arc<WorldCarver>], E>,
) -> Result<(), MaskGenerationError<E>> {
    for dx in -8..=8 {
        for dz in -8..=8 {
            let origin = ChunkPos::new(target.x.wrapping_add(dx), target.z.wrapping_add(dz));
            let selected = carvers(origin).map_err(MaskGenerationError::Source)?;
            for (index, carver) in selected.iter().enumerate() {
                let mut random =
                    large_feature_random(world_seed.wrapping_add(index as i64), origin);
                if carver.is_start_chunk(&mut random) {
                    carver
                        .carve(context, &mut random, target, origin, mask)
                        .map_err(MaskGenerationError::Carver)?;
                }
            }
        }
    }
    Ok(())
}
/// The legacy `WorldgenRandom.setLargeFeatureSeed` stream used by carving.
pub fn large_feature_random(seed: i64, origin: ChunkPos) -> LegacyRandom {
    let mut random = LegacyRandom::new(seed);
    let x = random.next_long();
    let z = random.next_long();
    random
        .set_seed(i64::from(origin.x).wrapping_mul(x) ^ i64::from(origin.z).wrapping_mul(z) ^ seed);
    random
}

#[cfg(test)]
mod tests {
    use super::*;

    fn canyon_carver() -> Arc<WorldCarver> {
        Arc::new(
            WorldCarver::from_json(
                r#"{
                    "type": "minecraft:canyon",
                    "probability": 1.0,
                    "y": {
                        "type": "minecraft:uniform",
                        "min_inclusive": { "absolute": 0 },
                        "max_inclusive": { "absolute": 16 }
                    },
                    "vertical_rotation": { "type": "minecraft:constant", "value": -0.25 },
                    "shape": {
                        "distance_factor": { "type": "minecraft:constant", "value": 1.0 },
                        "thickness": { "type": "minecraft:constant", "value": 4.0 },
                        "width_smoothness": 3,
                        "horizontal_radius_factor": { "type": "minecraft:constant", "value": 1.0 },
                        "vertical_radius_default_factor": 1.0,
                        "vertical_radius_center_factor": 0.0,
                        "y_scale": { "type": "minecraft:constant", "value": 3.0 }
                    }
                }"#,
            )
            .unwrap(),
        )
    }

    #[test]
    fn canyon_respects_noise_min_y_above_dimension_min_y() {
        let carvers = vec![canyon_carver()];
        let target = ChunkPos::new(0, 0);
        // Noise settings min_y = 0, height = 128 inside a dimension with min_y = -64, height = 384.
        let noise_ctx = WorldGenerationContext::new(0, 128, 63);
        let mismatched =
            generate_carving_mask_for_height(42, target, noise_ctx, -64, 384, false, |_| {
                Ok::<_, ()>(carvers.as_slice())
            })
            .expect("mismatched dimension/noise min_y must not fail or panic");
        let equal = generate_carving_mask_for_height(42, target, noise_ctx, 0, 128, false, |_| {
            Ok::<_, ()>(carvers.as_slice())
        })
        .expect("equal dimension/noise min_y");

        assert_eq!(mismatched.min_y(), 1);
        assert_eq!(mismatched.max_y(), 120);
        assert_eq!(mismatched.min_y(), equal.min_y());
        assert_eq!(mismatched.max_y(), equal.max_y());
        assert!(!mismatched.is_empty(), "canyon should carve cells");

        for x in 0..16 {
            for z in 0..16 {
                // Below noise_min_y + 1 must never be carved.
                for y in -64..=1 {
                    assert!(
                        !mismatched.is_carved(x, y, z),
                        "unexpected carve below noise min at ({x}, {y}, {z})"
                    );
                }
                for y in 0..128 {
                    assert_eq!(
                        mismatched.is_carved(x, y, z),
                        equal.is_carved(x, y, z),
                        "carved state diverged at ({x}, {y}, {z})"
                    );
                }
            }
        }

        // When chunk min_y > noise min_y, mask min clamps up to chunk_min_y + 1.
        let raised_chunk =
            generate_carving_mask_for_height(42, target, noise_ctx, 16, 128, false, |_| {
                Ok::<_, ()>(carvers.as_slice())
            })
            .unwrap();
        assert_eq!(raised_chunk.min_y(), 17);
        assert_eq!(raised_chunk.max_y(), 120);
    }
}
