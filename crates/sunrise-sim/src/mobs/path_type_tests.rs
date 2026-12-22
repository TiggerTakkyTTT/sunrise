//! A state's `PathType` follows the `isPathfindable(LAND)` answer a mod part gave (#3179). The
//! expected types are Vanilla's `WalkNodeEvaluator.getPathTypeFromState`: tagged
//! block-specific types come first, then `Blocked` when the state is not land-pathfindable, else
//! `Water` for a water state, else `Open`.
use super::{MobData, PartAnswers, PathComputationType, PathType};
use crate::blocks::BlockFacts;
use sunrise_world::registry::{BlockRegistry, BlockStateId};

/// The prepared resources the game tests read: a missing folder fails the test.
fn load() -> (&'static BlockRegistry, BlockFacts, MobData) {
    let root = crate::prepared_test_root::prepared_root(&[&["facts.json"]]);
    let registry = crate::assets::Assets::load(&root).unwrap().registry;
    let facts = BlockFacts::load(&root, registry).unwrap();
    let data = MobData::load(
        &sunrise_assets::resource_source::ResourceRoot::directory(root),
        facts.states.len(),
    )
    .unwrap();
    (registry, facts, data)
}

#[test]
#[ignore = "daily"]
fn path_tags_drive_defaults_reload_and_ground_flying_probes() {
    use crate::mobs::{
        TestMob,
        path::{Evaluator, Finder},
        world::with_isolated_path_test_world,
    };
    use std::collections::HashSet;
    use std::sync::Arc;
    use sunrise_core::geometry::Vec3;

    with_isolated_path_test_world(
        |world, registry| {
            world
                .chunks
                .insert((0, 0), Arc::new(crate::chunk::Chunk::empty(0, 0)));
            world
                .set(4, 64, 4, registry.default_state("minecraft:glass").unwrap())
                .unwrap();
        },
        |world, types| {
            let path_tags = [
                ("open", "air", PathType::Open),
                ("drop_down", "lily_pad", PathType::DropDown),
                ("powder_snow", "powder_snow", PathType::PowderSnow),
                ("rails", "rail", PathType::Rail),
                ("damaging", "cactus", PathType::Damaging),
                ("leaves", "oak_leaves", PathType::Leaves),
                ("sticky", "honey_block", PathType::Sticky),
                ("avoid_in_air", "cocoa", PathType::AvoidInAir),
                ("damage_cautious", "wither_rose", PathType::DamageCautious),
            ];
            let defaults = &world.items.unwrap().block_tags;
            let state = |name| {
                world
                    .registry
                    .default_state(&format!("minecraft:{name}"))
                    .unwrap()
            };
            let mut tags = defaults.clone();
            let resolve = |tags: &std::collections::HashMap<String, HashSet<String>>| {
                world
                    .data
                    .resolve_parts_with_tags(world.facts, &PartAnswers::default(), Some(tags))
            };
            resolve(&tags);
            for (_, block, kind) in path_tags {
                assert_eq!(world.data.path_type(state(block)), kind, "{block}");
            }
            for (tag, _, kind) in path_tags {
                tags.insert(
                    format!("minecraft:pathfinding/{tag}"),
                    HashSet::from(["minecraft:glass".to_owned()]),
                );
                resolve(&tags);
                assert_eq!(world.data.path_type(state("glass")), kind, "{tag}");
                tags.clone_from(defaults);
            }
            // WalkNodeEvaluator uses PathType declaration order when tags overlap.
            for tag in ["rails", "damaging", "damage_cautious"] {
                tags.insert(
                    format!("minecraft:pathfinding/{tag}"),
                    HashSet::from(["minecraft:glass".to_owned()]),
                );
            }
            resolve(&tags);
            assert_eq!(world.data.path_type(state("glass")), PathType::Rail);
            tags.clone_from(defaults);
            tags.insert(
                "minecraft:pathfinding/avoid_in_air".to_owned(),
                HashSet::from(["minecraft:glass".to_owned()]),
            );
            resolve(&tags);
            assert_eq!(world.data.path_type(state("cocoa")), PathType::Blocked);
            let mob = TestMob::new(
                1,
                Arc::new(types.types["minecraft:parrot"].clone()),
                Vec3::new(4.5, 65.0, 4.5),
                0.0,
            );
            let path_mob = mob.path_mob(&mob.base, mob.synced.read());
            assert_eq!(
                Finder::new(world, &path_mob, Evaluator::Fly).path_type_at(4, 65, 4),
                PathType::AvoidInAir
            );
            assert_eq!(
                Finder::new(world, &path_mob, Evaluator::Walk).path_type_at(4, 65, 4),
                PathType::Walkable
            );
        },
    );
}

#[test]
#[ignore = "daily"]
fn a_states_path_type_follows_the_land_answer_its_parts_gave() {
    let (registry, facts, data) = load();
    let state = |name: &str| registry.default_state(name).unwrap();
    let names = [
        "minecraft:glass",
        "minecraft:short_grass",
        "minecraft:seagrass",
        "minecraft:oak_fence",
        "minecraft:oak_leaves",
        "minecraft:air",
    ];
    let exported = names.map(|name| data.path_type(state(name)));
    assert_eq!(
        exported,
        [
            PathType::Blocked,
            PathType::Open,
            PathType::Water,
            PathType::Fence,
            PathType::Leaves,
            PathType::Open,
        ]
    );
    // Glass becomes land; grass, seagrass, the fence, the leaves and air stop being land.
    let glass = state("minecraft:glass");
    let land: Box<[u8]> = (0..data.states.len())
        .map(|i| {
            let id = BlockStateId(i as u32);
            PathComputationType::ALL
                .into_iter()
                .filter(|&kind| {
                    if kind == PathComputationType::Land {
                        id == glass
                    } else {
                        data.block_pathfindable(id, kind)
                    }
                })
                .fold(0, |bits, kind| bits | PartAnswers::pathfindable_bit(kind))
        })
        .collect();
    data.resolve_parts(
        &facts,
        &PartAnswers {
            pathfindable: Some(&land),
        },
    );
    assert_eq!(
        names.map(|name| data.path_type(state(name))),
        [
            PathType::Open,
            PathType::Blocked,
            PathType::Blocked,
            // Fences, leaves and air have types of their own, asked before `isPathfindable`.
            PathType::Fence,
            PathType::Leaves,
            PathType::Open,
        ]
    );
    // Adjacency is positional now; its fluid fallback is covered by native_path_types_tests.
    // Without the answers, every state is back to its exported type.
    data.resolve_parts(&facts, &PartAnswers::default());
    assert_eq!(names.map(|name| data.path_type(state(name))), exported);
    for (i, row) in data.states.iter().enumerate() {
        assert_eq!(data.path_type(BlockStateId(i as u32)), row.path);
    }
}
