use super::*;
use crate::mobs::{MobSyncedWork, Species};
use crate::store::base::EntityBase;

fn steerable(species: Species, name: &str) -> Mob {
    let mut kind = crate::mobs::sensor_scan_tests::kind();
    let ty = Arc::make_mut(&mut kind);
    ty.species = species;
    ty.id = format!("minecraft:{name}");
    Mob::new(kind, 0.0)
}

fn body(m: &Mob, uuid: [i32; 4]) -> EntityBase {
    let mut base = crate::mobs::living::test_base(m, 1, Vec3::new(0.5, 64.0, 0.5));
    base.uuid = uuid;
    base
}

fn steering_tag(boosting: bool, boost_time: i32, boost_time_total: i32) -> Tag {
    Tag::compound([
        ("boosting", Tag::Byte(i8::from(boosting))),
        ("boost_time", Tag::Int(boost_time)),
        ("boost_time_total", Tag::Int(boost_time_total)),
    ])
}

/// `ItemBasedSteering.save` / `load` (26.4): active, expired and absent boosts
/// round-trip for both pigs and striders.
#[test]
fn pig_and_strider_boost_round_trips_through_item_based_steering() {
    for (species, name) in [(Species::Pig, "pig"), (Species::Strider, "strider")] {
        let mut m = steerable(species, name);
        let types = HashMap::from([(m.kind.id.clone(), m.kind.clone())]);
        let base = body(&m, [1, 2, 3, 4]);
        let synced = MobSyncedWork::for_mob(&m, None);

        // Active mid-duration boost and expired boost (tickBoost leaves boost_time past total).
        for (boosting, boost_time, boost_time_total) in [(true, 120, 300), (false, 301, 0)] {
            m.extra.counter = boost_time;
            m.extra.counter2 = boost_time_total;
            let saved = mob_to_nbt(
                &m,
                &base,
                synced.read(),
                None,
                None,
                |_| None,
                &Default::default(),
            );
            assert_eq!(
                saved.get("item_based_steering"),
                Some(&steering_tag(boosting, boost_time, boost_time_total)),
                "{name}: ({boosting}, {boost_time}, {boost_time_total})"
            );

            let (_reloaded_base, reloaded, _reloaded_synced) =
                mob_from_nbt(&saved, &types, 2, None).unwrap();
            assert_eq!(reloaded.extra.counter, boost_time, "{name}: boost_time");
            assert_eq!(
                reloaded.extra.counter2, boost_time_total,
                "{name}: boost_time_total"
            );
        }

        // Absent `item_based_steering` tag defaults to not boosting with zero counters.
        let absent = Tag::compound([
            ("id", string(&m.kind.id)),
            ("Pos", doubles(&[0.5, 64.0, 0.5])),
        ]);
        let (absent_base, absent_loaded, absent_synced) =
            mob_from_nbt(&absent, &types, 3, None).unwrap();
        assert_eq!(absent_loaded.extra.counter, 0, "{name}: absent boost_time");
        assert_eq!(
            absent_loaded.extra.counter2, 0,
            "{name}: absent boost_time_total"
        );
        let absent_saved = mob_to_nbt(
            &absent_loaded,
            &absent_base,
            absent_synced.read(),
            None,
            None,
            |_| None,
            &Default::default(),
        );
        assert_eq!(
            absent_saved.get("item_based_steering"),
            Some(&steering_tag(false, 0, 0)),
            "{name}: absent saved"
        );

        // `boosting: false` ignores any saved `boost_time_total`.
        let mut disabled = absent;
        put(
            &mut disabled,
            "item_based_steering",
            steering_tag(false, 50, 300),
        );
        let (_disabled_base, disabled_loaded, _disabled_synced) =
            mob_from_nbt(&disabled, &types, 4, None).unwrap();
        assert_eq!(disabled_loaded.extra.counter, 50, "{name}: disabled time");
        assert_eq!(
            disabled_loaded.extra.counter2, 0,
            "{name}: disabled total cleared"
        );
    }
}
