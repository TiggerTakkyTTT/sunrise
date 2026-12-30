use super::*;
use crate::mobs::{
    MobRows, TestMob, WireRides, aquatic::test_rows::Rows, riders, teams::TeamsView,
    world::with_prepared_built_test_world,
};
use crate::store::base::BaseFlags;
use std::sync::Arc;
use sunrise_world::registry::BlockRegistry;

const SITE: [i32; 3] = [10, 100, 8];

#[derive(Debug, PartialEq)]
struct SiteMemories {
    potential: Option<[i32; 3]>,
    job: Option<[i32; 3]>,
    walk: Option<WalkTarget>,
    look: Option<Tracker>,
}

fn memory(potential: Option<[i32; 3]>, job: Option<[i32; 3]>) -> SiteMemories {
    SiteMemories {
        potential,
        job,
        walk: None,
        look: None,
    }
}

#[test]
#[ignore = "daily"]
fn yield_job_site_uses_recipient_path_and_sensor_order() {
    let mut actual = Vec::new();
    let mut expected = Vec::new();
    // Java 26.3 YieldJobSite, observed with an established butcher and a
    // jobless donor. The closed cell is beyond the smoker's valid range.
    for (case, closed, baby, held, second, keeps, receiver) in [
        ("free", false, false, None, false, false, true),
        ("shut", true, false, None, false, true, false),
        ("same site", true, false, Some(SITE), false, false, false),
        (
            "other site",
            true,
            false,
            Some([10, 100, 7]),
            false,
            true,
            false,
        ),
        ("first reachable", false, false, None, true, false, true),
        ("baby donor", false, true, None, false, true, false),
        ("mounted near", false, false, None, false, false, true),
        ("mounted range", false, false, None, false, true, false),
    ] {
        let mounted = matches!(case, "mounted near" | "mounted range");
        let site = if case == "mounted range" {
            [25, 100, 8]
        } else {
            SITE
        };
        let build = |world: &mut crate::world::World, registry: &BlockRegistry| {
            world
                .chunks
                .insert((0, 0), Arc::new(crate::chunk::Chunk::empty(0, 0)));
            let stone = registry.default_state("minecraft:stone").unwrap();
            world
                .chunks
                .insert((1, 0), Arc::new(crate::chunk::Chunk::empty(1, 0)));
            for x in 2..28 {
                for z in 2..15 {
                    world.set(x, 99, z, stone).unwrap();
                }
            }
            let smoker = registry.default_state("minecraft:smoker").unwrap();
            world.set(site[0], site[1], site[2], smoker).unwrap();
            if closed {
                let glass = registry.default_state("minecraft:glass").unwrap();
                for x in 5..=7 {
                    for y in 100..=102 {
                        for z in 7..=9 {
                            if x != 6 || z != 8 || y == 102 {
                                world.set(x, y, z, glass).unwrap();
                            }
                        }
                    }
                }
            }
        };
        with_prepared_built_test_world(&[], build, |w, types| {
            let kind = Arc::new(types.types["minecraft:villager"].clone());
            let butcher = w.professions.resolve("minecraft:butcher").unwrap();
            let villager = |id, x, z, profession, age, job| {
                let mut t = TestMob::new(id, kind.clone(), Vec3::new(x, 100.0, z), 0.0);
                t.base.flags.insert(BaseFlags::ON_GROUND);
                t.mob.extra.home = job;
                t.mob.extra.age = age;
                crate::mobs::villager::set_profession(&mut t.mob, w.professions, profession);
                init(&mut t.mob, 0, 0, 0);
                (t.mob, t.base, t.synced)
            };
            let mut donor = villager(1, 12.5, 8.5, 0, if baby { -24000 } else { 0 }, None);
            let mut neighbours = vec![Who::Mob(2)];
            if second {
                neighbours.push(Who::Mob(3));
            }
            let mm = mem(&mut donor.0);
            mm.potential_job_site.set(site);
            mm.look_target.set(Tracker::Block(site));
            mm.walk_target.set(WalkTarget::block(site, 0.5, 1));
            mm.mobs.set_list(neighbours);
            let pig_kind = Arc::new(types.types["minecraft:pig"].clone());
            let mut pig = TestMob::new(4, pig_kind, Vec3::new(6.5, 100.0, 8.5), 0.0);
            pig.base.flags.insert(BaseFlags::ON_GROUND);
            let mut recipient = villager(2, 6.5, 8.5, butcher, 0, held);
            if case == "free" {
                // The recipient can accept the site before its first brain tick.
                crate::mobs::villager::ext_mut(&mut recipient.0).brain = None;
                recipient.2.set_no_ai(true);
            }
            let mut rows: Rows = [
                donor,
                recipient,
                villager(3, 8.5, 10.5, butcher, 0, None),
                (pig.mob, pig.base, pig.synced),
            ]
            .into_iter()
            .collect();
            let seen = [rows.seen_at(1), rows.seen_at(2), rows.seen_at(3)];
            let rides = WireRides(if mounted { vec![(2, 4)] } else { Vec::new() });
            let w = MobWorld {
                others: &seen,
                rides: &rides,
                ..w.clone()
            };
            let mut level = crate::health::TestLevel::new(0);
            let mut level = level.level();
            let mut events = Vec::new();
            let donor_key = rows.key_of(1).unwrap();
            // The server calls this same loan setup before it ticks the brain.
            riders::tick_with(
                &mut rows,
                donor_key,
                &w,
                &mut level,
                &mut events,
                |mob, base, synced, w, level, events| {
                    assert!(
                        w.live_mobs.is_none(),
                        "job-site reads leave the pushing view alone"
                    );
                    let mut cx = Bx {
                        w,
                        base,
                        synced,
                        level,
                        events,
                        now: w.game_time,
                        refresh: false,
                    };
                    assert_eq!(yield_job_site(mob, &mut cx), !baby);
                },
            );
            crate::mobs::apply_brain_events(
                &mut rows,
                &mut level,
                &mut events,
                0,
                TeamsView::empty(),
            );
            let mount_navigation = (case == "mounted near").then(|| {
                let target = |id| {
                    rows.row(rows.key_of(id).unwrap())
                        .unwrap()
                        .mob
                        .ai
                        .nav
                        .target_pos
                        .is_some()
                };
                (target(4), target(2))
            });
            let read = |id| {
                let mob = rows.row(rows.key_of(id).unwrap()).unwrap().mob;
                let Some(mm) = stored_memories(mob) else {
                    return memory(None, None);
                };
                SiteMemories {
                    potential: mm.potential_job_site.value(),
                    job: mm.job_site.value(),
                    walk: mm.walk_target.value(),
                    look: mm.look_target.value(),
                }
            };
            actual.push((
                case,
                [read(1), read(2), read(3)],
                mount_navigation,
                rows.seen_at(1).potential_job,
            ));
            let mut donor = memory(keeps.then_some(site), None);
            let mut first = memory(receiver.then_some(site), held);
            for target in [keeps.then_some(&mut donor), receiver.then_some(&mut first)]
                .into_iter()
                .flatten()
            {
                target.walk = Some(WalkTarget::block(site, 0.5, 1));
                target.look = Some(Tracker::Block(site));
            }
            expected.push((
                case,
                [donor, first, memory(None, None)],
                (case == "mounted near").then_some((true, false)),
                receiver.then_some(site),
            ));
        });
    }
    for (observed, java) in actual.iter().zip(&expected) {
        println!(
            "{}: {}",
            observed.0,
            if observed == java { "match" } else { "diff" }
        );
    }
    assert_eq!(actual, expected);
}
