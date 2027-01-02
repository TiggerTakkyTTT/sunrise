//! Allays on the game side: spotting and picking up matching drops,
//! throwing their load to the player or note block, dancing to jukeboxes,
//! and the hand-over interaction (`Allay.mobInteract`).

use super::level_sounds_common::LevelSound;
use crate::game::server_side::creatures_server::borrowed_tick::mob_read;
use mod_api::SoundSource;
use {
    sunrise_items::items::ItemStack, sunrise_sim::first_person_sim::Hand,
    sunrise_sim::mobs::Species, sunrise_sim::mobs::allay, sunrise_sim::store::key::EntityKey,
};

impl crate::game::ServerGame<'_> {
    /// `Allay.mobInteract`'s `level().playSound(player, this, sound, NEUTRAL,
    /// 2, 1)`, bound to allay `allay`. Vanilla leaves the player out because
    /// their client played it; Sunrise's own client plays it from the
    /// packet, so every player gets it.
    fn play_allay_sound(&mut self, sound: &str, at: [f64; 3], allay: u32) {
        let sound = LevelSound::new(sound, at, 2.0, 1.0).in_source(SoundSource::Neutral);
        self.play_bound_sound(sound, allay, None);
    }

    pub(in crate::game) fn tick_allays(&mut self, lp: &mut crate::game::server_side::ServerTurn) {
        sunrise_gameplay::allays::tick_allays(&mut crate::game::server_side::ServerAt {
            g: &mut *self,
            lp: &mut *lp,
        });
    }
    /// `Allay.mobInteract`: duplicate when dancing with an amethyst shard,
    /// take the held item, or hand back what it holds.
    pub(in crate::game) fn interact_allay(
        &mut self,
        lp: &mut crate::game::server_side::ServerTurn,
        key: EntityKey,
        item: Option<&ItemStack>,
    ) -> bool {
        let Some(read) = mob_read(&lp.common.lv.bodies.mobs, &lp.common.lv.store, key) else {
            return false;
        };
        let (m, base) = (read.mob, read.base);
        if m.species() != Species::Allay || !read.synced.alive() {
            return false;
        }
        let id = base.id.get();
        let at = base.position().components();
        let shard = item.is_some_and(|s| {
            self.items()
                .item_tags
                .get("minecraft:duplicates_allays")
                .is_some_and(|tag| tag.contains(&*s.item))
        });
        let holds = m.extra.main_hand_id().is_some();
        if m.extra.flag && shard && m.extra.egg_time == 0 {
            if let Some(m) = lp.common.lv.bodies.mobs.get_mut(key) {
                m.extra.egg_time = 6000;
            }
            if let Some(copy) = self.spawn_mob_raw(lp, "minecraft:allay", at, true)
                && let Some(c) = self.mob_object_mut(lp, copy)
            {
                c.extra.egg_time = 6000;
                if let Some(copy_key) = self.mob_key_by_id(lp, copy) {
                    self.lan_add_joined(lp, copy_key);
                }
            }
            // Allay.duplicateAllay: entity event 18, three spawnHeartParticle.
            self.mob_event_particles(lp, id, 18);
            self.play_allay_sound("minecraft:block.amethyst_block.chime", at, id);
            self.consume_held(lp);
            return true;
        }
        let acting = self.acting_uuid(lp);
        if !holds && let Some(mut given) = item.cloned() {
            let Some(m) = lp.common.lv.bodies.mobs.get_mut(key) else {
                return false;
            };
            // `Allay.mobInteract` hands over one item, its components and all.
            given.count = 1;
            m.extra.set_main_hand_stack(Some(given));
            // `Allay.mobInteract` remembers LIKED_PLAYER by UUID.
            allay::like_player(m, acting);
            self.play_allay_sound("minecraft:entity.allay.item_given", at, id);

            self.consume_held(lp);
            return true;
        }
        // Allay.mobInteract takes the item back only through an empty main hand.
        if holds && item.is_none() && self.common.hand == Hand::Main {
            let Some(m) = lp.common.lv.bodies.mobs.get_mut(key) else {
                return false;
            };
            // The hand's stack keeps the components (a potion) the items came with.
            let held = m
                .extra
                .main_hand_stack()
                .cloned()
                .unwrap_or_else(|| ItemStack::new("minecraft:air", 1));
            m.extra.set_main_hand(None);
            let carried = m.extra.allay.as_mut().and_then(|st| st.inventory.take());
            allay::forget_liked_player(m);
            self.play_allay_sound("minecraft:entity.allay.item_taken", at, id);

            // Allay.mobInteract ends with swing(MAIN_HAND, ...).
            if let Some(m) = lp.common.lv.bodies.mobs.get_mut(key) {
                m.swing();
            }
            if let Some(stack) = carried {
                self.throw_mob_item(lp, key, stack, at, (0.3, 0.3, 0.3), 0.3);
            }
            self.give_or_drop_stack(lp, ItemStack { count: 1, ..held });
            return true;
        }
        false
    }
}

