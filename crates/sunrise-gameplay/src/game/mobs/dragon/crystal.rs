//! An end crystal's construction and the blocks its tick reads.
use sunrise_core::position::BlockPos;
use sunrise_gameplay_common::game::GameGameExt1 as _;
use sunrise_sim::store::key::EntityKey;

impl crate::game::ServerGame<'_> {
    /// The block the crystal `key` stands in, where its tick would light its fire.
    pub(in crate::game::server_side) fn crystal_block(
        lp: &crate::game::server_side::ServerTurn,
        key: EntityKey,
    ) -> Option<BlockPos> {
        let crystal = lp.common.lv.bodies.crystals.get(key)?;
        Some(BlockPos::containing(crystal.position))
    }
    /// The fire the crystal `key` lights in a level with a dragon fight, once its portal is behind it: in the air
    /// where it came out in this level, or at `left` for one that changed level. One that waits for its exit to load
    /// is on its way and lights none.
    pub(in crate::game::server_side) fn light_crystal(
        &mut self,
        lp: &mut crate::game::server_side::ServerTurn,
        key: EntityKey,
        left: BlockPos,
    ) {
        if !self.dimension_type(lp).has_ender_dragon_fight {
            return;
        }
        let id = lp.common.lv.bodies.crystals.get(key).map(|c| c.id);
        let mut waiting = lp.lv.portal_states.gateway_arrivals.iter();
        if waiting.any(|arrival| Some(arrival.traveller) == id) {
            return;
        }
        let at = Self::crystal_block(lp, key).unwrap_or(left);
        let world = &lp.common.lv.world;
        if self
            .common
            .res
            .facts()
            .is_air(world.block(at.x, at.y, at.z))
            && world.loaded(at.x, at.z)
        {
            // Soul fire on its base blocks, and fire shaped by what burns around it elsewhere.
            let fire = self.with_level(lp, |b, level, ticks| b.fire_state_for(level, ticks, at));
            let _ = self.level_set(lp, [at.x, at.y, at.z], fire);
        }
    }
    /// `EndCrystal.tick`'s `applyEffectsFromBlocks` for the crystal `key`, which never moves: a cobweb or powder snow in its box (2 x 2 x 2, deflated by `1.0E-5F`) calls `makeStuckInBlock`, which resets its fall distance. Powder snow's inside shape for a fall over 2.5 is only 0.9 tall (`FALLING_COLLISION_SHAPE`). A bubble column's reset and `stepOn` for a grounded crystal are not ported.
    pub(in crate::game::server_side) fn crystal_block_effects(
        &mut self,
        lp: &mut crate::game::server_side::ServerTurn,
        key: EntityKey,
    ) {
        let Some((p, fall)) = lp
            .common
            .lv
            .bodies
            .crystals
            .get(key)
            .map(|c| (c.position, c.fall.1))
        else {
            return;
        };
        let e = f64::from(1.0e-5_f32);
        let lo = [p.x - 1.0 + e, p.y + e, p.z - 1.0 + e].map(|v| v.floor() as i32);
        let hi = [p.x + 1.0 - e, p.y + 2.0 - e, p.z + 1.0 - e].map(|v| v.floor() as i32);
        let facts = self.common.res.facts();
        let stuck = (lo[0]..=hi[0]).any(|x| {
            (lo[1]..=hi[1]).any(|y| {
                (lo[2]..=hi[2]).any(
                    |z| match &*facts.get(lp.common.lv.world.block(x, y, z)).name {
                        "minecraft:cobweb" => true,
                        "minecraft:powder_snow" => fall <= 2.5 || p.y + e < f64::from(y) + 0.9,
                        _ => false,
                    },
                )
            })
        });
        if stuck && let Some(c) = lp.common.lv.bodies.crystals.get_mut(key) {
            c.fall.1 = 0.0;
        }
    }
}
