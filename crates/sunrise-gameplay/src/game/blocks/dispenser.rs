//! Dispenser behaviours: `DispenserBlock.getDispenseMethod(..).dispense` with
//! every `DispenseItemBehavior` registration of vanilla that Sunrise has the
//! entities for. A behaviour returns what is left in the slot and the level
//! event it plays (`DefaultDispenseItemBehavior.dispense` then plays that
//! event and the smoke animation, event 2000).
#[allow(unused_imports)]
use super::{Dim, item_abilities::ability};
use crate::game::loot_facts::{level_id_for_loan, loot_operands};
use crate::game::server_side::acting_state::mob_key_of;
use crate::game::server_side::creatures_server::borrowed_tick::{lend_mob_synced, mob_synced_ref};
#[allow(unused_imports)]
use crate::game::server_side::lan_entities::advance_entity_id_counter;
use crate::game::server_side::level_loan::LevelLoanScope;
#[allow(unused_imports)]
use mod_api::{EntityId, LevelRef, LevelWriteError, SoundSource};
#[allow(unused_imports)]
use std::ops::ControlFlow;
use sunrise_core::identifier::Identifier;
#[allow(unused_imports)]
use sunrise_core::{
    geometry::{Aabb, Direction, Vec3},
    position::BlockPos,
    random::RandomSource,
};
#[allow(unused_imports)]
pub(in crate::game) use sunrise_gameplay::dispense_rules::{
    CLICK, Dispensed, FAIL, Pos, Slot, body_equipment_species, equip_sound, mob_set_slot,
    mob_slot_item, offset, tipped_effect,
};
#[allow(unused_imports)]
use sunrise_gameplay::dispense_rules::{
    LAUNCH, block_box, data_value, mob_can_dispenser_equip, mob_can_use_slot, overlaps,
    section_order, shrink, step, y_rot,
};
#[allow(unused_imports)]
use sunrise_gameplay_common::game::api_values::{TryIntoApi, TryIntoEnginePreservingCount};
#[allow(unused_imports)]
use sunrise_gameplay_common::game::level_sounds_common::LevelSound;
use sunrise_gameplay_common::game::spill_common;
use sunrise_gameplay_common::game::tool_modification::ToolModificationGameExt1 as _;
use sunrise_items::dispense_behavior::{Behavior, ProjectileSound};
use sunrise_level::world::loan::RandomLoan;
use sunrise_sim::store::{
    base::{DEFAULT_MAX_AIR, EntityBase},
    cold::ColdBase,
    key::EntityKey,
    occupant::ServerOccupant,
};
use sunrise_world::loot::access::{
    LootFacts, LootOps, LootParam, LootSequences, LootStreams, ParamSet,
};
use sunrise_world::loot::{LootAbilityTool, LootToolAccess, eval};
#[allow(unused_imports)]
use sunrise_world::{
    fluid::FluidKind,
    level::{PlaceContext, PlacementSource},
    registry::BlockStateId,
};
#[allow(unused_imports)]
use {
    sunrise_game_data::Result, sunrise_items::items::ItemStack, sunrise_items::items::Items,
    sunrise_level::block_entities::BlockEntityIdentity, sunrise_level::collisions::SceneCollisions,
    sunrise_level::containers::BlockEntity, sunrise_level::particle_options::ParticleOptions,
    sunrise_level::particle_options::ParticleType, sunrise_sim::mobs::Species,
    sunrise_sim::mobs::equip::equippable, sunrise_sim::mobs::sulfur_cube,
    sunrise_sim::projectiles::Projectile, sunrise_sim::projectiles::ProjectileKind,
};

/// Items with a Vanilla `ProjectileItem.asProjectile` constructor.
fn is_dispenser_projectile(item: &str) -> bool {
    matches!(
        item,
        "minecraft:arrow"
            | "minecraft:tipped_arrow"
            | "minecraft:spectral_arrow"
            | "minecraft:egg"
            | "minecraft:blue_egg"
            | "minecraft:brown_egg"
            | "minecraft:snowball"
            | "minecraft:ice_ball"
            | "minecraft:experience_bottle"
            | "minecraft:splash_potion"
            | "minecraft:lingering_potion"
            | "minecraft:firework_rocket"
            | "minecraft:fire_charge"
            | "minecraft:wind_charge"
            | "minecraft:trident"
    )
}

/// A behaviour returns a detached stack; the dispenser applies the slot limit afterwards.
pub fn mod_dispensed(
    (stack, event): mod_api::Dispensed,
    items: &Items,
) -> std::result::Result<Dispensed, mod_api::StackWriteError> {
    let stack = stack
        .as_ref()
        .map(|stack| stack.try_into_engine_preserving_count(items))
        .transpose()?;
    Ok((stack, event))
}

thread_local! {
    /// `OptionalDispenseItemBehavior.success` of the registered behaviours
    /// that leave it unset on some paths (brush, TNT, honeycomb, chest).
    /// Vanilla keeps one behaviour instance per item for the whole run, so
    /// there the flag carries over from that item's previous dispense.
    // LOOKUP
    pub(in crate::game) static SUCCESS: std::cell::RefCell<sunrise_level::fast_hash::FxHashMap<&'static str, bool>> =
        std::cell::RefCell::new(sunrise_level::fast_hash::FxHashMap::default());
}
pub(in crate::game) fn set_success(behaviour: &'static str, success: bool) {
    SUCCESS.with(|s| s.borrow_mut().insert(behaviour, success));
}
/// The level event `OptionalDispenseItemBehavior.playSound` plays for the flag.
pub(in crate::game) fn optional_event(behaviour: &'static str) -> i32 {
    if SUCCESS.with(|s| s.borrow().get(behaviour).copied().unwrap_or(true)) {
        CLICK
    } else {
        FAIL
    }
}

/// Entities `getEntitiesOfClass(.., AABB(pos))` can find.
#[derive(Clone, Copy)]
pub(in crate::game) enum Target {
    Player,
    /// A server player, by connection: the integrated owner and every guest.
    Guest(u32),
    Mob(EntityKey),
    Stand(EntityKey),
}

/// The wire id of the live entity `key` names.
fn key_id(lp: &crate::game::server_side::ServerTurn, key: EntityKey) -> Option<u32> {
    Some(lp.common.lv.store.base(key)?.id.get())
}

/// The position of the live entity `key` names.
fn key_position(lp: &crate::game::server_side::ServerTurn, key: EntityKey) -> Option<Vec3> {
    Some(lp.common.lv.store.base(key)?.position())
}

#[derive(Clone, Copy)]
pub(in crate::game) struct DispenseSource {
    pub(in crate::game) dim: Dim,
    pub(in crate::game) pos: Pos,
    pub(in crate::game) holder: Option<BlockEntityIdentity>,
}

pub(in crate::game) struct DispenseScope<'a, 'g> {
    pub(in crate::game) game: &'a mut crate::game::ServerGame<'g>,
    pub(in crate::game) outer: Option<DispenseSource>,
}

impl Drop for DispenseScope<'_, '_> {
    fn drop(&mut self) {
        self.game.server.dispense_source = self.outer.take();
    }
}