use sunrise_gameplay_common::game::tables::GameItems as _;

use sunrise_gameplay_common::game::item_use_stacks::ItemUseStacksGameExt1 as _;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::native_entity_refs::tests::{
        prepare_entity_ticking_neighborhood, with_game_at,
    };
    use mod_api::EntityId;
    use sunrise_core::{
        geometry::Vec3,
        position::ChunkPos,
        prepared_test_support::{SERVER_INPUTS, WORLDGEN_INPUTS},
        random::LegacyRandom,
    };
    use sunrise_sim::{
        health::TestLevel,
        mobs::{Mob, MobSyncedWork, animal_brain, item_sensor::DroppedItems},
        store::base::{DEFAULT_MAX_AIR, EntityBase},
    };

    #[test]
    #[ignore = "daily"]
    fn allay_remembers_the_same_drop_between_item_sensor_ticks() {
        let root = crate::prepared_test_root::prepared_root(&[WORLDGEN_INPUTS, SERVER_INPUTS]);
        with_game_at(root, |game| {
            game.with_turn(|game, lp| {
                prepare_entity_ticking_neighborhood(game, lp, ChunkPos::new(0, 0));
                let kind = game.common.res.mob_types()["minecraft:allay"].clone();
                let mut mob = Mob::with_random(kind, 0.0, LegacyRandom::new(12_345));
                let mut base = EntityBase::new(
                    EntityId::new(99).unwrap(),
                    mob.kind.type_key,
                    [0; 4],
                    Vec3::new(8.5, 201.0, 8.5),
                    DEFAULT_MAX_AIR,
                );
                let gold = || ItemStack::new("minecraft:gold_ingot", 1);
                mob.extra.set_main_hand_stack(Some(gold()));
                let mut synced = MobSyncedWork::for_mob(&mob, None);
                game.spawn_item(lp, gold(), [6.5, 201.0, 8.5], [0.0; 3], 0);
                let west = game.just_spawned_item_key(lp).unwrap();
                let west_id = lp.common.lv.store.base(west).unwrap().id;
                let west_handle = game.server_mint_entity(lp, west_id.get()).unwrap();
                game.spawn_item(lp, gold(), [10.8, 201.0, 8.5], [0.0; 3], 0);
                let east = game.just_spawned_item_key(lp).unwrap();
                let east_id = lp.common.lv.store.base(east).unwrap().id;
                let mut test_level = TestLevel::new(0);
                let mut level = test_level.level();

                // Java 26.3 with the same seeded allay's sensor delay: scans
                // on ticks 15 and 35. Movement and removal between scans do
                // not change the remembered entity.
                for tick in 1..=35 {
                    if tick == 16 {
                        assert!(game.entity_teleport_to(lp, west_handle, [7.75, 201.0, 8.5], None));
                    }
                    if tick == 17 {
                        assert!(game.entity_teleport_to(
                            lp,
                            west_handle,
                            [7.875, 201.0, 8.5],
                            None
                        ));
                        assert!(game.remove_dropped(lp, west).is_some());
                    }
                    let view = crate::game::server_side::ServerAtRef { g: game, lp };
                    let w = view.mob_world_base(&[]);
                    animal_brain::tick(
                        &mut mob,
                        &mut base,
                        &mut synced,
                        &w,
                        &mut level,
                        &mut Vec::new(),
                    );

                    let wanted = allay::wanted_item(&mob);
                    let live_x = wanted.and_then(|id| {
                        DroppedItems::new(&lp.common.lv.store, &lp.common.lv.bodies.items)
                            .by_id(id)
                            .map(|(_, base)| base.position().x)
                    });
                    let expected = match tick {
                        1..=14 => (None, None),
                        15 => (Some(west_id), Some(6.5)),
                        16 => (Some(west_id), Some(7.75)),
                        17..=34 => (Some(west_id), None),
                        _ => (Some(east_id), Some(10.8)),
                    };
                    assert_eq!((wanted, live_x), expected, "sensor tick {tick}");
                    let tracked_x = allay::wanted_position(&mob, &w).map(|position| position[0]);
                    let expected_x = match tick {
                        17..=34 => Some(7.875),
                        _ => expected.1,
                    };
                    assert_eq!(tracked_x, expected_x, "tracked position at tick {tick}");
                }
            });
        });
    }
}
