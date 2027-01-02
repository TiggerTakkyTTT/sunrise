#![cfg(test)]

#[cfg(test)]
pub(crate) mod tests {
    use sunrise_gameplay_common::game::tables::WorldTablesExt;
    #[test]
    #[ignore = "daily"]
    fn horse_inventory_click_keeps_complete_body_stack() {
        use mod_api::EntityId;
        use sunrise_core::geometry::Vec3;
        use sunrise_items::items::ItemStack;
        use sunrise_sim::store::{
            base::{DEFAULT_MAX_AIR, EntityBase},
            cold::ColdBase,
        };
        use sunrise_sim::{menu::Input, mobs::Mob};
        sunrise_gameplay::game::native_entity_refs::tests::with_game(|game| {
            game.with_turn(|game, lp| {
                let kind = game.res.mob_types().get("minecraft:horse").unwrap().clone();
                let mut mob = Mob::new(kind, 0.0);
                mob.extra.tame = true;
                let mut armor = ItemStack::new("minecraft:iron_horse_armor", 3);
                armor.damage = 7;
                armor
                    .data_mut()
                    .enchantments
                    .push(("minecraft:unbreaking".into(), 2));
                mob.extra.set_body_stack(Some(armor.clone()));
                let base = EntityBase::new(
                    EntityId::new(12).unwrap(),
                    mob.kind.type_key,
                    [0, 0, 0, 12],
                    Vec3::ZERO,
                    DEFAULT_MAX_AIR,
                );
                let key = game.admit_new_mob(lp, base, ColdBase::new(), mob);
                let mut menu = game.mount_engine_menu(lp, 12, 0).unwrap();
                assert_eq!(menu.slot(1), Some(&armor));
                let at = sunrise_gameplay_common::game::SideGame::at_ref(&*game, &*lp);
                let env = game.menu_env(lp, &at);
                let _ = menu.click(&env, 2, 0, Input::Pickup);
                game.lan_mount_store(lp, 12, 0, &menu);
                assert_eq!(
                    lp.common
                        .lv
                        .bodies
                        .mobs
                        .get(key)
                        .unwrap()
                        .equipment_stacks()[6],
                    Some(armor.clone())
                );
                // The armor stayed in its slot: only a stack the menu puts there is a
                // guaranteed drop (`Mob.createEquipmentSlotContainer`).
                let preserved = |lp: &sunrise_gameplay::game::server_side::ServerTurn| {
                    let horse = lp.common.lv.bodies.mobs.get(key).unwrap();
                    ["saddle", "body"]
                        .map(|slot| sunrise_sim::mobs::drops::is_preserved(horse, slot))
                };
                assert_eq!(preserved(lp), [false, false]);
                assert!(!lp.common.lv.bodies.mobs.get(key).unwrap().persistent);
                // The saddle from the first inventory slot, then the armor off and on again.
                let mut menu = game.mount_engine_menu(lp, 12, 0).unwrap();
                menu.load_slot(2, Some(ItemStack::new("minecraft:saddle", 1)));
                for (slot, expected, expected_persistent) in [
                    (2, [false, false], false),
                    (0, [true, false], true),
                    (1, [true, false], true),
                    (1, [true, true], true),
                ] {
                    let at = sunrise_gameplay_common::game::SideGame::at_ref(&*game, &*lp);
                    let env = game.menu_env(lp, &at);
                    let _ = menu.click(&env, slot, 0, Input::Pickup);
                    game.lan_mount_store(lp, 12, 0, &menu);
                    assert_eq!(preserved(lp), expected, "slot {slot}");
                    assert_eq!(
                        lp.common.lv.bodies.mobs.get(key).unwrap().persistent,
                        expected_persistent,
                        "slot {slot} persistent"
                    );
                }
                // Gear a command gave the mount, then a hotbar key with an equal stack, or half
                // of the stack taken: `setByPlayer` guarantees the drop and marks the mount
                // persistent, `splitTheItem` does neither.
                let saddle = ItemStack::new("minecraft:saddle", 1);
                armor.count = 1;
                let mut two = armor.clone();
                two.count = 2;
                for (slot, button, input, expected, expected_persistent) in [
                    (0, 0, Input::Swap, [true, false], true),
                    (1, 1, Input::Swap, [false, true], true),
                    (1, 1, Input::Pickup, [false, false], false),
                ] {
                    let horse = lp.common.lv.bodies.mobs.get_mut(key).unwrap();
                    horse.extra.drop_chances = None;
                    horse.persistent = false;
                    horse.set_saddle(Some(saddle.clone()));
                    let worn = if input == Input::Swap { &armor } else { &two };
                    horse.extra.set_body_stack(Some(worn.clone()));
                    let mut menu = game.mount_engine_menu(lp, 12, 0).unwrap();
                    menu.load_slot(29, Some(saddle.clone()));
                    menu.load_slot(30, Some(armor.clone()));
                    let at = sunrise_gameplay_common::game::SideGame::at_ref(&*game, &*lp);
                    let env = game.menu_env(lp, &at);
                    let _ = menu.click(&env, slot, button, input);
                    game.lan_mount_store(lp, 12, 0, &menu);
                    assert_eq!(preserved(lp), expected, "slot {slot} {input:?}");
                    assert_eq!(
                        lp.common.lv.bodies.mobs.get(key).unwrap().persistent,
                        expected_persistent,
                        "slot {slot} {input:?} persistent"
                    );
                }
                // Control: saddling a tame horse by hand sets only the guaranteed drop, not
                // `PersistenceRequired` (`Equippable.equipOnTarget`).
                let horse = lp.common.lv.bodies.mobs.get_mut(key).unwrap();
                horse.extra.drop_chances = None;
                horse.persistent = false;
                horse.set_saddle(None);
                lp.common.pl.selected = 0;
                lp.common.pl.inventory[0] = Some(saddle.clone());
                assert!(game.interact_mount(lp, key, "minecraft:saddle"));
                assert_eq!(preserved(lp), [true, false]);
                assert!(!lp.common.lv.bodies.mobs.get(key).unwrap().persistent);
            });
        });
    }
}
