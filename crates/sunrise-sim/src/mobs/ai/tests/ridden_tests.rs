use super::*;
use crate::mobs::world::with_prepared_test_world;

/// #2920: a saddled horse ridden forward, ticked on the server; with `client` its rider's client moves it (`travelRidden` without `canSimulateMovement`): it only turns to the rider's look and stops.
fn ridden(client: bool) -> (Mob, EntityBase, MobSyncedWork) {
    let mut out = None;
    with_prepared_test_world(&[], |w, types| {
        let kind = std::sync::Arc::new(types.types["minecraft:horse"].clone());
        let mut m = Mob::new(kind, 0.0);
        let mut base = crate::mobs::living::test_base(&m, 1, Vec3::new(0.5, 64.0, 0.5));
        let mut synced = MobSyncedWork::for_mob(&m, None);
        m.set_saddle(Some(crate::items::ItemStack::new("minecraft:saddle", 1)));
        m.persistent = true;
        m.rider = Some(super::super::equine::Rider {
            forward: 1.0,
            yaw: 90.0,
            client,
            ..Default::default()
        });
        let (mut test_level, mut events) = (crate::health::TestLevel::new(0), Vec::new());
        let level = &mut test_level.level();
        for _ in 0..5 {
            let old_pos = m.server_old().pos;
            tick(
                &mut MobTurn {
                    mob: &mut m,
                    base: &mut base,
                    synced: &mut synced,
                },
                old_pos,
                w,
                level,
                &mut events,
            );
        }
        out = Some((m, base, synced));
    });
    out.unwrap()
}

#[test]
#[ignore = "daily"]
fn the_server_leaves_a_horse_to_its_riders_client() {
    let (_, moved_base, _) = ridden(false);
    // The host's own ride: the horse walks west and falls through the air.
    assert!(moved_base.position().x < 0.4, "{:?}", moved_base.position());
    assert!(
        moved_base.position().y < 64.0,
        "{:?}",
        moved_base.position()
    );
    let (_held, held_base, _) = ridden(true);
    assert_eq!(held_base.position(), Vec3::new(0.5, 64.0, 0.5));
    assert_eq!(held_base.velocity, Vec3::ZERO);
    assert_eq!(held_base.yaw, 90.0, "tickRidden still turns it");
}

#[test]
#[ignore = "daily"]
fn ridden_horse_retains_knockback_and_wind_launch_motion_when_ticked() {
    with_prepared_test_world(&[], |w, types| {
        let kind = std::sync::Arc::new(types.types["minecraft:horse"].clone());
        let mut m = Mob::new(kind, 0.0);
        let mut base = crate::mobs::living::test_base(&m, 1, Vec3::new(0.5, 64.0, 0.5));
        base.flags.insert(crate::store::base::BaseFlags::ON_GROUND);
        let mut synced = MobSyncedWork::for_mob(&m, None);
        m.set_saddle(Some(crate::items::ItemStack::new("minecraft:saddle", 1)));
        m.persistent = true;
        m.rider = Some(super::super::equine::Rider {
            forward: 0.0,
            yaw: 0.0,
            client: false,
            ..Default::default()
        });
        let (mut test_level, mut events) = (crate::health::TestLevel::new(0), Vec::new());
        let level = &mut test_level.level();
        let hit = crate::mobs::Damage::of(crate::mobs::DamageKind::MobAttack);
        assert!(m.knockback(&mut base, &mut synced, level, 0.4, 1.0, 0.0, &hit, 4.0));
        // Add an upward wind-charge impulse as well.
        base.velocity = Vec3::new(base.velocity.x, base.velocity.y + 0.6, base.velocity.z);
        let old_pos = m.server_old().pos;
        tick(
            &mut MobTurn {
                mob: &mut m,
                base: &mut base,
                synced: &mut synced,
            },
            old_pos,
            w,
            level,
            &mut events,
        );
        assert!(
            base.position().y > 64.5,
            "ridden horse must launch upward on knockback + wind impulse: {:?}",
            base.position()
        );
        assert!(
            base.position().x < 0.2,
            "ridden horse must move horizontally from knockback: {:?}",
            base.position()
        );
    });
}
