//! Apply ordered carving-mask intervals to pre-lighting terrain.
use super::{
    material_condition::{
        CompiledSurfaceRule, MaterialConditions, MaterialDensitySources, MaterialRule,
        MaterialSurfaceQueries,
    },
    material_stage::{SurfaceError, TopMaterialInputs, top_material_cell},
    terrain::{TerrainAquifer, TerrainBlockStates, TerrainChunk, TerrainError},
};
use crate::{
    heightmap::HeightmapState,
    registry::{BlockRegistry, BlockStateId},
};
use std::collections::BTreeSet;
use sunrise_core::{
    carving::CarvingMask, density::SamplerContext, noise::DensityVolume, position::BlockPos,
    random::RandomSource,
};

/// Per-state predicates resolved once from the world's block registry and
/// `minecraft:uncarvable` tag. Keep these bound to the same registry as the chunk.
pub struct CarvingBlocks {
    flags: Vec<u8>,
}
impl CarvingBlocks {
    pub fn from_registry(
        registry: &BlockRegistry,
        uncarvable: &BTreeSet<String>, // LOOKUP
    ) -> Result<Self, TerrainError> {
        // ORDER-FREE: sorted keys, error only
        for name in uncarvable.iter().map(String::as_str).chain([
            "minecraft:grass_block",
            "minecraft:mycelium",
            "minecraft:dirt",
        ]) {
            if registry.default_state(name).is_none() {
                return Err(TerrainError::InvalidState);
            }
        }
        let flags = (0..registry.len())
            .map(|index| {
                let name = &registry.state(BlockStateId(index as u32)).unwrap().name;
                u8::from(uncarvable.contains(name))
                    | (u8::from(matches!(
                        name.as_str(),
                        "minecraft:grass_block" | "minecraft:mycelium"
                    )) << 1)
                    | (u8::from(name == "minecraft:dirt") << 2)
            })
            .collect();
        Ok(Self { flags })
    }
    fn flags(&self, state: BlockStateId) -> Result<u8, TerrainError> {
        self.flags
            .get(state.0 as usize)
            .copied()
            .ok_or(TerrainError::InvalidState)
    }
}

/// Visit mask runs in packed order and each interval top to bottom. The filter
/// receives local X/Z and absolute Y before any block or aquifer lookup. A run
/// remembers grass/mycelium even if its aquifer returns no replacement. Exposed
/// dirt below subsequent carved cells is restored through `top_material`.
/// Earlier writes, aquifer state and fluid postprocessing survive later errors.
pub fn apply_carving_mask<R: RandomSource, S: MaterialSurfaceQueries, B: TerrainBlockStates>(
    chunk: &mut TerrainChunk<'_, B>,
    mask: &CarvingMask,
    rule: MaterialRule,
    inputs: TopMaterialInputs<'_, R, S>,
    aquifer: &mut (impl TerrainAquifer + ?Sized),
    blocks: &CarvingBlocks,
    filter: impl FnMut([i32; 3]) -> bool,
) -> Result<(), SurfaceError>
where
    R::Positional: Clone,
{
    apply_carving_mask_shared(
        chunk, mask, &rule, &mut None, inputs, aquifer, blocks, None, filter,
    )
}
/// `apply_carving_mask` with the rule compiled once for the chunks `shared`
/// serves (`MaterialConditions::add_shared_rule`).
pub fn apply_carving_mask_shared<
    R: RandomSource,
    S: MaterialSurfaceQueries,
    B: TerrainBlockStates,