impl crate::game::ServerGame<'_> {
    pub(in crate::game) fn block_at(
        &self,
        lp: &crate::game::server_side::ServerTurn,
        p: Pos,
    ) -> BlockStateId {
        lp.common.lv.world.block(p.0, p.1, p.2)
    }
    pub(in crate::game::server_side) fn water_at(
        &self,
        lp: &crate::game::server_side::ServerTurn,
        p: Pos,
    ) -> bool {
        matches!(
            self.res.behaviours().fluid_kind(self.block_at(lp, p)),
            FluidKind::Water | FluidKind::FlowingWater
        )
    }
    pub(in crate::game) fn center(p: Pos) -> [f64; 3] {
        [
            f64::from(p.0) + 0.5,
            f64::from(p.1) + 0.5,
            f64::from(p.2) + 0.5,
        ]
    }
    pub(in crate::game) fn pos_of(p: Pos) -> BlockPos {
        BlockPos::new(p.0, p.1, p.2)
    }

    /// Publish dispenser feedback after commit so the client plays its sound and smoke once.
    pub(in crate::game) fn dispenser_event(
        &mut self,
        lp: &mut crate::game::server_side::ServerTurn,
        id: i32,
        pos: Pos,
        data: i32,
    ) {
        if self.has_open_transaction() {
            self.after_commit(
                lp,
                sunrise_gameplay_common::game::transactions::After::DispenseEvent(id, pos, data),
            );
            return;
        }
        self.server_level_event_at(lp, id, [pos.0, pos.1, pos.2], data);
    }

    // ---- DefaultDispenseItemBehavior ----

    /// `DispenserBlock.getDispensePosition(source, scale, offset)`; vanilla adds
    /// `scale * step + offset` first, then adds that sum to the block centre.
    pub(in crate::game::server_side) fn dispense_position(
        pos: Pos,
        facing: Direction,
        scale: f64,
        offset: [f64; 3],
    ) -> Vec3 {
        let s = step(facing);
        let c = Self::center(pos);
        Vec3::new(
            c[0] + (scale * f64::from(s[0]) + offset[0]),
            c[1] + (scale * f64::from(s[1]) + offset[1]),
            c[2] + (scale * f64::from(s[2]) + offset[2]),
        )
    }
    /// `DefaultDispenseItemBehavior.spawnItem` at `getDispensePosition`.
    pub(in crate::game::server_side) fn prepared_dispensed(
        &mut self,
        lp: &mut crate::game::server_side::ServerTurn,
        pos: Pos,
        facing: Direction,
        stack: ItemStack,
    ) -> spill_common::Spawn {
        let s = step(facing);
        let p = Self::dispense_position(pos, facing, 0.7, [0.0; 3]);
        let mut at = [p.x, p.y, p.z];
        at[1] -= if s[1] != 0 { 0.125 } else { 0.156_25 };
        // Vanilla constructs the entity and samples the source level's RNG before adding it.
        // Keep those draws in order even when publication is deferred by the journal.
        let random = spill_common::prepare_item_random(None);
        let r = lp.common.lv.world.random.get_mut();
        let pow = r.next_double() * 0.1 + 0.2;
        let spread = 0.017_227_5 * 6.0;
        let v = [
            r.triangle(f64::from(s[0]) * pow, spread),
            r.triangle(0.2, spread),
            r.triangle(f64::from(s[2]) * pow, spread),
        ];
        spill_common::Spawn {
            random: Some(random),
            stack,
            pos: at,
            motion: Some(v),
            delay: 0,
        }
    }

    pub(in crate::game::server_side) fn spawn_dispensed(
        &mut self,
        lp: &mut crate::game::server_side::ServerTurn,
        pos: Pos,
        facing: Direction,
        stack: ItemStack,
    ) {
        let spawn = self.prepared_dispensed(lp, pos, facing, stack);
        self.commit_dispensed(lp, pos, facing, spawn, false);
    }

    pub(in crate::game::server_side) fn stage_dispensed(
        &mut self,
        lp: &mut crate::game::server_side::ServerTurn,
        pos: Pos,
        facing: Direction,
        stack: ItemStack,
        play_events: bool,
    ) {
        let spawn = self.prepared_dispensed(lp, pos, facing, stack);
        if self.has_open_transaction() {
            self.after_commit(
                lp,
                sunrise_gameplay_common::game::transactions::After::DispenserDrop {
                    pos,
                    facing,
                    spawn: Box::new(spawn),
                    play_events,
                },
            );
        } else {
            self.commit_dispensed(lp, pos, facing, spawn, play_events);
        }
    }

    pub(in crate::game) fn commit_dispensed(
        &mut self,
        lp: &mut crate::game::server_side::ServerTurn,
        pos: Pos,
        facing: Direction,
        spawn: spill_common::Spawn,
        play_events: bool,
    ) {
        self.add_item_entity_prepared(
            lp,
            spawn.stack,
            spawn.pos,
            spawn.motion,
            spawn.delay,
            spawn.random,
        );
        if play_events {
            self.commit_dispense_feedback(lp, pos, facing, CLICK);
        }
    }

    pub(in crate::game) fn commit_dispense_feedback(
        &mut self,
        lp: &mut crate::game::server_side::ServerTurn,
        pos: Pos,
        facing: Direction,
        event: i32,
    ) {
        self.dispenser_event(lp, event, pos, 0);
        self.dispenser_event(lp, 2000, pos, data_value(facing));
    }

    /// `ShootProjectileDispenseBehavior.playSuccessSound` and its default smoke animation.
    pub(in crate::game) fn commit_projectile_dispense_feedback(
        &mut self,
        lp: &mut crate::game::server_side::ServerTurn,
        pos: Pos,
        facing: Direction,
    ) {
        let center = Self::center(pos);
        let direction = step(facing);
        self.server_play_sound(
            "minecraft:block.dispenser.launch",
            [
                center[0] + f64::from(direction[0]) * 0.5,
                center[1] + f64::from(direction[1]) * 0.5,
                center[2] + f64::from(direction[2]) * 0.5,
            ],
            1.0,
            1.2,
        );
        self.dispenser_event(lp, 2000, pos, data_value(facing));
    }

    pub(in crate::game) fn play_ordered_projectile_sound(
        &mut self,
        lp: &mut crate::game::server_side::ServerTurn,
        pos: Pos,
        facing: Direction,
        sound: Option<&ProjectileSound>,
    ) {
        let (event, volume, pitch) = match sound {
            Some(sound) => {
                let random = lp.common.lv.world.random.get_mut();
                (
                    sound.event.as_str(),
                    sound.volume.sample(random),
                    sound.pitch.sample(random),
                )
            }
            None => ("minecraft:block.dispenser.launch", 1.0, 1.2),
        };
        let at = Self::dispense_position(pos, facing, 0.5, [0.0; 3]).components();
        if let Some(sound) = sound.filter(|sound| sound.direct) {
            self.server_play_sound_on_direct(
                SoundSource::Blocks.index(),
                event,
                at,
                volume,
                pitch,
                sound.fixed_range,
            );
        } else if let Some(range) = sound.and_then(|sound| sound.fixed_range) {
            self.server_play_sound_on_fixed_range(
                SoundSource::Blocks.index(),
                event,
                at,
                volume,
                pitch,
                range,
            );
        } else {
            self.server_play_sound_on(SoundSource::Blocks.index(), event, at, volume, pitch);
        }
    }

    /// `IgniteDispenseBehavior.playSuccessSound` and its default smoke animation.
    pub(in crate::game) fn commit_ignite_dispense_feedback(
        &mut self,
        lp: &mut crate::game::server_side::ServerTurn,
        pos: Pos,
        facing: Direction,
    ) {
        self.dispenser_event(lp, 2000, pos, data_value(facing));
        let pitch =
            sunrise_items::items::fire_starter_pitch(false, lp.common.lv.world.random.get_mut());
        self.server_play_sound_on(
            mod_api::SoundSource::Blocks.index(),
            "minecraft:item.flintandsteel.use",
            Self::center(offset(pos, facing)),
            1.0,
            pitch,
        );
    }

    /// `FillBottleDispenseBehavior.playSuccessSound` and its default smoke animation.
    pub(in crate::game) fn commit_bottle_fill_dispense_feedback(
        &mut self,
        lp: &mut crate::game::server_side::ServerTurn,
        pos: Pos,
        facing: Direction,
    ) {
        let center = Self::center(pos);
        let direction = step(facing);
        self.server_play_sound_on(
            mod_api::SoundSource::Blocks.index(),
            "minecraft:item.bottle.fill",
            [
                center[0] + f64::from(direction[0]) * 0.5,
                center[1] + f64::from(direction[1]) * 0.5,
                center[2] + f64::from(direction[2]) * 0.5,
            ],
            1.0,
            1.0,
        );
        self.dispenser_event(lp, 2000, pos, data_value(facing));
    }

    /// `DefaultDispenseItemBehavior.execute`: drop one item.
    pub(in crate::game) fn default_execute(
        &mut self,
        lp: &mut crate::game::server_side::ServerTurn,
        pos: Pos,
        facing: Direction,
        mut stack: ItemStack,
    ) -> Option<ItemStack> {
        let one = ItemStack {
            count: 1,
            ..stack.clone()
        };
        stack.count -= 1;
        self.stage_dispensed(lp, pos, facing, one, false);
        (stack.count > 0).then_some(stack)
    }

    /// Sunrise represents a DispenserBlockEntity as the dispenser state and a slot holder.
    pub(super) fn dispenser_source(
        &self,
        lp: &crate::game::server_side::ServerTurn,
        pos: Pos,
    ) -> Option<u64> {
        if !lp.common.lv.world.loaded(pos.0, pos.2)
            || self.dispenser_block_name(lp, pos).as_ref() != "minecraft:dispenser"
            || !matches!(lp.common.lv.world.block_entities.get(&pos), Some(holder @ BlockEntity::Chest(_)) if holder.fits("minecraft:dispenser"))
        {
            return None;
        }
        lp.common.lv.world.block_entities.generation(&pos)
    }
    pub(in crate::game) fn level_dispense_default(
        &mut self,
        lp: &mut crate::game::server_side::ServerTurn,
        level: LevelRef,
        [x, y, z]: [i32; 3],
        facing: Direction,
        stack: mod_api::ItemStack,
    ) -> std::result::Result<Option<mod_api::ItemStack>, LevelWriteError> {
        let stack = stack
            .try_into_engine_preserving_count(self.items())
            .map_err(LevelWriteError::InvalidStack)?;
        let left = self.in_handle_level(
            lp,
            level,
            LevelWriteError::Unavailable,
            LevelWriteError::Stale,
            |game, lp| {
                if game.common.transactions.overlaps(lp.common.lv.dim()) {
                    return Err(LevelWriteError::Unsettled);
                }
                game.while_suspended(lp, |game, lp| {
                    let pos = (x, y, z);
                    game.dispenser_source(lp, pos)
                        .ok_or(LevelWriteError::InvalidDispenser)?;
                    Ok((stack.count != 0)
                        .then(|| game.default_execute(lp, pos, facing, stack))
                        .flatten())
                })
            },
        )?;
        left.try_into_api()
            .map_err(|error| LevelWriteError::InvalidStack(error.into_write_error()))
    }

    pub(in crate::game) fn level_dispense_with_remainder(
        &mut self,
        lp: &mut crate::game::server_side::ServerTurn,
        level: LevelRef,
        [x, y, z]: [i32; 3],
        facing: Direction,
        stack: mod_api::ItemStack,
        remainder: mod_api::ItemStack,
    ) -> std::result::Result<Option<mod_api::ItemStack>, LevelWriteError> {
        let stack = stack
            .try_into_engine_preserving_count(self.items())
            .map_err(LevelWriteError::InvalidStack)?;
        let remainder = remainder
            .try_into_engine_preserving_count(self.items())
            .map_err(LevelWriteError::InvalidStack)?;
        let left = self.in_handle_level(
            lp,
            level,
            LevelWriteError::Unavailable,
            LevelWriteError::Stale,
            |game, lp| {
                if game.common.transactions.overlaps(lp.common.lv.dim()) {
                    return Err(LevelWriteError::Unsettled);
                }
                game.while_suspended(lp, |game, lp| {
                    let pos = (x, y, z);
                    game.dispenser_source(lp, pos)
                        .ok_or(LevelWriteError::InvalidDispenser)?;
                    if stack.count == 0 {
                        return Ok(None);
                    }
                    Ok(game.consume_with_remainder(lp, pos, facing, stack, remainder))
                })
            },
        )?;
        left.try_into_api()
            .map_err(|error| LevelWriteError::InvalidStack(error.into_write_error()))
    }
    /// `DefaultDispenseItemBehavior.addToInventoryOrDispense` for a mod's dispense helper, in the
    /// level in place: refuses a client, another dimension or an unloaded chunk.
    pub(in crate::game) fn dispense_add_remainder(
        &mut self,
        lp: &mut crate::game::server_side::ServerTurn,
        dimension: &str,
        pos: [i32; 3],
        facing: Direction,
        remainder: ItemStack,
    ) -> std::result::Result<(), mod_api::LevelWriteError> {
        if !(self.server.serving.is_some() || self.common.options.dedicated.is_some())
            || dimension != lp.common.lv.dim().id()
            || !lp
                .common
                .lv
                .world
                .chunks
                .contains_key(&(pos[0] >> 4, pos[2] >> 4))
        {
            return Err(mod_api::LevelWriteError::Unavailable);
        }
        self.add_to_inventory_or_dispense(lp, (pos[0], pos[1], pos[2]), facing, remainder);
        Ok(())
    }
    /// `new DefaultDispenseItemBehavior().dispense(..)` including its events.
    pub(in crate::game) fn dispense_default_in_level(
        &mut self,
        lp: &mut crate::game::server_side::ServerTurn,
        pos: Pos,
        facing: Direction,
        stack: ItemStack,
    ) -> Option<ItemStack> {
        let left = self.default_execute(lp, pos, facing, stack);
        self.after_commit(
            lp,
            sunrise_gameplay_common::game::transactions::After::DispenserFeedback {
                pos,
                facing,
                event: CLICK,
            },
        );
        left
    }
    /// `DefaultDispenseItemBehavior.addToInventoryOrDispense`: inserts `remainder` into the
    /// dispenser (`insertItem`) or drops what does not fit with the dispenser click and smoke.
    /// Journals each slot write and defers dropped items and level events while a storage
    /// transaction is open.
    pub fn add_to_inventory_or_dispense(
        &mut self,
        lp: &mut crate::game::server_side::ServerTurn,
        pos: Pos,
        facing: Direction,
        mut rest: ItemStack,
    ) {
        if rest.count == 0 {
            return;
        }
        let max = self.containers(lp).max_stack(&rest);
        let resident = lp.common.lv.world.block_entities.identity(pos);
        // Like BlockSource, a running behaviour retains its original dispenser even if
        // the transfer or its commit listeners replace the block. A stand-alone helper
        // call has no BlockSource and uses the currently resident container.
        let holder = match self.server.dispense_source {
            Some(source) if source.dim == lp.common.lv.dim() && source.pos == pos => source.holder,
            _ => resident,
        };
        let slots = lp
            .common
            .lv
            .world
            .block_entities
            .get(&pos)
            .filter(|_| holder == resident)
            .map_or(0, |entity| entity.slots().len());
        let mut set_item = false;
        for slot in 0..slots {
            let room = lp
                .common
                .lv
                .world
                .block_entities
                .get(&pos)
                .and_then(|entity| entity.slots().get(slot))
                .map_or(0, |existing| match existing {
                    None => max,
                    Some(item)
                        if item.same_item_same_components_with_prototype(&rest, self.items()) =>
                    {
                        max.saturating_sub(item.count)
                    }
                    Some(_) => 0,
                });
            let n = rest.count.min(room);
            if n == 0 {
                continue;
            }
            self.journal_block_entity_slot(lp, pos, slot);
            if let Some(cell) = lp
                .common
                .lv
                .world
                .block_entities
                .get_mut(&pos)
                .and_then(|entity| entity.slot_mut(slot))
            {
                match cell {
                    None => {
                        *cell = Some(ItemStack {
                            count: n,
                            ..rest.clone()
                        });
                        set_item = true;
                    }
                    Some(e) => {
                        e.count += n;
                    }
                }
                rest.count -= n;
            }
            if rest.count == 0 {
                break;
            }
        }
        // DispenserBlockEntity.insertItem calls setItem only for an empty slot; an in-place
        // merge is covered by dispenseFrom's normal final setItem on the active slot.
        if set_item && let Some(holder) = holder {
            self.after_holder_changed(lp, holder);
        }
        if rest.count > 0 {
            self.stage_dispensed(lp, pos, facing, rest, true);
        }
    }
    /// `DefaultDispenseItemBehavior.consumeWithRemainder`: the remainder goes
    /// into the dispenser (`insertItem`) or is dropped.
    pub(in crate::game) fn consume_with_remainder(
        &mut self,
        lp: &mut crate::game::server_side::ServerTurn,
        pos: Pos,
        facing: Direction,
        mut stack: ItemStack,
        remainder: ItemStack,
    ) -> Option<ItemStack> {
        stack.count -= 1;
        if stack.count == 0 {
            return Some(remainder);
        }
        self.add_to_inventory_or_dispense(lp, pos, facing, remainder);
        Some(stack)
    }
    /// `ItemStack.hurtAndBreak(amount)` without an entity.
    pub fn hurt_and_break(
        &mut self,
        lp: &mut crate::game::server_side::ServerTurn,
        stack: ItemStack,
        amount: u32,
    ) -> Option<ItemStack> {
        self.damage_stack(lp, &stack, amount.min(i32::MAX as u32) as i32, false)
            .0
    }

    // ---- the registry ----

    /// `DispenserBlock.getDispenseMethod(..).dispense(source, stack)`: the replacement
    /// for the slot, or `Break` when the slot must not be written at all.
    pub fn dispense_item(
        &mut self,
        lp: &mut crate::game::server_side::ServerTurn,
        pos: Pos,
        facing: Direction,
        stack: ItemStack,
    ) -> Result<ControlFlow<(), Option<ItemStack>>> {
        let outer = self.server.dispense_source.replace(DispenseSource {
            dim: lp.common.lv.dim(),
            pos,
            holder: lp.common.lv.world.block_entities.identity(pos),
        });
        let scope = DispenseScope { game: self, outer };
        scope.game.dispense_item_from_source(lp, pos, facing, stack)
    }

    pub(in crate::game::server_side) fn dispense_item_from_source(
        &mut self,
        lp: &mut crate::game::server_side::ServerTurn,
        pos: Pos,
        facing: Direction,
        stack: ItemStack,
    ) -> Result<ControlFlow<(), Option<ItemStack>>> {
        let mut answer = None;
        let block_hooks_active =
            self.server.serving.is_some() || self.common.options.dedicated.is_some();
        let block_reply_state = if block_hooks_active {
            // The block the dispenser faces has the first say (`dispense_method`), then the
            // item's own part (`dispense_item`); the first answer wins.
            let front = self.block_at(lp, offset(pos, facing));
            let mut inert = false;
            self.native_dispense_method(
                lp,
                lp.common.lv.dim().id(),
                [pos.0, pos.1, pos.2],
                facing,
                front,
                &stack,
                &mut answer,
                &mut inert,
            );
            if inert {
                return Ok(ControlFlow::Break(()));
            }
            if answer.is_none() {
                self.native_dispense_item(
                    lp,
                    lp.common.lv.dim().id(),
                    [pos.0, pos.1, pos.2],
                    facing,
                    &stack,
                    &mut answer,
                );
            }
            Some(front)
        } else {
            None
        };
        if let Some(answer) = answer {
            let (left, event) = match mod_dispensed(answer, self.items()) {
                Ok(dispensed) => dispensed,
                Err(error) => {
                    // The chosen behaviour may have committed effects already. Do not run a
                    // second behaviour on the original stack if its remainder is refused.
                    log::warn!("mod dispense remainder refused at {pos:?}: {error:?}");
                    return Ok(ControlFlow::Break(()));
                }
            };
            if event == FAIL {
                self.native_block_failed_dispense(
                    lp,
                    lp.common.lv.dim().id(),
                    [pos.0, pos.1, pos.2],
                    &stack.item,
                );
            }
            // Feedback follows the behaviour's effects. Event 0 still replaces the slot,
            // but plays neither sound nor smoke.
            if event != 0 {
                self.after_commit(
                    lp,
                    sunrise_gameplay_common::game::transactions::After::DispenserFeedback {
                        pos,
                        facing,
                        event,
                    },
                );
            }
            return Ok(ControlFlow::Continue(left));
        }
        // A refused reply may have stopped dispatch before the disabled block owner.
        if let Some(front) = block_reply_state
            && mod_api::__private::any_mod_disabled()
            && front.try_into_api().is_ok_and(|state| {
                mod_api::__private::block_hook_inert(mod_api::HookId::DispenseMethod, state)
            })
        {
            return Ok(ControlFlow::Break(()));
        }
        if !self
            .common
            .item_features
            .item_enabled(&stack, self.enabled_feature_ids())
        {
            return self
                .dispense_ordered(lp, pos, facing, stack, &[Behavior::DropItem])
                .map(ControlFlow::Continue);
        }
        match self.items().dispense_behaviors(&stack) {
            Ok(Some(behaviors)) => {
                return self
                    .dispense_ordered(lp, pos, facing, stack, &behaviors)
                    .map(ControlFlow::Continue);
            }
            Err(error) => {
                log::warn!(
                    "invalid dispense_behavior on {} at {pos:?}: {error}",
                    stack.item
                );
                return self
                    .dispense_ordered(lp, pos, facing, stack, &[])
                    .map(ControlFlow::Continue);
            }
            Ok(None) => {}
        }
        let item = stack.item.to_string();
        // A stack able to `shears_harvest` is dispensed as shears are, whatever its item.
        let shears = self.stack_shears(lp, &stack, ability::SHEARS_HARVEST);
        let mut projectile_sound = false;
        let mut ignite_sound = false;
        let mut bottle_fill_sound = false;
        let (left, event) = match item.as_str() {
            _ if shears => self.dispense_shears(lp, pos, facing, stack)?,

            _ if is_dispenser_projectile(&item) && item != "minecraft:trident" => {
                let dispensed = self.dispense_projectile(lp, pos, facing, stack);
                projectile_sound = dispensed.1 == LAUNCH;
                dispensed
            }
            "minecraft:armor_stand" => self.dispense_armor_stand(lp, pos, facing, stack),
            "minecraft:chest" => self.dispense_chest(lp, pos, facing, stack, true),
            "minecraft:lava_bucket"
            | "minecraft:water_bucket"
            | "minecraft:powder_snow_bucket"
            | "minecraft:salmon_bucket"
            | "minecraft:cod_bucket"
            | "minecraft:pufferfish_bucket"
            | "minecraft:tropical_fish_bucket"
            | "minecraft:axolotl_bucket"
            | "minecraft:tadpole_bucket"
            | "minecraft:sulfur_cube_bucket" => {
                self.dispense_filled_bucket(lp, pos, facing, stack)?
            }
            "minecraft:bucket" => self.dispense_empty_bucket(lp, pos, facing, stack)?,
            "minecraft:flint_and_steel" => {
                let dispensed = self.dispense_flint_and_steel(lp, pos, facing, stack)?;
                ignite_sound = dispensed.1 == CLICK;
                dispensed
            }
            "minecraft:bone_meal" => self.dispense_bone_meal(lp, pos, facing, stack)?,
            "minecraft:tnt" => self.dispense_tnt(lp, pos, facing, stack),
            "minecraft:wither_skeleton_skull" => {
                self.dispense_wither_skull(lp, pos, facing, stack, true)?
            }
            "minecraft:carved_pumpkin" => self.dispense_carved_pumpkin(lp, pos, facing, stack)?,
            "minecraft:glass_bottle" => {
                let dispensed = self.dispense_glass_bottle(lp, pos, facing, stack, true)?;
                bottle_fill_sound = dispensed.1 == CLICK;
                dispensed
            }
            "minecraft:glowstone" => self.dispense_glowstone(lp, pos, facing, stack)?,
            "minecraft:brush" => self.dispense_brush(lp, pos, facing, stack),
            "minecraft:honeycomb" => self.dispense_honeycomb(lp, pos, facing, stack)?,
            "minecraft:potion" => self.dispense_potion(lp, pos, facing, stack)?,
            _ if item.ends_with("shulker_box") => {
                self.dispense_shulker_box(lp, pos, facing, stack)?
            }
            _ if self.dispenses_as_filled_bucket(&item) => {
                self.dispense_filled_bucket(lp, pos, facing, stack)?
            }
            _ if sunrise_gameplay_common::game::boats_common::any_boat_wood(&item).is_some() => {
                self.dispense_boat(lp, pos, facing, stack, true)
            }
            _ if super::minecarts::CartKind::from_id(&item).is_some() => {
                self.dispense_minecart(lp, pos, facing, stack, true)
            }
            _ => self.dispense_default_method(lp, pos, facing, stack)?,
        };
        if event == FAIL {
            self.native_block_failed_dispense(
                lp,
                lp.common.lv.dim().id(),
                [pos.0, pos.1, pos.2],
                &item,
            );
        }
        let feedback = if projectile_sound {
            sunrise_gameplay_common::game::transactions::After::ProjectileDispenserFeedback {
                pos,
                facing,
            }
        } else if ignite_sound {
            sunrise_gameplay_common::game::transactions::After::IgniteDispenserFeedback {
                pos,
                facing,
            }
        } else if bottle_fill_sound {
            sunrise_gameplay_common::game::transactions::After::BottleFillDispenserFeedback {
                pos,
                facing,
            }
        } else {
            sunrise_gameplay_common::game::transactions::After::DispenserFeedback {
                pos,
                facing,
                event,
            }
        };
        self.after_commit(lp, feedback);
        Ok(ControlFlow::Continue(left))
    }

    /// `DropperBlock.getDispenseMethods`: consults `minecraft:dropper` in the active
    /// `dispense_behavior` registry. Returns `None` when the registry has not been
    /// populated (e.g. minimal unit tests without datapacks), so the caller falls back
    /// to Vanilla's default `[insert_into_container, drop_item]` behavior.
    pub(in crate::game) fn dropper_dispense_behaviors(&self) -> Option<std::sync::Arc<[Behavior]>> {
        let mut probe = ItemStack::new("minecraft:dropper", 1);
        probe.data_mut().set_other(
            sunrise_items::dispense_behavior::REGISTRY,
            Some(sunrise_core::nbt::Tag::String("minecraft:dropper".into())),
        );
        self.items().dispense_behaviors(&probe).ok().flatten()
    }

    /// Runs `DropperBlock`'s resolved `minecraft:dropper` behavior list inside a
    /// `DispenseScope`, preserving container-part and mod-hook handling for
    /// `InsertIntoContainer`.
    pub(in crate::game) fn dispense_dropper_behaviors(
        &mut self,
        lp: &mut crate::game::server_side::ServerTurn,
        pos: Pos,
        facing: Direction,
        stack: ItemStack,
        view: &sunrise_gameplay_common::game::machine_containers::View,
        slot: usize,
        behaviors: &[Behavior],
    ) -> Result<ControlFlow<(), Option<ItemStack>>> {
        let outer = self.server.dispense_source.replace(DispenseSource {
            dim: lp.common.lv.dim(),
            pos,
            holder: lp.common.lv.world.block_entities.identity(pos),
        });
        let scope = DispenseScope { game: self, outer };
        scope.game.dispense_ordered_with_source(
            lp,
            pos,
            facing,
            stack,
            behaviors,
            Some((view, slot)),
        )
    }

    fn dispense_ordered(
        &mut self,
        lp: &mut crate::game::server_side::ServerTurn,
        pos: Pos,
        facing: Direction,
        stack: ItemStack,
        behaviors: &[Behavior],
    ) -> Result<Option<ItemStack>> {
        match self.dispense_ordered_with_source(lp, pos, facing, stack, behaviors, None)? {
            ControlFlow::Continue(left) => Ok(left),
            ControlFlow::Break(()) => Ok(None),
        }
    }

    fn dispense_ordered_with_source(
        &mut self,
        lp: &mut crate::game::server_side::ServerTurn,
        pos: Pos,
        facing: Direction,
        stack: ItemStack,
        behaviors: &[Behavior],
        source_slot: Option<(
            &sunrise_gameplay_common::game::machine_containers::View,
            usize,
        )>,
    ) -> Result<ControlFlow<(), Option<ItemStack>>> {
        use sunrise_gameplay_common::game::machine_containers::Kind;
        use sunrise_gameplay_common::game::transactions::After;

        let item = stack.item.clone();
        let mut terminal = false;
        let mut sound = None;
        let mut ignite_sound = false;
        let mut bottle_fill_sound = false;
        let mut suppress_feedback = false;
        let mut handled_in_place = false;
        let (left, event) = run_ordered_dispense_behaviors(
            behaviors,
            stack,
            |behavior, stack| -> Result<DispenseResult> {
                let result = match behavior {
                    Behavior::DropItem => DispenseResult::success(self.default_execute(
                        lp,
                        pos,
                        facing,
                        stack.clone(),
                    )),
                    Behavior::ChargeRespawnAnchor => {
                        match self.charge_dispensed_anchor(lp, offset(pos, facing))? {
                            Some(true) => DispenseResult::success(shrink(stack.clone())),
                            Some(false) => DispenseResult::stopping_failure(),
                            None => DispenseResult::Failure,
                        }
                    }
                    Behavior::SpawnTnt => {
                        if !self.dispenser_tnt_enabled() {
                            DispenseResult::Failure
                        } else if self.tnt_prime_allowed(lp, Self::pos_of(offset(pos, facing))) {
                            self.spawn_dispensed_tnt(lp, offset(pos, facing));
                            DispenseResult::success(shrink(stack.clone()))
                        } else {
                            DispenseResult::stopping_failure()
                        }
                    }
                    Behavior::EquipSulfurCube => {
                        let swallowable = self
                            .items()
                            .item_tags
                            .get("minecraft:sulfur_cube_swallowable")
                            .is_some_and(|tag| tag.contains(stack.item.as_ref()));
                        if swallowable && self.sulfur_cube_swallow(lp, offset(pos, facing), stack) {
                            DispenseResult::success(shrink(stack.clone()))
                        } else {
                            DispenseResult::Failure
                        }
                    }
                    Behavior::Equip => {
                        let mut stack = stack.clone();
                        if self.dispense_equipment(lp, pos, facing, &mut stack) {
                            DispenseResult::success(Some(stack).filter(|stack| !stack.is_empty()))
                        } else {
                            DispenseResult::Failure
                        }
                    }
                    Behavior::GrowPlant => {
                        let (left, event) =
                            self.dispense_bone_meal(lp, pos, facing, stack.clone())?;
                        if event == FAIL {
                            DispenseResult::Failure
                        } else {
                            DispenseResult::success(left)
                        }
                    }
                    Behavior::Shear => {
                        let (left, event) = self.dispense_shears(lp, pos, facing, stack.clone())?;
                        if event == FAIL {
                            DispenseResult::Failure
                        } else {
                            DispenseResult::success(left)
                        }
                    }
                    Behavior::ShootProjectile(projectile) => {
                        if is_dispenser_projectile(&stack.item) {
                            let at = Self::dispense_position(
                                pos,
                                facing,
                                projectile.scale,
                                projectile.offset,
                            );
                            let dir = step(facing).map(f64::from);
                            self.shoot_projectile_item(
                                lp,
                                at,
                                dir,
                                stack,
                                projectile.power,
                                projectile.uncertainty,
                            );
                            sound = Some(projectile.sound.clone());
                            DispenseResult::success(shrink(stack.clone()))
                        } else {
                            DispenseResult::Failure
                        }
                    }
                    Behavior::PlaceArmorStand => {
                        let (remaining, event) =
                            self.dispense_armor_stand(lp, pos, facing, stack.clone());
                        if event == FAIL {
                            DispenseResult::Failure
                        } else {
                            DispenseResult::success(remaining)
                        }
                    }
                    Behavior::FillBucket => {
                        let target = Self::pos_of(offset(pos, facing));
                        let picked = self.with_level(lp, |b, level, ticks| {
                            b.bucket_pickup(level, ticks, target, false)
                        });
                        self.server_process_level_events(lp)?;
                        if let Some(filled) = picked {
                            let sound = match filled {
                                "minecraft:lava_bucket" => "minecraft:item.bucket.fill_lava",
                                "minecraft:powder_snow_bucket" => {
                                    "minecraft:item.bucket.fill_powder_snow"
                                }
                                _ => "minecraft:item.bucket.fill",
                            };
                            self.server_play_sound_on(
                                SoundSource::Blocks.index(),
                                sound,
                                Self::center((target.x, target.y, target.z)),
                                1.0,
                                1.0,
                            );
                            self.post_block_game_event(
                                lp,
                                "minecraft:fluid_pickup",
                                [target.x, target.y, target.z],
                                None,
                                None,
                            );
                            let filled = ItemStack::new(filled, 1);
                            DispenseResult::success(self.consume_with_remainder(
                                lp,
                                pos,
                                facing,
                                stack.clone(),
                                filled,
                            ))
                        } else {
                            DispenseResult::Failure
                        }
                    }
                    Behavior::EquipChest => {
                        let (remaining, event) =
                            self.dispense_chest(lp, pos, facing, stack.clone(), false);
                        if event == FAIL {
                            DispenseResult::Failure
                        } else {
                            DispenseResult::success(remaining)
                        }
                    }
                    Behavior::Ignite => {
                        let (remaining, event) =
                            self.dispense_flint_and_steel(lp, pos, facing, stack.clone())?;
                        if event == FAIL {
                            DispenseResult::Failure
                        } else {
                            ignite_sound = true;
                            DispenseResult::success(remaining)
                        }
                    }
                    Behavior::SpawnWitherFromWitherSkeletonSkull => {
                        let (remaining, event) =
                            self.dispense_wither_skull(lp, pos, facing, stack.clone(), false)?;
                        if event == FAIL {
                            DispenseResult::Failure
                        } else {
                            DispenseResult::success(remaining)
                        }
                    }
                    Behavior::BrushArmadillo => {
                        let (remaining, event) =
                            self.dispense_brush(lp, pos, facing, stack.clone());
                        if event == FAIL {
                            DispenseResult::Failure
                        } else {
                            DispenseResult::success(remaining)
                        }
                    }
                    Behavior::EmptyBucket => {
                        let (remaining, event) =
                            self.dispense_filled_bucket_ordered(lp, pos, facing, stack.clone())?;
                        if event == FAIL {
                            DispenseResult::Failure
                        } else {
                            DispenseResult::success(remaining)
                        }
                    }
                    Behavior::PlaceBoat => {
                        let (remaining, event) =
                            self.dispense_boat(lp, pos, facing, stack.clone(), false);
                        if event == FAIL {
                            DispenseResult::Failure
                        } else {
                            DispenseResult::success(remaining)
                        }
                    }
                    Behavior::PlaceMinecart => {
                        let (remaining, event) =
                            self.dispense_minecart(lp, pos, facing, stack.clone(), false);
                        if event == FAIL {
                            DispenseResult::Failure
                        } else {
                            DispenseResult::success(remaining)
                        }
                    }
                    Behavior::FillBottle => {
                        let (remaining, event) =
                            self.dispense_glass_bottle(lp, pos, facing, stack.clone(), false)?;
                        if event == FAIL {
                            DispenseResult::Failure
                        } else {
                            bottle_fill_sound = true;
                            DispenseResult::success(remaining)
                        }
                    }
                    Behavior::SpawnGolemFromCarvedPumpkin => {
                        let target = offset(pos, facing);
                        if !self.common.res.facts().is_air(self.block_at(lp, target))
                            || !self.can_spawn_golem(lp, [target.0, target.1, target.2])
                        {
                            DispenseResult::Failure
                        } else {
                            let pumpkin = self
                                .common
                                .pack
                                .assets
                                .registry
                                .default_state("minecraft:carved_pumpkin")
                                .ok_or("missing carved pumpkin default state")?;
                            self.set_golem_head(lp, [target.0, target.1, target.2], pumpkin)?;
                            self.post_block_game_event(
                                lp,
                                "minecraft:block_place",
                                [target.0, target.1, target.2],
                                None,
                                Some(pumpkin),
                            );
                            DispenseResult::success(shrink(stack.clone()))
                        }
                    }
                    Behavior::ConvertToMud => {
                        let target = offset(pos, facing);
                        if stack.potion() != Some("minecraft:water")
                            || !self.in_block_tag(
                                "minecraft:convertible_to_mud",
                                &self.dispenser_block_name(lp, target),
                            )
                        {
                            DispenseResult::Failure
                        } else {
                            for _ in 0..5 {
                                let (x, z) = {
                                    let random = lp.common.lv.world.random.get_mut();
                                    (
                                        f64::from(pos.0) + random.next_double(),
                                        f64::from(pos.2) + random.next_double(),
                                    )
                                };
                                self.server_send_particles(
                                    sunrise_sim::lan::server_effects::ServerQueuedParticle {
                                        dimension: lp.common.lv.dim().id(),
                                        particle: sunrise_sim::lan::server_effects::ServerParticle::simple(
                                            sunrise_level::particle_options::ParticleType::Splash,
                                        ),
                                        at: [x, f64::from(pos.1) + 1.0, z],
                                        spread: [0.0; 3],
                                        speed: [1.0; 3],
                                        count: 1,
                                        randomization: 0,
                                        except: None,
                                    },
                                    lp,
                                );
                            }
                            self.server_play_sound_on(
                                SoundSource::Blocks.index(),
                                "minecraft:item.bottle.empty",
                                Self::center(pos),
                                1.0,
                                1.0,
                            );
                            self.post_block_game_event(
                                lp,
                                "minecraft:fluid_place",
                                [pos.0, pos.1, pos.2],
                                None,
                                None,
                            );
                            let mud = self
                                .common
                                .pack
                                .assets
                                .registry
                                .default_state("minecraft:mud")
                                .ok_or("missing mud default state")?;
                            self.level_set(lp, [target.0, target.1, target.2], mud)?;
                            DispenseResult::success(self.consume_with_remainder(
                                lp,
                                pos,
                                facing,
                                stack.clone(),
                                ItemStack::new("minecraft:glass_bottle", 1),
                            ))
                        }
                    }
                    Behavior::InsertIntoContainer => {
                        let target = offset(pos, facing);
                        let side = facing.opposite();
                        let inserted =
                            self.with_container_at(lp, target, side, |game, lp, into| {
                                // Refused moves leave the item in the dropper without dropping it,
                                // and full targets are skipped.
                                let canceled = source_slot.is_some()
                                    && mod_api::__private::listened(
                                        mod_api::HookId::InventoryMoveItem,
                                    )
                                    && !game.container_target_is_full(lp, &into, side)
                                    && game.dropper_move_canceled(lp, pos, target, &stack.item);
                                match into {
                                    super::machines::ContainerTarget::View(_) if canceled => {
                                        ControlFlow::Continue(false)
                                    }
                                    super::machines::ContainerTarget::Part(_) if canceled => {
                                        ControlFlow::Break(())
                                    }
                                    // Ask compost listeners before taking the slot so a stale stack
                                    // is never written back.
                                    super::machines::ContainerTarget::View(into)
                                        if source_slot.is_some()
                                            && matches!(into.kind, Kind::Composter(_))
                                            && mod_api::__private::listened(
                                                mod_api::HookId::CompostItem,
                                            ) =>
                                    {
                                        let (view, slot) = source_slot.unwrap();
                                        let (x, y, z) = into.first.0;
                                        game.journal_block_entity_slot(lp, pos, slot);
                                        if game.composter_move_from(
                                            lp,
                                            view,
                                            slot,
                                            [x, y, z],
                                            side == Direction::Up,
                                        ) {
                                            game.view_changed(lp, into);
                                        }
                                        ControlFlow::Break(())
                                    }
                                    super::machines::ContainerTarget::View(into) => {
                                        let one = ItemStack {
                                            count: 1,
                                            ..stack.clone()
                                        };
                                        let inserted = game
                                            .add_item(lp, None, into, one, Some(side))
                                            .is_none();
                                        if inserted {
                                            game.view_changed(lp, into);
                                        }
                                        ControlFlow::Continue(inserted)
                                    }
                                    super::machines::ContainerTarget::Part(part) => {
                                        if let Some((view, slot)) = source_slot {
                                            game.dropper_into_part(lp, &part, &stack, view, slot);
                                            ControlFlow::Break(())
                                        } else {
                                            ControlFlow::Continue(false)
                                        }
                                    }
                                }
                            });
                        match inserted {
                            Some(ControlFlow::Break(())) => {
                                handled_in_place = true;
                                suppress_feedback = true;
                                DispenseResult::StoppingFailure { sound_event: 0 }
                            }
                            Some(ControlFlow::Continue(true)) => {
                                suppress_feedback = true;
                                DispenseResult::Success {
                                    remaining: shrink(stack.clone()),
                                    sound_event: 0,
                                }
                            }
                            Some(ControlFlow::Continue(false)) => {
                                // Vanilla's InsertIntoContainerDispenseBehavior is terminal when
                                // the one-item remainder does not fit, and overrides both sounds
                                // and the animation to no-ops.
                                suppress_feedback = true;
                                DispenseResult::StoppingFailure { sound_event: 0 }
                            }
                            None => DispenseResult::Failure,
                        }
                    }
                    Behavior::PlaceBlock => {
                        let front = offset(pos, facing);
                        let below_empty = self
                            .common
                            .res
                            .facts()
                            .is_air(self.block_at(lp, (front.0, front.1 - 1, front.2)));
                        let context = Self::directional_place_context(
                            front,
                            facing,
                            below_empty,
                            stack.item.to_string(),
                        );
                        let placed = self.place_item_block(lp, &context, false, stack)?;
                        self.server_process_level_events(lp)?;
                        if placed.is_some() {
                            DispenseResult::success(shrink(stack.clone()))
                        } else {
                            DispenseResult::Failure
                        }
                    }
                    Behavior::SpawnMob => {
                        let (remaining, event) =
                            self.dispense_spawn_mob(lp, pos, facing, stack.clone())?;
                        if event == FAIL {
                            DispenseResult::Failure
                        } else {
                            DispenseResult::success(remaining)
                        }
                    }
                    Behavior::TransformBlock(transformer_id) => {
                        use sunrise_sim::block_transform::Around;
                        use sunrise_world::worldgen::anchor::WorldGenerationContext;

                        let target = offset(pos, facing);
                        let target_block = Self::pos_of(target);
                        let registry = self.common.pack.assets.registry;
                        struct Column<'a> {
                            world: &'a sunrise_level::world::World,
                            registry: &'a sunrise_world::registry::BlockRegistry,
                            origin: [i32; 3],
                            sea_level: i32,
                        }
                        impl Around for Column<'_> {
                            fn state(&self, offset: [i32; 3]) -> sunrise_world::chunk::BlockState {
                                let air = || sunrise_world::chunk::BlockState {
                                    name: "minecraft:air".into(),
                                    properties: Default::default(),
                                };
                                let Some(x) = self.origin[0].checked_add(offset[0]) else {
                                    return air();
                                };
                                let Some(y) = self.origin[1].checked_add(offset[1]) else {
                                    return air();
                                };
                                let Some(z) = self.origin[2].checked_add(offset[2]) else {
                                    return air();
                                };
                                self.registry
                                    .state(self.world.block(x, y, z))
                                    .cloned()
                                    .unwrap_or_else(air)
                            }
                            fn origin(&self) -> [i32; 3] {
                                self.origin
                            }
                            fn bounds(&self) -> WorldGenerationContext {
                                let layout = self.world.layout();
                                WorldGenerationContext::new(
                                    layout.min_y(),
                                    layout.height(),
                                    self.sea_level,
                                )
                            }
                        }

                        let around = Column {
                            world: &lp.common.lv.world,
                            registry,
                            origin: [target.0, target.1, target.2],
                            sea_level: lp.common.lv.dim().sea_level(),
                        };
                        let [dx, dy, dz] = step(facing);
                        let face_name = match (-dx, -dy, -dz) {
                            (0, -1, 0) => "down",
                            (0, 1, 0) => "up",
                            (0, 0, -1) => "north",
                            (0, 0, 1) => "south",
                            (-1, 0, 0) => "west",
                            _ => "east",
                        };
                        let Some(transformers) = self
                            .server_world_tables()
                            .map(|tables| std::sync::Arc::clone(&tables.transformers))
                        else {
                            return Ok(DispenseResult::Failure);
                        };
                        if !transformers.contains(transformer_id.as_str()) {
                            return Ok(DispenseResult::stopping_failure());
                        }
                        let mut random = lp.common.lv.world.random.get().clone();
                        let candidate = transformers.apply_with_random(
                            self.items(),
                            registry,
                            transformer_id.as_str(),
                            face_name,
                            &around,
                            &mut random,
                        );
                        *lp.common.lv.world.random.get_mut() = random;
                        let Some((_, transform, new)) = candidate else {
                            // Vanilla returns PASS here. Keep both the world and stack untouched
                            // so a later behavior in this ordered list can run.
                            return Ok(DispenseResult::Failure);
                        };
                        let new = registry
                            .resolve(&new)
                            .map_err(|error| format!("transform_block result: {error}"))?;
                        let new = if transform.update_from_neighbors {
                            self.with_level(lp, |blocks, level, ticks| {
                                blocks.update_from_neighbour_shapes(level, ticks, target_block, new)
                            })
                        } else {
                            new
                        };
                        let old = self.block_at(lp, target);
                        if let Some(table) = &transform.loot {
                            let drops = self.interact_loot_at(
                                lp,
                                table,
                                [target.0, target.1, target.2],
                                old,
                                None,
                                Some(stack),
                            );
                            for drop in drops {
                                if transform.drop_strategy == "clicked_face" {
                                    self.pop_resource_from_face(
                                        lp,
                                        [target.0, target.1, target.2],
                                        step(facing.opposite()),
                                        drop,
                                    );
                                } else {
                                    self.pop_resource(lp, [target.0, target.1, target.2], drop);
                                }
                            }
                        }
                        let items = self.items();
                        let info = items.get(&stack.item);
                        let damageable = items.stack_max_damage(stack) > 0;
                        let stackable = stack.effective_max_stack_size(info).unwrap_or(1) > 1
                            && (!damageable || stack.damage == 0);
                        let remaining = if stackable {
                            if transform.consume_on_use {
                                shrink(stack.clone())
                            } else {
                                Some(stack.clone())
                            }
                        } else if transform.damage > 0 {
                            self.hurt_and_break(lp, stack.clone(), transform.damage)
                        } else {
                            Some(stack.clone())
                        };
                        self.level_set_with_flags(
                            lp,
                            [target.0, target.1, target.2],
                            new,
                            sunrise_world::level::flags::UPDATE_ALL_IMMEDIATE,
                        )?;
                        if !transform.sound.is_empty() {
                            self.server_play_sound_on(
                                SoundSource::Blocks.index(),
                                &transform.sound,
                                Self::center(target),
                                1.0,
                                1.0,
                            );
                        }
                        if !transform.particle.is_empty() {
                            self.transform_particle(
                                lp,
                                &transform.particle,
                                [target.0, target.1, target.2],
                            );
                        }
                        self.post_block_game_event(
                            lp,
                            "minecraft:block_change",
                            [target.0, target.1, target.2],
                            None,
                            Some(new),
                        );
                        if transform.transform_type == "copper_chest" {
                            self.transform_copper_chest_neighbour(
                                lp,
                                [target.0, target.1, target.2],
                                old,
                                &transform.particle,
                            );
                        }
                        DispenseResult::success(remaining)
                    }
                    Behavior::Unported(kind) => {
                        log::warn!(
                            "dispense behavior {kind} has no independent implementation at {pos:?}"
                        );
                        DispenseResult::stopping_failure()
                    }
                };
                terminal = result.should_stop();
                Ok(result)
            },
        )?;
        if handled_in_place {
            return Ok(ControlFlow::Break(()));
        }
        if event == FAIL {
            self.native_block_failed_dispense(
                lp,
                lp.common.lv.dim().id(),
                [pos.0, pos.1, pos.2],
                &item,
            );
        }
        if terminal {
            if suppress_feedback {
                // InsertIntoContainerDispenseBehavior overrides success and failure sound and
                // animation to no-ops, including its terminal stopping failure.
            } else if ignite_sound {
                self.after_commit(lp, After::IgniteDispenserFeedback { pos, facing });
            } else if bottle_fill_sound {
                self.after_commit(lp, After::BottleFillDispenserFeedback { pos, facing });
            } else if let Some(sound) = sound {
                self.dispenser_event(lp, 2000, pos, data_value(facing));
                self.after_commit(lp, After::OrderedProjectileSound { pos, facing, sound });
            } else {
                self.dispenser_event(lp, 2000, pos, data_value(facing));
                self.dispenser_event(lp, event, pos, 0);
            }
        } else {
            self.dispenser_event(lp, event, pos, 0);
            self.dispenser_event(lp, 2000, pos, data_value(facing));
        }
        Ok(ControlFlow::Continue(left))
    }
    /// `DispenserBlock.getDefaultDispenseMethod`: equipment, spawn eggs, or a drop.
    pub fn dispense_default_method(
        &mut self,
        lp: &mut crate::game::server_side::ServerTurn,
        pos: Pos,
        facing: Direction,
        stack: ItemStack,
    ) -> Result<Dispensed> {
        // `ItemStack.has(DataComponents.EQUIPPABLE)`: the stack's own, a removed one included.
        if equippable(self.items(), &stack).is_some() {
            let mut stack = stack;
            if self.dispense_equipment(lp, pos, facing, &mut stack) {
                return Ok((Some(stack).filter(|s| s.count > 0), CLICK));
            }
            return Ok((self.default_execute(lp, pos, facing, stack), CLICK));
        }
        let swallowable = self
            .common
            .res
            .items()
            .item_tags
            .get("minecraft:sulfur_cube_swallowable")
            .is_some_and(|t| t.contains(&*stack.item));
        if swallowable {
            let front = offset(pos, facing);
            if self.sulfur_cube_swallow(lp, front, &stack) {
                return Ok((shrink(stack), CLICK));
            }
            return Ok((self.default_execute(lp, pos, facing, stack), CLICK));
        }
        if self.is_spawn_egg(&stack) {
            return self.dispense_spawn_egg(lp, pos, facing, stack);
        }
        Ok((self.default_execute(lp, pos, facing, stack), CLICK))
    }

    // ---- entities ----

    /// Entities whose box overlaps the block at `p`, in `getEntitiesOfClass`
    /// order ([`section_order`]): players are entities of the level like any
    /// other, so they sort with the mobs and stands.
    pub(in crate::game) fn targets_at(
        &self,
        lp: &crate::game::server_side::ServerTurn,
        p: Pos,
    ) -> Vec<Target> {
        let block = block_box(p);
        let key = |at: Vec3, id: u32| (section_order(at), id);
        let view = lp.common.lv.store.view();
        let mut found: Vec<(_, Target)> = view
            .iter_bases()
            .filter(|(_, base)| !base.is_removed())
            .filter_map(|(at, base)| {
                let target = if lp.common.lv.bodies.mobs.contains(at) {
                    Target::Mob(at)
                } else if lp.common.lv.bodies.armor_stands.contains(at) {
                    Target::Stand(at)
                } else {
                    return None;
                };
                view.bounds(at)
                    .is_some_and(|b| overlaps(b, block))
                    .then(|| (key(base.position(), base.id.get()), target))
            })
            .collect();
        // `ServerLevel.getEntities`: every player placed in this level, the
        // integrated owner included (a server has no player of its own), its
        // client loaded or not (it joins the level at placeNewPlayer/respawn).
        if let Some(host) = &self.server.lan {
            let players = crate::game::server_side::players::ServerPlayersRef::new(
                &self.server.players,
                &lp.common.pl,
                &lp.pl,
            );
            found.extend(
                (host.hub.guests.iter())
                    .filter_map(|g| sunrise_sim::lan::GuestRead::of(g, &players))
                    .filter(|g| {
                        host.hub.here(lp.lv.hub_level(), g) && !g.body.death.dead && !g.spectator()
                    })
                    .filter(|g| overlaps(g.bounds(), block))
                    .map(|g| {
                        let at = g.position();
                        (
                            key(Vec3::new(at[0], at[1], at[2]), g.entity_id as u32),
                            Target::Guest(g.conn),
                        )
                    }),
            );
        }
        if let Some(v) = self.player_view(lp)
            && v.alive
            && !self.common.spectator(&lp.common)
            && overlaps(v.bounds, block)
        {
            // The local player joins before the chunks around it load their
            // entities (prepareLevels loads only saved tickets): the lowest id,
            // 0 as `own_entity_id` has it.
            found.push((key(v.position, 0), Target::Player));
        }
        found.sort_by_key(|(k, _)| *k);
        found.into_iter().map(|(_, t)| t).collect()
    }
    /// `EntityType.getYOffset(level, pos, false, box)`: [`Self::drop_offset_from`] without
    /// `movedUp`.
    pub(in crate::game::server_side) fn drop_offset(
        &self,
        lp: &crate::game::server_side::ServerTurn,
        width: f64,
        height: f64,
        p: Pos,
    ) -> f64 {
        self.drop_offset_from(lp, width, height, p, false)
    }
    /// `EntityType.getYOffset(level, pos, movedUp, box)`: the entity box set on
    /// top of the block (`setPos(x + 0.5, y + 1, z + 0.5)`) falls one block
    /// against the collision shapes overlapping that block, or, `moved_up`, two
    /// blocks against those of the block and the one under it.
    pub(in crate::game::server_side) fn drop_offset_from(
        &self,
        lp: &crate::game::server_side::ServerTurn,
        width: f64,
        height: f64,
        p: Pos,
        moved_up: bool,
    ) -> f64 {
        use sunrise_world::{
            block_collision_scan::BlockCollisionScan, collision_context::CollisionContext,
        };
        let h = width / 2.0;
        let (x, z) = (f64::from(p.0) + 0.5, f64::from(p.2) + 0.5);
        let y = f64::from(p.1) + 1.0;
        let entity = Aabb::new(
            Vec3::new(x - h, y, z - h),
            Vec3::new(x + h, y + height, z + h),
        );
        let cell = Aabb::new(
            Vec3::new(
                f64::from(p.0),
                f64::from(p.1) - if moved_up { 1.0 } else { 0.0 },
                f64::from(p.2),
            ),
            Vec3::new(
                f64::from(p.0) + 1.0,
                f64::from(p.1) + 1.0,
                f64::from(p.2) + 1.0,
            ),
        );
        let mut scene = SceneCollisions {
            world: &lp.common.lv.world,
            binding: self.common.collision,
            subject: None,
        };
        let mut amount = if moved_up { -2.0 } else { -1.0 };
        // Level.getCollisions(null, aabb): CollisionContext.empty().
        if let Ok(scan) = BlockCollisionScan::new(
            &mut scene,
            CollisionContext::empty(false),
            cell,
            false,
            1_000_000,
        ) {
            for hit in scan.flatten() {
                amount = hit
                    .shape
                    .collide(sunrise_core::geometry::Axis::Y, entity, amount);
            }
        }
        1.0 + amount
    }
    /// `EntityType.spawn(.., pos, reason, tryMoveDown, false)` for a mob.
    pub fn spawn_mob_at(
        &mut self,
        lp: &mut crate::game::server_side::ServerTurn,
        kind: &str,
        p: Pos,
        try_move_down: bool,
    ) -> Option<u32> {
        let name = if kind.contains(':') {
            kind.to_owned()
        } else {
            format!("minecraft:{kind}")
        };
        // Ender Dragons are simulated separately from `Mob` and therefore do
        // not have a mob-type registry entry for the generic dispenser path.
        if name == "minecraft:ender_dragon" {
            // `EntityType.getYOffset` uses the created entity's full 16 by 8
            // bounding box when the dispenser asks to move it down.
            let y_off = if try_move_down {
                self.drop_offset(lp, 16.0, 8.0, p)
            } else {
                0.0
            };
            let at = [
                f64::from(p.0) + 0.5,
                f64::from(p.1) + y_off,
                f64::from(p.2) + 0.5,
            ];
            return self.spawn_dragon_spawned(
                lp,
                at,
                sunrise_gameplay_common::game::creatures::SpawnSite::Finalizing(
                    sunrise_sim::mobs::spawn_rules::Reason::Dispenser,
                ),
            );
        }
        let t = self.common.res.mob_types().get(&name)?.clone();
        let y_off = if try_move_down {
            self.drop_offset(lp, t.width, t.height, p)
        } else {
            0.0
        };
        let at = [
            f64::from(p.0) + 0.5,
            f64::from(p.1) + y_off,
            f64::from(p.2) + 0.5,
        ];
        let mob = self.create_mob_reason(
            lp,
            &name,
            at,
            true,
            sunrise_gameplay_common::game::creatures::SpawnSite::Finalizing(
                sunrise_sim::mobs::spawn_rules::Reason::Dispenser,
            ),
            None,
        )?;
        Some(self.insert_spawned_mob(lp, mob)?.id)
    }
    /// `addFreshEntityWithPassengers` for a placed mob: its whole ride tree from the root vehicle (a baby zombie's chicken is created in `finalizeSpawn`), once its configuration is done.
    fn lan_add_placed_mob(&mut self, lp: &mut crate::game::server_side::ServerTurn, id: u32) {
        if self.server.lan.is_none() {
            return;
        }
        let Some(placed) = mob_key_of(lp, id) else {
            return;
        };
        let riding = lp.common.lv.store.riding();
        let root = riding.root_of(ServerOccupant::Entity(placed));
        let keys: Vec<EntityKey> = std::iter::once(root)
            .chain(riding.all_passengers_preorder(root))
            .filter_map(|o| match o {
                ServerOccupant::Entity(key) => Some(key),
                ServerOccupant::Player(_) => None,
            })
            .collect();
        self.lan_add_joined_batch(lp, &keys);
    }
    /// `Player.setItemSlot` of a dispensed piece for the player in place:
    /// `onEquipItem` plays the sound and the event; the modifiers follow.
    pub(in crate::game) fn put_on_player(
        &mut self,
        lp: &mut crate::game::server_side::ServerTurn,
        slot: Slot,
        one: &ItemStack,
    ) {
        let name = match slot.armor_index() {
            Some(i) => {
                lp.common.pl.armor[i] = Some(one.clone());
                ["head", "chest", "legs", "feet"][i]
            }
            None => {
                lp.common.pl.offhand = Some(one.clone());
                "offhand"
            }
        };
        self.player_equipped(lp, name, Some(one));
        self.apply_equipment(lp);
    }
    /// After `EntityType.spawn` / `MobBucketItem.spawn`: `mob.playAmbientSound()`.
    pub(in crate::game::server_side) fn mob_ambient(
        &mut self,
        lp: &mut crate::game::server_side::ServerTurn,
        id: u32,
    ) -> Result<()> {
        if self.dragon_spawn_ambient(lp, id) {
            return Ok(());
        }
        let Some(key) = mob_key_of(lp, id) else {
            return Ok(());
        };
        let Some(base) = lp.common.lv.store.base(key).copied() else {
            return Ok(());
        };
        let Some(synced) = lend_mob_synced(&lp.common.lv.store, key) else {
            return Ok(());
        };
        let Some(mut mob) = lp.common.lv.bodies.mobs.remove(key) else {
            return Ok(());
        };
        let mut events = Vec::new();
        {
            let mob_at = crate::game::server_side::ServerAtRef {
                g: &*self,
                lp: &*lp,
            };
            let w = mob_at.mob_world_base(&[]);
            sunrise_sim::mobs::ai::ambient_sound(&mut mob, &base, synced.read(), &w, &mut events);
        }
        lp.common.lv.bodies.mobs.insert(key, mob);
        self.handle_mob_events(lp, events)
    }
    /// A mob a bucket emptied (`MobBucketItem.spawn`): the bucket's components
    /// and entity data (`loadFromBucketTag`), then `setFromBucket(true)`, which
    /// `requiresCustomPersistence` reads, then it calls out. Only the bucket's
    /// data can make it persistent, not the spawn: `spawn_mob_at` creates a
    /// persistent mob. A tadpole's setter does nothing: its `fromBucket` is
    /// always true.
    pub fn mob_placed(
        &mut self,
        lp: &mut crate::game::server_side::ServerTurn,
        id: u32,
        stack: &ItemStack,
    ) -> Result<()> {
        let variants = world_variants!(self);
        let key = mob_key_of(lp, id);
        let lv = &mut lp.common.lv;
        let mut written = None;
        if let Some(key) = key
            && let (Some(m), Some(mut base), Some(mut synced)) = (
                lv.bodies.mobs.get_mut(key),
                lv.store.base(key).copied(),
                lend_mob_synced(&lv.store, key),
            )
        {
            m.persistent = false;
            sunrise_sim::entity_nbt::apply_item_components(m, &mut base, &mut synced, stack);
            sunrise_sim::entity_nbt::apply_item_variant_components(m, &mut synced, stack, variants);
            match m.species() {
                Species::Cod
                | Species::Salmon
                | Species::Pufferfish
                | Species::TropicalFish
                | Species::Axolotl => {
                    if let Some(species) = synced.species_mut() {
                        species.set_from_bucket(true);
                    }
                }
                Species::SulfurCube => {
                    // SulfurCube.loadFromBucketTag: its own lowercase keys, 0
                    // and false when absent, whatever `Age` the data holds.
                    let data = stack
                        .data()
                        .and_then(|c| c.other("minecraft:bucket_entity_data"));
                    let age = data.and_then(|d| sunrise_sim::save::number(d.get("age")));
                    m.extra.age = age.unwrap_or(0) as i32;
                    synced.set_age_locked(
                        data.is_some_and(|d| sunrise_sim::entity_nbt::flag(d, "age_locked")),
                    );
                    m.extra.scratch[3] = 1;
                }
                _ => {}
            }
            written = Some((key, base, synced));
        }
        if let Some((key, base, synced)) = written {
            self.settle_mob_row(lp, key, Some(&base), Some(&synced));
        }
        self.lan_add_placed_mob(lp, id);
        self.mob_ambient(lp, id)
    }
    /// `SpawnEggItemBehavior.execute`: spawn the type selected by the stack's entity data.
    pub(in crate::game::server_side) fn dispense_spawn_egg(
        &mut self,
        lp: &mut crate::game::server_side::ServerTurn,
        pos: Pos,
        facing: Direction,
        stack: ItemStack,
    ) -> Result<Dispensed> {
        self.dispense_spawn_mob_inner(lp, pos, facing, stack, false)
    }

    /// Vanilla 26.4 `SpawnMobDispenseBehavior`: failures fall through the ordered
    /// behavior list without dropping or otherwise changing the original stack.
    fn dispense_spawn_mob(
        &mut self,
        lp: &mut crate::game::server_side::ServerTurn,
        pos: Pos,
        facing: Direction,
        stack: ItemStack,
    ) -> Result<Dispensed> {
        self.dispense_spawn_mob_inner(lp, pos, facing, stack, true)
    }

    fn dispense_spawn_mob_inner(
        &mut self,
        lp: &mut crate::game::server_side::ServerTurn,
        pos: Pos,
        facing: Direction,
        stack: ItemStack,
        ordered: bool,
    ) -> Result<Dispensed> {
        let items = self.common.res.shared_items();
        let Some(data) = sunrise_sim::block_entity_item::item_entity_data(&stack, &items) else {
            if ordered {
                return Ok((Some(stack), FAIL));
            }
            // Without effective ENTITY_DATA, DispenserBlock selects the ordinary drop.
            return Ok((self.default_execute(lp, pos, facing, stack), CLICK));
        };
        if !self.common.spawn_egg_allowed(&data.kind) {
            return Ok((Some(stack), if ordered { FAIL } else { CLICK }));
        }
        let front = offset(pos, facing);
        let Some(id) = self.spawn_mob_at(lp, &data.kind, front, facing != Direction::Up) else {
            return Ok((Some(stack), if ordered { FAIL } else { CLICK }));
        };
        // EntityType.create: `finalizeSpawn` first, the egg's components after.
        let variants = world_variants!(self);
        let key = mob_key_of(lp, id);
        let lv = &mut lp.common.lv;
        let mut written = None;
        if let Some(key) = key
            && let (Some(m), Some(mut base), Some(mut synced)) = (
                lv.bodies.mobs.get_mut(key),
                lv.store.base(key).copied(),
                lend_mob_synced(&lv.store, key),
            )
        {
            // SpawnEggItemBehavior's `EntityType.spawn` never calls
            // `setPersistenceRequired`, as a spawn egg used by hand doesn't;
            // only the elder guardian's and copper golem's constructors do.
            m.persistent = matches!(m.species(), Species::ElderGuardian | Species::CopperGolem);
            sunrise_sim::entity_nbt::apply_item_components(m, &mut base, &mut synced, &stack);
            sunrise_sim::entity_nbt::apply_item_variant_components(
                m,
                &mut synced,
                &stack,
                variants,
            );
            written = Some((key, base, synced));
        }
        if let Some((key, base, synced)) = written {
            self.settle_mob_row(lp, key, Some(&base), Some(&synced));
        }
        // EntityType.updateCustomEntityTag: a configured egg
        // (`/give @s pig_spawn_egg[minecraft:entity_data={…}]`) spawns the mob
        // it describes from a dispenser too, not only from a player's hand.
        self.apply_spawn_egg_entity_data(lp, id, &data);
        self.lan_add_placed_mob(lp, id);
        self.mob_ambient(lp, id)?;
        // SpawnEggItemBehavior: the entity was placed by the dispenser.
        self.post_block_game_event(
            lp,
            "minecraft:entity_place",
            [pos.0, pos.1, pos.2],
            None,
            None,
        );
        Ok((shrink(stack), CLICK))
    }

    // ---- ProjectileDispenseBehavior ----

    pub(in crate::game::server_side) fn dispense_projectile(
        &mut self,
        lp: &mut crate::game::server_side::ServerTurn,
        pos: Pos,
        facing: Direction,
        stack: ItemStack,
    ) -> Dispensed {
        let item = stack.item.to_string();
        let s = step(facing);
        let dir = [f64::from(s[0]), f64::from(s[1]), f64::from(s[2])];
        // ProjectileItem.DispenseConfig per item: position, uncertainty, power, event.
        let (at, uncertainty, power, event) = match item.as_str() {
            "minecraft:firework_rocket" => (
                Self::dispense_position(pos, facing, 0.500_009_999_999_747_4, [0.0; 3]),
                1.0,
                0.5,
                1004,
            ),
            "minecraft:fire_charge" => (
                Self::dispense_position(pos, facing, 1.0, [0.0; 3]),
                6.666_666_5,
                1.0,
                1018,
            ),
            "minecraft:wind_charge" => (
                Self::dispense_position(pos, facing, 1.0, [0.0; 3]),
                6.666_666_5,
                1.0,
                1051,
            ),
            "minecraft:experience_bottle"
            | "minecraft:splash_potion"
            | "minecraft:lingering_potion" => (
                Self::dispense_position(pos, facing, f64::from(0.7_f32), [0.0, 0.1, 0.0]),
                3.0,
                1.375,
                LAUNCH,
            ),
            _ => (
                Self::dispense_position(pos, facing, f64::from(0.7_f32), [0.0, 0.1, 0.0]),
                6.0,
                1.1,
                LAUNCH,
            ),
        };
        self.shoot_projectile_item(lp, at, dir, &stack, power, uncertainty);
        (shrink(stack), event)
    }

    /// `ProjectileItem.asProjectile` and `Projectile.spawnProjectileUsingShoot`:
    /// one of `stack` fired from `at` along `dir`.
    pub fn shoot_projectile_item(
        &mut self,
        lp: &mut crate::game::server_side::ServerTurn,
        at: Vec3,
        dir: [f64; 3],
        stack: &ItemStack,
        power: f32,
        uncertainty: f32,
    ) {
        let item = stack.item.to_string();
        let one = ItemStack {
            count: 1,
            ..stack.clone()
        };
        if item == "minecraft:trident" {
            let mut own = sunrise_sim::save::Constructed::fresh();
            let (mut base, mut trident) = self.new_trident(lp, at, one, &mut own);
            trident.pickup = sunrise_sim::entities::arrows::Pickup::Allowed;
            trident.shoot(&mut base.velocity, &mut own.random, dir, power, uncertainty);
            base.yaw = trident.yaw;
            base.pitch = trident.pitch;
            if let Some(key) = self.spawn_trident(lp, base, trident, own.random) {
                self.lan_add_joined(lp, key);
            }
            return;
        }
        // A rocket makes its own random in `launch_angled_rocket`: the constructor's draws
        // and then the shot's spread come from that one.
        if item == "minecraft:firework_rocket" {
            self.launch_angled_rocket(lp, at, &one, None, |own| {
                let mut shot = Projectile::new(ProjectileKind::Snowball, at, None);
                let mut velocity = Vec3::ZERO;
                shot.shoot(&mut velocity, own, dir, power, uncertainty);
                velocity
            });
            return;
        }
        // Projectile.shoot spreads the shot with the projectile's own random.
        match item.as_str() {
            "minecraft:experience_bottle"
            | "minecraft:splash_potion"
            | "minecraft:lingering_potion" => {
                let mut shot =
                    crate::game::server_side::potions_server::thrown_projectile(one, at, false);
                let mut own = sunrise_sim::save::Constructed::fresh();
                let mut velocity = Vec3::ZERO;
                shot.shoot(&mut velocity, &mut own.random, dir, power, uncertainty);
                self.add_fresh_projectile(lp, shot, velocity, own);
            }
            _ => {
                let kind = match item.as_str() {
                    "minecraft:arrow" => ProjectileKind::Arrow {
                        base_damage: 2.0,
                        critical: false,
                        effect: None,
                    },
                    "minecraft:spectral_arrow" => ProjectileKind::SpectralArrow {
                        base_damage: 2.0,
                        critical: false,
                    },
                    "minecraft:tipped_arrow" => ProjectileKind::Arrow {
                        base_damage: 2.0,
                        critical: false,
                        effect: tipped_effect(stack),
                    },
                    "minecraft:fire_charge" | "minecraft:wind_charge" => {
                        // asProjectile aims with the level's random first; the
                        // shot along the facing then replaces that motion.
                        let r = lp.common.lv.world.random.get_mut();
                        let _ = (
                            r.triangle(dir[0], 0.114_85),
                            r.triangle(dir[1], 0.114_85),
                            r.triangle(dir[2], 0.114_85),
                        );
                        if item == "minecraft:wind_charge" {
                            ProjectileKind::WindCharge
                        } else {
                            ProjectileKind::SmallFireball
                        }
                    }
                    "minecraft:egg" | "minecraft:blue_egg" | "minecraft:brown_egg" => {
                        ProjectileKind::Egg
                    }
                    "minecraft:ice_ball" => ProjectileKind::IceBall,
                    _ => ProjectileKind::Snowball,
                };
                let mut shot = Projectile::new(kind, at, None);
                shot.set_egg_item(&one);
                // ArrowItem/SpectralArrowItem.asProjectile: dispensed arrows
                // may be picked up.
                if let Some(a) = shot.arrow.as_mut() {
                    a.set_item(&one);
                    a.pickup = sunrise_sim::entities::arrows::Pickup::Allowed;
                }
                let mut own = sunrise_sim::save::Constructed::fresh();
                let mut velocity = Vec3::ZERO;
                shot.shoot(&mut velocity, &mut own.random, dir, power, uncertainty);
                self.spawn_projectile(lp, shot, velocity, own, &one);
            }
        }
    }

    // ---- entities placed by items ----

    pub(in crate::game::server_side) fn dispense_armor_stand(
        &mut self,
        lp: &mut crate::game::server_side::ServerTurn,
        pos: Pos,
        facing: Direction,
        stack: ItemStack,
    ) -> Dispensed {
        let front = offset(pos, facing);
        let foot = Vec3::new(
            f64::from(front.0) + 0.5,
            f64::from(front.1),
            f64::from(front.2) + 0.5,
        );
        // EntityType.create rolls a yaw from the level random before the stack config turns it.
        let _ = lp.common.lv.world.random.get_mut().next_float();
        self.install_dispensed_stand_before_stack_config(lp, front, foot, facing, &stack);
        // PlaceArmorStandDispenseBehavior.execute calls ArmorStandItem.playSound.
        self.server_play_sound_on(
            mod_api::SoundSource::Blocks.index(),
            "minecraft:entity.armor_stand.place",
            [foot.x, foot.y, foot.z],
            0.75,
            0.8,
        );
        (shrink(stack), CLICK)
    }

    #[inline(always)]
    fn install_dispensed_stand_before_stack_config(
        &mut self,
        lp: &mut crate::game::server_side::ServerTurn,
        front: Pos,
        foot: Vec3,
        facing: Direction,
        stack: &ItemStack,
    ) {
        let id = self.take_entity_id();
        let entity_id = EntityId::new(id).expect("take_entity_id mints non-zero ids");
        let yaw = y_rot(facing);
        let (stand, uuid, random) = sunrise_sim::entities::ArmorStand::new_with_uuid(foot, yaw);
        let mut base = EntityBase::new(
            entity_id,
            mod_api::__private::entity_types::ARMOR_STAND,
            uuid,
            foot,
            DEFAULT_MAX_AIR,
        );
        base.yaw = yaw;
        lp.common
            .lv
            .world
            .modified
            .insert((front.0 >> 4, front.2 >> 4));
        let key = self.admit_new_armor_stand(lp, base, ColdBase::with_random(random), stand);
        // EntityType.appendDefaultStackConfig: the dispenser's yaw first, then
        // the item's createDefaultStackConfig with no user.
        self.apply_item_stack_config(
            lp,
            super::commands::Target::Stand(id),
            "minecraft:armor_stand",
            stack,
            false,
        );
        self.lan_add_joined(lp, key);
    }
    /// A tame donkey, mule or llama in front without a chest gets it.
    pub(in crate::game::server_side) fn dispense_chest(
        &mut self,
        lp: &mut crate::game::server_side::ServerTurn,
        pos: Pos,
        facing: Direction,
        stack: ItemStack,
        drop_on_failure: bool,
    ) -> Dispensed {
        let front = offset(pos, facing);
        for target in self.targets_at(lp, front) {
            let Target::Mob(key) = target else { continue };
            let Some(m) = lp.common.lv.bodies.mobs.get(key) else {
                continue;
            };
            let Some(synced) = mob_synced_ref(&lp.common.lv.store, key) else {
                continue;
            };
            let species = m.species();
            if sunrise_sim::mobs::equine::is_chested(species)
                && synced.alive()
                && m.extra.tame
                && synced
                    .species()
                    .and_then(|species| species.chested())
                    .is_some_and(|chested| !chested)
            {
                self.with_mob_synced(lp, key, |w| {
                    if let Some(species) = w.species_mut() {
                        species.set_chested(true);
                    }
                });
                let sound = match species {
                    Species::Mule => "minecraft:entity.mule.chest",
                    Species::Llama | Species::TraderLlama => "minecraft:entity.llama.chest",
                    _ => "minecraft:entity.donkey.chest",
                };
                let r = lp.common.lv.world.random.get_mut();
                let pitch = (r.next_float() - r.next_float()) * 0.2 + 1.0;
                self.server_play_sound_on(
                    mod_api::SoundSource::Blocks.index(),
                    sound,
                    Self::center(front),
                    1.0,
                    pitch,
                );
                set_success("chest", true);
                return (shrink(stack), CLICK);
            }
        }
        if drop_on_failure {
            (
                self.default_execute(lp, pos, facing, stack),
                optional_event("chest"),
            )
        } else {
            (Some(stack), FAIL)
        }
    }
    /// `BoatDispenseItemBehavior`.
    fn dispense_spawn_failure(
        &mut self,
        lp: &mut crate::game::server_side::ServerTurn,
        pos: Pos,
        facing: Direction,
        stack: ItemStack,
        drop_on_failure: bool,
    ) -> Dispensed {
        if drop_on_failure {
            (
                self.dispense_default_in_level(lp, pos, facing, stack),
                CLICK,
            )
        } else {
            (Some(stack), FAIL)
        }
    }

    pub(in crate::game::server_side) fn dispense_boat(
        &mut self,
        lp: &mut crate::game::server_side::ServerTurn,
        pos: Pos,
        facing: Direction,
        stack: ItemStack,
        drop_on_failure: bool,
    ) -> Dispensed {
        if sunrise_gameplay_common::game::boats_common::registered_boat_item(
            &stack.item,
            self.common.res.items(),
        )
        .is_none()
        {
            return Self::dispense_spawn_failure(self, lp, pos, facing, stack, drop_on_failure);
        }
        let Some(entity_type) = self.common.res.items().vehicle_entity_data_type(&stack) else {
            return Self::dispense_spawn_failure(self, lp, pos, facing, stack, drop_on_failure);
        };
        let Some((wood, chest)) = sunrise_gameplay_common::game::boats_common::registered_boat(
            &entity_type,
            &self.common.res.items().component_registry,
        ) else {
            return Self::dispense_spawn_failure(self, lp, pos, facing, stack, drop_on_failure);
        };
        let wood = wood.to_owned();
        let front = offset(pos, facing);
        let s = step(facing);
        let c = Self::center(pos);
        // Boat width 1.375.
        let outside = 0.5625 + 1.375 / 2.0;
        let (x, y, z) = (
            c[0] + f64::from(s[0]) * outside,
            c[1] + f64::from(s[1]) * f64::from(1.125f32),
            c[2] + f64::from(s[2]) * outside,
        );
        let below = (front.0, front.1 - 1, front.2);
        let y_offset = if self.water_at(lp, front) {
            1.0
        } else if self.common.res.facts().is_air(self.block_at(lp, front))
            && self.water_at(lp, below)
        {
            0.0
        } else {
            return Self::dispense_spawn_failure(self, lp, pos, facing, stack, drop_on_failure);
        };
        let at = Vec3::new(x, y + y_offset, z);
        let mut boat =
            sunrise_gameplay_common::game::boats_common::Boat::new(wood.into(), at, y_rot(facing));
        if chest {
            boat = boat.with_chest();
        }
        let id = self.take_entity_id();
        let entity_id = EntityId::new(id).expect("take_entity_id mints non-zero ids");
        let uuid = self.mob_uuid(lp, id);
        let (kind, yaw) = (boat.entity_type(), boat.yaw);
        let mut base = EntityBase::new(entity_id, boat.kind(), uuid, at, DEFAULT_MAX_AIR);
        base.yaw = yaw;
        lp.common
            .lv
            .world
            .modified
            .insert((front.0 >> 4, front.2 >> 4));
        let key = self.admit_new_boat(lp, base, ColdBase::new(), boat);
        // BoatDispenseItemBehavior: createDefaultStackConfig with no user,
        // then setYRot(direction.toYRot()).
        self.apply_item_stack_config(lp, super::commands::Target::Boat(id), &kind, &stack, false);
        self.set_boat_yaw(lp, id, yaw);
        self.lan_add_joined(lp, key);
        if self.server.serving.is_some() || self.common.options.dedicated.is_some() {
            self.native_vehicle_create(lp, &kind, [at.x, at.y, at.z]);
        }
        (shrink(stack), CLICK)
    }
    /// `MinecartDispenseItemBehavior`.
    pub(in crate::game::server_side) fn dispense_minecart(
        &mut self,
        lp: &mut crate::game::server_side::ServerTurn,
        pos: Pos,
        facing: Direction,
        stack: ItemStack,
        drop_on_failure: bool,
    ) -> Dispensed {
        if super::minecarts::CartKind::from_id(&stack.item)
            .is_none_or(|k| k == super::minecarts::CartKind::Spawner)
        {
            return Self::dispense_spawn_failure(self, lp, pos, facing, stack, drop_on_failure);
        }
        let Some(entity_type) = self.common.res.items().vehicle_entity_data_type(&stack) else {
            return Self::dispense_spawn_failure(self, lp, pos, facing, stack, drop_on_failure);
        };
        let Some(kind) = super::minecarts::CartKind::from_id(&entity_type) else {
            return Self::dispense_spawn_failure(self, lp, pos, facing, stack, drop_on_failure);
        };
        let s = step(facing);
        let c = Self::center(pos);
        let (x, base_y, z) = (
            c[0] + f64::from(s[0]) * 1.125,
            c[1].floor() + f64::from(s[1]),
            c[2] + f64::from(s[2]) * 1.125,
        );
        let front = offset(pos, facing);
        let y_offset = if let Some(rail) = self.rail(lp, None, front.0, front.1, front.2) {
            if rail.shape.is_slope() { 0.6 } else { 0.1 }
        } else {
            if !self.common.res.facts().is_air(self.block_at(lp, front)) {
                return Self::dispense_spawn_failure(self, lp, pos, facing, stack, drop_on_failure);
            }
            let below = (front.0, front.1 - 1, front.2);
            let Some(rail) = self.rail(lp, None, below.0, below.1, below.2) else {
                return Self::dispense_spawn_failure(self, lp, pos, facing, stack, drop_on_failure);
            };
            if facing != Direction::Down && rail.shape.is_slope() {
                -0.4
            } else {
                -0.9
            }
        };
        let at = Vec3::new(x, base_y + y_offset, z);
        let id = self.take_entity_id();
        let base = EntityBase::new(
            EntityId::new(id).expect("take_entity_id mints non-zero ids"),
            sunrise_gameplay_common::game::minecarts::cart_key(kind),
            sunrise_sim::save::random_uuid(),
            at,
            DEFAULT_MAX_AIR,
        );
        let cold = ColdBase::with_random(sunrise_core::random::EntityRandom::own(
            sunrise_level::random_source::entity(),
        ));
        lp.common
            .lv
            .world
            .modified
            .insert((front.0 >> 4, front.2 >> 4));
        let key = self.admit_new_cart(lp, base, cold, super::minecarts::Minecart::new(kind, at));
        // AbstractMinecart.createMinecart: createDefaultStackConfig with no user.
        self.apply_item_stack_config(
            lp,
            super::commands::Target::Cart(id),
            kind.id(),
            &stack,
            false,
        );
        self.lan_add_joined(lp, key);
        if self.server.serving.is_some() || self.common.options.dedicated.is_some() {
            self.native_vehicle_create(lp, kind.id(), [at.x, at.y, at.z]);
        }
        (shrink(stack), CLICK)
    }

    // ---- buckets ----

    /// The empty bucket: `BucketPickup.pickupBlock`.
    pub(in crate::game::server_side) fn dispense_empty_bucket(
        &mut self,
        lp: &mut crate::game::server_side::ServerTurn,
        pos: Pos,
        facing: Direction,
        stack: ItemStack,
    ) -> Result<Dispensed> {
        let target = Self::pos_of(offset(pos, facing));
        let picked = self.with_level(lp, |b, level, ticks| {
            b.bucket_pickup(level, ticks, target, false)
        });
        self.server_process_level_events(lp)?;
        match picked {
            Some(filled) => {
                self.post_block_game_event(
                    lp,
                    "minecraft:fluid_pickup",
                    [target.x, target.y, target.z],
                    None,
                    None,
                );
                let filled = ItemStack::new(filled, 1);
                Ok((
                    self.consume_with_remainder(lp, pos, facing, stack, filled),
                    CLICK,
                ))
            }
            None => Ok((self.default_execute(lp, pos, facing, stack), CLICK)),
        }
    }

    // ---- fire, bone meal and TNT ----

    pub(in crate::game::server_side) fn dispense_flint_and_steel(
        &mut self,
        lp: &mut crate::game::server_side::ServerTurn,
        pos: Pos,
        facing: Direction,
        stack: ItemStack,
    ) -> Result<Dispensed> {
        let target = offset(pos, facing);
        let target_pos = Self::pos_of(target);
        let name = self.dispenser_block_name(lp, target);
        let mut success = true;
        // tryIgniteExplosiveEntities: the first sulfur cube that can explode is primed.
        let cube = self
            .targets_at(lp, target)
            .into_iter()
            .find_map(|t| match t {
                Target::Mob(key) => {
                    let m = lp.common.lv.bodies.mobs.get(key)?;
                    let synced = mob_synced_ref(&lp.common.lv.store, key)?;
                    (m.species() == Species::SulfurCube
                        && synced.alive()
                        && !sulfur_cube::primed(m)
                        && sulfur_cube::archetype(m).is_some_and(|a| a.explosion.is_some()))
                    .then_some(key)
                }
                _ => None,
            });
        if let Some(key) = cube {
            // IgniteDispenseBehavior.tryIgniteExplosiveEntities -> SulfurCube.primeTime(false):
            // only returns true (consuming durability and playing success) when TNT_EXPLODES is on
            // and the cube is actually primed; otherwise fall through to block ignition.
            let lv = &mut lp.common.lv;
            if self
                .common
                .ui
                .rules
                .bool_at(sunrise_game_data::gamerules::vanilla::TNT_EXPLODES)
                && let (Some(m), Some(mut base), Some(synced)) = (
                    lv.bodies.mobs.get_mut(key),
                    lv.store.base(key).copied(),
                    mob_synced_ref(&lv.store, key),
                )
                && sulfur_cube::prime(m, &mut base, synced, false)
            {
                // primeTime's sound and PRIME_FUSE, which the priming queued.
                let events = std::mem::take(&mut m.outbox);
                self.commit_base(lp, key, &base);
                self.handle_mob_events(lp, events)?;
                return Ok((self.hurt_and_break(lp, stack, 1), CLICK));
            }
        }
        // getToolModifiedState(FIRESTARTER_LIGHT) on a hit at the target's centre, from the
        // dispenser's side, with no player, asked only where no fire can be placed.
        let hit = super::Hit {
            pos: [target.0, target.1, target.2],
            face: facing.opposite().normal(),
            point: [
                f64::from(target.0) + 0.5,
                f64::from(target.1) + 0.5,
                f64::from(target.2) + 0.5,
            ],
            inside: false,
        };
        if self.with_level(lp, |b, level, ticks| {
            b.fire_can_be_placed_at(level, ticks, target_pos, facing)
        }) {
            if !self.native_block_ignite_allowed(lp, target_pos, "flint_and_steel") {
                return Ok((Some(stack), CLICK));
            }
            let fire = self.with_level(lp, |b, level, ticks| {
                b.fire_state_for(level, ticks, target_pos)
            });
            self.level_set(lp, [target.0, target.1, target.2], fire)?;
            self.post_block_game_event(
                lp,
                "minecraft:block_place",
                [target.0, target.1, target.2],
                None,
                None,
            );
        } else if let Some(lit) = self.fire_starter_lit(lp, &hit, &stack, false)? {
            self.level_set(lp, [target.0, target.1, target.2], lit)?;
            self.post_block_game_event(
                lp,
                "minecraft:block_change",
                [target.0, target.1, target.2],
                None,
                None,
            );
        } else if &*name == "minecraft:tnt" {
            if self
                .common
                .ui
                .rules
                .bool_at(sunrise_game_data::gamerules::vanilla::TNT_EXPLODES)
                && self.tnt_prime_allowed(lp, target_pos)
            {
                self.spawn_primed_tnt(lp, target_pos, false, None, None);
                self.with_level(lp, |b, level, ticks| {
                    b.remove_block(level, ticks, target_pos, false)
                });
                self.server_process_level_events(lp)?;
            } else {
                success = false;
            }
        } else {
            success = false;
        }
        let event = if success { CLICK } else { FAIL };
        if success {
            return Ok((self.hurt_and_break(lp, stack, 1), event));
        }
        Ok((Some(stack), event))
    }
    pub(in crate::game::server_side) fn dispense_bone_meal(
        &mut self,
        lp: &mut crate::game::server_side::ServerTurn,
        pos: Pos,
        facing: Direction,
        mut stack: ItemStack,
    ) -> Result<Dispensed> {
        let target = offset(pos, facing);
        let target_pos = Self::pos_of(target);
        let ask = self.bonemeal(lp, target_pos, false, &mut stack);
        let grown = self.with_level(lp, |b, level, ticks| {
            ask.crop
                .unwrap_or_else(|| b.grow_crop(level, ticks, target_pos, ask.check))
                || b.grow_water_plant(level, ticks, target_pos, None)
        });
        if grown {
            lp.common
                .lv
                .level_events
                .push(sunrise_world::level::LevelEvent::LevelEvent {
                    id: 1505,
                    pos: target_pos,
                    data: 15,
                    source: None,
                });
        }
        self.server_process_level_events(lp)?;
        // A canceled `BonemealEvent` that succeeded uses none of the meal.
        let left = if grown && ask.crop != Some(true) {
            shrink(stack)
        } else {
            (stack.count > 0).then_some(stack)
        };
        Ok((left, if grown { CLICK } else { FAIL }))
    }

    // ---- blocks placed by dispensers ----

    pub(in crate::game::server_side) fn dispense_wither_skull(
        &mut self,
        lp: &mut crate::game::server_side::ServerTurn,
        pos: Pos,
        facing: Direction,
        stack: ItemStack,
        drop_on_failure: bool,
    ) -> Result<Dispensed> {
        let target = offset(pos, facing);
        let free = self.common.res.facts().is_air(self.block_at(lp, target))
            && target.1 >= lp.common.lv.world.bottom_y() + 2
            && self.common.ui.difficulty != 0
            && self.can_build_wither(lp, target);
        if free {
            let rotation = match facing {
                Direction::Up | Direction::Down => 0,
                other => {
                    // RotationSegment.convertToSegment: the 2D data value * 4.
                    (match other {
                        Direction::South => 0,
                        Direction::West => 1,
                        Direction::North => 2,
                        _ => 3,
                    }) * 4
                }
            };
            let skull = self
                .common
                .pack
                .assets
                .registry
                .default_state("minecraft:wither_skeleton_skull")
                .and_then(|s| {
                    self.common
                        .with_props(s, &[("rotation", &rotation.to_string())])
                });
            if let Some(skull) = skull {
                self.level_set(lp, [target.0, target.1, target.2], skull)?;
                if let Some(entity) = BlockEntity::for_block("minecraft:wither_skeleton_skull") {
                    lp.common.lv.world.block_entities.insert(target, entity);
                }
                self.post_block_game_event(
                    lp,
                    "minecraft:block_place",
                    [target.0, target.1, target.2],
                    None,
                    None,
                );
                self.check_wither_spawn(lp, [target.0, target.1, target.2])?;
                return Ok((shrink(stack), CLICK));
            }
        }
        if drop_on_failure {
            let mut stack = stack;
            let equipped = self.dispense_equipment(lp, pos, facing, &mut stack);
            Ok((
                Some(stack).filter(|s| s.count > 0),
                if equipped { CLICK } else { FAIL },
            ))
        } else {
            Ok((Some(stack), FAIL))
        }
    }
    /// `WitherSkullBlock.getOrCreateWitherBase().find(level, pos)`: a soul
    /// sand T for the skull row, in any orientation.
    pub(in crate::game::server_side) fn can_build_wither(
        &self,
        lp: &crate::game::server_side::ServerTurn,
        head: Pos,
    ) -> bool {
        self.find_wither_pattern(
            lp,
            sunrise_sim::block_pattern::WITHER_BASE,
            [head.0, head.1, head.2],
            lp.common.lv.world.block(head.0, head.1, head.2),
        )
        .is_some()
    }
    pub(in crate::game::server_side) fn dispense_carved_pumpkin(
        &mut self,
        lp: &mut crate::game::server_side::ServerTurn,
        pos: Pos,
        facing: Direction,
        stack: ItemStack,
    ) -> Result<Dispensed> {
        let target = offset(pos, facing);
        if self.common.res.facts().is_air(self.block_at(lp, target))
            && self.can_spawn_golem(lp, [target.0, target.1, target.2])
        {
            if let Some(pumpkin) = self
                .common
                .pack
                .assets
                .registry
                .default_state("minecraft:carved_pumpkin")
            {
                let head = [target.0, target.1, target.2];
                self.set_golem_head(lp, head, pumpkin)?;
                self.post_block_game_event(lp, "minecraft:block_place", head, None, None);
            }
            return Ok((shrink(stack), CLICK));
        }
        let mut stack = stack;
        let equipped = self.dispense_equipment(lp, pos, facing, &mut stack);
        Ok((
            Some(stack).filter(|s| s.count > 0),
            if equipped { CLICK } else { FAIL },
        ))
    }
    /// Vanilla's `DirectionalPlaceContext`, used by block and shulker-box dispense behaviors.
    pub(in crate::game::server_side) fn directional_place_context(
        front: Pos,
        facing: Direction,
        below_empty: bool,
        item: String,
    ) -> PlaceContext {
        let clicked_face = if below_empty { facing } else { Direction::Up };
        PlaceContext {
            clicked_pos: Self::pos_of(front),
            face: clicked_face,
            hit: Vec3::new(
                f64::from(front.0) + 0.5,
                f64::from(front.1),
                f64::from(front.2) + 0.5,
            ),
            inside: false,
            source: PlacementSource::Directional { direction: facing },
            item,
            can_use_game_master_blocks: false,
        }
    }
    /// `ShulkerBoxDispenseBehavior`: place it like a `DirectionalPlaceContext`.
    pub(in crate::game::server_side) fn dispense_shulker_box(
        &mut self,
        lp: &mut crate::game::server_side::ServerTurn,
        pos: Pos,
        facing: Direction,
        stack: ItemStack,
    ) -> Result<Dispensed> {
        let front = offset(pos, facing);
        let below_empty = self
            .common
            .res
            .facts()
            .is_air(self.block_at(lp, (front.0, front.1 - 1, front.2)));
        let ctx =
            Self::directional_place_context(front, facing, below_empty, stack.item.to_string());
        // DirectionalPlaceContext places at the front block or nowhere. A shulker box is
        // neither a slab nor snow, so `canPlace` always has an answer here.
        if self.with_level(lp, |b, level, ticks| {
            b.directional_can_place(level, ticks, &ctx)
        }) != Ok(true)
        {
            return Ok((Some(stack), FAIL));
        }
        if self.place_item_block(lp, &ctx, false, &stack)?.is_none() {
            self.server_process_level_events(lp)?;
            return Ok((Some(stack), FAIL));
        }
        self.server_process_level_events(lp)?;
        Ok((shrink(stack), CLICK))
    }

    // ---- bottles, glowstone, shears, brush, honeycomb ----

    pub(in crate::game::server_side) fn dispense_glass_bottle(
        &mut self,
        lp: &mut crate::game::server_side::ServerTurn,
        pos: Pos,
        facing: Direction,
        stack: ItemStack,
        drop_on_failure: bool,
    ) -> Result<Dispensed> {
        let target = offset(pos, facing);
        let state = self.block_at(lp, target);
        let name = self.dispenser_block_name(lp, target);
        let honey = self
            .common
            .prop(state, "honey_level")
            .and_then(|v| v.parse::<i32>().ok());
        if self.in_block_tag("minecraft:beehives", &name)
            && let Some(level) = honey
            && level >= 5
        {
            // releaseBeesAndResetHoneyLevel.
            if let Some(reset) = self.common.with_props(state, &[("honey_level", "0")]) {
                self.level_set(lp, [target.0, target.1, target.2], reset)?;
            }
            self.dispenser_empty_hive(lp, target, state);
            let bottle = ItemStack::new("minecraft:honey_bottle", 1);
            self.post_block_game_event(
                lp,
                "minecraft:fluid_pickup",
                [pos.0, pos.1, pos.2],
                None,
                None,
            );
            return Ok((
                self.consume_with_remainder(lp, pos, facing, stack, bottle),
                CLICK,
            ));
        }
        if self.water_at(lp, target) {
            let water = ItemStack::new("minecraft:potion", 1).with_potion("minecraft:water");
            self.post_block_game_event(
                lp,
                "minecraft:fluid_pickup",
                [pos.0, pos.1, pos.2],
                None,
                None,
            );
            return Ok((
                self.consume_with_remainder(lp, pos, facing, stack, water),
                CLICK,
            ));
        }
        Ok(if drop_on_failure {
            (self.default_execute(lp, pos, facing, stack), FAIL)
        } else {
            (Some(stack), FAIL)
        })
    }
    pub(in crate::game::server_side) fn dispense_shears(
        &mut self,
        lp: &mut crate::game::server_side::ServerTurn,
        pos: Pos,
        facing: Direction,
        stack: ItemStack,
    ) -> Result<Dispensed> {
        let target = offset(pos, facing);
        let sheared =
            self.shear_beehive(lp, target, &stack)? || self.shear_entity(lp, target, &stack)?;
        if sheared {
            return Ok((self.hurt_and_break(lp, stack, 1), CLICK));
        }
        Ok((Some(stack), FAIL))
    }
    /// The bees of a hive a dispenser harvested come out (`BEE_RELEASED`:
    /// not at night nor in the rain), through the front of its old state.
    pub(in crate::game) fn dispenser_empty_hive(
        &mut self,
        lp: &mut crate::game::server_side::ServerTurn,
        target: Pos,
        old: BlockStateId,
    ) {
        let facing = self.common.prop(old, "facing");
        self.empty_hive(
            lp,
            [target.0, target.1, target.2],
            sunrise_sim::beehive::facing_step(facing.as_deref()),
            sunrise_sim::beehive::Release::BeeReleased,
        );
    }
    /// `LootTable.getRandomItems` of `table` in the context of `parent`: the
    /// draws come from `parent`'s server random sequence when it names one (a
    /// nested `loot_table` entry shares its parent's context), else the level's.
    pub(in crate::game) fn sequence_loot(
        &mut self,
        lp: &mut crate::game::server_side::ServerTurn,
        parent: &str,
        table: &str,
        held: Option<&ItemStack>,
    ) -> Vec<ItemStack> {
        let Some(level) = level_id_for_loan(self, lp) else {
            log::error!("loot {table}: the level is not loaded");
            return Vec::new();
        };
        let mut scope = match LevelLoanScope::<RandomLoan>::open(&mut *self, lp, level) {
            Ok(scope) => scope,
            Err(error) => {
                log::error!("loot {table}: the level random cannot be lent: {error:?}");
                return Vec::new();
            }
        };
        let rolled = scope.run(|game, lp, loan| {
            let mut operands = loot_operands(game, &*lp)?;
            let items = operands.items;
            let generation = items.loot_generation();
            let Some(id) = Identifier::parse(table)
                .ok()
                .and_then(|id| generation.table_id(&id))
            else {
                return Some(Ok(Vec::new()));
            };
            let sequence = Identifier::parse(parent)
                .ok()
                .and_then(|parent| generation.table_id(&parent))
                .and_then(|parent| generation.table(parent).random_sequence());
            let set = if held.is_some() {
                ParamSet::default().with(LootParam::Tool)
            } else {
                ParamSet::default()
            };
            let facts = LootFacts {
                set,
                origin: None,
                this: None,
                interacting: None,
                target: None,
                attacker: None,
                direct_attacker: None,
                last_damage_player: None,
                damage: None,
                tool: held.map(|held| held as &dyn LootToolAccess),
                tool_extra: held.map(|held| held as &dyn LootAbilityTool),
                explosion_radius: None,
                block: None,
                enchantment_level: None,
                enchantment_active: None,
                container: None,
                luck: 0.0,
            };
            let (reads, mut pool, mut effects, caps) = operands.split();
            let stream: &mut dyn sunrise_world::loot::roll_random::RollRandom = match sequence {
                Some(sequence) => pool.sequence(sequence),
                None => &mut loan.random,
            };
            Some(
                eval::roll_root(
                    generation,
                    id,
                    LootStreams::Given(stream),
                    LootOps {
                        facts: &facts,
                        reads: &reads,
                        items: &caps,
                        dynamic: None,
                        effects: &mut effects,
                    },
                )
                .map(|rolled| rolled.stacks),
            )
        });
        if let Err(fault) = scope.finish() {
            log::error!("loot {table}: the level random was not restored: {fault:?}");
        }
        match rolled {
            Ok(Some(Ok(stacks))) => stacks,
            Ok(Some(Err(error))) => {
                log::error!("loot {table}: {error}");
                Vec::new()
            }
            Ok(None) => {
                log::error!("loot {table}: the world's loot tables are not loaded");
                Vec::new()
            }
            Err(fault) => {
                log::error!("loot {table}: the level random is not lent: {fault:?}");
                Vec::new()
            }
        }
    }
    /// `Entity.spawnAtLocation(level, stack, offset)`: an item at the entity's
    /// feet plus the offset, moving as `new ItemEntity` makes it.
    pub fn spawn_at_location(
        &mut self,
        lp: &mut crate::game::server_side::ServerTurn,
        at: Vec3,
        y_offset: f64,
        stack: ItemStack,
    ) -> [f64; 3] {
        self.spawn_item_own(lp, stack, [at.x, at.y + y_offset, at.z], 10)
    }
    /// `MushroomCow.shear`: `player` is who sheared it, none for a dispenser.
    pub(in crate::game) fn shear_mooshroom(
        &mut self,
        lp: &mut crate::game::server_side::ServerTurn,
        key: EntityKey,
        player: Option<u128>,
        tool: &ItemStack,
    ) {
        let Some(old) = lp.common.lv.bodies.mobs.get(key).cloned() else {
            return;
        };
        let Some((at, old_id)) = lp
            .common
            .lv
            .store
            .base(key)
            .map(|base| (base.position(), base.id.get()))
        else {
            return;
        };
        let height = f64::from(old.height());
        let table = if old.extra.variant == 1 {
            "minecraft:shearing/mooshroom/brown"
        } else {
            "minecraft:shearing/mooshroom/red"
        };
        // shear: level.playSound(null, this, MOOSHROOM_SHEAR, source, 1, 1),
        // PLAYERS for a player's shears and BLOCKS for a dispenser's.
        let source = if player.is_some() {
            SoundSource::Players
        } else {
            SoundSource::Blocks
        };
        let shear = LevelSound::new(
            "minecraft:entity.mooshroom.shear",
            [at.x, at.y, at.z],
            1.0,
            1.0,
        )
        .in_source(source);
        self.play_bound_sound(shear, old_id, None);
        self.convert_to(
            lp,
            key,
            &old,
            "minecraft:cow",
            sunrise_sim::mobs::conversion::Params {
                keep_equipment: false,
                preserve_can_pick_up_loot: false,
            },
            false,
            |game, lp, _| {
                game.mooshroom_shear_puff(lp, [at.x, at.y, at.z], height);
                let mut drops =
                    game.sequence_loot(lp, "minecraft:shearing/mooshroom", table, Some(tool));
                game.native_use_drops(
                    lp,
                    table,
                    [at.x, at.y, at.z],
                    None,
                    Some((old_id, "minecraft:mooshroom")),
                    player,
                    Some(tool),
                    &mut drops,
                );
                for stack in drops {
                    for _ in 0..stack.count {
                        game.spawn_item_own(
                            lp,
                            ItemStack {
                                count: 1,
                                ..stack.clone()
                            },
                            [at.x, at.y + height, at.z],
                            0,
                        );
                    }
                }
            },
        );
    }
}

