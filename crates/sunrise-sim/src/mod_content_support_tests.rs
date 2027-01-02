//! `isFaceSturdy` of a declared block comes from its declared shape, not its template.
use super::*;
use crate::mobs::data::{MobData, STURDY_TOP, VALID_SPAWN};
use std::collections::HashMap;
use sunrise_assets::resource_source::ResourceRoot;
use sunrise_core::{
    geometry::Direction,
    position::{BlockPos, ChunkPos},
    random::{LegacyRandom, LevelRandom},
};
use sunrise_world::{
    block_support::{CachedBlockSupportRegistry, SupportType},
    level::{Behaviours, BlockEntityNeighbors, LevelAccess, Ticks},
    registry::{BlockRegistry, BlockTableFile},
};

const FULL: &str = "[[0,0,0,1,1,1]]";
const HALVES: &str = "[[0,0,0,1,0.5,1],[0,0.5,0,1,1,1]]";
const NINE: &str = "[[0,0,0,1,0.5625,1]]";
const POST: &str = "[[0.375,0,0.375,0.625,1,0.625]]";
/// `box(7,0,7,9,1,9)`: what a hanging block without collision holds a lantern by.
const HANGER: &str = "[[0.4375,0,0.4375,0.5625,0.0625,0.5625]]";
const RING: &str =
    "[[0,0,0,1,1,0.125],[0,0,0.875,1,1,1],[0,0,0.125,0.125,1,0.875],[0.875,0,0.125,1,1,0.875]]";

/// The bits of the FULL, CENTER and RIGID faces, each a set of `1 << Direction`.
const fn bits(full: i64, center: i64, rigid: i64) -> i64 {
    full | center << 6 | rigid << 12
}
const ALL: i64 = bits(63, 63, 63);
const DOWN_ONLY: i64 = bits(1, 1, 1);
const POST_BITS: i64 = bits(0, 0b11, 0);
const HANGER_BITS: i64 = bits(0, 1, 0);
const RING_BITS: i64 = bits(0b111100, 0b111100, 63);
/// Vanilla's exported row of every `minecraft:scaffolding` state.
const SCAFFOLDING_BITS: i64 = bits(0b10, 0b10, 0b10);
const SCAFFOLDING: &str = r#","context_collision":"scaffolding","state_properties":{
    "distance":{"type":"enum","values":["0","1","2","3","4","5","6","7"]},
    "bottom":{"type":"enum","values":["false","true"]}}"#;

