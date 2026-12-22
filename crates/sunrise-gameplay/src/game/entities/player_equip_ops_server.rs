//! Server-side `LivingEntity.onEquipItem` hook, sound, and game event for players.
use crate::game::ServerGame;
use sunrise_gameplay_common::game::player_equip::ARMOR;
use sunrise_items::items::ItemStack;

impl ServerGame<'_> {
    pub(in crate::game) fn server_player_equipped(
        &mut self,
        lp: &mut crate::game::server_side::ServerTurn,
        slot: &str,
        new: Option<&ItemStack>,
    ) {
        if self.common.spectator(&lp.common) {
            return;
        }
        let Some(at) = lp
            .common
            .pl
            .player
            .as_ref()
            .filter(|_| self.acting_in_level_in_place(lp))
            .map(|p| p.position)
        else {
            return;
        };
        let at = [at.x, at.y, at.z];
        let equippable = new.and_then(|stack| {
            let equippable = sunrise_sim::item_sync::equippable(stack, self.items())?;
            Some((equippable.slot == slot, self.items().equip_sound(stack)))
        });
        if let Some((true, Some(sound))) = &equippable {
            let players = sunrise_level::sim_settings::SOUND_SOURCES
                .iter()
                .position(|s| *s == "player")
                .unwrap_or(0);
            self.server_play_sound_on(players, sound, at, 1.0, 1.0);
        }
        if ARMOR.contains(&slot) {
            let event = if equippable.is_some() {
                "minecraft:equip"
            } else {
                "minecraft:unequip"
            };
            let ctx = self.player_context(lp, None);
            self.post_game_event(lp, event, at, ctx);
        }
    }
}

use sunrise_gameplay_common::game::tables::GameItems as _;

#[cfg(test)]
mod tests {
    use super::ServerGame;
    use crate::dispense_rules::Slot;
    use sunrise_sim::mobs::{Mob, Species};

    fn mob_of(species: Species) -> Mob {
        let mut kind = (*sunrise_sim::mobs::sensor_scan_tests::kind()).clone();
        kind.species = species;
        Mob::new(std::sync::Arc::new(kind), 0.0)
    }

    #[test]
    fn resolve_mob_equip_sound_respects_optional_and_custom_saddle_sounds() {
        let pig = mob_of(Species::Pig);
        let camel = mob_of(Species::Camel);
        let horse = mob_of(Species::Horse);

        // Absent equip_sound stays silent even on a saddle slot (26.4 optional equip_sound).
        assert_eq!(
            ServerGame::resolve_mob_equip_sound(&pig, Slot::Saddle, None),
            None
        );
        assert_eq!(
            ServerGame::resolve_mob_equip_sound(&horse, Slot::Body, None),
            None
        );

        // Saddleable.DEFAULT_EQUIP_SOUND (`minecraft:entity.horse.saddle`) resolves to each mob's saddle sound.
        assert_eq!(
            ServerGame::resolve_mob_equip_sound(
                &pig,
                Slot::Saddle,
                Some("minecraft:entity.horse.saddle".into()),
            )
            .as_deref(),
            Some("minecraft:entity.pig.saddle")
        );
        assert_eq!(
            ServerGame::resolve_mob_equip_sound(
                &camel,
                Slot::Saddle,
                Some("minecraft:entity.horse.saddle".into()),
            )
            .as_deref(),
            Some("minecraft:entity.camel.saddle")
        );

        // Custom component-defined equip_sound on a saddle is preserved (MC-280455).
        assert_eq!(
            ServerGame::resolve_mob_equip_sound(
                &pig,
                Slot::Saddle,
                Some("minecraft:block.bell.use".into()),
            )
            .as_deref(),
            Some("minecraft:block.bell.use")
        );
        assert_eq!(
            ServerGame::resolve_mob_equip_sound(
                &camel,
                Slot::Saddle,
                Some("minecraft:block.bell.use".into()),
            )
            .as_deref(),
            Some("minecraft:block.bell.use")
        );

        // Non-saddle slots play their explicit equip_sound unchanged.
        assert_eq!(
            ServerGame::resolve_mob_equip_sound(
                &horse,
                Slot::Body,
                Some("minecraft:entity.horse.armor".into()),
            )
            .as_deref(),
            Some("minecraft:entity.horse.armor")
        );
    }
}