#[cfg(any(test, feature = "test-support"))]
pub mod tests {
    #[allow(unused_imports)]
    use super::*;
    #[allow(unused_imports)]
    use sunrise_sim::mobs::Mob;

    #[cfg(test)]
    fn mob_keys(lp: &crate::game::server_side::ServerTurn) -> Vec<EntityKey> {
        lp.common
            .lv
            .bodies
            .mobs
            .iter()
            .map(|(key, _)| key)
            .collect()
    }

    #[cfg(test)]
    #[test]
    #[ignore = "daily"]
    fn a_dispenser_keeps_the_egg_if_its_type_cannot_spawn_in_peaceful() {
        use crate::game::server_side::creatures_server::peaceful_fixture;
        use {
            sunrise_gameplay_common::game::execution_role::ExecutionRole,
            sunrise_gameplay_common::game::server_side::commands::peaceful_tests,
        };

        peaceful_fixture::with_types(ExecutionRole::IntegratedServer, |game| {
            game.with_turn(|game, lp| {
                let egg = peaceful_tests::trader_egg();
                let dispense =
                    |game: &mut crate::game::ServerGame<'_>,
                     lp: &mut crate::game::server_side::ServerTurn| {
                        game.dispense_spawn_egg(lp, (4, 64, 4), Direction::Up, egg.clone())
                            .unwrap()
                            .0
                    };
                assert_eq!(dispense(game, lp).unwrap().count, 1);
                assert!(mob_keys(lp).is_empty());
                game.set_difficulty_forced(lp, 2);
                assert!(dispense(game, lp).is_none());
                let mobs = mob_keys(lp);
                assert_eq!(mobs.len(), 1);
                assert_eq!(
                    lp.common.lv.bodies.mobs.get(mobs[0]).unwrap().kind.id,
                    peaceful_tests::TRADER
                );
            });
        });
    }

