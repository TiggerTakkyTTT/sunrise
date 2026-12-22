use std::{collections::BTreeSet, sync::Arc};
use sunrise_core::{
    carving::CarvingMask,
    density::{ConstantSampler, SamplerContext},
    position::ChunkPos,
    random::{RandomSource, XoroshiroRandom},
};
use {
    sunrise_core::nbt::Tag,
    sunrise_world::{
        DATA_VERSION,
        heightmap::HeightmapState,
        registry::{BlockRegistry, BlockStateId},
        worldgen::{
            anchor::WorldGenerationContext,
            aquifer::AquiferError,
            carving::{CarvingBlocks, apply_carving_mask, apply_carving_mask_shared},
            material_condition::{MaterialCondition, MaterialRule, MaterialSurfaceQueries},
            material_stage::TopMaterialInputs,
            terrain::{TerrainAquifer, TerrainBlockStates, TerrainChunk},
        },
    },
};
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
        self.0 == 3 || self.0 == 7
    }
    fn blocks_motion_in_heightmap(self) -> bool {
        self.0 >= 2 && !self.has_fluid()
    }
    fn blocks_motion_in_heightmap_no_leaves(self) -> bool {
        self.blocks_motion_in_heightmap()
    }
}
struct Properties;
impl TerrainBlockStates for Properties {
    type State = State;
    fn heightmap_state(&self, id: BlockStateId) -> State {
        State(id.0)
    }
}
struct Surface;
impl MaterialSurfaceQueries for Surface {
    fn surface_depth(&mut self, _: i32, _: i32) -> i32 {
        1
    }
    fn surface_secondary(&mut self, _: i32, _: i32) -> f64 {
        0.
    }
}
struct Aquifer(Vec<i32>);
impl TerrainAquifer for Aquifer {
    fn compute_substance(
        &mut self,
        _: &mut SamplerContext,
        [_x, y, _z]: [i32; 3],
        density: f64,
    ) -> Result<Option<BlockStateId>, AquiferError> {
        assert_eq!(density.to_bits(), 0);
        self.0.push(y);
        match y {
            8 => Ok(None),
            7 => Ok(Some(BlockStateId(0))),
            _ => Err(AquiferError::OutsideGrid),
        }
    }
    fn should_schedule_fluid_update(&self) -> bool {
        false
    }
}
fn registry() -> BlockRegistry {
    let names = [
        "minecraft:air",
        "minecraft:void_air",
        "minecraft:stone",
        "minecraft:water",
        "minecraft:grass_block",
        "minecraft:mycelium",
        "minecraft:dirt",
        "minecraft:lava",
    ];
    BlockRegistry::from_nbt(&Tag::compound([
        ("DataVersion", Tag::Int(DATA_VERSION)),
        (
            "states",
            Tag::List(
                names
                    .iter()
                    .map(|name| Tag::compound([("id", Tag::String((*name).into()))]))
                    .collect(),
            ),
        ),
        (
            "defaults",
            Tag::Compound(
                names
                    .iter()
                    .enumerate()
                    .map(|(id, name)| ((*name).into(), Tag::Int(id as i32)))
                    .collect(),
            ),
        ),
    ]))
    .unwrap()
}
#[test]
fn filters_and_uncarvable_blocks_precede_aquifers_and_failures_keep_surface_restoration() {
    let registry = registry();
    for scenario in 0..3 {
        let uncarvable = if scenario == 2 {
            BTreeSet::from(["minecraft:grass_block".to_owned()])
        } else {
            BTreeSet::new()
        };
        let blocks = CarvingBlocks::from_registry(&registry, &uncarvable).unwrap();
        let mut chunk =
            TerrainChunk::new(ChunkPos::new(-1, 2), 0, 16, &registry, Properties).unwrap();
        for (y, state) in [(8, 4), (7, 2), (6, 6)] {
            chunk.set_block_raw(0, y, 0, BlockStateId(state)).unwrap();
        }
        let mut mask = CarvingMask::new(0, 15).unwrap();
        for y in 6..=8 {
            mask.carve(0, y, 0).unwrap();
        }
        let mut context = SamplerContext::cached();
        let mut aquifer = Aquifer(Vec::new());
        let mut filtered = Vec::new();
        let result = apply_carving_mask(
            &mut chunk,
            &mask,
            MaterialRule::Block(BlockStateId(3)),
            TopMaterialInputs::<XoroshiroRandom, _> {
                generation: WorldGenerationContext::new(0, 16, 8),
                root: XoroshiroRandom::new(0).fork_positional(),
                surface: Surface,
                preliminary_surface: Arc::new(ConstantSampler(0.)),
                density_context: &mut context,
            },
            &mut aquifer,
            &blocks,
            |position| {
                filtered.push(position);
                scenario != 1 || position[1] != 8
            },
        );
        assert!(result.is_err());
        assert_eq!(filtered, [[0, 8, 0], [0, 7, 0], [0, 6, 0]]);
        assert_eq!(
            aquifer.0,
            if scenario == 0 {
                vec![8, 7, 6]
            } else {
                vec![7, 6]
            }
        );
        assert_eq!(chunk.block(0, 8, 0), BlockStateId(4));
        assert_eq!(chunk.block(0, 7, 0), BlockStateId(0));
        assert_eq!(
            chunk.block(0, 6, 0),
            BlockStateId(if scenario == 0 { 3 } else { 6 })
        );
        assert_eq!(
            chunk.postprocessing()[0],
            if scenario == 0 { vec![6 << 4] } else { vec![] }
        );
    }
}

