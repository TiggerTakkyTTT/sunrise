//! Opaque Ice through the real mesher: regular ice moves from the translucent
//! pass to the solid pass without its texture alpha, keeps its faces toward
//! air, loses the faces between two ice blocks, and leaves other translucent
//! blocks alone. Needs prepared resources, like the other mesher geometry tests.
use super::*;
use crate::{
    assets::{Assets, RenderAssets},
    biome::Biomes,
    blocks::BlockFacts,
    chunk::Chunk,
    models,
};

pub(super) struct Fixture {
    pub(super) assets: Assets,
    pub(super) biomes: Biomes,
    pub(super) render: RenderAssets,
    pub(super) visibility: sunrise_world::block_render::FaceVisibility,
    pub(super) tables: MeshTables,
}

pub(super) fn fixture() -> Fixture {
    let root = std::env::var_os("SUNRISE_MESH_TEST_RESOURCES")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| {
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../.local/sunrise-client/26.3")
        });
    let assets = Assets::load(&root).unwrap();
    let facts = BlockFacts::load(&root, assets.registry).unwrap();
    let biomes = Biomes::load(&sunrise_assets::resource_source::ResourceRoot::directory(
        root.clone(),
    ))
    .unwrap();
    let render = crate::assets::RenderAssets::load(
        &sunrise_assets::resource_source::ResourceRoot::directory(root.clone()),
        &assets,
    )
    .unwrap();
    let visibility = models::load_visibility(&root, assets.registry).unwrap();
    let tables = MeshTables::new(&assets, &render, &facts, visibility.clone(), None).unwrap();
    Fixture {
        assets,
        biomes,
        render,
        visibility,
        tables,
    }
}

fn state(f: &Fixture, name: &str) -> u32 {
    f.assets.registry.default_state(name).unwrap().0
}

fn mesh(f: &Fixture, chunk: &Chunk, opaque_ice: bool) -> SectionMesh {
    let region = [[Some(chunk); 3]; 3];
    let mut mesher = Mesher {
        nether_shading: false,
        shader_pack_lighting: false,
        separate_ao: false,
        shader_pack: false,
        assets: &f.assets,
        render: &f.render,
        tables: &f.tables,
        biomes: &f.biomes,
        visibility: f.visibility.clone(),
        zoom: BiomeZoom::new(0),
        blend_radius: 0,
        smooth_lighting: false,
        cutout_leaves: true,
        opaque_ice,
        translucent_layers: &[],
        layer_overrides: &[],
        leaf_culling: LeafCullingMode::Off,
        hidden_states: &[],
        part_tables: Default::default(),
    };
    mesher.mesh(&region, 0)
}

const BASE: i32 = MIN_Y + 4;

#[test]
#[ignore = "daily"]
fn off_keeps_regular_ice_in_the_translucent_pass() {
    let f = fixture();
    let mut chunk = Chunk::empty(0, 0);
    chunk.set(8, BASE, 8, state(&f, "minecraft:ice"));
    let mesh = mesh(&f, &chunk, false);
    assert!(mesh.solid.is_empty());
    assert_eq!(mesh.translucent.len(), 24);
}

#[test]
#[ignore = "daily"]
fn on_draws_regular_ice_opaque_in_the_solid_pass() {
    let f = fixture();
    let mut chunk = Chunk::empty(0, 0);
    chunk.set(8, BASE, 8, state(&f, "minecraft:ice"));
    let mesh = mesh(&f, &chunk, true);
    assert!(mesh.translucent.is_empty());
    let quads = mesh.solid.as_chunks::<4>().0;
    assert_eq!(quads.len(), 6);
    for quad in quads {
        assert!(
            quad.iter().all(|v| v.layer & OPAQUE_LAYER != 0),
            "an opaque ice quad kept its texture alpha"
        );
    }
}

#[test]
#[ignore = "daily"]
fn on_culls_the_face_between_two_ice_blocks() {
    let f = fixture();
    let ice = state(&f, "minecraft:ice");
    let mut chunk = Chunk::empty(0, 0);
    chunk.set(7, BASE, 8, ice);
    chunk.set(8, BASE, 8, ice);
    let mesh = mesh(&f, &chunk, true);
    assert!(mesh.translucent.is_empty());
    // Two cubes, six faces each, minus the face they share.
    assert_eq!(mesh.solid.len(), 10 * 4);
}

#[test]
#[ignore = "daily"]
fn on_leaves_other_translucent_blocks_alone() {
    let f = fixture();
    let mut chunk = Chunk::empty(0, 0);
    chunk.set(4, BASE, 8, state(&f, "minecraft:ice"));
    chunk.set(12, BASE, 8, state(&f, "minecraft:slime_block"));
    let mesh = mesh(&f, &chunk, true);
    assert_eq!(mesh.solid.len(), 24, "only the ice cube is solid");
    assert!(
        mesh.translucent.len() >= 24,
        "the slime cube is still translucent"
    );
}

