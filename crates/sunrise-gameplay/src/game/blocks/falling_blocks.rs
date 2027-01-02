//! Falling block entities (`FallingBlockEntity.tick`): the move (`fall_step`), its landing's end (`finish_falling_step`) and the drop (`drop_falling_block`).
use super::nether_portal::FallingExit;
use super::*;
use crate::game::deflect::with_flag;
use sunrise_core::position::BlockPos;
use sunrise_gameplay_common::game::collider_rays::ColliderRays;
use sunrise_sim::store::{
    base::{BaseFlags, EntityBase, RemovalReason, SHARED_FLAG_ON_FIRE},
    classes_generated::{EntityC, FallingBlockEntityC},
    cold::ColdBase,
    entity_store::{FamilyBody, SyncBits},
    family::Family,
    key::EntityKey,
    occupant::ServerOccupant,
};
use sunrise_world::world_ray::{RayBlockMode, RayFluidMode};

/// `FallingBlockEntity.teleport`'s `fromOrToEnd`: the source and destination differ and one is the End.
fn crosses_end(source: Dim, destination: Dim) -> bool {
    source != destination && (source == Dim::End || destination == Dim::End)
}

/// A falling block in the middle of its tick, as the shared walk's `applyAndClear` sees it ([`mod_api::InsideEffects::apply_and_clear`]): its ticked body `f`, its motion and where it is now.
struct FallingInsideAccess<'a, 'g> {
    game: &'a mut crate::game::ServerGame<'g>,
    lp: &'a mut crate::game::server_side::ServerTurn,
    key: EntityKey,
    id: u32,
    f: &'a mut FallingBlock,
    velocity: &'a mut Vec3,
    pos: Vec3,
}

impl FallingInsideAccess<'_, '_> {
    /// `FallingBlockEntity.hurtServer`: marks it hurt (`markHurt`) unless `isInvulnerableToBase` refuses (a creative player behind the hurt gets past its `Invulnerable`), and answers false.
    fn mark_hurt(
        &mut self,
        damage_type: &str,
        source: crate::game::entity_server::InsideHurtSource,
    ) {
        let creative = self.game.creative_source_of(&*self.lp, source.causing);
        // The store's flag, which loading, `/data` and the mods' `set_invulnerable` all write.
        let flag = self
            .lp
            .common
            .lv
            .store
            .base(self.key)
            .is_some_and(|base| base.flags.contains(BaseFlags::INVULNERABLE));
        let vanilla = self
            .game
            .refuses_damage_with((flag, 0), damage_type, creative);
        let source = self.game.inside_hurt_source(&*self.lp, damage_type, source);
        if !self.game.native_nonliving_invulnerable(
            self.lp,
            self.id,
            "minecraft:falling_block",
            source,
            vanilla,
        ) {
            self.f.request_sync(SyncBits::VELOCITY);
        }
    }
}

