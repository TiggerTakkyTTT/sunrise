//! Surface-stage column traversal and pre-lighting chunk writes.
use super::{
    DecodeError,
    anchor::WorldGenerationContext,
    material_condition::{
        BandRule, CompiledSurfaceRule, MaterialConditions, MaterialDensitySources, MaterialRule,
        MaterialRuleError, MaterialSurfaceQueries,
    },
    material_extensions::{ExtensionError, MaterialCell, MaterialColumn, MaterialExtensions},
    terrain::{ColumnBounds, TerrainBlockStates, TerrainChunk, TerrainError},
};
use crate::{
    heightmap::{HeightmapState, HeightmapType},
    registry::BlockStateId,
};
use std::sync::Arc;
use sunrise_core::{
    carving::CarvingMask,
    density::{DensitySampler, SamplerContext},
    noise::DensityVolume,
    position::BlockPos,
    random::RandomSource,
};

pub struct SurfaceInputs<'a, R: RandomSource, S: MaterialSurfaceQueries> {
    pub generation: WorldGenerationContext,
    pub noise_volume: DensityVolume,
    /// Final-density cells from the preceding noise fill. Positive cells are
    /// vanilla's internal `NoiseColumn.SOLID` markers until this rule writes
    /// their actual block state.
    pub noise_density: Option<&'a mut [f32]>,
    /// Explicit NoiseColumn.SOLID results from aquifer pressure barriers, parallel to density.
    pub noise_solid_markers: Option<&'a mut [u8]>,
    pub root: R::Positional,
    pub surface: S,
    pub preliminary_surface: Arc<dyn DensitySampler>,
    pub density_context: &'a mut SamplerContext,
    /// Inclusive generation write bounds, contained within the chunk.
    pub write_min_y: i32,
    pub write_max_y: i32,
}
pub struct TopMaterialInputs<'a, R: RandomSource, S: MaterialSurfaceQueries> {
    pub generation: WorldGenerationContext,
    pub root: R::Positional,
    pub surface: S,
    pub preliminary_surface: Arc<dyn DensitySampler>,
    pub density_context: &'a mut SamplerContext,
}
#[derive(Debug)]
pub enum SurfaceError {
    Terrain(TerrainError),
    Rule(MaterialRuleError),
    Decode(DecodeError),
    InvalidBounds,
    InvalidVolume,
    IterationLimit,
}
impl std::fmt::Display for SurfaceError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{self:?}")
    }
}
impl std::error::Error for SurfaceError {}
impl From<TerrainError> for SurfaceError {
    fn from(e: TerrainError) -> Self {
        Self::Terrain(e)
    }
}
impl From<MaterialRuleError> for SurfaceError {
    fn from(e: MaterialRuleError) -> Self {
        Self::Rule(e)
    }
}
impl From<DecodeError> for SurfaceError {
    fn from(e: DecodeError) -> Self {
        Self::Decode(e)
    }
}
impl From<ExtensionError<SurfaceError>> for SurfaceError {
    fn from(e: ExtensionError<SurfaceError>) -> Self {
        match e {
            ExtensionError::Column(e) => e,
            ExtensionError::IterationLimit => Self::IterationLimit,
        }
    }
}