    /// One scene per dispense, three blocks apart: a dispenser at (5, 64, 2 + 3 row) facing east,
    /// and in front a zombie that picks up loot (id 10 + row) and an armour stand (id 20 + row),
    /// the zombie first. Dispenses `stack` and answers whether the dispenser equipped it, the
    /// zombie's slot that took it, whether the stand took it, and where the two stand.
    pub fn dress(
        game: &mut crate::game::ServerGame<'_>,
        lp: &mut crate::game::server_side::ServerTurn,
        row: u32,
        stack: ItemStack,
    ) -> (bool, Option<Slot>, bool, [f64; 3]) {
        use sunrise_core::geometry::Vec3;
        (lp.common.lv.world.chunks)
            .insert((0, 0), Arc::new(sunrise_level::chunk::Chunk::empty(0, 0)));
        let kind = game
            .common
            .res
            .mob_types()
            .get("minecraft:zombie")
            .unwrap()
            .clone();
        let z = 2 + 3 * row as i32;
        let at = Vec3::new(6.5, 64.0, f64::from(z) + 0.5);
        let mut zombie_base = EntityBase::new(
            EntityId::new(10 + row).unwrap(),
            kind.type_key,
            [0, 0, 0, 10 + row as i32],
            at,
            DEFAULT_MAX_AIR,
        );
        zombie_base.yaw = 0.0;
        let mut zombie = sunrise_sim::mobs::Mob::new(kind, 0.0);
        zombie.extra.pick_up_loot = true;
        let zombie_key = game.admit_new_mob(lp, zombie_base, ColdBase::new(), zombie);
        let (stand, uuid, random) = sunrise_sim::entities::ArmorStand::new_with_uuid(at, 0.0);
        let stand_base = EntityBase::new(
            EntityId::new(20 + row).unwrap(),
            mod_api::__private::entity_types::ARMOR_STAND,
            uuid,
            at,
            DEFAULT_MAX_AIR,
        );
        let stand_key =
            game.admit_new_armor_stand(lp, stand_base, ColdBase::with_random(random), stand);
        let mut stack = stack;
        let done = game.dispense_equipment(lp, (5, 64, z), Direction::East, &mut stack);
        let zombie = lp.common.lv.bodies.mobs.get(zombie_key).unwrap();
        let worn = [Slot::Head, Slot::Chest, Slot::Legs, Slot::Feet]
            .into_iter()
            .find(|slot| mob_slot_item(zombie, *slot).is_some());
        let stand = lp.common.lv.bodies.armor_stands.get(stand_key).unwrap();
        (
            done,
            worn,
            stand.equipment.iter().any(Option::is_some),
            [at.x, at.y, at.z],
        )
    }

