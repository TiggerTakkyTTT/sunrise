//! `FallingBlockEntity.tick` as one scheduled turn: its move, its landing or drop, and the parts' notice of a tick it ends in the air.
use crate::game::{ServerGame, server_side::ServerTurn};
use sunrise_core::{
    geometry::{Aabb, Vec3},
    position::BlockPos,
};
use sunrise_gameplay_common::game::{FallStep, FallingBlock};
use sunrise_sim::store::{family::Family, key::EntityKey};
use sunrise_world::registry::BlockStateId;

/// Whether the falling block `key` still has its store row and its body.
fn falling_live(lp: &ServerTurn, key: EntityKey) -> bool {
    lp.common
        .lv
        .store
        .base(key)
        .is_some_and(|base| !base.is_removed())
        && lp.common.lv.bodies.falling.contains(key)
}

impl ServerGame<'_> {
    /// `FallingBlockEntity.tick` after `baseTick` for the falling block `key`; an error from its collision search leaves its position and age as they were.
    pub fn tick_falling_body(
        &mut self,
        lp: &mut ServerTurn,
        key: EntityKey,
    ) -> sunrise_game_data::Result<()> {
        let Some(base) = lp
            .common
            .lv
            .store
            .base(key)
            .filter(|base| !base.is_removed())
        else {
            return Ok(());
        };
        let (id, at, velocity) = (base.id.get(), base.position(), base.velocity);
        let Some(f) = lp.common.lv.bodies.falling.get(key).cloned() else {
            return Ok(());
        };
        let area = f.bounds_at(at).expand_towards(velocity);
        let mut entities = Vec::new();
        self.passive_entity_collisions_in(
            lp,
            area.inflate(Vec3::new(1.0, 1.0, 1.0)),
            &mut entities,
        );
        let entry = self.with_entity_held_out(lp, id, |game, lp| {
            game.advance_falling(lp, key, f, velocity, &entities)
        })?;
        if let Some(entry) = entry {
            self.send_through_gateway(lp, id, entry);
            self.settle_falling_at_exit(lp, key);
        }
        Ok(())
    }

    /// `FallingBlockEntity.tick` after `handlePortal`: the block `key` lands where its gateway put it, or here when that let it stay; one whose exit still loads waits.
    pub(in crate::game) fn settle_falling_at_exit(&mut self, lp: &mut ServerTurn, key: EntityKey) {
        let store = &lp.common.lv.store;
        let Some(base) = store.base(key).filter(|base| !base.is_removed()) else {
            return;
        };
        let (id, at, mut velocity) = (base.id.get(), base.position(), base.velocity);
        let Some(mut f) = lp.common.lv.bodies.falling.get(key).cloned() else {
            return;
        };
        if self.awaits_gateway_exit(lp, id) {
            return;
        }
        self.with_entity_held_out(lp, id, |game, lp| {
            let step = game.fall_landing(lp, &mut f, &mut velocity, at);
            game.conclude_falling(lp, key, step, f, velocity);
        });
    }

    /// Ticks the unbound state clone `f` of the block `key` and stores it back, so a failed move leaves the resident body as it was; returns the End gateway it went into.
    fn advance_falling(
        &mut self,
        lp: &mut ServerTurn,
        key: EntityKey,
        mut f: FallingBlock,
        mut velocity: Vec3,
        entities: &[Aabb],
    ) -> sunrise_game_data::Result<Option<BlockPos>> {
        let Some(from) = lp.common.lv.store.base(key).map(|base| base.position()) else {
            return Ok(None);
        };
        let step = self.fall_step(lp, key, &mut f, &mut velocity, entities)?;
        if !falling_live(lp, key) {
            return Ok(None);
        }
        self.put_falling_state(lp, key, &f);
        self.put_body_velocity(lp, key, velocity);
        self.tilt_dripleaves_under(lp, key, Family::Falling, from, f.ground.on_ground)?;
        if let FallStep::Gateway(entry) = step {
            self.put_falling_body(lp, key, f);
            return Ok(Some(entry));
        }
        self.conclude_falling(lp, key, step, f, velocity);
        Ok(None)
    }

    /// Stores the ticked block `f` back, or ends it where `step` landed, dropped or lost it.
    fn conclude_falling(
        &mut self,
        lp: &mut ServerTurn,
        key: EntityKey,
        step: FallStep,
        f: FallingBlock,
        velocity: Vec3,
    ) {
        let Some(id) = lp.common.lv.store.base(key).map(|base| base.id.get()) else {
            return;
        };
        if !falling_live(lp, key) {
            return;
        }
        self.put_falling_state(lp, key, &f);
        self.put_body_velocity(lp, key, velocity);
        if matches!(step, FallStep::Falling) {
            self.store_falling_back(lp, key, f);
            return;
        }
        match self.finish_falling_step(lp, key, step, f) {
            Some(kept) if falling_live(lp, key) => {
                // Entity.scale(getAirDrag()) ends the tick of a block that stays.
                let velocity = sunrise_sim::entity_rules::scale_air_drag(velocity);
                self.put_body_velocity(lp, key, velocity);
                self.store_falling_back(lp, key, kept);
            }
            _ if falling_live(lp, key) => self.discard_falling(lp, key, id),
            _ => {}
        }
    }

    /// Puts the ticked block back in its column and tells its parts it ended the tick in the air.
    fn store_falling_back(&mut self, lp: &mut ServerTurn, key: EntityKey, f: FallingBlock) {
        let state = f.state;
        self.put_falling_body(lp, key, f);
        self.notify_falling_tick(lp, key, state);
    }

    /// Puts the ticked block back in its column.
    fn put_falling_body(&mut self, lp: &mut ServerTurn, key: EntityKey, mut f: FallingBlock) {
        if let Some(slot) = lp.common.lv.bodies.falling.get_mut(key) {
            std::mem::swap(&mut f.attachment_lifetime, &mut slot.attachment_lifetime);
            *slot = f;
        }
    }

    /// Tells the parts that listen to `state` that the falling block `key` ended its tick still falling.
    fn notify_falling_tick(&mut self, lp: &mut ServerTurn, key: EntityKey, state: BlockStateId) {
        if !sunrise_gameplay_common::game::api_values::block_state::block_listens(
            mod_api::HookId::FallingTick,
            state,
        ) {
            return;
        }
        let Some(epoch) = self.common.native_lifecycle.epoch() else {
            return;
        };
        let Some((id, p)) = lp
            .common
            .lv
            .store
            .base(key)
            .map(|base| (base.id, base.position()))
        else {
            return;
        };
        let pos = BlockPos::new(p.x.floor() as i32, p.y.floor() as i32, p.z.floor() as i32);
        self.native_falling_tick(
            lp,
            state,
            pos,
            mod_api::EntityRef::new(epoch, id, mod_api::Incarnation::ENTITY),
        );
    }
}