impl mod_api::InsideEntityAccess for FallingInsideAccess<'_, '_> {
    fn id(&self) -> u32 {
        self.id
    }
    fn kind(&self) -> &str {
        "minecraft:falling_block"
    }
    /// False once a hook in one of its writes killed it or took it out of the level ([`crate::game::entity_server::inside_live`]).
    fn is_alive(&self) -> bool {
        crate::game::entity_server::inside_live(self.lp, self.key)
    }
    fn position(&self) -> [f64; 3] {
        self.pos.components()
    }
    fn bounding_box(&self) -> [[f64; 3]; 2] {
        let bounds = self.f.bounds_at(self.pos);
        [
            bounds.min_position().components(),
            bounds.max_position().components(),
        ]
    }
    fn delta_movement(&self) -> [f64; 3] {
        self.velocity.components()
    }
    fn fire_ticks(&self) -> i32 {
        self.f.fire_ticks
    }
    fn is_on_fire(&self) -> bool {
        self.f.fire_ticks > 0
    }
    fn fall_distance(&self) -> f64 {
        self.f.fall_distance
    }
    fn block_state(&self, pos: [i32; 3]) -> Option<mod_api::BlockState> {
        self.game.inside_view_block_state(self.lp, pos)
    }
    fn push(&mut self, [x, y, z]: [f64; 3]) -> bool {
        if ![x, y, z].iter().all(|v| v.is_finite()) {
            return false;
        }
        *self.velocity = self.velocity.add_vector(Vec3::new(x, y, z));
        true
    }
    fn set_delta_movement(&mut self, [x, y, z]: [f64; 3]) -> bool {
        if ![x, y, z].iter().all(|v| v.is_finite()) {
            return false;
        }
        *self.velocity = Vec3::new(x, y, z);
        true
    }
    fn make_stuck_in_block(&mut self, [x, y, z]: [f64; 3]) -> bool {
        if ![x, y, z].iter().all(|v| v.is_finite()) {
            return false;
        }
        self.f.stuck = Vec3::new(x, y, z);
        self.f.fall_distance = 0.0;
        true
    }
    fn reset_fall_distance(&mut self) {
        self.f.fall_distance = 0.0;
    }
    fn set_remaining_fire_ticks(&mut self, ticks: i32) {
        self.f.fire_ticks = ticks;
    }
    fn add_effect(&mut self, _: mod_api::EffectKey, _: i32, _: u8) -> bool {
        false
    }
    /// `FallingBlockEntity.hurtServer`: a hurt the checks let through marks it hurt, and the answer is always false.
    fn hurt_with_source(
        &mut self,
        damage_type: &str,
        amount: f32,
        direct: Option<mod_api::EntityRef>,
        causing: Option<mod_api::EntityRef>,
    ) -> bool {
        if !self.is_alive() {
            return false;
        }
        let id = self.id;
        if let Some(source) = self.game.inside_view_hurt_source(
            self.lp,
            (id, super::commands::Target::Falling(id), self.position()),
            (damage_type, amount),
            direct,
            causing,
        ) {
            self.mark_hurt(damage_type, source);
        }
        false
    }
    /// Its `lavaHurt`: `hurtServer` answers false, so no burn sound.
    fn lava_hurt(&mut self) -> bool {
        if self.is_alive() {
            self.mark_hurt("minecraft:lava", Default::default());
        }
        false
    }
    fn set_block(&mut self, pos: [i32; 3], state: mod_api::BlockState) -> bool {
        self.game.inside_view_set_block(self.lp, pos, state)
    }
    fn destroy_block(&mut self, pos: [i32; 3], drop: bool) -> bool {
        self.game.inside_view_destroy_block(self.lp, pos, drop)
    }
    /// Sunrise keeps no `ticksFrozen` for a falling block, so powder snow's frost has nothing to count.
    fn apply_effect(&mut self, effect: mod_api::InsideEffect) {
        crate::game::entity_server::apply_fire_effect(effect, &mut self.f.fire_ticks, None);
    }
    fn apply_builtin(&mut self, action: mod_api::__private::BuiltinInsideAction) {
        use mod_api::__private::BuiltinInsideAction as Action;
        match action {
            // `BaseFireBlock.entityInside`'s hurt: `hurtServer` marks it hurt.
            Action::FireHurt(_) => self.mark_hurt("minecraft:in_fire", Default::default()),
            Action::LavaHurt => {
                self.lava_hurt();
            }
            // `PowderSnowBlock.entityInside`'s `runBefore(EXTINGUISH)`.
            Action::PowderSnowMelt([x, y, z]) => {
                if self.f.fire_ticks > 0 && self.is_alive() {
                    self.game
                        .inside_melt_powder_snow(self.lp, self.id, [x, y, z]);
                }
            }
            // `LayeredCauldronBlock.entityInside`'s `runBefore(EXTINGUISH)`: a falling block's `mayInteract` is always true.
            Action::LayeredCauldronExtinguish {
                pos: [x, y, z],
                state,
            } => {
                if self.f.fire_ticks > 0 {
                    self.game.cauldron_extinguish_at(
                        self.lp,
                        sunrise_core::position::BlockPos::new(x, y, z),
                        sunrise_world::registry::BlockStateId(state),
                    );
                }
            }
        }
    }
}