/// What the surface walk tells blocks apart by.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BlockKind {
    Air,
    Fluid,
    Solid,
}
impl BlockKind {
    fn of<B: TerrainBlockStates>(chunk: &TerrainChunk<'_, B>, state: BlockStateId) -> Self {
        Self::from_properties(chunk.block_properties(state))
    }
    fn from_properties(properties: impl HeightmapState) -> Self {
        if properties.is_air() {
            Self::Air
        } else if properties.has_fluid() {
            Self::Fluid
        } else {
            Self::Solid
        }
    }
}
/// One column's resolved blocks and their kinds, refilled per column and
/// kept across columns.
#[derive(Default)]
struct ColumnCache {
    states: Vec<BlockStateId>,
    kinds: Vec<BlockKind>,
}
struct Column<'a, 'r, B: TerrainBlockStates> {
    chunk: &'a mut TerrainChunk<'r, B>,
    x: i32,
    z: i32,
    min: i32,
    max: i32,
    noise_density: Option<&'a mut [f32]>,
    noise_solid_markers: Option<&'a mut [u8]>,
    noise_min_y: i32,
    noise_height: usize,
    /// Blocks `low..=high`, updated by `set_block`. The surface walk reads a
    /// column twice (top to bottom, then the stone-depth look-behind); the
    /// palette decode and property lookup are paid once per block.
    cache: &'a mut ColumnCache,
    low: i32,
    high: i32,
    /// This column's `TerrainChunk::worldgen_column_bounds`: most writes are
    /// far below the heightmaps and need no update.
    bounds: Option<ColumnBounds>,
}
impl<'a, 'r, B: TerrainBlockStates> Column<'a, 'r, B> {
    fn new(
        chunk: &'a mut TerrainChunk<'r, B>,
        x: i32,
        z: i32,
        min: i32,
        max: i32,
        top: i32,
        noise_density: Option<&'a mut [f32]>,
        noise_solid_markers: Option<&'a mut [u8]>,
        noise_min_y: i32,
        noise_height: usize,
        cache: &'a mut ColumnCache,
    ) -> Self {
        let chunk_min = chunk.min_y();
        let chunk_max = chunk_min.wrapping_add(chunk.height()).wrapping_sub(1);
        let high = top.min(chunk_max);
        let low = min.max(chunk_min);
        cache.states.clear();
        cache.kinds.clear();
        if high >= low {
            let count = (high - low + 1) as usize;
            cache.states.reserve(count);
            cache.kinds.reserve(count);
            // An all-air or one-state section part comes as one run, and runs
            // of one state share a kind lookup.
            let blocks: &TerrainChunk<'r, B> = chunk;
            let mut last = None;
            blocks.column_runs(x, z, low, high, |state, run| {
                let kind = match last {
                    Some((seen, kind)) if seen == state => kind,
                    _ => {
                        let kind = BlockKind::of(blocks, state);
                        last = Some((state, kind));
                        kind
                    }
                };
                cache.states.extend(std::iter::repeat_n(state, run));
                cache.kinds.extend(std::iter::repeat_n(kind, run));
            });
        }
        let bounds = chunk.worldgen_column_bounds(x, z);
        Self {
            chunk,
            x,
            z,
            min,
            max,
            noise_density,
            noise_solid_markers,
            noise_min_y,
            noise_height,
            cache,
            low,
            high,
            bounds,
        }
    }
    fn cache_index(&self, y: i32) -> Option<usize> {
        (y >= self.low && y <= self.high).then(|| (y - self.low) as usize)
    }
    fn kind(&self, y: i32) -> BlockKind {
        if self.noise_solid(y) {
            return BlockKind::Solid;
        }
        match self.cache_index(y) {
            Some(index) => self.cache.kinds[index],
            None => BlockKind::of(self.chunk, self.chunk.block(self.x, y, self.z)),
        }
    }
    fn noise_index(&self, y: i32) -> Option<usize> {
        let dy = y.checked_sub(self.noise_min_y)?;
        let dy = usize::try_from(dy).ok()?;
        (dy < self.noise_height).then_some(
            ((self.x as usize & 15) + (self.z as usize & 15) * 16) * self.noise_height + dy,
        )
    }
    fn noise_solid(&self, y: i32) -> bool {
        self.noise_index(y).is_some_and(|index| {
            self.noise_solid_markers
                .as_deref()
                .and_then(|markers| markers.get(index))
                .is_some_and(|marked| *marked != 0)
                || self
                    .noise_density
                    .as_deref()
                    .and_then(|density| density.get(index))
                    .is_some_and(|density| *density > 0.0)
        })
    }
    /// Whether `state` may be written at a whole run at once (`fill_opaque`):
    /// it is opaque for every heightmap the current stage keeps, and carries
    /// no fluid, so `set_block` would have marked no post-processing block.
    /// The column's bounds must be known: a missing map takes the single-block
    /// path, which primes it.
    fn fills_runs(&self, state: BlockStateId) -> bool {
        self.bounds.is_some() && self.chunk.stage_heightmaps_opaque(state)
    }
    /// Write `state` at every y in `low..=high`, high first, all of them solid
    /// blocks of this column: the top block takes the single-block path, the
    /// run below it the section fill.
    ///
    /// `state` is opaque, so `Heightmap::update` can only raise a map, at the
    /// y written: the top write raises it once and every lower y is then at or
    /// below `first_available - 2`, where the single-block path skips it. One
    /// update at the top therefore leaves the maps (and their bounds, which
    /// only follow a change) as a write per block leaves them.
    fn fill_opaque(
        &mut self,
        low: i32,
        high: i32,
        state: BlockStateId,
    ) -> Result<(), SurfaceError> {
        let high = high.min(self.max);
        let low = low.max(self.min);
        if high < low {
            return Ok(());
        }
        self.set_block(high, state)?;
        if high > low {
            match self.bounds {
                // A missing map takes the single-block path, which primes it.
                None => {
                    for y in (low..high).rev() {
                        self.set_block(y, state)?;
                    }
                    return Ok(());
                }
                Some(_) => {
                    self.chunk
                        .fill_solid_run(self.x, high - 1, self.z, high - low, state)?;
                }
            }
        }
        if let (Some(lo), Some(hi)) = (self.cache_index(low), self.cache_index(high)) {
            let kind = BlockKind::of(self.chunk, state);
            self.cache.states[lo..=hi].fill(state);
            self.cache.kinds[lo..=hi].fill(kind);
        }
        Ok(())
    }
}
impl<B: TerrainBlockStates> MaterialColumn for Column<'_, '_, B> {
    type Error = SurfaceError;
    fn cell(&mut self, y: i32) -> Result<MaterialCell, SurfaceError> {
        Ok(if self.noise_solid(y) {
            MaterialCell::Solid
        } else {
            MaterialCell::Block(self.block(y)?)
        })
    }
    fn block(&mut self, y: i32) -> Result<BlockStateId, SurfaceError> {
        Ok(match self.cache_index(y) {
            Some(index) => self.cache.states[index],
            None => self.chunk.block(self.x, y, self.z),
        })
    }
    fn set_block(&mut self, y: i32, state: BlockStateId) -> Result<(), SurfaceError> {
        if y >= self.min && y <= self.max {
            let properties = self.chunk.block_properties(state);
            // Most of the Nether's rule writes netherrack over netherrack.
            if self.block(y)? != state {
                self.chunk
                    .set_block_worldgen_column(self.x, y, self.z, state, &mut self.bounds)?;
                if let Some(index) = self.cache_index(y) {
                    self.cache.states[index] = state;
                    self.cache.kinds[index] = BlockKind::from_properties(properties);
                }
            }
            if properties.has_fluid() {
                self.chunk.mark_postprocessing(self.x, y, self.z);
            }
        }
        Ok(())
    }
    fn set_solid(&mut self, y: i32) -> Result<(), SurfaceError> {
        if let Some(index) = self.noise_index(y)
            && let Some(density) = self
                .noise_density
                .as_deref_mut()
                .and_then(|v| v.get_mut(index))
        {
            *density = 1.0;
            if let Some(marker) = self
                .noise_solid_markers
                .as_deref_mut()
                .and_then(|v| v.get_mut(index))
            {
                *marker = 1;
            }
            return Ok(());
        }
        Err(SurfaceError::InvalidVolume)
    }
    fn is_air(&self, state: BlockStateId) -> bool {
        self.chunk.block_properties(state).is_air()
    }
    fn same_block(&self, left: BlockStateId, right: BlockStateId) -> bool {
        self.chunk.same_block(left, right)
    }
}
fn first_available<B: TerrainBlockStates>(
    chunk: &mut TerrainChunk<'_, B>,
    x: i32,
    z: i32,
) -> Result<i32, SurfaceError> {
    if chunk.heightmap(HeightmapType::WorldSurfaceWg).is_none() {
        chunk.prime_heightmaps(&[HeightmapType::WorldSurfaceWg])?;
    }
    chunk
        .heightmap(HeightmapType::WorldSurfaceWg)
        .unwrap()
        .first_available(x, z)
        .map_err(TerrainError::from)
        .map_err(SurfaceError::from)
}
fn noise_first_available<B: TerrainBlockStates>(
    chunk: &mut TerrainChunk<'_, B>,
    x: i32,
    z: i32,
    noise_density: Option<&[f32]>,
    noise_solid_markers: Option<&[u8]>,
    noise_min_y: i32,
    noise_height: usize,
) -> Result<i32, SurfaceError> {
    let min = chunk.min_y();
    let max = min.wrapping_add(chunk.height());
    if noise_density.is_none() && noise_solid_markers.is_none() {
        return first_available(chunk, x, z);
    }
    if noise_density.is_some_and(|density| density.len() != 16 * 16 * noise_height)
        || noise_solid_markers.is_some_and(|markers| markers.len() != 16 * 16 * noise_height)
    {
        return Err(SurfaceError::InvalidVolume);
    }
    let col_base = ((x as usize & 15) + (z as usize & 15) * 16) * noise_height;
    for y in (min..max).rev() {
        let block = chunk.block(x, y, z);
        let dy = y.wrapping_sub(noise_min_y);
        let solid = usize::try_from(dy)
            .ok()
            .filter(|&dy| dy < noise_height)
            .is_some_and(|dy| {
                let index = col_base + dy;
                noise_solid_markers
                    .and_then(|markers| markers.get(index))
                    .is_some_and(|&marked| marked != 0)
                    || noise_density
                        .and_then(|density| density.get(index))
                        .is_some_and(|&density| density > 0.0)
            });
        if solid || BlockKind::of(chunk, block) != BlockKind::Air {
            return Ok(y.wrapping_add(1));
        }
    }
    Ok(min)
}
fn tick(remaining: &mut usize) -> Result<(), SurfaceError> {
    if *remaining == 0 {
        return Err(SurfaceError::IterationLimit);
    }
    *remaining -= 1;
    Ok(())
}