#[test]
fn carving_only_resolves_cells_marked_noise_solid() {
    let registry = registry();
    let blocks = CarvingBlocks::from_registry(&registry, &BTreeSet::new()).unwrap();
    let mut chunk = TerrainChunk::new(ChunkPos::new(-1, 2), 0, 16, &registry, Properties).unwrap();
    chunk.set_block_raw(0, 8, 0, BlockStateId(4)).unwrap(); // grass, explicit SOLID
    chunk.set_block_raw(0, 7, 0, BlockStateId(3)).unwrap(); // water, not SOLID
    chunk.set_block_raw(0, 6, 0, BlockStateId(7)).unwrap(); // lava, not SOLID
    let mut mask = CarvingMask::new(0, 15).unwrap();
    for y in 6..=8 {
        mask.carve(0, y, 0).unwrap();
    }

    let volume =
        sunrise_core::noise::DensityVolume::new([16, 16, 16], [-16, 0, 32], [1; 3]).unwrap();
    let mut markers = vec![0; volume.size()];
    markers[volume.index_of_block([-16, 8, 32]).unwrap()] = 1;
    let mut context = SamplerContext::cached();
    let mut aquifer = Aquifer(Vec::new());
    apply_carving_mask_shared(
        &mut chunk,
        &mask,
        &MaterialRule::Block(BlockStateId(2)),
        &mut None,
        TopMaterialInputs::<XoroshiroRandom, _> {
            generation: WorldGenerationContext::new(0, 16, 8),
            root: XoroshiroRandom::new(0).fork_positional(),
            surface: Surface,
            preliminary_surface: Arc::new(ConstantSampler(0.)),
            density_context: &mut context,
        },
        &mut aquifer,
        &blocks,
        Some((volume, &markers)),
        |_| true,
    )
    .unwrap();

    assert_eq!(aquifer.0, [8]);
    assert_eq!(chunk.block(0, 8, 0), BlockStateId(4));
    assert_eq!(chunk.block(0, 7, 0), BlockStateId(3));
    assert_eq!(chunk.block(0, 6, 0), BlockStateId(7));
    assert!(chunk.postprocessing()[0].is_empty());
}

struct CarvedTopAquifer(Vec<i32>);
impl TerrainAquifer for CarvedTopAquifer {
    fn compute_substance(
        &mut self,
        _: &mut SamplerContext,
        [_x, y, _z]: [i32; 3],
        density: f64,
    ) -> Result<Option<BlockStateId>, AquiferError> {
        assert_eq!(density.to_bits(), 0);
        self.0.push(y);
        match y {
            10 => Ok(Some(BlockStateId(3))), // aquifer water replaces the top SOLID
            9 => Ok(None),                   // SOLID continues at the dirt boundary
            _ => Err(AquiferError::OutsideGrid),
        }
    }
    fn should_schedule_fluid_update(&self) -> bool {
        false
    }
}

#[test]
fn carved_top_dirt_uses_vanilla_solid_below_depth() {
    let registry = registry();
    let blocks = CarvingBlocks::from_registry(&registry, &BTreeSet::new()).unwrap();
    let mut chunk = TerrainChunk::new(ChunkPos::new(-1, 2), 0, 16, &registry, Properties).unwrap();
    for (y, state) in [(10, 2), (9, 6), (8, 2), (7, 2)] {
        chunk.set_block_raw(0, y, 0, BlockStateId(state)).unwrap();
    }
    let mut mask = CarvingMask::new(0, 15).unwrap();
    mask.carve(0, 9, 0).unwrap();
    mask.carve(0, 10, 0).unwrap();
    let volume =
        sunrise_core::noise::DensityVolume::new([16, 16, 16], [-16, 0, 32], [1; 3]).unwrap();
    let mut markers = vec![0; volume.size()];
    for y in 7..=10 {
        markers[volume.index_of_block([-16, y, 32]).unwrap()] = 1;
    }
    let rule = MaterialRule::Sequence(vec![
        MaterialRule::Condition {
            if_true: MaterialCondition::StoneDepth {
                offset: 1,
                add_surface_depth: false,
                secondary_depth_range: 0,
                ceiling: true,
            },
            then_run: Box::new(MaterialRule::Block(BlockStateId(3))),
        },
        MaterialRule::Block(BlockStateId(6)),
    ]);
    let mut context = SamplerContext::cached();
    let mut aquifer = CarvedTopAquifer(Vec::new());
    apply_carving_mask_shared(
        &mut chunk,
        &mask,
        &rule,
        &mut None,
        TopMaterialInputs::<XoroshiroRandom, _> {
            generation: WorldGenerationContext::new(0, 16, 8),
            root: XoroshiroRandom::new(0).fork_positional(),
            surface: Surface,
            preliminary_surface: Arc::new(ConstantSampler(0.)),
            density_context: &mut context,
        },
        &mut aquifer,
        &blocks,
        Some((volume, &markers)),
        |_| true,
    )
    .unwrap();

    assert_eq!(aquifer.0, [10, 9]);
    assert_eq!(chunk.block(0, 10, 0), BlockStateId(3));
    // The contiguous SOLID run below y=9 has depth 3, so the rule's <=2
    // branch must not replace dirt. A fixed depth of one incorrectly chooses it.
    assert_eq!(chunk.block(0, 9, 0), BlockStateId(6));
    assert_eq!(chunk.block(0, 8, 0), BlockStateId(2));
}