    #[allow(unused_imports)]
    use std::sync::{Arc, atomic::AtomicI32, mpsc};
    #[allow(unused_imports)]
    use sunrise_protocol::packets::configuration::ClientInformation;
    #[allow(unused_imports)]
    use sunrise_sim::lan::{Joined, NetConfig, PlayerSender, guest::Guest, hub::HubConfig};

    pub fn dispense_at_guest(
        game: &mut crate::game::ServerGame<'_>,
        lp: &mut crate::game::server_side::ServerTurn,
        item: &str,
    ) -> (bool, u32) {
        let mut stack = ItemStack::new(item, 2);
        // The dispenser sits one block over the guest's feet, facing down.
        let done = game.dispense_equipment(lp, (8, 201, 8), Direction::Down, &mut stack);
        (done, stack.count)
    }

    #[cfg(test)]
    /// `SectionPos.asLong` packs z (22 bits) over y (20 bits) under a fixed x,
    /// and the section set is sorted as longs: z -1 packs as 0x3FFFFF << 20,
    /// above z 0's 0; y -1 at z 0 packs as 0xFFFFF, below z 1's 1 << 20.
    #[test]
    fn sections_sort_as_their_packed_keys() {
        use sunrise_core::geometry::Vec3;
        let at = |x: f64, y: f64, z: f64| super::section_order(Vec3::new(x, y, z));
        assert!(at(0.0, 0.0, -1.0) > at(0.0, 0.0, 0.0));
        assert!(at(0.0, -1.0, 0.0) < at(0.0, 0.0, 16.0));
        assert!(at(0.0, -1.0, 0.0) > at(0.0, 0.0, 0.0));
        // x is the outer loop, ascending as a signed coordinate.
        assert!(at(-1.0, 0.0, 0.0) < at(0.0, 0.0, 0.0));
        assert!(at(15.9, 0.0, 0.0) < at(16.0, 0.0, 0.0));
    }

    #[cfg(test)]
    #[test]
    fn shulker_box_dispenser_builds_directional_place_context() {
        use sunrise_core::{geometry::Vec3, position::BlockPos};
        for facing in Direction::ALL {
            let over_air = crate::game::ServerGame::directional_place_context(
                (10, 64, 5),
                facing,
                true,
                "minecraft:shulker_box".into(),
            );
            assert_eq!(over_air.clicked_pos, BlockPos::new(10, 64, 5));
            assert_eq!(over_air.face, facing);
            assert_eq!(over_air.hit, Vec3::new(10.5, 64.0, 5.5));
            assert!(!over_air.inside);
            assert_eq!(
                over_air.source,
                super::PlacementSource::Directional { direction: facing }
            );
            assert_eq!(over_air.item, "minecraft:shulker_box");
            assert!(!over_air.can_use_game_master_blocks);

            let over_solid = crate::game::ServerGame::directional_place_context(
                (10, 64, 5),
                facing,
                false,
                "minecraft:shulker_box".into(),
            );
            assert_eq!(over_solid.face, Direction::Up);
            assert_eq!(
                over_solid.source,
                super::PlacementSource::Directional { direction: facing }
            );
        }
    }
}