impl crate::game::ServerGame<'_> {
    /// The end of a piston's `Entity.move(MoverType.PISTON, …)` for falling block `key` after a step of `moved`: `checkFallDamage`.
    pub(in crate::game) fn finish_falling_piston_move(
        &mut self,
        lp: &mut crate::game::server_side::ServerTurn,
        key: EntityKey,
        moved: Vec3,
    ) {
        let Some(mut f) = lp.common.lv.bodies.falling.get(key).cloned() else {
            return;
        };
        let Some(at) = lp.common.lv.store.base(key).map(|base| base.position()) else {
            return;
        };
        if moved.y < 0.0 {
            f.fall_distance -= f64::from(moved.y as f32);
        }
        if f.ground.on_ground {
            self.falling_block_impact(lp, key, &mut f);
            if f.fall_distance > 0.0 {
                self.post_landing_event(lp, at, f.bounds_at(at), false);
            }
            f.fall_distance = 0.0;
        }
        self.put_falling_state(lp, key, &f);
        if let Some(slot) = lp.common.lv.bodies.falling.get_mut(key) {
            *slot = f;
        }
    }

    /// Admits a falling block the server built into the level's store, with its body in the falling column.
    pub fn admit_new_falling(
        &mut self,
        lp: &mut crate::game::server_side::ServerTurn,
        base: EntityBase,
        cold: ColdBase,
        body: FallingBlock,
    ) -> EntityKey {
        let bounds = body.bounds_at(base.position());
        let kind = base.kind;
        let (start_pos, no_gravity) = (
            [body.start_pos.x, body.start_pos.y, body.start_pos.z],
            body.no_gravity,
        );
        let key = crate::game::server_side::entity_io::admit_loaded_body(
            self,
            lp,
            base,
            cold,
            bounds,
            FamilyBody::for_kind(kind),
            &[],
            true,
            move |bodies, key| {
                bodies.falling.insert(key, body);
            },
        )
        .expect("a new falling block's id and UUID are free in its pinned level");
        self.put_falling_synced(lp, key, start_pos, no_gravity);
        key
    }

    /// Files `FallingBlockEntity.DATA_START_POS` and `Entity.DATA_NO_GRAVITY` into the store row of falling block `key`.
    pub(in crate::game) fn put_falling_synced(
        &mut self,
        lp: &mut crate::game::server_side::ServerTurn,
        key: EntityKey,
        start_pos: [i32; 3],
        no_gravity: bool,
    ) {
        let mut edit = self.edit_server(lp);
        let on_fire = edit
            .base(key)
            .is_some_and(|b| b.fire_ticks > 0 || b.flags.contains(BaseFlags::HAS_VISUAL_FIRE));
        let Some(mut synced) = edit.synced(ServerOccupant::Entity(key)) else {
            return;
        };
        if let Some(mut view) = synced.view::<FallingBlockEntityC>() {
            view.set(FallingBlockEntityC::DATA_START_POS, start_pos);
        }
        if let Some(mut view) = synced.view::<EntityC>() {
            let shared = view.get(EntityC::DATA_SHARED_FLAGS_ID);
            view.set(
                EntityC::DATA_SHARED_FLAGS_ID,
                with_flag(shared, SHARED_FLAG_ON_FIRE as i8, on_fire),
            );
            view.set(EntityC::DATA_NO_GRAVITY, no_gravity);
        }
    }

    /// Files the base state a falling block's body owns (fall distance, fire, ground) into its store row.
    pub(in crate::game) fn put_falling_state(
        &mut self,
        lp: &mut crate::game::server_side::ServerTurn,
        key: EntityKey,
        f: &FallingBlock,
    ) {
        let mut edit = self.edit_server(lp);
        let on_fire = f.fire_ticks > 0
            || edit
                .base(key)
                .is_some_and(|b| b.flags.contains(BaseFlags::HAS_VISUAL_FIRE));
        if let Some((mut actor, _)) = edit.turn_view(key) {
            actor.set_fall_distance(f.fall_distance);
            actor.set_fire_ticks(f.fire_ticks);
            actor.set_on_ground(f.ground.on_ground);
        }
        if let Some(mut synced) = edit.synced(ServerOccupant::Entity(key))
            && let Some(mut view) = synced.view::<EntityC>()
        {
            let shared = view.get(EntityC::DATA_SHARED_FLAGS_ID);
            let next = with_flag(shared, SHARED_FLAG_ON_FIRE as i8, on_fire);
            if next != shared {
                view.set(EntityC::DATA_SHARED_FLAGS_ID, next);
            }
        }
    }

    /// `Entity.discard` of the falling block `key`: its departure, its store row and its body.
    pub(in crate::game) fn discard_falling(
        &mut self,
        lp: &mut crate::game::server_side::ServerTurn,
        key: EntityKey,
        _id: u32,
    ) {
        crate::game::record_departure!(
            lp.common.lv.dim(),
            _id,
            "minecraft:falling_block",
            Some("discarded")
        );
        self.set_removed(lp, key, RemovalReason::Discarded);
        lp.common.lv.bodies.remove(Family::Falling, key);
    }

    /// The landing work of a falling block's tick: nothing for one gone, its item for one that dropped, or the landing decision for one on the ground (returning the block when it stays).
    pub(in crate::game) fn finish_falling_step(
        &mut self,
        lp: &mut crate::game::server_side::ServerTurn,
        key: EntityKey,
        step: FallStep,
        owner: FallingBlock,
    ) -> Option<FallingBlock> {
        match step {
            FallStep::Gone => None,
            FallStep::Dropped(at) => {
                self.drop_falling_block(lp, owner.state, at);
                None
            }
            FallStep::Landed {
                pos,
                stuck_in_water,
            } => {
                let _span = sunrise_level::spans::guard("falling_landing");
                self.finish_falling_block(lp, key, owner, pos, stuck_in_water)
            }
            FallStep::Falling | FallStep::Gateway(_) => unreachable!(),
        }
    }

    /// One `FallingBlockEntity.tick` move of `f`, the block `key`, which files its position at once and leaves its new motion in `velocity`.
    pub(in crate::game) fn fall_step(
        &mut self,
        lp: &mut crate::game::server_side::ServerTurn,
        key: EntityKey,
        f: &mut FallingBlock,
        velocity: &mut Vec3,
        entities: &[Aabb],
    ) -> Result<FallStep> {
        let Some(base) = lp.common.lv.store.base(key) else {
            return Ok(FallStep::Gone);
        };
        let (id, from, root) = (
            base.id.get(),
            base.position(),
            crate::game::server_side::actors::ActorRef::Entity(base.id),
        );
        if self.common.res.facts().is_air(f.state) {
            return Ok(FallStep::Gone);
        }
        if self.awaits_end_crossing(lp, root) || self.awaits_gateway_exit(lp, id) {
            return Ok(FallStep::Falling);
        }
        f.previous = from;
        f.age = f.age.wrapping_add(1);
        velocity.y -= sunrise_sim::entity_rules::EntityRules::get_gravity(f);
        let wanted = *velocity;
        // The falling block's Entity.move goes through the move gate (#2414), armed before the stuck multiplier.
        let mut gate = sunrise_sim::move_gate::armed(
            &self.common.loop_context,
            id,
            "minecraft:falling_block",
            MoverType::SelfMovement,
            wanted,
        );
        let mut wanted = gate.delta();
        // Entity.move: a cobweb it was in scales this move, which then starts from rest.
        if f.stuck.length_squared() > 1.0e-7 {
            wanted = wanted.multiply(f.stuck);
            f.stuck = Vec3::ZERO;
            *velocity = Vec3::ZERO;
        }
        let scene = collisions::SceneCollisions {
            world: &lp.common.lv.world,
            binding: self.common.collision,
            subject: Some(collisions::PowderSnowSubject {
                fall_distance: f.fall_distance,
                falling_block: true,
                ..Default::default()
            }),
        };
        // Entity.isDescending is isShiftKeyDown, which a falling block never is.
        let context = CollisionContext::for_entity(
            CollisionEntity {
                identity: EntityIdentity(u64::from(id)),
                kind: sunrise_world::collision_context::EntityContextKind::Other,
                y: from.y,
                descending: false,
                main_hand: None,
            },
            false,
        );
        // Entity.collide: the world border's walls and the entities that `canBeCollidedWith` it stop it too.
        let mut collisions = collisions::EntityCollisions {
            blocks: scene,
            entities,
            border: Some((lp.common.lv.border.geometry(), [from.x, from.z])),
        };
        let movement = sunrise_sim::move_gate::entities_resolve_with_context(
            &mut gate,
            &mut collisions,
            f.bounds_at(from),
            wanted,
            0.0,
            false,
            context,
        )?;
        let recorded = sunrise_sim::entities::move_applies(wanted, movement);
        let next = if recorded {
            Vec3::new(
                from.x + movement.x,
                from.y + movement.y,
                from.z + movement.z,
            )
        } else {
            from
        };
        if movement.y < 0.0 {
            f.fall_distance -= f64::from(movement.y as f32);
        }
        let body = sunrise_sim::motion::BodyMotion {
            world: &lp.common.lv.world,
            collision: self.common.collision,
            facts: self.common.res.facts(),
            blocks: Some(&self.common.res.motion().blocks),
            context: &self.common.loop_context,
            side: None,
        };
        if !gate.skipped() {
            body.record_move(
                sunrise_sim::motion::BodyCollision {
                    footprint: (next, f.bounds_at(next)),
                    movement: (wanted, movement),
                    authoritative: true,
                    context,
                    subject: Some(collisions::PowderSnowSubject {
                        fall_distance: f.fall_distance,
                        falling_block: true,
                        ..Default::default()
                    }),
                },
                &mut f.ground,
            );
        }
        let effect = body.legacy_contact(next, &f.ground);
        // Its move is filed at once, also for one that lands or drops.
        self.put_body_position(lp, key, next);
        if f.ground.on_ground {
            self.falling_block_impact(lp, key, f);
            if f.fall_distance > 0.0 {
                self.post_landing_event(lp, next, f.bounds_at(next), false);
            }
            f.fall_distance = 0.0;
        }
        let entity = (id, "minecraft:falling_block");
        let response = self
            .common
            .body_motion(&lp.common, &game_side!(lp; self))
            .restitute(
                entity,
                sunrise_sim::motion::BodyMove {
                    wanted,
                    moved: movement,
                    effect,
                },
                sunrise_sim::entity_rules::EntityRules::get_gravity(f),
                0.98_f32,
                *velocity,
                f.fall_distance,
            );
        *velocity = self.finish_body_restitution(lp, entity, next, response);
        let side = game_side!(lp; self);
        let body = self.common.body_motion(&lp.common, &side);
        body.apply_block_speed(next, velocity);
        let writes = self.body_step_on(lp, entity, (next, f.bounds_at(next)), &f.ground, velocity);
        super::entity::apply_contact_writes(
            writes,
            velocity,
            Some(&mut f.fall_distance),
            Some(&mut f.stuck),
            Some(&mut f.fire_ticks),
        );
        // applyEffectsFromBlocks: a cobweb makes it stuck, a bubble column lifts or drags it; the move is recorded unless it was blocked short of a tiny one.
        let world = &lp.common.lv.world;
        let facts = self.common.res.facts();
        let (registry, collision) = (self.common.pack.assets.registry, self.common.collision);
        let mut tops = Vec::new();
        let stuck = sunrise_sim::falling_block::apply_effects_from_blocks(
            from,
            next,
            recorded.then_some(wanted),
            velocity,
            &mut f.fall_distance,
            &mut tops,
            |p| {
                use sunrise_sim::falling_block::Inside;
                let name = &*facts.get(world.block(p.x, p.y, p.z)).name;
                if name == "minecraft:cobweb" {
                    Inside::Cobweb
                } else if name == "minecraft:powder_snow" {
                    Inside::PowderSnow
                } else if let Some(column) =
                    sunrise_sim::motion::bubble_column_at(world, registry, facts, collision, p)
                {
                    Inside::BubbleColumn(column)
                } else {
                    Inside::Nothing
                }
            },
        );
        if let Some(multiplier) = stuck {
            f.stuck = multiplier;
        }
        // checkInsideBlocks through the shared walk, then applyAndClear: lava and lava cauldrons ignite it and mark it hurt, water and water or powder snow cauldrons put it out, and the mods' entity_inside parts see it.
        let previous_fire = f.fire_ticks;
        let moves = [sunrise_sim::entities::Movement {
            from,
            to: next,
            wanted: recorded.then_some(wanted),
        }];
        let mut effects = self.block_effects_walk(
            lp,
            (id, "minecraft:falling_block"),
            &moves,
            |p| f.bounds_at(p),
            f.fall_distance,
        );
        let mut access = FallingInsideAccess {
            game: self,
            lp: &mut *lp,
            key,
            id,
            f: &mut *f,
            velocity: &mut *velocity,
            pos: next,
        };
        effects.apply_and_clear(&mut access);
        let alive = mod_api::InsideEntityAccess::is_alive(&access);
        // isInRain clears the fire; then the extinguish sound, and an unlit block settles at 0.
        if f.fire_ticks > 0 && self.in_rain(lp, next, f.bounds_at(next).max_position().y) {
            f.fire_ticks = 0;
        }
        if previous_fire > 0 && f.fire_ticks <= 0 {
            // `playEntityOnFireExtinguishedSound` draws from the block's own random, never another stream, as for an orb, boat or cart.
            let pitch = lp
                .common
                .lv
                .store
                .random_mut(key)
                .map(sunrise_gameplay_common::game::powder_snow::extinguish_pitch);
            if let Some(pitch) = pitch {
                self.extinguish_sound_at([next.x, next.y, next.z], pitch);
            }
        }
        if f.fire_ticks <= 0 && f.fire_ticks <= previous_fire {
            f.fire_ticks = 0;
        }
        for pos in tops {
            self.bubble_column_particles(lp, pos);
        }
        self.entity_powder_snow_particles(lp, from, next, f.bounds_at(next), *velocity, false);
        // A hook in its block effects killed it: `canUsePortal` and the landing's `isAlive()` let nothing more happen.
        if !alive {
            return Ok(FallStep::Falling);
        }
        // FallingBlockEntity.tick handles its portal after the move's block effects; a crossing it records keeps the block falling in its level until the transfer drains.
        Ok(match self.falling_through_portal(lp, key, f) {
            None => self.fall_landing(lp, f, velocity, next),
            Some(FallingExit::Gateway(entry)) => FallStep::Gateway(entry),
            Some(FallingExit::Level(destination)) => {
                self.fall_crossing(lp, key, f, velocity, next, destination)
            }
        })
    }

    /// `FallingBlockEntity.teleport` into another level: the block ends its tick in the air; only a crossing into or out of the End keeps the source's landing tick (`forceTickAfterTeleportToDuplicate`), run on a copy so the traveller stays whole for the arrival copy.
    fn fall_crossing(
        &mut self,
        lp: &mut crate::game::server_side::ServerTurn,
        key: EntityKey,
        f: &FallingBlock,
        velocity: &Vec3,
        next: Vec3,
        destination: Dim,
    ) -> FallStep {
        if crosses_end(lp.common.lv.dim(), destination) {
            let (mut source, mut source_velocity) = (f.clone(), *velocity);
            let step = self.fall_landing(lp, &mut source, &mut source_velocity, next);
            if !matches!(step, FallStep::Falling) {
                self.finish_falling_step(lp, key, step, source);
            }
        }
        FallStep::Falling
    }

    /// Whether the falling block `root` waits to cross into or out of the End: its source landing already ran, so it holds still until the transfer drains.
    fn awaits_end_crossing(
        &self,
        lp: &crate::game::server_side::ServerTurn,
        root: crate::game::server_side::actors::ActorRef,
    ) -> bool {
        let source = lp.common.lv.dim();
        let pending = &self.server.portals.pending;
        pending
            .iter()
            .any(|p| p.root == root && crosses_end(source, p.plan.dim))
    }

    /// Whether the falling block `id` waits for a gateway's exit to load: it holds still, and lands where the exit puts it.
    pub(in crate::game) fn awaits_gateway_exit(
        &self,
        lp: &crate::game::server_side::ServerTurn,
        id: u32,
    ) -> bool {
        let waiting = &lp.lv.portal_states.gateway_arrivals;
        waiting.iter().any(|arrival| arrival.traveller == id)
    }

    /// The rest of `FallingBlockEntity.tick` after its portal: the drop out of the world, the landing decision and the air drag.
    pub(in crate::game) fn fall_landing(
        &mut self,
        lp: &mut crate::game::server_side::ServerTurn,
        f: &mut FallingBlock,
        velocity: &mut Vec3,
        next: Vec3,
    ) -> FallStep {
        let y = next.y.floor() as i32;
        let outside = y <= lp.common.lv.world.bottom_y() || y >= lp.common.lv.world.top_y();
        let water = self.concrete_in_water(lp, f, *velocity, next);
        let landed = f.ground.on_ground || water.is_some();
        if !landed && (f.age > 100 && outside || f.age > 600) {
            let entity_drops = self
                .common
                .ui
                .rules
                .bool_at(sunrise_game_data::gamerules::vanilla::ENTITY_DROPS);
            return if f.drop_item && entity_drops {
                FallStep::Dropped(next)
            } else {
                FallStep::Gone
            };
        }
        if landed {
            let at = water.unwrap_or_else(|| BlockPos::containing(next));
            let pos = [at.x, at.y, at.z];
            // On the ground or in the water, before the landing decision.
            *velocity = velocity.multiply(Vec3::new(0.7, -0.5, 0.7));
            let at = lp.common.lv.world.block(pos[0], pos[1], pos[2]);
            if &*self.common.res.facts().get(at).name != "minecraft:moving_piston" {
                return FallStep::Landed {
                    pos,
                    stuck_in_water: water.is_some(),
                };
            }
        }
        // Entity.scale(getAirDrag()): 0.98F, widened before it scales motion.
        *velocity = sunrise_sim::entity_rules::scale_air_drag(*velocity);
        FallStep::Falling
    }

    /// Where concrete powder that moved to `next` meets water: its own block, or, moving faster
    /// than a block a tick, the first one its move crossed when that holds a water source.
    fn concrete_in_water(
        &self,
        lp: &crate::game::server_side::ServerTurn,
        f: &FallingBlock,
        velocity: Vec3,
        next: Vec3,
    ) -> Option<BlockPos> {
        let behaviours = self.common.res.behaviours();
        if !behaviours.is_concrete_powder(f.state) {
            return None;
        }
        let world = &lp.common.lv.world;
        let fluids = &self.common.res.motion().fluids;
        let water = |p: BlockPos| behaviours.holds_water(world.block(p.x, p.y, p.z));
        let mut met = Some(BlockPos::containing(next)).filter(|p| water(*p));
        if velocity.length_squared() > 1.0 {
            let rays = ColliderRays {
                scene: collisions::SceneCollisions {
                    world,
                    binding: self.common.collision,
                    subject: Some(collisions::PowderSnowSubject {
                        fall_distance: f.fall_distance,
                        falling_block: true,
                        ..Default::default()
                    }),
                },
                context: CollisionContext::for_entity(
                    CollisionEntity {
                        identity: EntityIdentity(0),
                        kind: sunrise_world::collision_context::EntityContextKind::Other,
                        y: next.y,
                        descending: false,
                        main_hand: None,
                    },
                    false,
                ),
                clip_data: None,
                report_unloaded: false,
            };
            let hit = sunrise_sim::motion::clip_world_with_fluids(
                rays,
                world,
                f.previous,
                next,
                RayBlockMode::Collider,
                RayFluidMode::SourceOnly,
                4096,
                || sunrise_sim::motion::FluidClip {
                    states: fluids.states(),
                    items: self.common.res.items(),
                    shapes: &fluids.shapes,
                },
            );
            if let Ok(hit) = hit
                && !hit.miss
                && water(hit.hit.block)
            {
                met = Some(hit.hit.block);
            }
        }
        met
    }

    /// `Entity.spawnAtLocation`: an item entity where the block was.
    pub(in crate::game::server_side) fn drop_falling_block(
        &mut self,
        lp: &mut crate::game::server_side::ServerTurn,
        state: BlockStateId,
        at: Vec3,
    ) {
        let item = self.common.res.facts().get(state).item.clone();
        if &*item != "minecraft:air" {
            // new ItemEntity(level, x, y, z, stack): the motion is from the item's own random, not the level's.
            let stack = ItemStack {
                item,
                count: 1,
                damage: 0,
                extra: None,
            };
            self.spawn_item_own(lp, stack, [at.x, at.y, at.z], 10);
        }
    }
}

