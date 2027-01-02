//! A panicking mob that burns runs for water, and nobody breeds with a mob that panics.
use super::*;
use crate::mobs::TestMob;
use crate::mobs::world::{with_prepared_built_test_world, with_prepared_test_world};
use std::sync::Arc;

const POOL: [i32; 3] = [3, 63, 0];

/// `f` with one of `species` on a stone floor and a pool `wide` blocks each way at [`POOL`].
fn beside_a_pool(species: &str, wide: i32, f: impl FnOnce(&mut TestMob, &MobWorld)) {
    with_prepared_built_test_world(
        &[],
        |world, registry| {
            for x in -1..=1 {
                for z in -1..=1 {
                    let chunk = crate::chunk::Chunk::empty(x, z);
                    world.chunks.insert((x, z), Arc::new(chunk));
                }
            }
            let state = |name| registry.default_state(name).unwrap();
            for x in -8..=8 {
                for z in -8..=8 {
                    let pool = (POOL[0]..POOL[0] + wide).contains(&x)
                        && (POOL[2]..POOL[2] + wide).contains(&z);
                    let name = if pool {
                        "minecraft:water"
                    } else {
                        "minecraft:stone"
                    };
                    world.set(x, POOL[1], z, state(name)).unwrap();
                }
            }
        },
        |w, types| {
            let kind = Arc::new(types.types[species].clone());
            let mut m = TestMob::new(1, kind, Vec3::new(0.5, 64.0, 0.5), 0.0);
            m.random.set_seed(7);
            f(&mut m, w);
        },
    );
}

#[test]
#[ignore = "daily"]
fn a_burning_mob_panics_toward_water() {
    for (species, fly) in [
        ("minecraft:sniffer", false),
        ("minecraft:camel", false),
        ("minecraft:tadpole", false),
        ("minecraft:copper_golem", false),
        ("minecraft:happy_ghast", true),
    ] {
        beside_a_pool(species, 2, |m, w| {
            if species == "minecraft:happy_ghast" {
                m.extra.age = -24000;
            }
            let [x, y, z] = POOL.map(f64::from);
            let water = Some([x + 0.5, y, z + 0.5]);
            assert_ne!(panic_pos(&mut m.mob, &m.base, w, fly), water, "{species}");
            m.base.fire_ticks = 100;
            assert_eq!(panic_pos(&mut m.mob, &m.base, w, fly), water, "{species}");
        });
    }
}

#[test]
#[ignore = "daily"]
fn a_mob_two_blocks_wide_wants_a_pool_it_fits() {
    for (species, takes) in [
        ("minecraft:sniffer", false),
        ("minecraft:camel", false),
        ("minecraft:tadpole", true),
    ] {
        beside_a_pool(species, 1, |m, w| {
            m.base.fire_ticks = 100;
            let [x, y, z] = POOL.map(f64::from);
            let pos = panic_pos(&mut m.mob, &m.base, w, false);
            assert_eq!(pos == Some([x + 0.5, y, z + 0.5]), takes, "{species}");
        });
    }
}

#[test]
#[ignore = "daily"]
fn a_mob_in_love_passes_over_a_panicking_partner() {
    for species in ["minecraft:sniffer", "minecraft:camel"] {
        for panicking in [false, true] {
            let mut pair = None;
            beside_a_pool(species, 1, |m, _| {
                let make_brain = super::make;
                let make = |id, x| {
                    let at = Vec3::new(x, 64.0, 0.5);
                    let mut m = TestMob::new(id, m.kind.clone(), at, 0.0);
                    make_brain(&mut m);
                    (m.extra.in_love, m.extra.tame) = (600, true);
                    m
                };
                pair = Some((make(1, 0.5), make(2, 2.5)));
            });
            let (mut a, mut b) = pair.unwrap();
            b.ai.panicking = panicking;
            let items = crate::items::Items::empty();
            let seen = b.seen(&crate::mobs::EmptyRides, None, &items);
            with_prepared_test_world(&[seen], |w, _| {
                mem(&mut a.mob).visible_mobs.set(Visible {
                    list: vec![VisibleEntity::Mob(2)],
                    ..Visible::default()
                });
                let partner = breed_partner(&mut a.mob, &a.base, a.synced.read(), w);
                let want = (!panicking).then_some(Who::Mob(2));
                assert_eq!(partner, want, "{species}, panicking: {panicking}");
            });
        }
    }
}