impl crate::game::ServerGame<'_> {
    /// The brush behaviour: the first armadillo in front that `brushOffScute`s.
    pub(in crate::game::server_side) fn dispense_brush(
        &mut self,
        lp: &mut crate::game::server_side::ServerTurn,
        pos: Pos,
        facing: Direction,
        stack: ItemStack,
    ) -> Dispensed {
        let target = offset(pos, facing);
        let armadillos: Vec<EntityKey> = self
            .targets_at(lp, target)
            .into_iter()
            .filter_map(|t| match t {
                Target::Mob(key)
                    if lp
                        .common
                        .lv
                        .bodies
                        .mobs
                        .get(key)
                        .is_some_and(|m| m.species() == Species::Armadillo)
                        && mob_synced_ref(&lp.common.lv.store, key).is_some_and(|s| s.alive()) =>
                {
                    Some(key)
                }
                _ => None,
            })
            .collect();
        for key in armadillos {
            if lp
                .common
                .lv
                .bodies
                .mobs
                .get(key)
                .is_none_or(|m| m.is_baby())
            {
                continue;
            }
            let (Some(at), Some(mob_id)) = (key_position(lp, key), key_id(lp, key)) else {
                continue;
            };
            let Some(target) = self.mob_loot_facts(lp, key) else {
                continue;
            };
            let drops = self.entity_interact_loot_at(
                lp,
                "minecraft:brush/armadillo",
                target,
                None,
                Some(&stack),
            );
            for d in drops {
                self.spawn_at_location(lp, at, 0.0, d);
            }
            self.server_play_sound(
                "minecraft:entity.armadillo.brush",
                [at.x, at.y, at.z],
                1.0,
                1.0,
            );
            let who = sunrise_sim::mobs::Who::Mob(mob_id);
            let ctx = self.who_context(lp, Some(who), None);
            self.post_game_event(lp, "minecraft:entity_interact", [at.x, at.y, at.z], ctx);
            // OptionalDispenseItemBehavior keeps its success flag on the
            // behaviour instance. A previous failed brush must not make this
            // successful brush play the dispenser failure sound.
            set_success("brush", true);
            return (self.hurt_and_break(lp, stack, 16), optional_event("brush"));
        }
        set_success("brush", false);
        (Some(stack), FAIL)
    }
    /// `EquipmentDispenseItemBehavior.dispenseEquipment`: the first living
    /// entity in front that `canEquipWithDispenser` gets one of the item.
    pub fn dispense_equipment(
        &mut self,
        lp: &mut crate::game::server_side::ServerTurn,
        pos: Pos,
        facing: Direction,
        stack: &mut ItemStack,
    ) -> bool {
        // The stack's own `equippable`: its slot and allowed entities, and `dispensable`.
        let Some(equippable) = equippable(self.items(), stack) else {
            return false;
        };
        let default = (self.items().get(&stack.item)).is_some_and(|info| info.equip_dispensable);
        let dispensable = sunrise_sim::item_sync::dispensable(stack, default);
        let Some(slot) = Slot::from_name(equippable.slot).filter(|_| dispensable) else {
            return false;
        };
        // Equippable.equipSound is optional in 26.4: an omitted sound stays silent.
        let sound = self.items().equip_sound(stack);
        let front = offset(pos, facing);
        let one = ItemStack {
            count: 1,
            ..stack.clone()
        };
        // `Equippable.canBeEquippedBy`, then the item's parts (`canEquip`) with the stack converted
        // once, for the entity in front.
        let targets = self.targets_at(lp, front);
        let prepared = self.common.equip_stack(stack);
        let guest_slots: Vec<(u32, u32, bool)> = {
            targets
                .iter()
                .filter_map(|t| match *t {
                    Target::Guest(conn) => {
                        let g = self.server.lan.as_ref()?.hub.guest(conn)?;
                        let items = crate::game::server_side::lan_crafting::record_view(
                            &self.server.players,
                            lp,
                            g.player,
                        )
                        .items;
                        let free = match slot {
                            Slot::OffHand => items.offhand.is_none(),
                            _ => slot.armor_index().is_some_and(|i| items.armor[i].is_none()),
                        };
                        Some((conn, g.entity_id as u32, free))
                    }
                    _ => None,
                })
                .collect()
        };
        let allows = |entity: u32, id: &str| {
            let data = equippable.allows(id);
            self.can_equip(lp, &prepared, equippable.slot, entity, id, data)
        };
        // LivingEntity.canEquipWithDispenser: alive, the slot usable, the
        // item's allowed entities, the slot empty and the dispenser rule.
        let target = targets.into_iter().find(|t| match *t {
            // Player.canUseSlot: every slot; the armour and the off hand are
            // the ones an equippable item can reach.
            Target::Player => {
                allows(self.own_entity_id(lp) as u32, "minecraft:player")
                    && match slot {
                        Slot::OffHand => lp.common.pl.offhand.is_none(),
                        _ => slot
                            .armor_index()
                            .is_some_and(|i| lp.common.pl.armor[i].is_none()),
                    }
            }
            Target::Guest(conn) => guest_slots
                .iter()
                .find(|(c, ..)| *c == conn)
                .is_some_and(|&(_, entity, free)| allows(entity, "minecraft:player") && free),
            // ArmorStand.canUseSlot: not a locked slot, and a hand needs arms.
            Target::Stand(key) => slot.stand_index().is_some_and(|s| {
                let (Some(stand), Some(id)) =
                    (lp.common.lv.bodies.armor_stands.get(key), key_id(lp, key))
                else {
                    return false;
                };
                allows(id, "minecraft:armor_stand")
                    && !stand.is_disabled(s)
                    && stand.equipment[s].is_none()
            }),
            Target::Mob(key) => {
                let (Some(m), Some(id), Some(synced)) = (
                    lp.common.lv.bodies.mobs.get(key),
                    key_id(lp, key),
                    mob_synced_ref(&lp.common.lv.store, key),
                ) else {
                    return false;
                };
                synced.alive()
                    && mob_can_use_slot(m, synced, slot)
                    && allows(id, &m.kind.id)
                    && mob_slot_item(m, slot).is_none()
                    && mob_can_dispenser_equip(m, slot)
            }
        });
        let Some(target) = target else {
            return false;
        };
        stack.count -= 1;
        // setItemSlot: onEquipItem plays the equip sound and the equip event.
        let (at, sound) = match target {
            Target::Guest(conn) => {
                // The guest's own turn: their state in place, so the slot, the
                // sound, the game event and the equipment sync run as for the host.
                let done = self
                    .for_player(lp, super::commands::Target::Guest(conn), |g, lp| {
                        g.put_on_player(lp, slot, &one)
                    })
                    .is_some();
                if !done {
                    stack.count += 1;
                    return false;
                }
                self.native_block_dispense_armor(
                    lp,
                    lp.common.lv.dim().id(),
                    [pos.0, pos.1, pos.2],
                    &stack.item,
                    "player",
                );
                return true;
            }
            Target::Player => {
                self.put_on_player(lp, slot, &one);
                self.native_block_dispense_armor(
                    lp,
                    lp.common.lv.dim().id(),
                    [pos.0, pos.1, pos.2],
                    &stack.item,
                    "player",
                );
                return true;
            }
            Target::Stand(key) => {
                if let Some(stand) = lp.common.lv.bodies.armor_stands.get_mut(key)
                    && let Some(s) = slot.stand_index()
                {
                    stand.equipment[s] = Some(one);
                }
                (key_position(lp, key), sound)
            }
            Target::Mob(key) => {
                let lv = &mut lp.common.lv;
                let sound = lv
                    .bodies
                    .mobs
                    .get_mut(key)
                    .zip(mob_synced_ref(&lv.store, key))
                    .and_then(|(m, synced)| {
                        mob_set_slot(m, slot, one);
                        // setGuaranteedDrop / setPersistenceRequired.
                        m.persistent = true;
                        if synced.silent() {
                            None
                        } else {
                            Self::resolve_mob_equip_sound(m, slot, sound)
                        }
                    });
                (key_position(lp, key), sound)
            }
        };
        if let Some(at) = at {
            if let Some(sound) = sound {
                self.server_play_sound(&sound, [at.x, at.y, at.z], 1.0, 1.0);
            }
            let who = match target {
                Target::Mob(key) => key_id(lp, key).map(sunrise_sim::mobs::Who::Mob),
                Target::Player | Target::Guest(_) | Target::Stand(_) => None,
            };
            let ctx = self.who_context(lp, who, None);
            self.post_game_event(lp, "minecraft:equip", [at.x, at.y, at.z], ctx);
        }
        self.native_block_dispense_armor(
            lp,
            lp.common.lv.dim().id(),
            [pos.0, pos.1, pos.2],
            &stack.item,
            match target {
                Target::Stand(_) => "armor_stand",
                Target::Mob(_) => "mob",
                Target::Player | Target::Guest(_) => "player",
            },
        );
        true
    }
    pub(in crate::game::server_side) fn dispense_glowstone(
        &mut self,
        lp: &mut crate::game::server_side::ServerTurn,
        pos: Pos,
        facing: Direction,
        stack: ItemStack,
    ) -> Result<Dispensed> {
        match self.charge_dispensed_anchor(lp, offset(pos, facing))? {
            Some(true) => Ok((shrink(stack), CLICK)),
            Some(false) => Ok((Some(stack), FAIL)),
            None => Ok((self.default_execute(lp, pos, facing, stack), CLICK)),
        }
    }

    /// Charge an anchor, with a terminal failure when the anchor is already full.
    fn charge_dispensed_anchor(
        &mut self,
        lp: &mut crate::game::server_side::ServerTurn,
        target: Pos,
    ) -> Result<Option<bool>> {
        if self.dispenser_block_name(lp, target).as_ref() != "minecraft:respawn_anchor" {
            return Ok(None);
        }
        let state = self.block_at(lp, target);
        let Some(charge) = self
            .common
            .prop(state, "charges")
            .and_then(|v| v.parse::<u8>().ok())
        else {
            return Err("respawn anchor state is missing its charge value".into());
        };
        if charge == 4 {
            return Ok(Some(false));
        }
        let next = self
            .common
            .with_props(state, &[("charges", &(charge + 1).to_string())])
            .ok_or("respawn anchor is missing its next charge state")?;
        self.level_set(lp, [target.0, target.1, target.2], next)?;
        // RespawnAnchorBlock.charge: Context.of(null, newState).
        self.post_block_game_event(
            lp,
            "minecraft:block_change",
            [target.0, target.1, target.2],
            None,
            Some(next),
        );
        self.server_play_sound(
            "minecraft:block.respawn_anchor.charge",
            Self::center(target),
            1.0,
            1.0,
        );
        Ok(Some(true))
    }

    pub(in crate::game::server_side) fn dispense_honeycomb(
        &mut self,
        lp: &mut crate::game::server_side::ServerTurn,
        pos: Pos,
        facing: Direction,
        stack: ItemStack,
    ) -> Result<Dispensed> {
        let target = offset(pos, facing);
        let state = self.block_at(lp, target);
        // HoneycombItem.getWaxed, as the player's honeycomb waxes.
        let Some(waxed) = self.common.honeycomb_waxed(state) else {
            return Ok((
                self.default_execute(lp, pos, facing, stack),
                optional_event("honeycomb"),
            ));
        };
        set_success("honeycomb", true);
        self.level_set(lp, [target.0, target.1, target.2], waxed)?;
        lp.common
            .lv
            .level_events
            .push(sunrise_world::level::LevelEvent::LevelEvent {
                id: 3003,
                pos: Self::pos_of(target),
                data: 0,
                source: None,
            });
        self.server_process_level_events(lp)?;
        self.server_play_sound(
            "minecraft:item.honeycomb.wax_on",
            Self::center(target),
            1.0,
            1.0,
        );
        Ok((shrink(stack), CLICK))
    }
    pub(in crate::game::server_side) fn dispense_potion(
        &mut self,
        lp: &mut crate::game::server_side::ServerTurn,
        pos: Pos,
        facing: Direction,
        stack: ItemStack,
    ) -> Result<Dispensed> {
        let target = offset(pos, facing);
        let water = stack.potion() == Some("minecraft:water");
        let name = self.dispenser_block_name(lp, target);
        if !water || !self.in_block_tag("minecraft:convertible_to_mud", &name) {
            // The inner default behaviour dispenses, then the potion's own
            // events play on top.
            return Ok((
                self.dispense_default_in_level(lp, pos, facing, stack),
                CLICK,
            ));
        }
        // The server picks the splash positions with the level random.
        for _ in 0..5 {
            let r = lp.common.lv.world.random.get_mut();
            let p = [
                f64::from(pos.0) + r.next_double(),
                f64::from(pos.1 + 1),
                f64::from(pos.2) + r.next_double(),
            ];
            self.server_particle_at(
                lp,
                sunrise_sim::lan::server_effects::ServerParticle::simple(ParticleType::Splash),
                p,
                [0.0; 3],
            );
        }
        self.server_play_sound("minecraft:item.bottle.empty", Self::center(pos), 1.0, 1.0);
        self.post_block_game_event(
            lp,
            "minecraft:fluid_place",
            [pos.0, pos.1, pos.2],
            None,
            None,
        );
        if let Some(mud) = self
            .common
            .pack
            .assets
            .registry
            .default_state("minecraft:mud")
        {
            self.level_set(lp, [target.0, target.1, target.2], mud)?;
        }
        let bottle = ItemStack::new("minecraft:glass_bottle", 1);
        Ok((
            self.consume_with_remainder(lp, pos, facing, stack, bottle),
            CLICK,
        ))
    }
    pub(in crate::game::server_side) fn dispense_tnt(
        &mut self,
        lp: &mut crate::game::server_side::ServerTurn,
        pos: Pos,
        facing: Direction,
        stack: ItemStack,
    ) -> Dispensed {
        if !self.dispenser_tnt_enabled() {
            set_success("tnt", false);
            return (Some(stack), FAIL);
        }
        let front = offset(pos, facing);
        if self.sulfur_cube_swallow(lp, front, &stack) {
            return (shrink(stack), optional_event("tnt"));
        }
        if !self.tnt_prime_allowed(lp, Self::pos_of(front)) {
            set_success("tnt", false);
            return (Some(stack), FAIL);
        }
        set_success("tnt", true);
        self.spawn_dispensed_tnt(lp, front);
        (shrink(stack), CLICK)
    }

    fn dispenser_tnt_enabled(&self) -> bool {
        self.common
            .ui
            .rules
            .bool_at(sunrise_game_data::gamerules::vanilla::TNT_EXPLODES)
    }

    fn spawn_dispensed_tnt(&mut self, lp: &mut crate::game::server_side::ServerTurn, front: Pos) {
        let target = Self::pos_of(front);
        // new PrimedTnt(level, x + 0.5, y, z + 0.5, null), its sound and ENTITY_PLACE.
        let rot =
            lp.common.lv.world.random.get_mut().next_double() * f64::from(std::f32::consts::TAU);
        self.add_primed_tnt(lp, target, rot, 80, None, None);
        self.server_play_sound(
            "minecraft:entity.tnt.primed",
            [
                f64::from(target.x) + 0.5,
                f64::from(target.y),
                f64::from(target.z) + 0.5,
            ],
            1.0,
            1.0,
        );
        self.post_block_game_event(
            lp,
            "minecraft:entity_place",
            [front.0, front.1, front.2],
            None,
            None,
        );
    }

    pub(in crate::game::server_side) fn shear_beehive(
        &mut self,
        lp: &mut crate::game::server_side::ServerTurn,
        target: Pos,
        tool: &ItemStack,
    ) -> Result<bool> {
        let state = self.block_at(lp, target);
        let name = self.dispenser_block_name(lp, target);
        let level = self
            .common
            .prop(state, "honey_level")
            .and_then(|v| v.parse::<i32>().ok());
        if !self.in_block_tag("minecraft:beehives", &name) || level.is_none_or(|l| l < 5) {
            return Ok(false);
        }
        self.server_play_sound(
            "minecraft:block.beehive.shear",
            Self::center(target),
            1.0,
            1.0,
        );
        // BeehiveBlock.dropHoneycomb (harvest/beehive), then
        // releaseBeesAndResetHoneyLevel and the shear event.
        let p = [target.0, target.1, target.2];
        for stack in
            self.interact_loot_at(lp, "minecraft:harvest/beehive", p, state, None, Some(tool))
        {
            self.pop_resource(lp, p, stack);
        }
        if let Some(reset) = self.common.with_props(state, &[("honey_level", "0")]) {
            self.level_set(lp, p, reset)?;
        }
        self.dispenser_empty_hive(lp, target, state);
        self.post_block_game_event(lp, "minecraft:shear", p, None, None);
        Ok(true)
    }
    /// `Sheep.setSheared` / `Bogged.setSheared` / `SnowGolem.setPumpkin(false)`: the mob's sheared slot.
    fn mark_sheared(
        &mut self,
        lp: &mut crate::game::server_side::ServerTurn,
        key: sunrise_sim::store::key::EntityKey,
    ) {
        self.with_mob_synced(lp, key, |w| {
            if let Some(species) = w.species_mut() {
                species.set_sheared(true);
            }
        });
    }
    /// `ShearsDispenseItemBehavior.tryShearEntity`: the first live, ready
    /// `Shearable` in the block is sheared (an entity part's `IShearable` answer comes first).
    pub fn shear_entity(
        &mut self,
        lp: &mut crate::game::server_side::ServerTurn,
        target: Pos,
        shears: &ItemStack,
    ) -> Result<bool> {
        for t in self.targets_at(lp, target) {
            // Entity.shearOffAllLeashConnections comes first, for any entity.
            if self.shear_off_leashes(lp, t) {
                return Ok(true);
            }
            let Target::Mob(key) = t else { continue };
            let part = self.part_shearable(lp, key, None, shears);
            let Some(m) = lp.common.lv.bodies.mobs.get(key) else {
                continue;
            };
            let (Some(at), Some(entity_id)) = (key_position(lp, key), key_id(lp, key)) else {
                continue;
            };
            let Some(synced) = mob_synced_ref(&lp.common.lv.store, key) else {
                continue;
            };
            if !synced.alive() || part.is_some_and(|(_, shearable)| !shearable) {
                continue;
            }
            let unsheared = synced.species().and_then(|species| species.sheared()) == Some(false);
            let kind = m.kind.id.clone();
            // shear(level, BLOCKS, tool): level.playSound(null, this, sound, BLOCKS, 1, 1).
            let shear_sound = |name: &'static str| {
                LevelSound::new(name, [at.x, at.y, at.z], 1.0, 1.0).in_source(SoundSource::Blocks)
            };
            match m.species() {
                _ if let Some((part, _)) = part => {
                    if self.part_shear(lp, key, part, None, shears).is_err() {
                        continue;
                    }
                }
                Species::SulfurCube if sulfur_cube::has_body(m) && !sulfur_cube::primed(m) => {
                    // SulfurCube.shear: the swallowed block comes out at the
                    // passenger attachment, and nothing is swallowed for 5 s.
                    let height = f64::from(m.height());
                    let body = lp
                        .common
                        .lv
                        .bodies
                        .mobs
                        .get_mut(key)
                        .and_then(|m| m.take_body_equipment());
                    if let Some(body) = body {
                        self.spawn_at_location(lp, at, height, body);
                    }
                    // setItemSlot(BODY, EMPTY): an unequip.
                    let ctx =
                        self.who_context(lp, Some(sunrise_sim::mobs::Who::Mob(entity_id)), None);
                    self.post_game_event(lp, "minecraft:unequip", [at.x, at.y, at.z], ctx);
                    if let Some(m) = lp.common.lv.bodies.mobs.get_mut(key) {
                        m.extra.ints[3] = sulfur_cube::PICKUP_TIMER;
                    }
                    self.server_play_sound(
                        "minecraft:entity.sulfur_cube.eject",
                        [at.x, at.y, at.z],
                        1.0,
                        1.0,
                    );
                }
                Species::Sheep if unsheared && !m.is_baby() => {
                    let color = sunrise_level::dyes::DYE_NAMES[m.extra.color as usize & 15];
                    self.play_bound_sound(
                        shear_sound("minecraft:entity.sheep.shear"),
                        entity_id,
                        None,
                    );
                    let drops = self.sequence_loot(
                        lp,
                        "minecraft:shearing/sheep",
                        &format!("minecraft:shearing/sheep/{color}"),
                        Some(shears),
                    );
                    for stack in drops {
                        for _ in 0..stack.count {
                            let one = ItemStack {
                                count: 1,
                                ..stack.clone()
                            };
                            self.spawn_at_location(lp, at, 1.0, one);
                            // Sheep.shear nudges each item with the sheep's own random.
                            let push = lp.common.lv.bodies.mobs.get_mut(key).map(|m| {
                                let r = &mut m.random;
                                [
                                    f64::from((r.next_float() - r.next_float()) * 0.1),
                                    f64::from(r.next_float() * 0.05),
                                    f64::from((r.next_float() - r.next_float()) * 0.1),
                                ]
                            });
                            let Some(push) = push else { continue };
                            let spawned = EntityId::new(self.server.next_entity)
                                .and_then(|id| lp.common.lv.store.by_id(id))
                                .and_then(|occupant| occupant.entity_key());
                            if let Some(item) = spawned {
                                let mut edit = self.edit_server(lp);
                                if let Some((mut actor, _)) = edit.turn_view(item) {
                                    let v = actor.velocity_mut();
                                    *v = Vec3::new(v.x + push[0], v.y + push[1], v.z + push[2]);
                                }
                            }
                        }
                    }
                    self.mark_sheared(lp, key);
                }
                Species::Bogged if unsheared => {
                    let height = f64::from(m.height());
                    self.play_bound_sound(
                        shear_sound("minecraft:entity.bogged.shear"),
                        entity_id,
                        None,
                    );
                    let drops = self.sequence_loot(
                        lp,
                        "minecraft:shearing/bogged",
                        "minecraft:shearing/bogged",
                        Some(shears),
                    );
                    for stack in drops {
                        self.spawn_at_location(lp, at, height, stack);
                    }
                    self.mark_sheared(lp, key);
                }
                Species::SnowGolem if unsheared => {
                    let eye = m.eye_height();
                    self.play_bound_sound(
                        shear_sound("minecraft:entity.snow_golem.shear"),
                        entity_id,
                        None,
                    );
                    self.mark_sheared(lp, key);
                    let drops = self.sequence_loot(
                        lp,
                        "minecraft:shearing/snow_golem",
                        "minecraft:shearing/snow_golem",
                        Some(shears),
                    );
                    for stack in drops {
                        self.spawn_at_location(lp, at, eye, stack);
                    }
                }
                // CopperGolem.shear: the antenna's flower drops 1.5 up.
                Species::CopperGolem if self.common.golem_shearable(&lp.common, key) => {
                    self.play_bound_sound(
                        shear_sound("minecraft:entity.copper_golem.shear"),
                        entity_id,
                        None,
                    );
                    let antenna = lp.common.lv.bodies.mobs.get_mut(key).and_then(|m| {
                        let antenna = m.saddle_item();
                        // setItemSlot(EQUIPMENT_SLOT_ANTENNA, EMPTY): an unequip.
                        m.set_saddle(None);
                        antenna
                    });
                    let ctx =
                        self.who_context(lp, Some(sunrise_sim::mobs::Who::Mob(entity_id)), None);
                    self.post_game_event(lp, "minecraft:unequip", [at.x, at.y, at.z], ctx);
                    if let Some(antenna) = antenna {
                        self.spawn_at_location(lp, at, 1.5, antenna);
                    }
                }
                Species::Mooshroom if !m.is_baby() => {
                    self.shear_mooshroom(lp, key, None, shears);
                }
                _ => continue,
            }
            self.native_block_shear_entity(
                lp,
                lp.common.lv.dim().id(),
                [target.0, target.1, target.2],
                entity_id,
                &kind,
            );
            self.post_block_game_event(
                lp,
                "minecraft:shear",
                [target.0, target.1, target.2],
                None,
                None,
            );
            return Ok(true);
        }
        Ok(false)
    }
    /// `Entity.shearOffAllLeashConnections(null)`: the entity's own lead and
    /// every lead held by it (within a 32 block box around its centre) drop;
    /// a shear game event at the entity and a snip at its block follow.
    pub(in crate::game) fn shear_off_leashes(
        &mut self,
        lp: &mut crate::game::server_side::ServerTurn,
        t: Target,
    ) -> bool {
        use sunrise_sim::mobs::{Who, leash::Holder};
        let (holder, centre, own) = match t {
            Target::Mob(key) => {
                let Some((id, b)) = key_id(lp, key).zip(lp.common.lv.store.view().bounds(key))
                else {
                    return false;
                };
                (Holder::Mob(id), b.center(), Some(key))
            }
            Target::Player => {
                let Some(v) = self.player_view(lp) else {
                    return false;
                };
                (Holder::Player, v.bounds.center(), None)
            }
            Target::Guest(_) | Target::Stand(_) => return false,
        };
        let area = Aabb::new(centre, centre).inflate(Vec3::new(16.0, 16.0, 16.0));
        let view = lp.common.lv.store.view();
        let mut leashed: Vec<(u32, EntityKey)> = view
            .iter_bases()
            .filter(|(_, base)| !base.is_removed())
            .filter_map(|(at, base)| {
                let m = lp.common.lv.bodies.mobs.get(at)?;
                (m.extra.leash == Some(holder)
                    && view.bounds(at).is_some_and(|b| overlaps(b, area)))
                .then(|| (base.id.get(), at))
            })
            .collect();
        leashed.sort_unstable_by_key(|&(id, _)| id);
        let own_leashed = own.is_some_and(|key| {
            lp.common
                .lv
                .bodies
                .mobs
                .get(key)
                .is_some_and(|m| m.extra.leash.is_some())
        });
        if leashed.is_empty() && !own_leashed {
            return false;
        }
        // Leashable.dropLeash: a lead item at the leashed entity's feet.
        let mut drop = |game: &mut Self, key: EntityKey| {
            let removed = lp
                .common
                .lv
                .bodies
                .mobs
                .get_mut(key)
                .is_some_and(|m| sunrise_sim::mobs::leash::remove(m).is_some());
            if removed && let Some(at) = key_position(lp, key) {
                game.spawn_at_location(lp, at, 0.0, ItemStack::new("minecraft:lead", 1));
            }
        };
        if let Some(key) = own.filter(|_| own_leashed) {
            drop(self, key);
        }
        for (_, key) in leashed {
            drop(self, key);
        }
        let (at, who) = match t {
            Target::Mob(key) => {
                let (Some(at), Some(id)) = (key_position(lp, key), key_id(lp, key)) else {
                    return true;
                };
                (at, Who::Mob(id))
            }
            _ => (
                lp.common
                    .pl
                    .player
                    .as_ref()
                    .map_or(Vec3::ZERO, |p| p.position),
                Who::Player,
            ),
        };
        let ctx = self.who_context(lp, Some(who), None);
        self.post_game_event(lp, "minecraft:shear", [at.x, at.y, at.z], ctx);
        let block = [at.x.floor() + 0.5, at.y.floor() + 0.5, at.z.floor() + 0.5];
        self.server_play_sound("minecraft:item.shears.snip", block, 1.0, 1.0);
        true
    }
    /// `SulfurCubeBlockDispenseItemBehavior.dispenseBlock`: the first sulfur
    /// cube in the block that `equipItem`s the stack swallows one.
    pub fn sulfur_cube_swallow(
        &mut self,
        lp: &mut crate::game::server_side::ServerTurn,
        target: Pos,
        stack: &ItemStack,
    ) -> bool {
        let cubes: Vec<EntityKey> = self
            .targets_at(lp, target)
            .into_iter()
            .filter_map(|t| match t {
                Target::Mob(key)
                    if lp
                        .common
                        .lv
                        .bodies
                        .mobs
                        .get(key)
                        .is_some_and(|m| m.species() == Species::SulfurCube) =>
                {
                    Some(key)
                }
                _ => None,
            })
            .collect();
        for key in cubes {
            let Some(m) = lp.common.lv.bodies.mobs.get(key) else {
                continue;
            };
            if m.is_baby() || sulfur_cube::primed(m) || m.extra.body_id() == Some(&*stack.item) {
                continue;
            }
            let height = f64::from(m.height());
            let (Some(at), Some(id)) = (key_position(lp, key), key_id(lp, key)) else {
                continue;
            };
            // The swallowed block comes out on top (the passenger attachment).
            let old = lp
                .common
                .lv
                .bodies
                .mobs
                .get_mut(key)
                .and_then(|m| m.take_body_equipment());
            if let Some(old) = old {
                self.spawn_at_location(lp, at, height, old);
            }
            let Some(m) = lp.common.lv.bodies.mobs.get_mut(key) else {
                continue;
            };
            m.extra.set_body_stack(Some(ItemStack {
                count: 1,
                ..stack.clone()
            }));
            m.persistent = true;
            // setItemSlot: a body item without `equippable` posts UNEQUIP.
            let ctx = self.who_context(lp, Some(sunrise_sim::mobs::Who::Mob(id)), None);
            self.post_game_event(lp, "minecraft:unequip", [at.x, at.y, at.z], ctx);
            self.server_play_sound(
                "minecraft:entity.sulfur_cube.absorb",
                [at.x, at.y, at.z],
                1.0,
                1.0,
            );
            return true;
        }
        false
    }
}