/// Apply a compiled top-material rule at one position with a worker the caller
/// built once. Carvers restore many cells per pass, so the rule is compiled and
/// the density bindings created once instead of per restored block.
pub(crate) fn top_material_cell<
    R: RandomSource,
    S: MaterialSurfaceQueries,
    B: TerrainBlockStates,
>(
    worker: &mut MaterialConditions<R, S>,
    chunk: &mut TerrainChunk<'_, B>,
    rule: usize,
    position: BlockPos,
    solid_above_depth: i32,
    solid_below_depth: i32,
    fluid_height: i32,
) -> Result<Option<BlockStateId>, SurfaceError> {
    let (lx, lz) = (position.x & 15, position.z & 15);
    let gx = first_available(chunk, (lx + 1).min(15), lz)?.wrapping_sub(first_available(
        chunk,
        (lx - 1).max(0),
        lz,
    )?);
    let gz = first_available(chunk, lx, (lz + 1).min(15))?.wrapping_sub(first_available(
        chunk,
        lx,
        (lz - 1).max(0),
    )?);
    worker.update_xz(position.x, position.z, gx, gz);
    worker.update_y(
        solid_above_depth,
        solid_below_depth,
        fluid_height,
        position.y,
    );
    worker.try_apply(rule, position).map_err(SurfaceError::from)
}

/// Evaluate the replacement surface under a carved block. Each call binds a
/// fresh one-cell material context, without restricting possible biomes, and
/// uses one stone block above/below. The caller applies the returned state.
/// Required heightmaps may be primed; block values are not changed here.
/// The caller's density context is retained on successful and failed evaluation.
pub fn top_material<R: RandomSource, S: MaterialSurfaceQueries, B: TerrainBlockStates>(
    chunk: &mut TerrainChunk<'_, B>,
    rule: MaterialRule,
    inputs: TopMaterialInputs<'_, R, S>,
    position: BlockPos,
    submerged: bool,
) -> Result<Option<BlockStateId>, SurfaceError> {
    let volume = DensityVolume::new([1; 3], [position.x, position.y, position.z], [1; 3])
        .map_err(|_| SurfaceError::InvalidVolume)?;
    let mut sources = MaterialDensitySources::new(
        inputs.surface,
        volume,
        inputs.preliminary_surface,
        SamplerContext::default(),
    )?;
    std::mem::swap(sources.sampler_context_mut(), inputs.density_context);
    let mut worker = MaterialConditions::<R, _>::with_possible_biomes(
        inputs.generation,
        inputs.root,
        sources,
        None,
    );
    let result = (|| {
        let rule = worker.add_rule(rule)?;
        top_material_cell(
            &mut worker,
            chunk,
            rule,
            position,
            1,
            1,
            if submerged {
                position.y.wrapping_add(1)
            } else {
                i32::MIN
            },
        )
    })();
    let (_, mut context) = worker.into_surface().into_parts();
    std::mem::swap(&mut context, inputs.density_context);
    result
}

/// Build one chunk's surface in vanilla X/Z/descending-Y order. Required heightmaps
/// are updated during writes, so later columns observe earlier modifications.
/// Providers, rule roots, extensions and random settings must belong to one world.
/// Failures retain prior chunk writes and fluid postprocessing entries.
pub fn build_surface<R: RandomSource, S: MaterialSurfaceQueries, B: TerrainBlockStates>(
    chunk: &mut TerrainChunk<'_, B>,
    rule: MaterialRule,
    inputs: SurfaceInputs<'_, R, S>,
    extensions: &MaterialExtensions<R::Positional>,
) -> Result<(), SurfaceError>
where
    R::Positional: Clone,
{
    build_surface_shared(chunk, &rule, &mut None, inputs, extensions)
}
/// `build_surface` with the rule compiled once for the chunks `shared` serves
/// (`MaterialConditions::add_shared_rule`): one world's, one worker's.
pub fn build_surface_shared<R: RandomSource, S: MaterialSurfaceQueries, B: TerrainBlockStates>(
    chunk: &mut TerrainChunk<'_, B>,
    rule: &MaterialRule,
    shared: &mut Option<CompiledSurfaceRule<R>>,
    inputs: SurfaceInputs<'_, R, S>,
    extensions: &MaterialExtensions<R::Positional>,
) -> Result<(), SurfaceError>
where
    R::Positional: Clone,
{
    build_surface_shared_with_carving(chunk, rule, shared, inputs, extensions, None)
}
/// `build_surface_shared`, additionally passing Vanilla 26.4's `CarvingMask`
/// so `extendFrozenOcean` skips writes to carved cells (`ChunkTerrainBuilder.createBlockColumn`).
pub(crate) fn build_surface_shared_with_carving<
    R: RandomSource,
    S: MaterialSurfaceQueries,
    B: TerrainBlockStates,
