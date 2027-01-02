//! Copper golem constants and role-neutral item/shearing queries.
use sunrise_sim::{mobs::Mob, store::key::EntityKey};

/// `Mob.dropPreservedEquipment`: only the slots with a guaranteed drop, taken off the golem.
pub use sunrise_sim::mobs::drops::drop_preserved_equipment as golem_preserved_equipment;

/// `ContainerOpenersCounter.CHECK_TICK_DELAY`.
pub const RECHECK_TICKS: i64 = 5;

impl crate::game::CommonGame<'_> {
    /// `readyForShearing`: the antenna holds a flower shears take.
    pub fn golem_shearable(&self, lp: &crate::game::CommonTurn, key: EntityKey) -> bool {
        lp.lv
            .bodies
            .mobs
            .get(key)
            .and_then(Mob::saddle_item)
            .is_some_and(|a| {
                self.res
                    .items()
                    .item_tags
                    .get("minecraft:shearable_from_copper_golem")
                    .is_some_and(|t| t.contains(&*a.item))
            })
    }
}