>(
    chunk: &mut TerrainChunk<'_, B>,
    mask: &CarvingMask,
    rule: &MaterialRule,
    shared: &mut Option<CompiledSurfaceRule<R>>,
    inputs: TopMaterialInputs<'_, R, S>,
    aquifer: &mut (impl TerrainAquifer + ?Sized),
    blocks: &CarvingBlocks,
    noise_solid: Option<(DensityVolume, &[u8])>,
    filter: impl FnMut([i32; 3]) -> bool,
) -> Result<(), SurfaceError>
where
    R::Positional: Clone,
{
    if mask.is_empty() {
        return Ok(());
    }
    if let Some((volume, markers)) = noise_solid {
        let [sx, sy, sz] = volume.sizes();
        let [min_x, min_y, min_z] = volume.minimum();
        if sx != 16
            || sz != 16
            || volume.steps() != [1; 3]
            || volume.size() != markers.len()
            || min_x != chunk.position().x.wrapping_shl(4)
            || min_z != chunk.position().z.wrapping_shl(4)
            || min_y < chunk.min_y()
            || i64::from(min_y) + sy as i64 > i64::from(chunk.min_y()) + i64::from(chunk.height())
        {
            return Err(SurfaceError::InvalidVolume);
        }
    }
    // Restoring the dirt under a carved cell used to build a fresh material
    // worker, compile the whole surface rule and allocate its bindings for every
    // cell. One worker now serves the pass; only the 1x1x1 bindings move.
    let TopMaterialInputs {
        generation,
        root,
        surface,
        preliminary_surface,
        density_context,
    } = inputs;
    let volume =
        DensityVolume::new([1; 3], [0; 3], [1; 3]).map_err(|_| SurfaceError::InvalidVolume)?;
    let sources = MaterialDensitySources::new(
        surface,
        volume,
        preliminary_surface,
        SamplerContext::default(),
    )?;
    let mut worker =
        MaterialConditions::<R, _>::with_possible_biomes(generation, root, sources, None);
    worker.adopt_shared_buffers(shared);
    let result = carve_columns(
        chunk,
        mask,
        rule,
        shared,
        &mut worker,
        density_context,
        aquifer,
        blocks,
        noise_solid,
        filter,
    );
    // On failure too: `shared` keeps the lent rule and the density storage.
    worker.finish_shared(shared);
    result
}
fn carve_columns<R: RandomSource, S: MaterialSurfaceQueries, B: TerrainBlockStates>(
    chunk: &mut TerrainChunk<'_, B>,
    mask: &CarvingMask,
    rule: &MaterialRule,
    shared: &mut Option<CompiledSurfaceRule<R>>,
    worker: &mut MaterialConditions<R, MaterialDensitySources<S>>,
    density_context: &mut SamplerContext,
    aquifer: &mut (impl TerrainAquifer + ?Sized),
    blocks: &CarvingBlocks,
    noise_solid: Option<(DensityVolume, &[u8])>,
    mut filter: impl FnMut([i32; 3]) -> bool,
) -> Result<(), SurfaceError>
where
    R::Positional: Clone,
{
    let rule = worker.add_shared_rule(rule, shared)?;
    if let Some((volume, markers)) = noise_solid {
        return carve_noise_columns(
            chunk,
            mask,
            rule,
            worker,
            density_context,
            aquifer,
            blocks,
            volume,
            markers,
            filter,
        );
    }
    let cx = chunk.position().x.wrapping_shl(4);
    let cz = chunk.position().z.wrapping_shl(4);
    for column in mask.columns() {
        let mut found_surface = false;
        let x = cx.wrapping_add(column.x);
        let z = cz.wrapping_add(column.z);
        for y in (column.min_y..=column.max_y).rev() {
            if !filter([column.x, y, column.z]) {
                continue;
            }
            let flags = blocks.flags(chunk.block(x, y, z))?;
            if flags & 1 != 0 {
                continue;
            }
            found_surface |= flags & 2 != 0;
            let Some(state) = aquifer
                .compute_substance(density_context, [x, y, z], 0.)
                .map_err(TerrainError::from)?
            else {
                continue;
            };
            chunk.set_block_worldgen(x, y, z, state)?;
            if aquifer.should_schedule_fluid_update() && chunk.block_properties(state).has_fluid() {
                chunk.mark_postprocessing(x, y, z);
            }
            let below = y.wrapping_sub(1);
            if found_surface && blocks.flags(chunk.block(x, below, z))? & 4 != 0 {
                let submerged = chunk.block_properties(state).has_fluid();
                worker.retarget_surface_densities([x, below, z])?;
                let replacement = top_material_cell(
                    worker,
                    chunk,
                    rule,
                    BlockPos::new(x, below, z),
                    1,
                    1,
                    if submerged {
                        below.wrapping_add(1)
                    } else {
                        i32::MIN
                    },
                )?;
                if let Some(replacement) = replacement {
                    chunk.set_block_worldgen(x, below, z, replacement)?;
                    if chunk.block_properties(replacement).has_fluid() {
                        chunk.mark_postprocessing(x, below, z);
                    }
                }
            }
        }
    }
    Ok(())
}