>(
    chunk: &mut TerrainChunk<'_, B>,
    rule: &MaterialRule,
    shared: &mut Option<CompiledSurfaceRule<R>>,
    inputs: SurfaceInputs<'_, R, S>,
    extensions: &MaterialExtensions<R::Positional>,
    carving_mask: Option<&CarvingMask>,
) -> Result<(), SurfaceError>
where
    R::Positional: Clone,
{
    let min = chunk.min_y();
    let max = min + chunk.height() - 1;
    if inputs.write_min_y < min
        || inputs.write_max_y > max
        || inputs.write_min_y > inputs.write_max_y
    {
        return Err(SurfaceError::InvalidBounds);
    }
    if inputs
        .noise_density
        .as_deref()
        .is_some_and(|density| density.len() != inputs.noise_volume.size())
    {
        return Err(SurfaceError::InvalidVolume);
    }
    let block_highest = chunk
        .highest_filled_section_index()
        .map_or(min - 1, |i| min + (i as i32) * 16 + 15);
    let noise_highest = inputs.noise_density.as_deref().and_then(|density| {
        let noise_height = inputs.noise_volume.sizes()[1];
        density
            .iter()
            .rposition(|value| *value > 0.0)
            .map(|index| inputs.noise_volume.minimum()[1] + (index % noise_height) as i32)
    });
    let highest = noise_highest.map_or(block_highest, |noise| block_highest.max(noise));
    // The ore veins' densities are sampled over this volume, each over its
    // own vein's rows of it when one of them is first read
    // (`bind_density_rows`). Above the highest y a vein can place a block at,
    // no density is asked for. Cutting the volume's top keeps every value
    // below it (interpolation steps up from each cell's bottom).
    let top = highest.min(rule.ore_vein_top());
    let sizes = inputs.noise_volume.sizes();
    let origin = inputs.noise_volume.minimum();
    let height = top.wrapping_sub(origin[1]).wrapping_add(1).max(1);
    let expected = DensityVolume::new([sizes[0] as i32, height, sizes[2] as i32], origin, [1; 3])
        .map_err(|_| SurfaceError::InvalidVolume)?;
    let mut sources = MaterialDensitySources::new(
        inputs.surface,
        expected,
        inputs.preliminary_surface,
        SamplerContext::default(),
    )?;
    std::mem::swap(sources.sampler_context_mut(), inputs.density_context);
    let mut worker = MaterialConditions::<R, _>::new(inputs.generation, inputs.root, sources);
    worker.adopt_shared_buffers(shared);
    let noise_min_y = inputs.noise_volume.minimum()[1];
    let noise_height = inputs.noise_volume.sizes()[1];
    let result = build_columns(
        chunk,
        rule,
        shared,
        &mut worker,
        extensions,
        carving_mask,
        inputs.write_min_y,
        inputs.write_max_y,
        noise_min_y,
        noise_height,
        inputs.noise_density,
        inputs.noise_solid_markers,
    );
    // On failure too: `shared` keeps the lent rule and the density storage.
    let (_, mut context) = worker.finish_shared(shared);
    std::mem::swap(&mut context, inputs.density_context);
    result
}
#[allow(clippy::too_many_arguments)]
fn build_columns<R: RandomSource, S: MaterialSurfaceQueries, B: TerrainBlockStates>(
    chunk: &mut TerrainChunk<'_, B>,
    rule: &MaterialRule,
    shared: &mut Option<CompiledSurfaceRule<R>>,
    worker: &mut MaterialConditions<R, S>,
    extensions: &MaterialExtensions<R::Positional>,
    carving_mask: Option<&CarvingMask>,
    write_min_y: i32,
    write_max_y: i32,
    noise_min_y: i32,
    noise_height: usize,
    mut noise_density: Option<&mut [f32]>,
    mut noise_solid_markers: Option<&mut [u8]>,
) -> Result<(), SurfaceError>
where
    R::Positional: Clone,
{
    let min = chunk.min_y();
    let rule = worker.add_shared_rule(rule, shared)?;
    let mut variants = worker.surface_variants(rule)?;
    let cx = chunk.position().x.wrapping_shl(4);
    let cz = chunk.position().z.wrapping_shl(4);
    if noise_density
        .as_deref()
        .is_some_and(|density| density.len() != 16 * 16 * noise_height)
        || noise_solid_markers
            .as_deref()
            .is_some_and(|markers| markers.len() != 16 * 16 * noise_height)
    {
        return Err(SurfaceError::InvalidVolume);
    }
    let air = chunk.air();
    // Precompute pre-extension column tops so steep surface gradients are
    // independent of eroded badlands surface extension order (Vanilla 26.4).
    let mut initial_tops = [[0i32; 16]; 16];
    for lx in 0..16 {
        for lz in 0..16 {
            initial_tops[lx as usize][lz as usize] = noise_first_available(
                chunk,
                lx,
                lz,
                noise_density.as_deref(),
                noise_solid_markers.as_deref(),
                noise_min_y,
                noise_height,
            )?;
        }
    }
    // One block buffer, refilled per column and kept across columns.
    let mut cache = ColumnCache::default();
    for lx in 0..16 {
        for lz in 0..16 {
            let x = cx.wrapping_add(lx);
            let z = cz.wrapping_add(lz);
            let original_top = initial_tops[lx as usize][lz as usize];
            let biome = worker
                .biome_at(BlockPos::new(x, original_top, z))?
                .ok_or(MaterialRuleError::MissingBiome)?;
            let top = if biome.as_ref() == "minecraft:eroded_badlands" {
                extensions.eroded_badlands(
                    &mut Column::new(
                        chunk,
                        x,
                        z,
                        write_min_y,
                        write_max_y,
                        original_top,
                        noise_density.as_deref_mut(),
                        noise_solid_markers.as_deref_mut(),
                        noise_min_y,
                        noise_height,
                        &mut cache,
                    ),
                    x,
                    z,
                    original_top,
                    min,
                )?;
                noise_first_available(
                    chunk,
                    lx,
                    lz,
                    noise_density.as_deref(),
                    noise_solid_markers.as_deref(),
                    noise_min_y,
                    noise_height,
                )?
            } else {
                original_top
            };
            let gx = initial_tops[(lx + 1).min(15) as usize][lz as usize]
                .wrapping_sub(initial_tops[(lx - 1).max(0) as usize][lz as usize]);
            let gz = initial_tops[lx as usize][(lz + 1).min(15) as usize]
                .wrapping_sub(initial_tops[lx as usize][(lz - 1).max(0) as usize]);
            worker.update_xz(x, z, gx, gz);
            let mut above = 0i32;
            let mut water = i32::MIN;
            let mut bottom = i32::MAX;
            let mut y = top;
            let mut budget = 1 << 20;
            // The walk descends, so the band only steps down.
            let mut band = variants.band(top);
            let mut band_low = variants.band_bounds(band)[0];
            // The column's minimum surface level, read once when first needed.
            let mut minimum = None;
            let mut column = Column::new(
                chunk,
                x,
                z,
                write_min_y,
                write_max_y,
                top,
                noise_density.as_deref_mut(),
                noise_solid_markers.as_deref_mut(),
                noise_min_y,
                noise_height,
                &mut cache,
            );
            while y >= min {
                tick(&mut budget)?;
                match column.kind(y) {
                    BlockKind::Air => {
                        above = 0;
                        water = i32::MIN;
                    }
                    BlockKind::Fluid => {
                        if water == i32::MIN {
                            water = y.wrapping_add(1);
                        }
                    }
                    BlockKind::Solid => {
                        if bottom >= y {
                            bottom = -32512; // DimensionType.MIN_Y << 4 for 26.3.
                            let mut below = y.wrapping_sub(1);
                            while below >= min - 1 {
                                tick(&mut budget)?;
                                if column.kind(below) != BlockKind::Solid {
                                    bottom = below.wrapping_add(1);
                                    break;
                                }
                                below = below.wrapping_sub(1);
                            }
                        }
                        above = above.wrapping_add(1);
                        if y >= write_min_y && y <= write_max_y {
                            let surface = variants.surface
                                && y >= match minimum {
                                    Some(level) => level,
                                    None => *minimum.insert(worker.minimum_surface_level()?),
                                };
                            while y < band_low {
                                band -= 1;
                                band_low = variants.band_bounds(band)[0];
                            }
                            // Where the rule gives no block, the block's context
                            // is not needed: each application sets its own first.
                            if let Some(band_rule) =
                                worker.surface_variant(&mut variants, band, surface)
                            {
                                worker.update_y(
                                    above,
                                    y.wrapping_sub(bottom).wrapping_add(1),
                                    water,
                                    y,
                                );
                                // A run of blocks the rule gives one state where
                                // none of its ore veins places one is written
                                // through the section fill, down to the first y
                                // where a vein can place a block, the band's
                                // bottom or the write bounds.
                                if let BandRule::Fill(_, index) = band_rule {
                                    let fill = variants.fill(index);
                                    if column.fills_runs(fill.block)
                                        && worker.veins_miss(fill, BlockPos::new(x, y, z))?
                                    {
                                        // A run above the minimum surface level stops
                                        // there too: below it the band takes its other
                                        // variant (`surface` is false).
                                        let lowest = match minimum {
                                            Some(level) if surface => {
                                                band_low.max(write_min_y).max(level)
                                            }
                                            _ => band_low.max(write_min_y),
                                        };
                                        let mut run_low = y;
                                        loop {
                                            let next = run_low.wrapping_sub(1);
                                            if next < lowest {
                                                break;
                                            }
                                            tick(&mut budget)?;
                                            if column.kind(next) != BlockKind::Solid
                                                || !worker
                                                    .veins_miss(fill, BlockPos::new(x, next, z))?
                                            {
                                                break;
                                            }
                                            run_low = next;
                                        }
                                        column.fill_opaque(run_low, y, fill.block)?;
                                        above = above.wrapping_add(y.wrapping_sub(run_low));
                                        // The run's blocks are written: the
                                        // loop continues below it.
                                        y = run_low.wrapping_sub(1);
                                        continue;
                                    }
                                }
                                let state = worker
                                    .try_apply(band_rule.rule(), BlockPos::new(x, y, z))?
                                    .unwrap_or(air);
                                column.set_block(y, state)?;
                            }
                        }
                    }
                }
                y = y.wrapping_sub(1);
            }
            if matches!(
                biome.as_ref(),
                "minecraft:frozen_ocean" | "minecraft:deep_frozen_ocean"
            ) {
                let minimum = worker.minimum_surface_level()?;
                let mut carved_column = CarvedFrozenOceanColumn {
                    inner: &mut column,
                    mask: carving_mask,
                    lx,
                    lz,
                };
                extensions.frozen_ocean_with_melt(
                    &mut carved_column,
                    [x, z],
                    original_top,
                    minimum,
                    |position, sea| {
                        worker
                            .melts_frozen_ocean(&biome, position, sea)
                            .map_err(SurfaceError::from)
                    },
                )?;
            }
        }
    }
    Ok(())
}