fn block(template: &str, rest: &str) -> String {
    format!(r#"{{"template":"minecraft:{template}","item":false{rest}}}"#)
}
fn shapes(boxes: &str) -> String {
    format!(r#","shapes":{{"default":{boxes}}}"#)
}
fn collision(boxes: &str) -> String {
    format!(r#","collision_shapes":{{"default":{boxes}}}"#)
}

fn support(boxes: &str) -> String {
    format!(r#","support_shapes":{{"default":{boxes}}}"#)
}

fn support_mod(dir: &Path, blocks: &[(&str, String)]) -> ContentMod {
    let manifest = manifest("prop", "");
    let paths: Vec<String> = blocks
        .iter()
        .map(|(name, _)| format!("data/prop/sunrise/block/{name}.json"))
        .collect();
    let mut files = vec![("sunrise-mod.toml", manifest.as_str())];
    files.extend(
        paths
            .iter()
            .zip(blocks)
            .map(|(path, (_, body))| (path.as_str(), body.as_str())),
    );
    folder_mod(dir, &files)
}

/// The generated `sturdy` column and `STURDY_TOP` flag, over a hand-made base.
#[test]
fn a_declared_shape_decides_the_sturdy_bits() {
    let template_bits = [ALL, 0, 5, 5, ALL, ALL];
    let names = ["plain", "bare", "leaves", "sign", "axis", "axis"];
    let axis = |index| match index {
        4 => r#","properties":{"axis":"x"}"#,
        5 => r#","properties":{"axis":"y"}"#,
        _ => "",
    };
    let facts: Vec<String> = (0..names.len())
        .map(|i| {
            let name = names[i];
            let axis = axis(i);
            format!(r#"["minecraft:{name}",false,false,"",{{"id":"minecraft:{name}"{axis}}}]"#)
        })
        .collect();
    let facts = format!(
        r#"{{"states":[{}],"defaults":{{"minecraft:plain":0,"minecraft:bare":1,
            "minecraft:leaves":2,"minecraft:sign":3,"minecraft:axis":4}}}}"#,
        facts.join(",")
    );
    let (base, _) = block_base_of("declared-sturdy", &[], &facts);
    let rows: Vec<String> = names
        .iter()
        .zip(template_bits)
        .map(|(name, sturdy)| format!(r#"[{sturdy},0,0,0,false,{{"id":"minecraft:{name}"}}]"#))
        .collect();
    fs::write(
        base.join("block-behaviours.json"),
        format!(
            r#"{{"items":{{}},"states":[{}],"blocks":[
                {{"name":"minecraft:plain","class":["Block"]}},
                {{"name":"minecraft:bare","class":["Block"]}},
                {{"name":"minecraft:leaves","class":["TintedParticleLeavesBlock","LeavesBlock","Block"]}},
                {{"name":"minecraft:sign","class":["CeilingHangingSignBlock","SignBlock","Block"]}},
                {{"name":"minecraft:axis","class":["RotatedPillarBlock","Block"]}}]}}"#,
            rows.join(",")
        ),
    )
    .unwrap();
    let cases = [
        ("undeclared", block("plain", ""), ALL),
        ("nine", block("plain", &shapes(NINE)), DOWN_ONLY),
        ("post", block("plain", &shapes(POST)), POST_BITS),
        ("ring", block("plain", &shapes(RING)), RING_BITS),
        ("halves", block("bare", &shapes(HALVES)), ALL),
        ("full", block("bare", &shapes(FULL)), ALL),
        // The collision shape decides, not the outline.
        (
            "no_collision",
            block("plain", &format!("{}{}", shapes(FULL), collision("[]"))),
            0,
        ),
        (
            "only_collision",
            block("plain", &collision(NINE)),
            DOWN_ONLY,
        ),
        // The offset at the origin, a quarter block to the north west.
        (
            "offset",
            block(
                "plain",
                &format!(r#"{},"properties":{{"offset":"XZ"}}"#, shapes(FULL)),
            ),
            bits(0, 0b010111, 0),
        ),
        // Scaffolding's collision in the empty context, whatever shape the block declares.
        (
            "scaffold",
            block("plain", &format!("{}{SCAFFOLDING}", shapes(FULL))),
            SCAFFOLDING_BITS,
        ),
        // `LeavesBlock` has a support shape of its own; a hanging sign's is its outline.
        ("leaves", block("leaves", &shapes(FULL)), 5),
        (
            "sign",
            block("sign", &format!("{}{}", shapes(NINE), collision("[]"))),
            DOWN_ONLY,
        ),
        ("sign_collision", block("sign", &collision(FULL)), 5),
        (
            "per_state",
            block(
                "axis",
                &format!(
                    r#","shapes":{{"properties":["axis"],"values":{{"x":{FULL}}},"default":{POST}}}"#
                ),
            ),
            ALL,
        ),
        // A declared support shape stands over the collision shape...
        (
            "hanger",
            block("plain", &format!("{}{}", collision("[]"), support(HANGER))),
            HANGER_BITS,
        ),
        ("support_only", block("plain", &support(NINE)), DOWN_ONLY),
        // ...over a support shape of the template's class, a hanging sign's outline and
        // scaffolding's collision...
        ("held_leaves", block("leaves", &support(FULL)), ALL),
        (
            "held_sign",
            block("sign", &format!("{}{}", shapes(FULL), support(NINE))),
            DOWN_ONLY,
        ),
        (
            "held_scaffold",
            block("plain", &format!("{}{SCAFFOLDING}", support("[]"))),
            0,
        ),
        // ...and stays where it was declared when the block has an offset.
        (
            "held_offset",
            block(
                "plain",
                &format!(
                    r#"{}{},"properties":{{"offset":"XZ"}}"#,
                    shapes(FULL),
                    support(FULL)
                ),
            ),
            ALL,
        ),
        (
            "held_state",
            block(
                "axis",
                &format!(
                    r#","support_shapes":{{"properties":["axis"],"values":{{"x":{HANGER}}},"default":{POST}}}"#
                ),
            ),
            HANGER_BITS,
        ),
        (
            "spawns",
            block(
                "bare",
                &format!(
                    r#"{},"properties":{{"spawn_rule":"default"}}"#,
                    shapes(FULL)
                ),
            ),
            ALL,
        ),
        (
            "refuses",
            block(
                "plain",
                &format!(
                    r#"{},"properties":{{"spawn_rule":"default"}}"#,
                    shapes(NINE)
                ),
            ),
            DOWN_ONLY,
        ),
    ];
    let blocks: Vec<(&str, String)> = cases
        .iter()
        .map(|(name, body, _)| (*name, body.clone()))
        .collect();
    let mods = [support_mod(&base.parent().unwrap().join("mod"), &blocks)];
    let plan = Plan::new(&base, &mods).unwrap();
    let mut behaviours: J = read_json(&base.join("block-behaviours.json")).unwrap();
    plan.json("block-behaviours.json", &mut behaviours).unwrap();
    let mob_rows: Vec<String> = template_bits
        .iter()
        .map(|bits| {
            let top = if bits & 2 != 0 { STURDY_TOP } else { 0 };
            format!(r#"["OPEN",{top},1.0]"#)
        })
        .collect();
    let mut mobs: J =
        serde_json::from_str(&format!(r#"{{"states":[{}]}}"#, mob_rows.join(","))).unwrap();
    plan.json("mob-data.json", &mut mobs).unwrap();
    let column = |doc: &J, state: usize, column: usize| {
        let doc = serde_json::to_value(doc).unwrap();
        doc["states"][state][column].as_i64().unwrap()
    };
    for (state, expected) in template_bits.into_iter().enumerate() {
        assert_eq!(column(&behaviours, state, 0), expected, "template {state}");
    }
    let first = |name: &str| {
        let id = format!("prop:{name}");
        let block = plan.blocks.iter().find(|b| b.decl.id == id).unwrap();
        block.rename.first as usize
    };
    for (name, _, expected) in &cases {
        let state = first(name);
        assert_eq!(column(&behaviours, state, 0), *expected, "{name}");
        let top = column(&mobs, state, 1) & i64::from(STURDY_TOP) != 0;
        assert_eq!(top, expected & 2 != 0, "{name}: STURDY_TOP");
    }
    for name in ["per_state", "held_state"] {
        assert_eq!(
            column(&behaviours, first(name) + 1, 0),
            POST_BITS,
            "{name}: the second state has its own shape"
        );
    }
    for (name, spawns) in [("spawns", true), ("refuses", false)] {
        let valid = column(&mobs, first(name), 1) & i64::from(VALID_SPAWN) != 0;
        assert_eq!(valid, spawns, "{name}: the default spawn rule");
    }
    fs::remove_dir_all(base.parent().unwrap()).unwrap();
}

struct Level {
    blocks: HashMap<BlockPos, BlockStateId>,
    air: BlockStateId,
    random: LevelRandom,
    /// The one block whose block entity publishes a collision shape.
    published: Option<(BlockStateId, VoxelShape)>,
}
impl BlockEntityNeighbors for Level {}
impl LevelAccess for Level {
    fn block_state(&self, pos: BlockPos) -> BlockStateId {
        self.blocks.get(&pos).copied().unwrap_or(self.air)
    }
    fn set_raw(&mut self, pos: BlockPos, state: BlockStateId) -> Option<BlockStateId> {
        Some(self.blocks.insert(pos, state).unwrap_or(self.air))
    }
    fn is_loaded(&self, _: BlockPos) -> bool {
        true
    }
    fn random(&mut self) -> &mut LevelRandom {
        &mut self.random
    }
    fn game_time(&self) -> i64 {
        0
    }
    fn published_collision_shape(&self, _: BlockPos, state: BlockStateId) -> Option<VoxelShape> {
        let (block, shape) = self.published.as_ref()?;
        (*block == state).then(|| shape.clone())
    }
}

fn state(registry: &BlockRegistry, name: &str, properties: &[(&str, &str)]) -> BlockStateId {
    let default = registry.default_state(name).unwrap();
    let mut state = registry.state(default).unwrap().clone();
    for (key, value) in properties {
        *state.properties.get_mut(*key).unwrap() = (*value).to_owned();
    }
    registry.id(&state).unwrap()
}

/// What stays on a block once it takes the place of the stone all of it was attached to, with the
/// shape its block entity publishes.
fn kept(
    b: &Behaviours,
    registry: &BlockRegistry,
    block: BlockStateId,
    published: Option<VoxelShape>,
) -> [bool; 6] {
    let air = registry.default_state("minecraft:air").unwrap();
    let stone = registry.default_state("minecraft:stone").unwrap();
    let mut level = Level {
        blocks: HashMap::new(),
        air,
        random: LevelRandom::for_level(LegacyRandom::new(1)),
        published: published.map(|shape| (block, shape)),
    };
    let mut ticks = Ticks::new(0);
    ticks.add_empty_chunk(ChunkPos::new(0, 0)).unwrap();
    let (first, second) = (BlockPos::new(4, 64, 4), BlockPos::new(10, 64, 4));
    let fence = BlockPos::new(5, 64, 4);
    let attached = [
        (BlockPos::new(4, 65, 4), "minecraft:torch", &[][..]),
        (BlockPos::new(10, 65, 4), "minecraft:repeater", &[]),
        (
            BlockPos::new(4, 64, 3),
            "minecraft:wall_torch",
            &[("facing", "north")],
        ),
        (
            BlockPos::new(4, 64, 5),
            "minecraft:lever",
            &[("face", "wall"), ("facing", "south")],
        ),
        (
            BlockPos::new(4, 63, 4),
            "minecraft:lantern",
            &[("hanging", "true")],
        ),
    ];
    for pos in [first, second] {
        level.blocks.insert(pos, stone);
    }
    for (pos, name, properties) in attached {
        level.blocks.insert(pos, state(registry, name, properties));
    }
    let joined = state(registry, "minecraft:oak_fence", &[("west", "true")]);
    level.blocks.insert(fence, joined);
    for pos in [first, second] {
        b.set_block(&mut level, &mut ticks, pos, block, 3);
    }
    let [torch, repeater, wall_torch, lever, lantern] =
        attached.map(|(pos, ..)| level.block_state(pos) != air);
    let fence = level.block_state(fence) == joined;
    [torch, repeater, wall_torch, lever, fence, lantern]
}

/// A torch (CENTER), a repeater (RIGID), a wall torch, a lever and a fence (FULL) and a hanging
/// lantern (CENTER) around each declared shape, and the three generated tables agreeing on it.
#[test]
#[ignore = "daily"]
fn attachments_follow_a_declared_shape() {
    let base = crate::prepared_test_root::prepared_root(&[]);
    let scratch = std::env::temp_dir().join(format!("sunrise-mod-support-{}", std::process::id()));
    let _ = fs::remove_dir_all(&scratch);
    // Torch, repeater, wall torch, lever, fence, lantern.
    let cases = [
        ("undeclared", block("stone", ""), [true; 6]),
        ("full", block("stone", &shapes(FULL)), [true; 6]),
        ("halves", block("stone", &shapes(HALVES)), [true; 6]),
        (
            "nine",
            block("stone", &shapes(NINE)),
            [false, false, false, false, false, true],
        ),
        (
            "post",
            block("stone", &shapes(POST)),
            [true, false, false, false, false, true],
        ),
        (
            "ring",
            block("stone", &shapes(RING)),
            [false, true, true, true, true, false],
        ),
        ("no_collision", block("stone", &collision("[]")), [false; 6]),
        // Firmer than its template.
        ("filled", block("end_rod", &shapes(FULL)), [true; 6]),
        (
            "hanger",
            block("stone", &format!("{}{}", collision("[]"), support(HANGER))),
            [false, false, false, false, false, true],
        ),
        // `Block.isExceptionForConnection`: a fence never joins leaves.
        (
            "held_leaves",
            block("oak_leaves", &support(FULL)),
            [true, true, true, true, false, true],
        ),
        // Its collision moves with the column and holds none of these alone.
        (
            "held_offset",
            block(
                "stone",
                &format!(
                    r#"{}{},"properties":{{"offset":"XZ"}}"#,
                    shapes(POST),
                    support(FULL)
                ),
            ),
            [true; 6],
        ),
        // A template without a cached support of its own.
        ("held_bamboo", block("bamboo", &support(FULL)), [true; 6]),
    ];
    let blocks: Vec<(&str, String)> = cases
        .iter()
        .map(|(name, body, _)| (*name, body.clone()))
        .collect();
    let mods = [support_mod(&scratch.join("mod"), &blocks)];
    let root = resource_root_fixture(&base, Path::new(""), &mods, &scratch.join("cache")).unwrap();
    let assets = Assets::load(&root).unwrap();
    let registry = assets.registry;
    let b = Behaviours::load(registry, &root).unwrap();
    let mobs = MobData::load(&ResourceRoot::directory(root.clone()), registry.len()).unwrap();
    for (name, _, expected) in &cases {
        let state = registry.default_state(&format!("prop:{name}")).unwrap();
        assert_eq!(kept(&b, registry, state, None), *expected, "{name}");
        assert!(b.has_cached_support(state), "{name}");
        assert_eq!(
            mobs.state(state).flags & STURDY_TOP != 0,
            b.is_face_sturdy(state, Direction::Up),
            "{name}: STURDY_TOP"
        );
    }

    // A published shape is the support unless the block declares one; fences read the cached bits.
    for (name, expected) in [
        ("no_collision", [true, true, true, true, false, true]),
        ("hanger", [false, false, false, false, false, true]),
    ] {
        let state = registry.default_state(&format!("prop:{name}")).unwrap();
        let published = Some(VoxelShape::block());
        assert_eq!(kept(&b, registry, state, published), expected, "{name}");
    }

    // World generation's support shapes give the exported bits for every vanilla and declared state.
    let table =
        BlockTableFile::open(&root.join("worldgen/blocks/cached-support.nbt"), registry).unwrap();
    let support = CachedBlockSupportRegistry::from_table(table.table("support").unwrap()).unwrap();
    let mut compared = 0;
    for id in (0..registry.len()).map(|id| BlockStateId(id as u32)) {
        for face in Direction::ALL {
            for (kind, sturdy) in [
                (SupportType::Full, b.is_face_sturdy(id, face)),
                (SupportType::Center, b.is_face_sturdy_center(id, face)),
                (SupportType::Rigid, b.is_face_sturdy_rigid(id, face)),
            ] {
                if let Some(cached) = support.is_face_sturdy(id, face, kind).unwrap() {
                    let state = registry.state(id).unwrap();
                    assert_eq!(cached, sturdy, "{state:?} {face:?} {kind:?}");
                    compared += 1;
                }
            }
        }
    }
    assert!(compared > 30_000 * 18, "{compared} faces compared");
    fs::remove_dir_all(&scratch).unwrap();
}
