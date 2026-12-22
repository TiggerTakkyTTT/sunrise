use super::*;
use crate::store::base::{BaseFlags, EntityBase};
use crate::store::entity_store::SyncBits;

impl Mob {
    /// Short `LivingEntity.knockback` entry, delegating to the full entry with
    /// `comes_from_effect = false`. Both entries are independent native internals points.
    /// API access refuses the `Mob` receiver and the unmirrored `DamageLevel`/`Damage`
    /// context.
    /// When the push reaches the living implementation, the hook runs once before resistance,
    /// motion changes and random draws.
    #[sunrise_mod_api_macros::replaceable]
    pub fn knockback(
        &mut self,
        base: &mut EntityBase,
        synced: &mut MobSyncedWork,
        level: &mut DamageLevel<'_>,
        power: f64,
        xd: f64,
        zd: f64,
        source: &Damage,
        damage: f32,
    ) -> bool {
        self.knockback_full(base, synced, level, power, xd, zd, source, damage, false)
    }
    /// `getAttributeValue(KNOCKBACK_RESISTANCE)` at the time of the push: the mob's attribute as
    /// it stands now, with the modifiers its gear granted at the last equipment check
    /// (`LivingEntity.collectEquipmentChanges`, once a tick).
    pub fn knockback_resistance(&self) -> f64 {
        match self.extra.gear_knockback.as_deref() {
            Some(gear) => finalize::value_with(
                self,
                finalize::Attr::KnockbackResistance,
                gear.modifiers.iter().copied(),
            ),
            None => self.attrs.knockback_resistance,
        }
    }
    /// Full knockback entry, including whether this is an extra effect push.
    /// The short entry delegates here once; direct full calls bypass the short entry.
    /// `SulfurCube.knockback` handles a block-carrying cube pushed by a causing entity without
    /// calling the living implementation. An effect push changes only the launch multiplier.
    /// API access has the same receiver/context refusal as the short entry.
    #[sunrise_mod_api_macros::replaceable]
    pub fn knockback_full(
        &mut self,
        base: &mut EntityBase,
        synced: &mut MobSyncedWork,
        level: &mut DamageLevel<'_>,
        power: f64,
        xd: f64,
        zd: f64,
        source: &Damage,
        damage: f32,
        comes_from_effect: bool,
    ) -> bool {
        if self.species() == Species::SulfurCube
            && sulfur_cube::has_body(self)
            && source.attacker.is_some()
        {
            sulfur_cube::knockback(
                self,
                base,
                synced,
                (xd, zd),
                source.from,
                damage,
                comes_from_effect.then_some(power),
            );
            return true;
        }
        if creaking::is_creaking(self) && !creaking::can_move(self) {
            return false;
        }
        // The native hook runs first, on the raw strength, then the resistance scales what it left.
        let mut knock = crate::health::Knock {
            strength: power,
            x: xd,
            z: zd,
        };
        let pushed = crate::health::Hurting::Mob(self, base, synced.read(), source);
        if level.knockback_canceled(pushed, &mut knock) {
            return false;
        }
        let resistance = self.knockback_resistance();
        if !knock.apply(
            &mut base.velocity,
            resistance,
            base.flags.contains(BaseFlags::ON_GROUND),
            &mut self.random,
        ) {
            return false;
        }
        synced.request_sync(SyncBits::NEEDS);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// #8216: direct knockback applies the same horizontal and vertical launch
    /// velocity (and `SyncBits::NEEDS`) to a ridden saddled mount as to a
    /// riderless one.
    #[test]
    fn ridden_mount_retains_knockback_horizontal_and_vertical_motion() {
        let mut kind = (*crate::mobs::sensor_scan_tests::kind()).clone();
        kind.species = Species::Horse;
        kind.id = "minecraft:horse".into();
        let kind = std::sync::Arc::new(kind);

        let mut riderless = Mob::new(kind.clone(), 0.0);
        let mut riderless_base = crate::mobs::living::test_base(&riderless, 1, Vec3::ZERO);
        riderless_base.flags.insert(BaseFlags::ON_GROUND);
        let mut riderless_synced = MobSyncedWork::for_mob(&riderless, None);

        let mut ridden = Mob::new(kind, 0.0);
        ridden.set_saddle(Some(crate::items::ItemStack::new("minecraft:saddle", 1)));
        ridden.rider = Some(super::equine::Rider {
            forward: 1.0,
            ..Default::default()
        });
        let mut ridden_base = crate::mobs::living::test_base(&ridden, 2, Vec3::ZERO);
        ridden_base.flags.insert(BaseFlags::ON_GROUND);
        let mut ridden_synced = MobSyncedWork::for_mob(&ridden, None);

        let mut test_level = crate::health::TestLevel::new(0);
        let mut level = test_level.level();
        let hit = Damage::of(DamageKind::MobAttack);

        assert!(riderless.knockback(
            &mut riderless_base,
            &mut riderless_synced,
            &mut level,
            0.4,
            1.0,
            0.0,
            &hit,
            4.0,
        ));
        assert!(ridden.knockback(
            &mut ridden_base,
            &mut ridden_synced,
            &mut level,
            0.4,
            1.0,
            0.0,
            &hit,
            4.0,
        ));

        assert_eq!(ridden_base.velocity, riderless_base.velocity);
        assert!(
            (ridden_base.velocity.y - 0.4).abs() < 1e-12,
            "grounded ridden mount must receive 0.4 upward knockback: {:?}",
            ridden_base.velocity
        );
        assert!(ridden_synced.sync_requests().contains(SyncBits::NEEDS));
    }
}
