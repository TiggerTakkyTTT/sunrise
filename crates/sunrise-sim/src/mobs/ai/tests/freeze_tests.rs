use super::*;
use std::sync::Arc;

/// `LivingEntity.aiStep`'s freezing, through `freeze_tick`: powder snow builds a mob's frozen ticks towards the 140 that freeze it, and at 140 a tick that falls on the 40-tick damage interval hurts it by 1. A skeleton answers `canFreeze` false, so it takes neither, and so does the stray (by tag), while the bogged, parched, wither skeleton and a zombie freeze.
#[test]
#[ignore = "daily"]
fn a_skeleton_never_freezes() {
    crate::mobs::world::with_prepared_built_test_world(
        &[],
        |world, registry| {
            let stone = registry.default_state("minecraft:stone").unwrap();
            let snow = registry.default_state("minecraft:powder_snow").unwrap();
            for cx in -1..1 {
                for cz in -1..1 {
                    world
                        .chunks
                        .insert((cx, cz), Arc::new(crate::chunk::Chunk::empty(cx, cz)));
                }
            }
            for x in -4..4 {
                for z in -4..4 {
                    world.set(x, 63, z, stone).unwrap();
                }
            }
            // The mob stands in this block.
            world.set(0, 64, 0, snow).unwrap();
        },
        |w, types| {
            let frozen_with = |id: &str, ticks_frozen: i32, body: Option<&str>| {
                let kind = Arc::new(types.types[id].clone());
                let mut m = Mob::new(kind, 0.0);
                let mut base = crate::mobs::living::test_base(&m, 1, Vec3::new(0.5, 64.0, 0.5));
                let mut synced = MobSyncedWork::for_mob(&m, None);
                synced.set_ticks_frozen(ticks_frozen);
                m.extra.set_body(body.map(Into::into));
                // The freeze damage falls on a tick that is a multiple of 40.
                base.tick_count = 40;
                let start = synced.health();
                // The block walk's FREEZE effect for the snow it stands in, followed by aiStep's freezing check.
                walk_and_freeze(
                    &mut m,
                    &mut base,
                    &mut synced,
                    w,
                    &mut crate::health::TestLevel::new(0).level(),
                    &mut Vec::new(),
                );
                (synced.ticks_frozen(), start - synced.health())
            };
            let frozen = |id: &str, ticks_frozen: i32| frozen_with(id, ticks_frozen, None);
            // Powder snow builds no frozen ticks on a skeleton, and one already frozen melts two ticks a tick instead of taking the damage a fully frozen mob takes at 140.
            for skeleton in ["minecraft:skeleton", "minecraft:stray"] {
                assert_eq!(frozen(skeleton, 0), (0, 0.0), "{skeleton}");
                assert_eq!(frozen(skeleton, 140), (138, 0.0), "{skeleton} frozen");
            }
            // The bogged, parched and wither skeleton extend AbstractSkeleton, not Skeleton, and freeze like a zombie.
            for sibling in [
                "minecraft:bogged",
                "minecraft:parched",
                "minecraft:wither_skeleton",
            ] {
                assert_eq!(frozen(sibling, 0), (1, 0.0), "{sibling}");
                assert_eq!(frozen(sibling, 139), (140, 1.0), "{sibling} frozen");
            }
            // A zombie in the same block freezes, and at 140 takes the 1.
            assert_eq!(frozen("minecraft:zombie", 139), (140, 1.0));
            // The 26.4 Frostbite is a zombie and remains susceptible to powder snow.
            assert_eq!(frozen("minecraft:frostbite", 139), (140, 1.0));
            // SulfurCube.canFreeze: a cube carrying a block in its body does not freeze; without one it freezes and takes the 1 like a zombie.
            assert_eq!(
                frozen_with("minecraft:sulfur_cube", 0, Some("minecraft:stone")),
                (0, 0.0)
            );
            assert_eq!(
                frozen_with("minecraft:sulfur_cube", 140, Some("minecraft:stone")),
                (138, 0.0)
            );
            assert_eq!(frozen("minecraft:sulfur_cube", 0), (1, 0.0));
            assert_eq!(frozen("minecraft:sulfur_cube", 139), (140, 1.0));
        },
    );
}