/// Replays Vanilla 26.4's full per-column `NoiseColumn` walk when the original
/// SOLID markers are available. In particular, `carved_top_block` is set by an
/// aquifer replacement of the first SOLID block, then consumed by the next
/// solid block (which may need its dirt material rule reevaluated).
#[allow(clippy::too_many_arguments)]
fn carve_noise_columns<R: RandomSource, S: MaterialSurfaceQueries, B: TerrainBlockStates>(
    chunk: &mut TerrainChunk<'_, B>,
    mask: &CarvingMask,
    rule: usize,
    worker: &mut MaterialConditions<R, MaterialDensitySources<S>>,
    density_context: &mut SamplerContext,
    aquifer: &mut (impl TerrainAquifer + ?Sized),
    blocks: &CarvingBlocks,
    volume: DensityVolume,
    markers: &[u8],
    mut filter: impl FnMut([i32; 3]) -> bool,
) -> Result<(), SurfaceError>
where
    R::Positional: Clone,
{
    let [sx, sy, _] = volume.sizes();
    let [min_x, min_y, min_z] = volume.minimum();

    let mut active = [[false; 16]; 16];
    for column in mask.columns() {
        active[column.x as usize][column.z as usize] = true;
    }
    for (local_x, by_z) in active.iter().enumerate() {
        for (local_z, &has_carving) in by_z.iter().enumerate() {
            if !has_carving {
                continue;
            }
            let x = min_x.wrapping_add(local_x as i32);
            let z = min_z.wrapping_add(local_z as i32);
            let base = (local_x + local_z * sx) * sy;
            let mut solid_above_depth = 0i32;
            let mut fluid_height = i32::MIN;
            let mut next_ceiling_y = i32::MAX;
            let mut carved_top_block = false;

            for index in (0..sy).rev() {
                let y = min_y.wrapping_add(index as i32);
                let carved = mask.is_carved(local_x as i32, y, local_z as i32)
                    && filter([local_x as i32, y, local_z as i32]);
                if markers[base + index] == 0 {
                    if chunk.block_properties(chunk.block(x, y, z)).has_fluid() {
                        if fluid_height == i32::MIN {
                            fluid_height = y.wrapping_add(1);
                        }
                    } else {
                        solid_above_depth = 0;
                        fluid_height = i32::MIN;
                    }
                    carved_top_block &= carved;
                    continue;
                }

                let index = index as i32;
                if index <= next_ceiling_y {
                    let mut probe = index - 1;
                    while probe >= 0 && markers[base + probe as usize] != 0 {
                        probe -= 1;
                    }
                    // Vanilla 26.4 DimensionType.WAY_BELOW_MIN_Y, returned by
                    // NoiseColumn when no non-SOLID cell exists below this run.
                    next_ceiling_y = if probe >= 0 { probe + 1 } else { -32_512 };
                }
                solid_above_depth += 1;
                let solid_below_depth = index.wrapping_sub(next_ceiling_y).wrapping_add(1);
                let flags = blocks.flags(chunk.block(x, y, z))?;
                if carved
                    && flags & 1 == 0
                    && let Some(state) = aquifer
                        .compute_substance(density_context, [x, y, z], 0.)
                        .map_err(TerrainError::from)?
                {
                    carved_top_block |= solid_above_depth == 1;
                    chunk.set_block_worldgen(x, y, z, state)?;
                    if aquifer.should_schedule_fluid_update()
                        && chunk.block_properties(state).has_fluid()
                    {
                        chunk.mark_postprocessing(x, y, z);
                    }
                    continue;
                }

                if carved_top_block {
                    if flags & 4 != 0 {
                        worker.retarget_surface_densities([x, y, z])?;
                        let replacement = top_material_cell(
                            worker,
                            chunk,
                            rule,
                            BlockPos::new(x, y, z),
                            1,
                            solid_below_depth,
                            fluid_height,
                        )?;
                        if let Some(replacement) = replacement {
                            chunk.set_block_worldgen(x, y, z, replacement)?;
                            if chunk.block_properties(replacement).has_fluid() {
                                chunk.mark_postprocessing(x, y, z);
                            }
                        }
                    }
                    carved_top_block = false;
                }
            }
        }
    }
    Ok(())
}
