//! Allays picking up matching item stacks on the logical server.
use crate::mob_level::MobLevel;
use sunrise_sim::{
    mobs::{Species, allay, mob_read},
    store::key::EntityKey,
};

pub fn tick_allays(level: &mut impl MobLevel) {
    let griefing = level.mob_griefing();
    let allays: Vec<EntityKey> = level.parts().mobs.species_keys(Species::Allay);
    for key in allays {
        if !level.was_ticked(key) {
            continue;
        }
        let (id, loots, reach) = {
            let p = level.parts();
            let Some(r) = mob_read(p.mobs, p.store, key) else {
                continue;
            };
            if !r.synced.alive() || r.mob.extra.main_hand_stack().is_none() {
                continue;
            }
            (
                r.base.id.get(),
                r.mob.can_pick_up_loot(),
                allay::pickup_reach(r.mob.bounds(r.base)),
            )
        };
        // Mob.aiStep takes each eligible drop from one level-order list.
        if loots && level.entity_grief(id, griefing) {
            for item_key in level.parts().dropped_in(reach) {
                let before = {
                    let p = level.parts();
                    let (Some(item), Some(m)) = (p.dropped.get(item_key), p.mobs.get(key)) else {
                        continue;
                    };
                    if item.pickup_delay > 0
                        || p.store.base(item_key).is_none_or(|base| base.is_removed())
                        || !allay::wants_item(m, &item.stack)
                    {
                        continue;
                    }
                    item.clone()
                };
                // InventoryCarrier.pickUpItem credits the thrower before inserting the stack.
                level.on_item_pickup(key, &before);
                let taken = {
                    let p = level.parts();
                    let (Some(item), Some(m)) = (p.dropped.get(item_key), p.mobs.get_mut(key))
                    else {
                        continue;
                    };
                    if p.store.base(item_key).is_none_or(|base| base.is_removed())
                        || item.stack_revision != before.stack_revision
                        || !allay::wants_item(m, &item.stack)
                    {
                        continue;
                    }
                    let max = m.kind.inventory_stack_limit(&item.stack);
                    m.extra.allay.as_mut().unwrap().add(item.stack.clone(), max)
                };
                if taken == 0 {
                    continue;
                }
                let mut packet_item = before;
                packet_item.stack.count = taken;
                level.take(id, item_key, &packet_item);
                let Some(item) = level.parts().dropped.get_mut(item_key) else {
                    continue;
                };
                item.stack.count -= taken;
                if item.stack.count == 0 {
                    level.discard_item(item_key);
                } else {
                    level.sync_item_stack(item_key);
                }
            }
        }
    }
}