#[test]
#[ignore = "daily"]
fn on_leaves_frosted_ice_translucent() {
    let f = fixture();
    let mut chunk = Chunk::empty(0, 0);
    chunk.set(8, BASE, 8, state(&f, "minecraft:frosted_ice"));
    let mesh = mesh(&f, &chunk, true);
    assert!(mesh.solid.is_empty());
    assert_eq!(mesh.translucent.len(), 24);
}

#[test]
#[ignore = "daily"]
fn on_leaves_brittle_ice_translucent() {
    let f = fixture();
    let mut chunk = Chunk::empty(0, 0);
    chunk.set(8, BASE, 8, state(&f, "minecraft:brittle_ice"));
    let mesh = mesh(&f, &chunk, true);
    assert!(mesh.solid.is_empty());
    assert_eq!(mesh.translucent.len(), 24);
}

fn mesh_region(f: &Fixture, region: &[[Option<&Chunk>; 3]; 3], opaque_ice: bool) -> SectionMesh {
    let mut mesher = Mesher {
        nether_shading: false,
        shader_pack_lighting: false,
        separate_ao: false,
        shader_pack: false,
        assets: &f.assets,
        render: &f.render,
        tables: &f.tables,
        biomes: &f.biomes,
        visibility: f.visibility.clone(),
        zoom: BiomeZoom::new(0),
        blend_radius: 0,
        smooth_lighting: false,
        cutout_leaves: true,
        opaque_ice,
        translucent_layers: &[],
        layer_overrides: &[],
        leaf_culling: LeafCullingMode::Off,
        hidden_states: &[],
        part_tables: Default::default(),
    };
    mesher.mesh(region, 0)
}

#[test]
#[ignore = "daily"]
fn ice_variants_cull_shared_interior_faces_across_pairs_and_chunk_boundaries() {
    let f = fixture();
    let ice = state(&f, "minecraft:ice");
    let frosted = state(&f, "minecraft:frosted_ice");
    let brittle = state(&f, "minecraft:brittle_ice");
    let slime = state(&f, "minecraft:slime_block");
    let glass = state(&f, "minecraft:blue_stained_glass");

    // All 9 ordered pairs of regular ice, frosted ice and brittle ice hide their
    // shared interior face (10 visible faces total instead of 12).
    for (name_a, a) in [("ice", ice), ("frosted", frosted), ("brittle", brittle)] {
        for (name_b, b) in [("ice", ice), ("frosted", frosted), ("brittle", brittle)] {
            let mut chunk = Chunk::empty(0, 0);
            chunk.set(7, BASE, 8, a);
            chunk.set(8, BASE, 8, b);
            let m = mesh(&f, &chunk, false);
            assert!(
                m.solid.is_empty(),
                "{name_a}+{name_b} should be translucent"
            );
            assert_eq!(
                m.translucent.len(),
                10 * 4,
                "{name_a}+{name_b} should cull their shared interior face"
            );
        }
    }

    // Adjacency to other translucent blocks keeps the ice face visible.
    for (name_a, a) in [("ice", ice), ("frosted", frosted), ("brittle", brittle)] {
        for (name_b, b) in [("slime", slime), ("blue_stained_glass", glass)] {
            let mut chunk = Chunk::empty(0, 0);
            chunk.set(7, BASE, 8, a);
            chunk.set(8, BASE, 8, b);
            let m = mesh(&f, &chunk, false);
            // Slime has an inner core + outer shell (>6 quads), stained glass has 6 quads;
            // either way the ice block keeps all 6 faces (never 10 total for glass).
            if b == glass {
                assert_eq!(
                    m.translucent.len(),
                    12 * 4,
                    "{name_a}+{name_b} must not cull the shared face"
                );
            } else {
                assert!(
                    m.translucent.len() >= 12 * 4,
                    "{name_a}+{name_b} must keep the ice face visible"
                );
            }
        }
    }

    // Across a chunk boundary (x=15 in chunk (0,0) adjacent to x=0 in chunk (1,0)):
    // each chunk's ice block hides its face toward the neighboring ice variant.
    let mut west = Chunk::empty(0, 0);
    let mut east = Chunk::empty(1, 0);
    let empty = Chunk::empty(0, 0);
    west.set(15, BASE, 8, ice);
    east.set(0, BASE, 8, brittle);
    let west_region = [
        [Some(&empty), Some(&empty), Some(&empty)],
        [Some(&empty), Some(&west), Some(&east)],
        [Some(&empty), Some(&empty), Some(&empty)],
    ];
    let east_region = [
        [Some(&empty), Some(&empty), Some(&empty)],
        [Some(&west), Some(&east), Some(&empty)],
        [Some(&empty), Some(&empty), Some(&empty)],
    ];
    assert_eq!(
        mesh_region(&f, &west_region, false).translucent.len(),
        5 * 4,
        "ice at x=15 should hide its east face against brittle_ice at x=0"
    );
    assert_eq!(
        mesh_region(&f, &east_region, false).translucent.len(),
        5 * 4,
        "brittle_ice at x=0 should hide its west face against ice at x=15"
    );
}