use sunrise_gameplay_common::game::tables::GameItems as _;

use sunrise_gameplay_common::game::tables::WorldTablesExt as _;

use sunrise_gameplay_common::game::transactions::TransactionsGameExt as _;

use sunrise_gameplay_common::game::GameGameExt1 as _;

use sunrise_gameplay_common::game::cart_rails::CartRailsGameExt1 as _;

use sunrise_gameplay_common::game::creatures::ModGameExt1 as _;

use sunrise_gameplay_common::game::equip_answers::EquipAnswersGameExt1 as _;

use sunrise_gameplay_common::game::held_items::HeldItemsGameExt1 as _;

use sunrise_gameplay_common::game::item_abilities::ItemAbilitiesGameExt1 as _;

use sunrise_gameplay_common::game::native_hooks::ModGameExt1 as _;

use sunrise_gameplay_common::game::player_equip::PlayerEquipGameExt2 as _;

use sunrise_gameplay_common::game::player_identity::PlayerIdentityGameExt1 as _;

#[cfg(test)]
mod sulfur_cube_dispenser_tests {
    use super::*;

    /// #8173 / #8232: IgniteDispenseBehavior.tryIgniteExplosiveEntities -> SulfurCube.primeTime(false)
    /// returns false when `tnt_explodes` is disabled, falling through instead of damaging flint and steel.
    #[test]
    #[ignore = "daily"]
    fn flint_and_steel_falls_through_on_tnt_sulfur_cube_when_tnt_explodes_is_false() {
        let mut resources = None;
        let mut fixture = crate::game::game_tests::tests::server_game(&mut resources);
        let game = fixture.game_mut();
        game.install_root_registry_snapshots();
        game.with_turn(|game, lp| {
            crate::game::native_entity_refs::tests::fixture_resident_column(
                &mut lp.common.lv.world,
                (0, 0),
            );
            let id = game
                .spawn_mob_raw(lp, "minecraft:sulfur_cube", [0.5, 64.0, 1.5], false)
                .unwrap();
            let key = game.mob_key_by_id(lp, id).unwrap();
            if let Some(m) = lp.common.lv.bodies.mobs.get_mut(key) {
                m.extra.size = 2;
                m.extra
                    .set_body_stack(Some(ItemStack::new("minecraft:tnt", 1)));
            }
            // Place a solid block at (0, 64, 1) so fallback fire placement cannot succeed either.
            let stone = game
                .pack
                .assets
                .registry
                .default_state("minecraft:stone")
                .unwrap();
            lp.common.lv.world.set(0, 64, 1, stone).unwrap();
            assert!(game.common.ui.rules.set(
                "minecraft:tnt_explodes",
                sunrise_game_data::gamerules::Value::Bool(false),
            ));
            let flint = ItemStack::new("minecraft:flint_and_steel", 1);
            let (left, event) = game
                .dispense_flint_and_steel(lp, (0, 64, 0), Direction::South, flint)
                .unwrap();
            assert_eq!(event, FAIL, "tnt_explodes=false must fail ignition");
            let left = left.expect("flint and steel preserved");
            assert_eq!(left.damage, 0, "flint and steel must not lose durability");
            assert!(
                !sulfur_cube::primed(lp.common.lv.bodies.mobs.get(key).unwrap()),
                "sulfur cube must remain unprimed"
            );
        });
    }

    /// #8232 (MC-311681): dispensers must neither shear TNT out of a primed sulfur cube nor
    /// swap its TNT for another swallowable block; unprimed cubes still shear and swap normally.
    #[test]
    #[ignore = "daily"]
    fn dispenser_does_not_remove_tnt_from_primed_sulfur_cube() {
        let mut resources = None;
        let mut fixture = crate::game::game_tests::tests::server_game(&mut resources);
        let game = fixture.game_mut();
        game.with_turn(|game, lp| {
            crate::game::native_entity_refs::tests::fixture_resident_column(
                &mut lp.common.lv.world,
                (0, 0),
            );
            let spawn_tnt_cube = |game: &mut crate::game::ServerGame<'_>,
                                  lp: &mut crate::game::server_side::ServerTurn,
                                  x: i32,
                                  primed: bool| {
                let id = game
                    .spawn_mob_raw(
                        lp,
                        "minecraft:sulfur_cube",
                        [f64::from(x) + 0.5, 64.0, 0.5],
                        false,
                    )
                    .unwrap();
                let key = game.mob_key_by_id(lp, id).unwrap();
                if let Some(m) = lp.common.lv.bodies.mobs.get_mut(key) {
                    m.extra.size = 2;
                    m.extra
                        .set_body_stack(Some(ItemStack::new("minecraft:tnt", 1)));
                }
                if primed {
                    let synced =
                        sunrise_sim::mobs::mob_synced_ref(&lp.common.lv.store, key).unwrap();
                    let mut base = *lp.common.lv.store.base(key).unwrap();
                    let m = lp.common.lv.bodies.mobs.get_mut(key).unwrap();
                    assert!(
                        sulfur_cube::prime_with_fuse(m, &mut base, synced, false, 80),
                        "sulfur cube with TNT must prime"
                    );
                }
                key
            };

            let primed_key = spawn_tnt_cube(game, lp, 0, true);
            let unprimed_key = spawn_tnt_cube(game, lp, 4, false);

            let shears = ItemStack::new("minecraft:shears", 1);
            let slime = ItemStack::new("minecraft:slime_block", 1);

            // Primed cube: neither shearing nor dispensing another swallowable item removes TNT.
            assert!(
                !game.shear_entity(lp, (0, 64, 0), &shears).unwrap(),
                "shears dispenser must not shear a primed sulfur cube"
            );
            assert!(
                !game.sulfur_cube_swallow(lp, (0, 64, 0), &slime),
                "swallow dispenser must not swap TNT out of a primed sulfur cube"
            );
            let primed_mob = lp.common.lv.bodies.mobs.get(primed_key).unwrap();
            assert_eq!(primed_mob.extra.body_id(), Some("minecraft:tnt"));
            assert!(sulfur_cube::primed(primed_mob));
            assert!(
                lp.common.lv.bodies.items.is_empty(),
                "primed sulfur cube must not drop TNT"
            );

            // Unprimed cube: swapping drops TNT and installs slime block; shearing then ejects it.
            assert!(
                game.sulfur_cube_swallow(lp, (4, 64, 0), &slime),
                "unprimed sulfur cube still swallows dispensed blocks"
            );
            assert_eq!(
                lp.common
                    .lv
                    .bodies
                    .mobs
                    .get(unprimed_key)
                    .unwrap()
                    .extra
                    .body_id(),
                Some("minecraft:slime_block")
            );
            assert!(
                lp.common
                    .lv
                    .bodies
                    .items
                    .iter()
                    .any(|(_, d)| &*d.stack.item == "minecraft:tnt"),
                "swapping an unprimed cube drops its old TNT"
            );
            assert!(
                game.shear_entity(lp, (4, 64, 0), &shears).unwrap(),
                "unprimed sulfur cube can still be sheared"
            );
            assert!(
                !sulfur_cube::has_body(lp.common.lv.bodies.mobs.get(unprimed_key).unwrap()),
                "shearing removes the unprimed cube's body block"
            );
        });
    }
}

/// Vanilla 26.4 `net.minecraft.core.dispenser.DispenseBehavior.DispenseResult`.
#[derive(Clone, Debug, PartialEq)]
pub enum DispenseResult {
    /// Terminal success (`shouldStop() == true`): replace the slot with `remaining`
    /// and play `sound_event` (default `CLICK` = 1000).
    Success {
        remaining: Option<ItemStack>,
        sound_event: i32,
    },
    /// Terminal failure (`shouldStop() == true`): stop running further fallback
    /// behaviors, keep the original stack, and play `sound_event` (default `FAIL` = 1001).
    StoppingFailure { sound_event: i32 },
    /// Non-terminal failure (`shouldStop() == false`): fall through to the next
    /// behavior in the ordered `minecraft:dispense_behavior` list.
    Failure,
}

impl DispenseResult {
    pub fn success(remaining: Option<ItemStack>) -> Self {
        Self::Success {
            remaining,
            sound_event: CLICK,
        }
    }

    pub fn stopping_failure() -> Self {
        Self::StoppingFailure { sound_event: FAIL }
    }

    pub fn should_stop(&self) -> bool {
        matches!(self, Self::Success { .. } | Self::StoppingFailure { .. })
    }
}

/// Vanilla 26.4 `DispenseBehavior.dispense`: executes `behaviors` in order,
/// stopping on `Success` or `StoppingFailure`, falling through on `Failure`,
/// and returning `(Some(stack), FAIL)` when the list is empty or exhausted.
pub fn run_ordered_dispense_behaviors<S, E>(
    behaviors: &[S],
    stack: ItemStack,
    mut execute: impl FnMut(&S, &ItemStack) -> std::result::Result<DispenseResult, E>,
) -> std::result::Result<Dispensed, E> {
    for behavior in behaviors {
        let result = execute(behavior, &stack)?;
        if result.should_stop() {
            return match result {
                DispenseResult::Success {
                    remaining,
                    sound_event,
                } => Ok((remaining, sound_event)),
                DispenseResult::StoppingFailure { sound_event } => Ok((Some(stack), sound_event)),
                DispenseResult::Failure => unreachable!(),
            };
        }
    }
    Ok((Some(stack), FAIL))
}

#[cfg(test)]
mod dispense_behavior_264_tests {
    use super::*;
    use crate::game::ServerGame;
    use serde_json::json;
    use sunrise_gameplay_common::game::chat_common::ChatCommonGameExt1 as _;
    use sunrise_items::dispense_behavior::decode_list;

    #[test]
    fn ordered_execution_falls_through_on_failure_and_stops_on_terminal_results() {
        let stack = ItemStack::new("minecraft:tnt", 2);
        let specs = decode_list(&json!([
            { "type": "minecraft:equip_sulfur_cube" },
            { "type": "minecraft:spawn_tnt" },
            { "type": "minecraft:drop_item" }
        ]))
        .unwrap();
        assert_eq!(specs.len(), 3);
        assert!(matches!(specs[0], Behavior::EquipSulfurCube));

        // 1) Failure falls through to the second behavior, which succeeds and stops before drop_item.
        let mut visited = Vec::new();
        let (left, event) = run_ordered_dispense_behaviors(&specs, stack.clone(), |spec, s| {
            visited.push(std::mem::discriminant(spec));
            Ok::<_, ()>(match spec {
                Behavior::EquipSulfurCube => DispenseResult::Failure,
                Behavior::SpawnTnt => {
                    let mut rem = s.clone();
                    rem.count -= 1;
                    DispenseResult::success(Some(rem))
                }
                _ => panic!("fallback should not run after Success"),
            })
        })
        .unwrap();
        assert_eq!(
            visited,
            [
                std::mem::discriminant(&Behavior::EquipSulfurCube),
                std::mem::discriminant(&Behavior::SpawnTnt)
            ]
        );
        assert_eq!(event, CLICK);
        assert_eq!(left.unwrap().count, 1);

        // 2) StoppingFailure stops immediately and returns original stack + FAIL without running fallback.
        let mut visited_stop = Vec::new();
        let (left_stop, event_stop) =
            run_ordered_dispense_behaviors(&specs, stack.clone(), |spec, _| {
                visited_stop.push(std::mem::discriminant(spec));
                Ok::<_, ()>(match spec {
                    Behavior::EquipSulfurCube => DispenseResult::stopping_failure(),
                    _ => panic!("fallback should not run after StoppingFailure"),
                })
            })
            .unwrap();
        assert_eq!(
            visited_stop,
            [std::mem::discriminant(&Behavior::EquipSulfurCube)]
        );
        assert_eq!(event_stop, FAIL);
        assert_eq!(left_stop.unwrap().count, 2);

        // 3) Exhausted or empty list returns original stack + FAIL.
        let (left_empty, event_empty) = run_ordered_dispense_behaviors::<Behavior, ()>(
            &[],
            stack.clone(),
            |_, _| unreachable!(),
        )
        .unwrap();
        assert_eq!(event_empty, FAIL);
        assert_eq!(left_empty.unwrap().count, 2);

        let (left_all_fail, event_all_fail) =
            run_ordered_dispense_behaviors(&specs, stack, |_, _| {
                Ok::<_, ()>(DispenseResult::Failure)
            })
            .unwrap();
        assert_eq!(event_all_fail, FAIL);
        assert_eq!(left_all_fail.unwrap().count, 2);
    }

    #[test]
    fn brush_success_clears_reused_optional_failure_state() {
        set_success("brush", false);
        assert_eq!(optional_event("brush"), FAIL);

        // Vanilla's registered brush behavior is reused, so a subsequent
        // successful adult brush must reset the flag left by a baby failure.
        set_success("brush", true);
        assert_eq!(optional_event("brush"), CLICK);
    }

    #[test]
    fn dispense_behavior_codec_rejects_malformed_entries() {
        assert!(decode_list(&json!({})).is_err());
        assert!(decode_list(&json!([{}])).is_err());
        assert!(decode_list(&json!([{"type": ""}])).is_err());
        let ok = decode_list(&json!([{"type": "drop_item"}])).unwrap();
        assert!(matches!(ok[0], Behavior::DropItem));
        let stand = decode_list(&json!([{"type": "minecraft:place_armor_stand"}])).unwrap();
        assert!(matches!(stand[0], Behavior::PlaceArmorStand));
        let wither = decode_list(&json!([{
            "type": "minecraft:spawn_wither_from_wither_skeleton_skull"
        }]))
        .unwrap();
        assert!(matches!(
            wither[0],
            Behavior::SpawnWitherFromWitherSkeletonSkull
        ));
        let brush = decode_list(&json!([{"type": "minecraft:brush_armadillo"}])).unwrap();
        assert!(matches!(brush[0], Behavior::BrushArmadillo));
        let empty_bucket = decode_list(&json!([{"type": "minecraft:empty_bucket"}])).unwrap();
        assert!(matches!(empty_bucket[0], Behavior::EmptyBucket));
        let fill_bottle = decode_list(&json!([{"type": "minecraft:fill_bottle"}])).unwrap();
        assert!(matches!(fill_bottle[0], Behavior::FillBottle));
        let mud = decode_list(&json!([{"type": "minecraft:convert_to_mud"}])).unwrap();
        assert!(matches!(mud[0], Behavior::ConvertToMud));
        assert!(decode_list(&json!([{"type": "test:unknown"}])).is_err());
    }

    #[test]
    #[ignore = "daily"]
    fn carved_pumpkin_behavior_builds_golem_or_falls_through_without_mutation() {
        let mut resources = None;
        let mut fixture = crate::game::game_tests::tests::server_game(&mut resources);
        let game = fixture.game_mut();
        game.with_turn(|game, lp| {
            crate::game::native_entity_refs::tests::fixture_resident_column(
                &mut lp.common.lv.world,
                (0, 0),
            );
            let set = |game: &mut ServerGame<'_>,
                       lp: &mut crate::game::server_side::ServerTurn,
                       p,
                       block: &str| {
                let state = game.pack.assets.registry.default_state(block).unwrap();
                game.level_set(lp, p, state).unwrap();
                state
            };
            set(game, lp, [0, 63, 0], "minecraft:snow_block");
            set(game, lp, [0, 62, 0], "minecraft:snow_block");
            let pumpkin = ItemStack::new("minecraft:carved_pumpkin", 1);
            let left = game
                .dispense_ordered(
                    lp,
                    (0, 64, 1),
                    Direction::North,
                    pumpkin,
                    &[Behavior::SpawnGolemFromCarvedPumpkin],
                )
                .unwrap();
            assert!(left.as_ref().is_none_or(|stack| stack.count == 0));
            assert!(lp.common.lv.bodies.mobs.iter().any(|(key, mob)| {
                mob.kind.id == "minecraft:snow_golem"
                    && lp
                        .common
                        .lv
                        .store
                        .base(key)
                        .is_some_and(|base| !base.is_removed())
            }));
            assert!(
                game.common
                    .res
                    .facts()
                    .is_air(game.block_at(lp, (0, 64, 0)))
            );

            let stone = set(game, lp, [4, 64, 0], "minecraft:stone");
            let before_items = lp.common.lv.bodies.items.iter().count();
            let pumpkin = ItemStack::new("minecraft:carved_pumpkin", 1);
            let left = game
                .dispense_ordered(
                    lp,
                    (4, 64, 1),
                    Direction::North,
                    pumpkin,
                    &[Behavior::SpawnGolemFromCarvedPumpkin, Behavior::DropItem],
                )
                .unwrap();
            assert!(
                left.as_ref().is_none_or(|stack| stack.count == 0),
                "drop_item consumes the fallback stack"
            );
            assert_eq!(game.block_at(lp, (4, 64, 0)), stone);
            assert_eq!(lp.common.lv.bodies.items.iter().count(), before_items + 1);
        });
    }