/// Mirrors Vanilla 26.4 `ChunkTerrainBuilder.createBlockColumn`: reads still
/// observe the column, while writes to carved cells are skipped.
struct CarvedFrozenOceanColumn<'a, C> {
    inner: &'a mut C,
    mask: Option<&'a CarvingMask>,
    lx: i32,
    lz: i32,
}
impl<C: MaterialColumn> MaterialColumn for CarvedFrozenOceanColumn<'_, C> {
    type Error = C::Error;
    fn cell(&mut self, y: i32) -> Result<MaterialCell, Self::Error> {
        self.inner.cell(y)
    }
    fn block(&mut self, y: i32) -> Result<BlockStateId, Self::Error> {
        self.inner.block(y)
    }
    fn set_block(&mut self, y: i32, state: BlockStateId) -> Result<(), Self::Error> {
        if self.mask.is_some_and(|m| m.is_carved(self.lx, y, self.lz)) {
            return Ok(());
        }
        self.inner.set_block(y, state)
    }
    fn set_solid(&mut self, y: i32) -> Result<(), Self::Error> {
        self.inner.set_solid(y)
    }
    fn is_air(&self, state: BlockStateId) -> bool {
        self.inner.is_air(state)
    }
    fn same_block(&self, left: BlockStateId, right: BlockStateId) -> bool {
        self.inner.same_block(left, right)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        DATA_VERSION,
        heightmap::{HeightmapState, HeightmapType},
        registry::{BlockRegistry, BlockStateId},
        worldgen::terrain::{PreLightChunkStage, TerrainBlockStates},
    };
    use sunrise_core::{nbt::Tag, position::ChunkPos};

    const STONE: BlockStateId = BlockStateId(2);

    #[derive(Clone, Copy)]
    struct State(u32);
    impl HeightmapState for State {
        fn is_air(self) -> bool {
            self.0 < 2
        }
        fn is_air_block(self) -> bool {
            self.0 == 0
        }
        fn has_fluid(self) -> bool {
            self.0 == 3
        }
        fn blocks_motion_in_heightmap(self) -> bool {
            self.0 == 2
        }
        fn blocks_motion_in_heightmap_no_leaves(self) -> bool {
            self.0 == 2
        }
    }
    struct Properties;
    impl TerrainBlockStates for Properties {
        type State = State;
        fn heightmap_state(&self, id: BlockStateId) -> State {
            State(id.0)
        }
    }
    fn registry() -> BlockRegistry {
        let names = ["minecraft:air", "minecraft:void_air", "minecraft:stone"];
        let states = names.map(|name| Tag::compound([("id", Tag::String(name.into()))]));
        let defaults = names
            .iter()
            .enumerate()
            .map(|(id, name)| ((*name).into(), Tag::Int(id as i32)))
            .collect();
        BlockRegistry::from_nbt(&Tag::compound([
            ("DataVersion", Tag::Int(DATA_VERSION)),
            ("states", Tag::List(states.to_vec())),
            ("defaults", Tag::Compound(defaults)),
        ]))
        .unwrap()
    }
    /// A chunk whose columns are stone up to `top` and air above it, written
    /// without a stage, so neither heightmap exists yet.
    fn chunk(registry: &BlockRegistry, top: i32) -> TerrainChunk<'_, Properties> {
        let mut chunk =
            TerrainChunk::new(ChunkPos::new(0, 0), -64, 128, registry, Properties).unwrap();
        chunk.set_generation_stage(PreLightChunkStage::Biomes);
        for y in -64..=top {
            for x in 0..16 {
                for z in 0..16 {
                    chunk.set_block_raw(x, y, z, STONE).unwrap();
                }
            }
        }
        chunk
    }
    /// The path `fill_opaque` replaces: one `set_block` per y, top down.
    fn write_per_block(
        chunk: &mut TerrainChunk<'_, Properties>,
        x: i32,
        z: i32,
        low: i32,
        high: i32,
        state: BlockStateId,
    ) {
        let mut bounds = chunk.worldgen_column_bounds(x, z);
        for y in (low..=high).rev() {
            if chunk.block(x, y, z) != state {
                chunk
                    .set_block_worldgen_column(x, y, z, state, &mut bounds)
                    .unwrap();
            }
        }
    }
    fn assert_same(a: &TerrainChunk<'_, Properties>, b: &TerrainChunk<'_, Properties>) {
        for section in 0..a.height() as usize / 16 {
            assert_eq!(
                a.section(section).unwrap().to_nbt().unwrap(),
                b.section(section).unwrap().to_nbt().unwrap(),
                "section {section}"
            );
        }
        for kind in HeightmapType::ALL {
            assert_eq!(
                a.heightmap(kind).map(|map| map.raw_data()),
                b.heightmap(kind).map(|map| map.raw_data()),
                "{kind:?}"
            );
        }
        assert_eq!(a.postprocessing(), b.postprocessing());
        for y in a.min_y()..a.min_y() + a.height() {
            for x in 0..16 {
                for z in 0..16 {
                    assert_eq!(a.block(x, y, z), b.block(x, y, z), "{x} {y} {z}");
                }
            }
        }
    }

    /// A run fill leaves the chunk and its heightmaps exactly as one write per
    /// block does, with the maps missing (so the first write primes them) and
    /// present, over runs that start in air, in stone or on the chunk's floor.
    #[test]
    fn fill_opaque_writes_what_a_write_per_block_writes() {
        let registry = registry();
        for primed in [false, true] {
            for (top, low, high) in [
                (0, -40, 12),
                (0, -64, 63),
                (0, -16, -1),
                (0, 0, 0),
                (0, 5, 12),
                (40, -60, 40),
            ] {
                let (mut per_block, mut filled) = (chunk(&registry, top), chunk(&registry, top));
                if primed {
                    for chunk in [&mut per_block, &mut filled] {
                        chunk.prime_heightmaps(&HeightmapType::ALL).unwrap();
                    }
                }
                write_per_block(&mut per_block, 3, 5, low, high, STONE);
                let mut cache = ColumnCache::default();
                Column::new(
                    &mut filled,
                    3,
                    5,
                    -64,
                    63,
                    63,
                    None,
                    None,
                    -64,
                    0,
                    &mut cache,
                )
                .fill_opaque(low, high, STONE)
                .unwrap();
                assert_same(&per_block, &filled);
            }
        }
        // A write that changes nothing either way, and one the write bounds
        // clip, leave the same chunk.
        let (mut per_block, mut filled) = (chunk(&registry, 0), chunk(&registry, 0));
        write_per_block(&mut per_block, 0, 0, -70, -64, STONE);
        let mut cache = ColumnCache::default();
        Column::new(&mut filled, 0, 0, -64, 0, 0, None, None, -64, 0, &mut cache)
            .fill_opaque(-70, -64, STONE)
            .unwrap();
        assert_same(&per_block, &filled);
        // Below the chunk: the run stops at the write bounds.
        assert_ne!(filled.block(0, -70, 0), STONE);
    }

    #[test]
    fn negative_density_respects_explicit_noise_solid_marker() {
        let registry = registry();
        let mut chunk = chunk(&registry, -1);
        let mut density = vec![-0.5; 2];
        let mut markers = [1, 0];
        let mut cache = ColumnCache::default();
        {
            let mut column = Column::new(
                &mut chunk,
                0,
                0,
                0,
                1,
                1,
                Some(&mut density),
                Some(&mut markers),
                0,
                2,
                &mut cache,
            );
            assert_eq!(column.cell(0).unwrap(), MaterialCell::Solid);
            assert_eq!(
                column.cell(1).unwrap(),
                MaterialCell::Block(BlockStateId(0))
            );
            column.set_solid(1).unwrap();
            assert_eq!(column.cell(1).unwrap(), MaterialCell::Solid);
        }
        assert_eq!(markers[1], 1);
    }

    #[test]
    fn noise_first_available_respects_explicit_solid_markers_at_negative_density() {
        let registry = registry();
        let mut chunk = chunk(&registry, -65);
        let height = 16usize;
        let density = vec![-0.5; 16 * 16 * height];
        let mut markers = vec![0u8; 16 * 16 * height];
        let idx = |lx: usize, lz: usize, dy: usize| (lx + lz * 16) * height + dy;
        // Center column (2, 2) has a negative-density aquifer SOLID barrier at y = 3.
        markers[idx(2, 2, 3)] = 1;
        // East neighbor (3, 2) has a barrier at y = 8 -> gx = 9 - (-64).
        markers[idx(3, 2, 8)] = 1;
        // South neighbor (2, 3) has a barrier at y = 6 -> gz = 7 - (-64).
        markers[idx(2, 3, 6)] = 1;

        assert_eq!(
            noise_first_available(&mut chunk, 2, 2, Some(&density), Some(&markers), 0, height)
                .unwrap(),
            4
        );
        assert_eq!(
            noise_first_available(&mut chunk, 3, 2, Some(&density), Some(&markers), 0, height)
                .unwrap(),
            9
        );
        assert_eq!(
            noise_first_available(&mut chunk, 2, 3, Some(&density), Some(&markers), 0, height)
                .unwrap(),
            7
        );
        // Unmarked column remains at chunk min_y.
        assert_eq!(
            noise_first_available(&mut chunk, 1, 2, Some(&density), Some(&markers), 0, height)
                .unwrap(),
            -64
        );
    }

    #[test]
    fn steep_surface_rule_ignores_eroded_badlands_extension_order() {
        use crate::worldgen::{
            material_condition::{MaterialCondition, MaterialRule},
            material_extensions::{ExtensionBlocks, ExtensionNoises},
        };
        use sunrise_core::{
            density::{DensitySampler, SampleError},
            noise::Noise,
            random::{LegacyRandom, RandomSource},
        };

        #[derive(Debug)]
        struct ConstNoise(f32);
        impl Noise for ConstNoise {
            fn range(&self) -> Result<[f32; 2], sunrise_core::noise::NanRange> {
                Ok([self.0, self.0])
            }
            fn get2(&self, _x: f64, _z: f64) -> f32 {
                self.0
            }
            fn get3(&self, _x: f64, _y: f64, _z: f64) -> f32 {
                self.0
            }
        }
        #[derive(Debug)]
        struct ZeroDensity;
        impl DensitySampler for ZeroDensity {
            fn sample_value(
                &self,
                _context: &mut SamplerContext,
                _position: [i32; 3],
            ) -> Result<f32, SampleError> {
                Ok(0.0)
            }
            fn sample_volume(
                &self,
                _context: &mut SamplerContext,
                buffer: &mut [f32],
                volume: DensityVolume,
            ) -> Result<(), SampleError> {
                buffer[..volume.size()].fill(0.0);
                Ok(())
            }
        }
        struct BorderQueries {
            badlands_x: i32,
        }
        impl MaterialSurfaceQueries for BorderQueries {
            fn surface_depth(&mut self, _x: i32, _z: i32) -> i32 {
                3
            }
            fn surface_secondary(&mut self, _x: i32, _z: i32) -> f64 {
                0.0
            }
            fn band(&mut self, _position: BlockPos) -> Result<BlockStateId, MaterialRuleError> {
                Ok(STONE)
            }
            fn biome(&mut self, position: BlockPos) -> Result<Option<Arc<str>>, MaterialRuleError> {
                Ok(Some(if position.x == self.badlands_x {
                    Arc::from("minecraft:eroded_badlands")
                } else {
                    Arc::from("minecraft:plains")
                }))
            }
        }

        // Registry with air(0), void_air(1), stone(2), water(3), steep_marker(4), flat_marker(5).
        let names = [
            "minecraft:air",
            "minecraft:void_air",
            "minecraft:stone",
            "minecraft:water",
            "minecraft:red_sandstone",
            "minecraft:sandstone",
        ];
        let states = names.map(|name| Tag::compound([("id", Tag::String(name.into()))]));
        let defaults = names
            .iter()
            .enumerate()
            .map(|(id, name)| ((*name).into(), Tag::Int(id as i32)))
            .collect();
        let reg = BlockRegistry::from_nbt(&Tag::compound([
            ("DataVersion", Tag::Int(DATA_VERSION)),
            ("states", Tag::List(states.to_vec())),
            ("defaults", Tag::Compound(defaults)),
        ]))
        .unwrap();
        let steep_state = BlockStateId(4);
        let flat_state = BlockStateId(5);
        let water_state = BlockStateId(3);

        // Rule: if steep -> steep_state, else -> flat_state.
        let rule = MaterialRule::Sequence(vec![
            MaterialRule::Condition {
                if_true: MaterialCondition::Steep,
                then_run: Box::new(MaterialRule::Block(steep_state)),
            },
            MaterialRule::Block(flat_state),
        ]);

        // Flat terrain at y = 60 across the whole chunk, EXCEPT a real cliff at x = 10..11
        // (y = 70 at x = 10, y = 60 at x = 11 -> gx at x=11 is 60 - 70 = -10 <= -4 -> steep).
        // Column x = 4 is eroded_badlands and extends upward to ~88 when visited BEFORE x = 5!
        // Under the 26.3 bug, x = 5 would read x = 4's extended height (~88) and get gx = 60 - 88 = -28 (false steep).
        // Under 26.4, x = 5 reads pre-extension heights (60 - 60 = 0) and stays flat!
        let height = 128usize;
        let mut density = vec![-1.0f32; 16 * 16 * height];
        let mut markers = vec![0u8; 16 * 16 * height];
        let idx = |lx: usize, lz: usize, dy: usize| (lx + lz * 16) * height + dy;
        for lx in 0..16 {
            for lz in 0..16 {
                let top = if lx == 10 { 70 } else { 60 };
                for y in 0..=top {
                    density[idx(lx, lz, y)] = 1.0;
                    markers[idx(lx, lz, y)] = 1;
                }
            }
        }
        let mut chunk = TerrainChunk::new(ChunkPos::new(0, 0), 0, 128, &reg, Properties).unwrap();
        chunk.set_generation_stage(PreLightChunkStage::Biomes);
        let root = LegacyRandom::new(1).fork_positional();
        let extensions = MaterialExtensions::new(
            root,
            ExtensionBlocks {
                water: water_state,
                packed_ice: STONE,
                snow: STONE,
            },
            ExtensionNoises {
                badlands_surface: Arc::new(ConstNoise(0.35)),
                badlands_pillar: Arc::new(ConstNoise(0.35)),
                badlands_roof: Arc::new(ConstNoise(0.35)),
                iceberg_surface: Arc::new(ConstNoise(0.0)),
                iceberg_pillar: Arc::new(ConstNoise(0.0)),
                iceberg_roof: Arc::new(ConstNoise(0.0)),
            },
            63,
        );
        let volume = DensityVolume::new([16, 128, 16], [0, 0, 0], [1, 1, 1]).unwrap();
        let mut ctx = SamplerContext::default();
        build_surface::<LegacyRandom, _, _>(
            &mut chunk,
            rule,
            SurfaceInputs {
                generation: WorldGenerationContext::new(0, 128, 63),
                noise_volume: volume,
                noise_density: Some(&mut density),
                noise_solid_markers: Some(&mut markers),
                root,
                surface: BorderQueries { badlands_x: 4 },
                preliminary_surface: Arc::new(ZeroDensity),
                density_context: &mut ctx,
                write_min_y: 0,
                write_max_y: 127,
            },
            &extensions,
        )
        .unwrap();

        // Eroded badlands column (x = 4) actually extended above y = 60.
        assert_eq!(chunk.block(4, 75, 4), flat_state);
        // Border column (x = 5, visited AFTER x = 4) must NOT become steep from x = 4's extension!
        assert_eq!(
            chunk.block(5, 60, 4),
            flat_state,
            "border column x=5 must not see eroded badlands extension at x=4"
        );
        // Border column (x = 3, visited BEFORE x = 4) also stays flat.
        assert_eq!(chunk.block(3, 60, 4), flat_state);
        // Genuine pre-extension cliff at x = 11 (next to x = 10 at y = 70) still triggers steep!
        assert_eq!(chunk.block(11, 60, 4), steep_state);
    }

    #[test]
    fn carved_frozen_ocean_column_skips_carved_writes_while_preserving_reads() {
        struct RecordingColumn {
            states: std::collections::BTreeMap<i32, BlockStateId>,
        }
        impl MaterialColumn for RecordingColumn {
            type Error = ();
            fn cell(&mut self, y: i32) -> Result<MaterialCell, ()> {
                Ok(MaterialCell::Block(self.block(y)?))
            }
            fn block(&mut self, y: i32) -> Result<BlockStateId, ()> {
                Ok(self.states.get(&y).copied().unwrap_or(BlockStateId(0)))
            }
            fn set_block(&mut self, y: i32, state: BlockStateId) -> Result<(), ()> {
                self.states.insert(y, state);
                Ok(())
            }
            fn set_solid(&mut self, _: i32) -> Result<(), ()> {
                Ok(())
            }
            fn is_air(&self, state: BlockStateId) -> bool {
                state == BlockStateId(0)
            }
            fn same_block(&self, left: BlockStateId, right: BlockStateId) -> bool {
                left == right
            }
        }

        let mut mask = CarvingMask::new(0, 128).unwrap();
        mask.carve(3, 52, 7).unwrap();
        let mut inner = RecordingColumn {
            states: std::collections::BTreeMap::from([
                (52, BlockStateId(9)),
                (53, BlockStateId(9)),
            ]),
        };
        let mut column = CarvedFrozenOceanColumn {
            inner: &mut inner,
            mask: Some(&mask),
            lx: 3,
            lz: 7,
        };
        assert_eq!(column.block(52).unwrap(), BlockStateId(9));
        column.set_block(52, STONE).unwrap();
        column.set_block(53, STONE).unwrap();
        assert_eq!(
            inner.states[&52],
            BlockStateId(9),
            "carved cell must not be overwritten by frozen ocean extension"
        );
        assert_eq!(
            inner.states[&53], STONE,
            "uncarved cell must still receive frozen ocean extension write"
        );
    }
}