/// The 26.4 freezing effect advances frozen ticks once per active effect tick,
/// changes the fully-frozen damage to 1.5, and is still gated by vanilla's
/// freeze immunity checks (fire and the wearable tag).
#[test]
#[ignore = "daily"]
fn freezing_effect_accumulates_damages_and_respects_fire_and_immune_wearables() {
    let root = crate::prepared_test_root::prepared_root(&[]);
    let ran = crate::mobs::world::with_resource_test_world(
        &root,
        &[],
        true,
        true,
        |_, _| {},
        |w, types| {
            let make_mob = |kind: &str, id: u32| {
                let kind = Arc::new(types.types[kind].clone());
                let m = Mob::new(kind, 0.0);
                let base = crate::mobs::living::test_base(&m, id, Vec3::new(0.5, 64.0, 0.5));
                let synced = MobSyncedWork::for_mob(&m, None);
                (m, base, synced)
            };
            let effect_tick = |m: &mut Mob, base: &mut EntityBase, synced: &mut MobSyncedWork| {
                let mut damage = crate::health::TestLevel::new(0);
                let pass = EffectPass::new(m);
                let _ = tick_effects_until_hurt(
                    m,
                    base,
                    synced,
                    Some(w),
                    w.loop_context,
                    &mut damage.level(),
                    w.mod_effects,
                    &mut |_, _, _| {},
                    false,
                    pass,
                );
            };

            let (mut pig, mut pig_base, mut pig_synced) = make_mob("minecraft:pig", 26400);
            pig_synced.set_ticks_frozen(139);
            pig_base.tick_count = 40;
            pig.add_effect(&mut pig_synced, "minecraft:freezing", 2, 0);
            effect_tick(&mut pig, &mut pig_base, &mut pig_synced);
            assert_eq!(pig_synced.ticks_frozen(), 140);
            let before_damage = pig_synced.health();
            freeze_tick(
                &mut pig,
                &mut pig_base,
                &mut pig_synced,
                w,
                &mut crate::health::TestLevel::new(0).level(),
                &mut Vec::new(),
            );
            assert_eq!(before_damage - pig_synced.health(), 1.5);

            let (mut burning, mut burning_base, mut burning_synced) =
                make_mob("minecraft:pig", 26401);
            burning_base.fire_ticks = 20;
            burning_synced.set_ticks_frozen(139);
            burning_base.tick_count = 40;
            burning.add_effect(&mut burning_synced, "minecraft:freezing", 2, 0);
            effect_tick(&mut burning, &mut burning_base, &mut burning_synced);
            assert_eq!(burning_synced.ticks_frozen(), 139);
            let before_burning_tick = burning_synced.health();
            freeze_tick(
                &mut burning,
                &mut burning_base,
                &mut burning_synced,
                w,
                &mut crate::health::TestLevel::new(0).level(),
                &mut Vec::new(),
            );
            assert_eq!(burning_synced.ticks_frozen(), 137);
            assert_eq!(burning_synced.health(), before_burning_tick);

            let (mut armored, mut armored_base, mut armored_synced) =
                make_mob("minecraft:horse", 26402);
            armored
                .extra
                .set_body(Some("minecraft:leather_horse_armor".into()));
            armored.add_effect(&mut armored_synced, "minecraft:freezing", 2, 0);
            effect_tick(&mut armored, &mut armored_base, &mut armored_synced);
            assert_eq!(armored_synced.ticks_frozen(), 0);
        },
    );
    assert!(
        ran,
        "freezing behavior test needs prepared vanilla resources"
    );
}