    #[test]
    #[ignore = "daily"]
    fn water_potion_converts_tagged_dirt_or_falls_through_without_mutation() {
        let mut resources = None;
        let mut fixture = crate::game::game_tests::tests::server_game(&mut resources);
        let game = fixture.game_mut();
        game.with_turn(|game, lp| {
            crate::game::native_entity_refs::tests::fixture_resident_column(
                &mut lp.common.lv.world,
                (0, 0),
            );
            let dirt = game
                .common
                .pack
                .assets
                .registry
                .default_state("minecraft:dirt")
                .unwrap();
            game.level_set(lp, [0, 64, 1], dirt).unwrap();
            let potion = ItemStack::new("minecraft:potion", 1).with_potion("minecraft:water");
            assert_eq!(potion.potion(), Some("minecraft:water"));
            let target_name = game.dispenser_block_name(lp, (0, 64, 1));
            assert_eq!(target_name.as_ref(), "minecraft:dirt");
            assert!(game.in_block_tag("minecraft:convertible_to_mud", &target_name));
            let left = game
                .dispense_ordered(
                    lp,
                    (0, 64, 2),
                    Direction::North,
                    potion,
                    &[Behavior::ConvertToMud],
                )
                .unwrap();
            assert_eq!(
                left.as_ref().map(|stack| stack.item.as_ref()),
                Some("minecraft:glass_bottle"),
                "water potion conversion leaves its Vanilla bottle remainder"
            );
            assert_eq!(
                game.dispenser_block_name(lp, (0, 64, 1)).as_ref(),
                "minecraft:mud"
            );

            let stone = game
                .common
                .pack
                .assets
                .registry
                .default_state("minecraft:stone")
                .unwrap();
            game.level_set(lp, [4, 64, 1], stone).unwrap();
            let before_items = lp.common.lv.bodies.items.iter().count();
            let potion = ItemStack::new("minecraft:potion", 1).with_potion("minecraft:water");
            let left = game
                .dispense_ordered(
                    lp,
                    (4, 64, 2),
                    Direction::North,
                    potion,
                    &[Behavior::ConvertToMud, Behavior::DropItem],
                )
                .unwrap();
            assert!(left.as_ref().is_none_or(|stack| stack.count == 0));
            assert_eq!(game.block_at(lp, (4, 64, 1)), stone);
            assert_eq!(lp.common.lv.bodies.items.iter().count(), before_items + 1);
        });
    }

    #[test]
    #[ignore = "daily"]
    fn ordered_container_block_and_mob_behaviors_match_vanilla_outcomes() {
        let mut resources = None;
        let mut fixture = crate::game::game_tests::tests::server_game(&mut resources);
        let game = fixture.game_mut();
        game.with_turn(|game, lp| {
            crate::game::native_entity_refs::tests::fixture_resident_column(
                &mut lp.common.lv.world,
                (0, 0),
            );
            let set = |game: &mut ServerGame<'_>,
                       lp: &mut crate::game::server_side::ServerTurn,
                       p,
                       block: &str| {
                let state = game.pack.assets.registry.default_state(block).unwrap();
                game.level_set(lp, p, state).unwrap();
                state
            };

            // HopperBlockEntity.addItem: one item enters the adjacent container.
            set(game, lp, [1, 64, 0], "minecraft:chest");
            lp.common
                .lv
                .world
                .block_entities
                .insert((1, 64, 0), BlockEntity::Chest(vec![None; 27]));
            let left = game
                .dispense_ordered(
                    lp,
                    (0, 64, 0),
                    Direction::East,
                    ItemStack::new("minecraft:diamond", 2),
                    &[Behavior::InsertIntoContainer],
                )
                .unwrap();
            assert_eq!(left.unwrap().count, 1);
            assert_eq!(
                lp.common
                    .lv
                    .world
                    .block_entities
                    .get(&(1, 64, 0))
                    .unwrap()
                    .slots()[0]
                    .as_ref()
                    .map(|stack| (stack.item.as_ref(), stack.count)),
                Some(("minecraft:diamond", 1))
            );

            // A full incompatible container is a terminal failure: it keeps the
            // original item and does not run the following drop_item fallback.
            if let BlockEntity::Chest(slots) = lp
                .common
                .lv
                .world
                .block_entities
                .get_mut(&(1, 64, 0))
                .unwrap()
            {
                slots.fill(Some(ItemStack::new("minecraft:stone", 64)));
            }
            let before_items = lp.common.lv.bodies.items.iter().count();
            let original = ItemStack::new("minecraft:diamond", 1);
            let left = game
                .dispense_ordered(
                    lp,
                    (0, 64, 0),
                    Direction::East,
                    original.clone(),
                    &[Behavior::InsertIntoContainer, Behavior::DropItem],
                )
                .unwrap();
            assert_eq!(left, Some(original));
            assert_eq!(lp.common.lv.bodies.items.iter().count(), before_items);

            // PlaceBlock uses the common BlockItem directional placement path.
            let stone = set(game, lp, [4, 63, 3], "minecraft:stone");
            let left = game
                .dispense_ordered(
                    lp,
                    (4, 64, 4),
                    Direction::North,
                    ItemStack::new("minecraft:stone", 2),
                    &[Behavior::PlaceBlock],
                )
                .unwrap();
            assert_eq!(left.unwrap().count, 1);
            assert_eq!(game.block_at(lp, (4, 64, 3)), stone);

            let blocked = set(game, lp, [8, 64, 8], "minecraft:stone");
            let before_items = lp.common.lv.bodies.items.iter().count();
            let left = game
                .dispense_ordered(
                    lp,
                    (8, 64, 9),
                    Direction::North,
                    ItemStack::new("minecraft:stone", 1),
                    &[Behavior::PlaceBlock, Behavior::DropItem],
                )
                .unwrap();
            assert!(left.is_none());
            assert_eq!(game.block_at(lp, (8, 64, 8)), blocked);
            assert_eq!(lp.common.lv.bodies.items.iter().count(), before_items + 1);

            // SpawnMob uses the entity type on the stack and places one mob.
            set(game, lp, [11, 63, 8], "minecraft:stone");
            let before_mobs = lp.common.lv.bodies.mobs.iter().len();
            let left = game
                .dispense_ordered(
                    lp,
                    (10, 64, 8),
                    Direction::East,
                    ItemStack::new("minecraft:pig_spawn_egg", 2),
                    &[Behavior::SpawnMob],
                )
                .unwrap();
            assert_eq!(left.unwrap().count, 1);
            assert_eq!(lp.common.lv.bodies.mobs.iter().len(), before_mobs + 1);
            assert!(
                lp.common
                    .lv
                    .bodies
                    .mobs
                    .iter()
                    .any(|(_, mob)| mob.kind.id == "minecraft:pig")
            );

            // Missing typed entity data fails without a spawn or stack mutation,
            // allowing the explicitly ordered vanilla drop fallback.
            let before_items = lp.common.lv.bodies.items.iter().count();
            let left = game
                .dispense_ordered(
                    lp,
                    (14, 64, 8),
                    Direction::East,
                    ItemStack::new("minecraft:stone", 1),
                    &[Behavior::SpawnMob, Behavior::DropItem],
                )
                .unwrap();
            assert!(left.is_none());
            assert_eq!(lp.common.lv.bodies.items.iter().count(), before_items + 1);
        });
    }

    #[test]
    #[ignore = "daily"]
    fn wither_skull_behavior_builds_or_falls_through_without_mutation() {
        let mut resources = None;
        let mut fixture = crate::game::game_tests::tests::server_game(&mut resources);
        let game = fixture.game_mut();
        game.with_turn(|game, lp| {
            game.common.ui.difficulty = 2;
            crate::game::native_entity_refs::tests::fixture_resident_column(
                &mut lp.common.lv.world,
                (0, 0),
            );
            let set = |game: &mut ServerGame<'_>,
                       lp: &mut crate::game::server_side::ServerTurn,
                       p,
                       block: &str| {
                let state = game.pack.assets.registry.default_state(block).unwrap();
                game.level_set(lp, p, state).unwrap();
                state
            };
            // Vanilla WITHER_BASE is a 3-block soul-sand row with one centered
            // block below it; the skull is placed directly above the center.
            for x in 2..=4 {
                set(game, lp, [x, 64, 8], "minecraft:soul_sand");
            }
            set(game, lp, [3, 63, 8], "minecraft:soul_sand");
            let skull = ItemStack::new("minecraft:wither_skeleton_skull", 2);
            let left = game
                .dispense_ordered(
                    lp,
                    (3, 65, 9),
                    Direction::North,
                    skull,
                    &[Behavior::SpawnWitherFromWitherSkeletonSkull],
                )
                .unwrap();
            assert_eq!(left.unwrap().count, 1);
            let head = game.block_at(lp, (3, 65, 8));
            assert_eq!(
                &*game.common.res.facts().get(head).name,
                "minecraft:wither_skeleton_skull"
            );
            assert!(
                !lp.common
                    .lv
                    .bodies
                    .mobs
                    .iter()
                    .any(|(_, mob)| { mob.kind.id == "minecraft:wither" })
            );

            // A failed pattern is a nonterminal Failure: the explicit fallback
            // receives the untouched skull and drops it instead of consuming it.
            let before = lp.common.lv.bodies.items.iter().count();
            let left = game
                .dispense_ordered(
                    lp,
                    (8, 65, 9),
                    Direction::North,
                    ItemStack::new("minecraft:wither_skeleton_skull", 1),
                    &[
                        Behavior::SpawnWitherFromWitherSkeletonSkull,
                        Behavior::DropItem,
                    ],
                )
                .unwrap();
            assert!(left.is_none_or(|stack| stack.count == 0));
            assert_eq!(lp.common.lv.bodies.items.iter().count(), before + 1);
            assert!(
                game.common
                    .res
                    .facts()
                    .is_air(game.block_at(lp, (8, 65, 8)))
            );
        });
    }

    #[test]
    fn shoot_projectile_float_fields_match_vanilla_inclusive_bounds() {
        for field in ["uncertainty", "power"] {
            let valid = || {
                json!({
                    "type": "minecraft:shoot_projectile",
                    "offset": [0.0, 0.1, 0.0],
                    "scale": 0.7,
                    "uncertainty": 1.0,
                    "power": 1.0
                })
            };
            let mut missing = valid();
            missing.as_object_mut().unwrap().remove(field);
            assert!(decode_list(&json!([missing])).is_err(), "missing {field}");
            for endpoint in [0, 128] {
                let mut entry = valid();
                entry[field] = json!(endpoint);
                assert!(decode_list(&json!([entry])).is_ok(), "{field}={endpoint}");
            }
            for invalid in [json!("1"), json!(-0.01), json!(128.01), json!(null)] {
                let mut entry = valid();
                entry[field] = invalid.clone();
                assert!(decode_list(&json!([entry])).is_err(), "{field}={invalid}");
            }
        }

        // Fields owned by other behavior codecs are left to those codecs.
        assert!(
            decode_list(&json!([
                { "type": "drop_item", "power": -1 }
            ]))
            .is_ok()
        );
    }

    #[test]
    fn shoot_projectile_inline_sound_holder_preserves_fixed_range() {
        let projectile = |sound| {
            json!({
                "type": "minecraft:shoot_projectile",
                "offset": [0.0, 0.0, 0.0],
                "scale": 1.0,
                "uncertainty": 0.0,
                "power": 1.0,
                "sound": {
                    "sound": sound,
                    "volume": 1.0,
                    "pitch": 1.0,
                },
            })
        };
        let decoded = decode_list(&json!([projectile(json!({
            "sound_id": "minecraft:entity.arrow.shoot",
            "range": 24.5
        }))]))
        .unwrap();
        let Behavior::ShootProjectile(value) = &decoded[0] else {
            panic!("projectile behavior")
        };
        assert_eq!(
            value.sound.as_ref().and_then(|sound| sound.fixed_range),
            Some(24.5)
        );
        assert!(value.sound.as_ref().is_some_and(|sound| sound.direct));

        let decoded =
            decode_list(&json!([projectile(json!("minecraft:entity.arrow.shoot"))])).unwrap();
        let Behavior::ShootProjectile(value) = &decoded[0] else {
            panic!("projectile behavior")
        };
        assert_eq!(
            value.sound.as_ref().and_then(|sound| sound.fixed_range),
            None
        );
        assert!(!value.sound.as_ref().unwrap().direct);

        let decoded = decode_list(&json!([projectile(json!({
            "sound_id": "minecraft:entity.arrow.shoot",
            "range": "far"
        }))]))
        .unwrap();
        let Behavior::ShootProjectile(value) = &decoded[0] else {
            panic!("projectile behavior")
        };
        assert!(value.sound.as_ref().is_some_and(|sound| sound.direct));
        assert_eq!(
            value.sound.as_ref().and_then(|sound| sound.fixed_range),
            None
        );
    }

    #[test]
    #[ignore = "daily"]
    fn pack_dispense_behaviors_run_in_order_and_dropper_ignores_them() {
        use crate::game::{dispense_fixture, native_entity_refs::tests::with_game};
        use sunrise_gameplay_common::game::test_fixtures::run_with_game_stack;

        run_with_game_stack(|| {
            mod_platform::testing::with_mods(std::sync::Arc::from([]), || {
                with_game(|game| {
                    game.with_turn(|game, lp| {
                    let root = tempfile::tempdir().unwrap();
                    let write = crate::game::remote::recipe_properties::tests::cut_pack(root.path());
                    write("data/test/dispense_behavior/ordered.json", r#"[
                        {"type":"shoot_projectile","offset":[0.25,0.125,0.5],
                         "scale":1.0,"uncertainty":0.0,"power":128.0,
                         "sound":{"sound":"minecraft:block.dispenser.launch","volume":1.75,"pitch":0.5}},
                        {"type":"grow_plant"},{"type":"shear"},
                        {"type":"charge_respawn_anchor"},
                        {"type":"drop_item"}
                    ]"#);
                    write("data/test/dispense_behavior/disabled_tnt.json", r#"[
                        {"type":"spawn_tnt"},{"type":"drop_item"}
                    ]"#);
                    game.server.session.install_fixture_root(root.path());
                    game.build_registries();
                    game.reload_datapacks(lp, false, &[]).unwrap();

                    let pos = BlockPos::new(4, 64, 4);
                    let key = (pos.x, pos.y, pos.z);
                    let front = (5, 64, 4);
                    lp.common.lv.world.chunks.insert(
                        (0, 0),
                        std::sync::Arc::new(sunrise_level::chunk::Chunk::empty(0, 0)),
                    );
                    let default = |name| game.pack.assets.registry.default_state(name).unwrap();
                    let dispenser = game.common.with_props(default("minecraft:dispenser"), &[("facing", "east")]).unwrap();
                    let dropper = game.common.with_props(default("minecraft:dropper"), &[("facing", "east")]).unwrap();
                    let full_anchor = game.common.with_props(default("minecraft:respawn_anchor"), &[("charges", "4")]).unwrap();
                    let air = default("minecraft:air");
                    let copper = default("minecraft:copper_block");
                    let waxed_copper = default("minecraft:waxed_copper_block");
                    let stone = default("minecraft:stone");
                    lp.common.lv.world.set(pos.x, pos.y, pos.z, dispenser).unwrap();
                    lp.common.lv.world.set(front.0, front.1, front.2, full_anchor).unwrap();
                    lp.common.lv.world.block_entities.insert(key, BlockEntity::Chest(vec![None; 9]));

                    let item = |id, behavior| sunrise_items::item_nbt::item_from_snbt(&format!(
                        r#"{{id:"minecraft:{id}",count:2,components:{{"minecraft:dispense_behavior":{behavior}}}}}"#,
                    )).unwrap();
                    let dispense = |game: &mut ServerGame<'_>, lp: &mut crate::game::server_side::ServerTurn, stack, state| {
                        *lp.common.lv.world.block_entities.get_mut(&key).unwrap().slot_mut(0).unwrap() = Some(stack);
                        dispense_fixture::start_recording();
                        game.dispense_from(lp, pos, state).unwrap();
                        let events = dispense_fixture::stop_recording();
                        let count = lp.common.lv.world.block_entities.get(&key).unwrap().slots()[0].as_ref().unwrap().count;
                        (count, events.into_iter().filter(|line| line.starts_with("L ")).collect::<Vec<_>>())
                    };
                    let named = r#""test:ordered""#;
                    let storage = |lp: &crate::game::server_side::ServerTurn| lp.common.lv.bodies.items.len();
                    assert_eq!(dispense(game, lp, item("stone", named), dispenser),
                        (2, vec!["L 2000 4,64,4 5".into(), "L 1001 4,64,4 0".into()]));
                    assert_eq!(storage(lp), 0);

                    lp.common.lv.world.set(front.0, front.1, front.2, air).unwrap();
                    assert_eq!(dispense(game, lp, item("stone", named), dispenser),
                        (1, vec!["L 2000 4,64,4 5".into(), "L 1000 4,64,4 0".into()]));
                    assert_eq!(storage(lp), 1);

                    game.server.audio_capture_active = true;
                    assert_eq!(dispense(game, lp, item("arrow", named), dispenser),
                        (1, vec!["L 2000 4,64,4 5".into()]));
                    let (key_arrow, _) = lp.common.lv.bodies.projectiles.iter().next().unwrap();
                    let arrow = lp.common.lv.store.base(key_arrow).unwrap();
                    assert_eq!(arrow.position().components(), [5.75, 64.625, 5.0]);
                    assert_eq!(arrow.velocity.components(), [128.0, 0.0, 0.0]);
                    let sound = game.server.pending_sounds.last().unwrap();
                    assert_eq!((sound.event.as_str(), sound.source, sound.volume, sound.pitch),
                        ("minecraft:block.dispenser.launch", SoundSource::Blocks.index(), 1.75, 0.5));
                    assert_eq!(storage(lp), 1);

                    assert!(game.common.ui.rules.set("minecraft:tnt_explodes", sunrise_game_data::gamerules::Value::Bool(false)));
                    assert_eq!(dispense(game, lp, item("stone", r#""test:disabled_tnt""#), dispenser).0, 1);
                    assert_eq!(storage(lp), 2);
                    assert_eq!(dispense(game, lp, item("stone", "[]"), dispenser),
                        (2, vec!["L 1001 4,64,4 0".into(), "L 2000 4,64,4 5".into()]));
                    assert_eq!(storage(lp), 2);
                    let removed = sunrise_items::item_nbt::item_from_snbt(
                        r#"{id:"minecraft:stone",count:2,components:{"!minecraft:dispense_behavior":{}}}"#
                    ).unwrap();
                    assert_eq!(dispense(game, lp, removed, dispenser).0, 2);
                    assert_eq!(storage(lp), 2);
                    assert_eq!(dispense(game, lp, ItemStack::new("minecraft:stone", 2), dispenser).0, 1);
                    assert_eq!(storage(lp), 3);

                    lp.common.lv.world.set(front.0, front.1, front.2, copper).unwrap();
                    let wax_behavior = r#"[{type:"transform_block",transformer:"minecraft:honeycomb"}]"#;
                    assert_eq!(dispense(game, lp, item("honeycomb", wax_behavior), dispenser).0, 1);
                    assert_eq!(game.block_at(lp, front), waxed_copper);
                    assert_eq!(storage(lp), 3);

                    lp.common.lv.world.set(front.0, front.1, front.2, stone).unwrap();
                    let wax_then_drop = r#"[{type:"transform_block",transformer:"minecraft:honeycomb"},{type:"drop_item"}]"#;
                    assert_eq!(dispense(game, lp, item("honeycomb", wax_then_drop), dispenser).0, 1);
                    assert_eq!(game.block_at(lp, front), stone);
                    assert_eq!(storage(lp), 4);

                    lp.common.lv.world.set(pos.x, pos.y, pos.z, dropper).unwrap();
                    assert_eq!(dispense(game, lp, item("stone", "[]"), dropper).0, 1);
                    assert_eq!(storage(lp), 5);
                })
                });
            });
        });
    }

    #[test]
    #[ignore = "daily"]
    fn dropper_uses_registry_override_and_empty_dropper_emits_block_activate() {
        use crate::game::{dispense_fixture, native_entity_refs::tests::with_game};
        use sunrise_gameplay_common::game::test_fixtures::run_with_game_stack;

        run_with_game_stack(|| {
            mod_platform::testing::with_mods(std::sync::Arc::from([]), || {
                with_game(|game| {
                    game.with_turn(|game, lp| {
                        let root = tempfile::tempdir().unwrap();
                        let write =
                            crate::game::remote::recipe_properties::tests::cut_pack(root.path());
                        write(
                            "data/minecraft/dispense_behavior/dropper.json",
                            r#"[{"type":"transform_block","transformer":"minecraft:honeycomb"}]"#,
                        );
                        game.server.session.install_fixture_root(root.path());
                        game.build_registries();
                        game.reload_datapacks(lp, false, &[]).unwrap();

                        let pos = BlockPos::new(4, 64, 4);
                        let key = (pos.x, pos.y, pos.z);
                        let front = (5, 64, 4);
                        lp.common.lv.world.chunks.insert(
                            (0, 0),
                            std::sync::Arc::new(sunrise_level::chunk::Chunk::empty(0, 0)),
                        );
                        let default = |name| game.pack.assets.registry.default_state(name).unwrap();
                        let dropper = game
                            .common
                            .with_props(default("minecraft:dropper"), &[("facing", "east")])
                            .unwrap();
                        let copper = default("minecraft:copper_block");
                        let waxed_copper = default("minecraft:waxed_copper_block");
                        let stone = default("minecraft:stone");
                        lp.common.lv.world.set(pos.x, pos.y, pos.z, dropper).unwrap();
                        lp.common
                            .lv
                            .world
                            .block_entities
                            .insert(key, BlockEntity::Chest(vec![None; 9]));

                        // Empty dropper emits fail level event and GameEvent.BLOCK_ACTIVATE (26.4).
                        dispense_fixture::start_recording();
                        game.dispense_from(lp, pos, dropper).unwrap();
                        let empty_events = dispense_fixture::stop_recording();
                        assert!(empty_events.iter().any(|line| line == "L 1001 4,64,4 0"));
                        assert!(
                            empty_events
                                .iter()
                                .any(|line| line == "G 4,64,4 minecraft:block_activate")
                        );

                        // Overridden minecraft:dropper executes transform_block instead of dropping,
                        // even when the item itself carries an empty minecraft:dispense_behavior.
                        lp.common
                            .lv
                            .world
                            .set(front.0, front.1, front.2, copper)
                            .unwrap();
                        let stack = sunrise_items::item_nbt::item_from_snbt(
                            r#"{id:"minecraft:stone",count:2,components:{"minecraft:dispense_behavior":[]}}"#,
                        )
                        .unwrap();
                        *lp.common
                            .lv
                            .world
                            .block_entities
                            .get_mut(&key)
                            .unwrap()
                            .slot_mut(0)
                            .unwrap() = Some(stack);
                        dispense_fixture::start_recording();
                        game.dispense_from(lp, pos, dropper).unwrap();
                        let events = dispense_fixture::stop_recording();
                        assert_eq!(game.block_at(lp, front), waxed_copper);
                        assert_eq!(
                            lp.common
                                .lv
                                .world
                                .block_entities
                                .get(&key)
                                .unwrap()
                                .slots()[0]
                                .as_ref()
                                .unwrap()
                                .count,
                            1
                        );
                        assert_eq!(lp.common.lv.bodies.items.len(), 0);
                        assert!(events.iter().any(|line| line == "L 1000 4,64,4 0"));

                        // When the overridden behavior fails and has no drop_item fallback,
                        // nothing is dropped and the stack remains untouched.
                        lp.common
                            .lv
                            .world
                            .set(front.0, front.1, front.2, stone)
                            .unwrap();
                        dispense_fixture::start_recording();
                        game.dispense_from(lp, pos, dropper).unwrap();
                        let fail_events = dispense_fixture::stop_recording();
                        assert_eq!(game.block_at(lp, front), stone);
                        assert_eq!(
                            lp.common
                                .lv
                                .world
                                .block_entities
                                .get(&key)
                                .unwrap()
                                .slots()[0]
                                .as_ref()
                                .unwrap()
                                .count,
                            1
                        );
                        assert_eq!(lp.common.lv.bodies.items.len(), 0);
                        assert!(fail_events.iter().any(|line| line == "L 1001 4,64,4 0"));
                    });
                });
            });
        });
    }
}