use sunrise_gameplay_common::game::entity_common::EntityCommonGameExt1 as _;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::server_side::{
        actors::ActorRef,
        nether_portal::{PendingPortal, Plan},
        server_travel::TravelCause,
    };

    /// `Entity.<init>`'s UUID from `seed`, and its random after the draw.
    fn made_from(seed: i64) -> ([i32; 4], u64) {
        let mut random = sunrise_core::random::LegacyRandom::new(seed);
        let uuid = sunrise_sim::save::insecure_uuid(&mut random);
        (uuid, random.state())
    }

    #[test]
    #[ignore = "daily"]
    fn a_falling_block_takes_its_seed_and_id_before_the_items_its_write_drops() {
        use crate::game::native_entity_refs::tests::{
            prepare_entity_ticking_neighborhood, with_game_at,
        };
        use sunrise_level::random_source::{record_seeds, replay_seeds, unique_seed};
        with_game_at(crate::prepared_test_root::prepared_root(&[]), |game| {
            game.with_turn(|game, lp| {
                game.load_server_loot();
                prepare_entity_ticking_neighborhood(
                    game,
                    lp,
                    sunrise_core::position::ChunkPos::new(0, 0),
                );
                let cases = [
                    ("minecraft:sand", "minecraft:torch"),
                    ("minecraft:sand", "minecraft:sea_pickle"),
                    ("minecraft:gravel", "minecraft:rail"),
                    ("minecraft:gravel", "minecraft:white_carpet"),
                ];
                for (x, (falling, dependent)) in cases.into_iter().enumerate() {
                    let registry = &game.pack.assets.registry;
                    let falling = registry.default_state(falling).unwrap();
                    let on_top = registry.default_state(dependent).unwrap();
                    let at = BlockPos::new(x as i32 * 3, 100, 1);
                    let world = &mut lp.common.lv.world;
                    world.set(at.x, at.y, at.z, falling).unwrap();
                    world.set(at.x, at.y + 1, at.z, on_top).unwrap();
                    lp.common.lv.block_ticks.schedule_block(
                        game.common.level_data.game_time,
                        at,
                        game.common.res.behaviours().block(falling),
                        0,
                        sunrise_core::ticks::TickPriority::Normal,
                    );
                    let before = game.server.next_entity;
                    let (seeds, tape) = record_seeds(|| [unique_seed(), unique_seed()]);
                    replay_seeds(tape.clone(), || {
                        game.tick_scheduled(lp).unwrap();
                        game.server_process_level_events(lp).unwrap();
                    });
                    assert!(tape.complete(), "{dependent}: two entities, two seeds");

                    let store = &lp.common.lv.store;
                    let made = |key| {
                        let base = store.base(key).unwrap();
                        let random = store.cold(key).unwrap().random.as_ref().unwrap();
                        (base.id.get(), base.uuid, random.state())
                    };
                    let blocks = &lp.common.lv.bodies.falling;
                    let (key, _) = blocks.iter().find(|(_, f)| f.start_pos == at).unwrap();
                    let (uuid, state) = made_from(seeds[0]);
                    assert_eq!(made(key), (before + 1, uuid, state), "under {dependent}");
                    let items = &lp.common.lv.bodies.items;
                    let mut dropped = items.iter().map(|(key, item)| (made(key), &item.stack));
                    let ((id, uuid, _), stack) =
                        dropped.find(|((id, ..), _)| *id > before).unwrap();
                    assert_eq!(&*stack.item, dependent);
                    assert_eq!(
                        (id, uuid),
                        (before + 2, made_from(seeds[1]).0),
                        "{dependent}"
                    );
                }
            });
        });
    }

    fn resting_sand(state: BlockStateId, at: Vec3) -> FallingBlock {
        let mut block = FallingBlock {
            size_answer: None,
            ground: Default::default(),
            fire_ticks: 0,
            sync_delta: SyncBits::EMPTY,
            attachment_lifetime: Default::default(),
            rotation: [0.0; 2],
            state,
            blocks_building: true,
            start_pos: BlockPos::new(0, 65, 0),
            previous: at,
            age: 0,
            no_gravity: false,
            portal: Default::default(),
            drop_item: false,
            fall_distance: 0.0,
            stuck: Vec3::ZERO,
            damage: Default::default(),
            saved: None,
        };
        block.ground.on_ground = true;
        block
    }

    /// A sand block at rest on the ground crossing towards `destination`: whether its source landing placed the block, and whether the traveller stayed live and whole.
    fn crossing_lands(destination: Dim) -> (bool, bool) {
        let mut outcome = (false, false);
        crate::game::native_entity_refs::tests::with_game(|game| {
            game.with_turn(|game, lp| {
                lp.common.lv.world.chunks.insert(
                    (0, 0),
                    std::sync::Arc::new(sunrise_level::chunk::Chunk::empty(0, 0)),
                );
                let sand = game
                    .pack
                    .assets
                    .registry
                    .default_state("minecraft:sand")
                    .unwrap();
                let at = Vec3::new(0.5, 65.0, 0.5);
                let base = EntityBase::new(
                    mod_api::EntityId::new(71).unwrap(),
                    mod_api::__private::entity_types::FALLING_BLOCK,
                    [0, 0, 0, 71],
                    at,
                    sunrise_sim::store::base::DEFAULT_MAX_AIR,
                );
                let body = resting_sand(sand, at);
                let key = game.admit_new_falling(lp, base, ColdBase::new(), body.clone());
                let velocity = Vec3::new(0.0, -0.5, 0.0);
                let step = game.fall_crossing(lp, key, &body, &velocity, at, destination);
                let placed = lp.common.lv.world.block(0, 65, 0) == sand;
                let live = lp
                    .common
                    .lv
                    .store
                    .base(key)
                    .is_some_and(|base| !base.is_removed())
                    && lp.common.lv.bodies.falling.contains(key);
                outcome = (placed, live && matches!(step, FallStep::Falling));
            });
        });
        outcome
    }

    #[test]
    #[ignore = "daily"]
    fn a_block_crossing_into_the_end_lands_in_its_source_and_stays_for_its_copy() {
        assert_eq!(crossing_lands(Dim::End), (true, true));
    }

    #[test]
    #[ignore = "daily"]
    fn a_block_crossing_through_a_nether_portal_does_not_land_in_its_source() {
        assert_eq!(crossing_lands(Dim::Nether), (false, true));
    }

    /// Concrete powder off the ground lands in its own block's water, flowing or not, or at the
    /// first source a move of over a block crossed; sand and dry powder keep falling.
    #[test]
    #[ignore = "daily"]
    fn concrete_powder_lands_where_it_meets_water() {
        crate::game::native_entity_refs::tests::with_game(|game| {
            game.with_turn(|game, lp| {
                lp.common.lv.world.chunks.insert(
                    (0, 0),
                    std::sync::Arc::new(sunrise_level::chunk::Chunk::empty(0, 0)),
                );
                let registry = game.pack.assets.registry;
                let named = |name: &str| registry.default_state(name).unwrap();
                let (powder, sand) = (
                    named("minecraft:white_concrete_powder"),
                    named("minecraft:sand"),
                );
                let water = named("minecraft:water");
                let flowing = BlockStateId(water.0 + 2);
                let at = |y: f64| Vec3::new(0.5, y, 0.5);
                // The block, the water at y 64, the move's start, its end and its speed, and the landing.
                for (state, pool, from, to, speed, lands) in [
                    (powder, Some(water), 65.2, 64.7, -0.5, true),
                    (powder, Some(flowing), 65.2, 64.7, -0.5, true),
                    (powder, Some(water), 65.9, 63.7, -2.2, true),
                    (powder, Some(flowing), 65.9, 63.7, -2.2, false),
                    (powder, Some(water), 65.9, 65.2, -0.7, false),
                    (powder, None, 65.2, 64.7, -0.5, false),
                    (sand, Some(water), 65.2, 64.7, -0.5, false),
                ] {
                    let fill = pool.unwrap_or(named("minecraft:air"));
                    lp.common.lv.world.set(0, 64, 0, fill).unwrap();
                    let mut body = resting_sand(state, at(from));
                    body.ground.on_ground = false;
                    let mut velocity = Vec3::new(0.0, speed, 0.0);
                    let step = game.fall_landing(lp, &mut body, &mut velocity, at(to));
                    let landed = matches!(
                        step,
                        FallStep::Landed {
                            pos: [0, 64, 0],
                            stuck_in_water: true
                        }
                    );
                    assert_eq!(landed, lands, "{state:?} over {pool:?} from {from} to {to}");
                }
            });
        });
    }

    #[test]
    #[ignore = "daily"]
    fn only_a_block_waiting_on_an_end_crossing_holds_still() {
        crate::game::native_entity_refs::tests::with_game(|game| {
            game.with_turn(|game, lp| {
                let root = ActorRef::Entity(mod_api::EntityId::new(71).unwrap());
                let plan_to = |dim, end| Plan {
                    dim,
                    approximate: BlockPos::new(0, 64, 0),
                    entry_x_axis: true,
                    offset: Vec3::ZERO,
                    width: 0.98,
                    height: 0.98,
                    end,
                    from_end: false,
                };
                assert!(!game.awaits_end_crossing(lp, root));
                let nether = plan_to(Dim::Nether, false);
                let cause = TravelCause::of_plan(&nether);
                game.server.portals.pending.push(PendingPortal {
                    root,
                    plan: nether,
                    cause,
                });
                assert!(!game.awaits_end_crossing(lp, root));
                let end = plan_to(Dim::End, true);
                let cause = TravelCause::of_plan(&end);
                game.server.portals.pending.clear();
                game.server.portals.pending.push(PendingPortal {
                    root,
                    plan: end,
                    cause,
                });
                assert!(game.awaits_end_crossing(lp, root));
            });
        });
    }
}
