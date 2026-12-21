//! `DyeItem.interactLivingEntity`: the client hears it, the server changes wool.
use super::{Mob, MobSyncedRef, Species};
use crate::items::ItemStack;
use sunrise_core::nbt::Tag;
use sunrise_items::items::Items;

/// The sixteen vanilla DyeItems dispatch this interaction. Their DYE component
/// can be overridden or removed without changing the underlying Item class.
fn color(items: &Items, stack: &ItemStack) -> Option<u8> {
    if stack.count == 0 || !items.item_in_tag("minecraft:sheep_wool_dyes", &stack.item) {
        return None;
    }
    let vanilla = stack
        .item
        .strip_prefix("minecraft:")
        .and_then(|name| name.strip_suffix("_dye"))
        .and_then(|name| {
            sunrise_level::dyes::DYE_NAMES
                .iter()
                .position(|&d| d == name)
        })
        .map(|i| i as u8);
    let Some(data) = stack.data() else {
        return vanilla;
    };
    if data.other("!minecraft:dye").is_some() {
        return None;
    }
    let Some(value) = data.other("minecraft:dye") else {
        return vanilla;
    };
    let Tag::String(name) = value else {
        return None;
    };
    sunrise_level::dyes::DYE_NAMES
        .iter()
        .position(|&d| d == name.to_string_lossy())
        .map(|i| i as u8)
}

/// Whether this invocation plays DYE_USE. Client state is deliberately left
/// untouched, so repeated client clicks keep playing until metadata arrives.
/// Player.interactOn's creative count restoration belongs to the caller.
pub fn interact(
    items: &Items,
    mob: &mut Mob,
    synced: MobSyncedRef<'_>,
    stack: &mut ItemStack,
    client: bool,
) -> bool {
    if mob.species() != Species::Sheep
        || !synced.alive()
        || synced.species().and_then(|s| s.sheared()).unwrap_or(false)
    {
        return false;
    }
    let Some(color) = color(items, stack).filter(|&c| c != mob.extra.color) else {
        return false;
    };
    if !client {
        mob.extra.color = color;
        stack.count -= 1;
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mobs::MobSyncedWork;
    use std::sync::Arc;

    fn sheep() -> (Mob, MobSyncedWork) {
        let mut kind = crate::mobs::sensor_scan_tests::kind();
        Arc::make_mut(&mut kind).species = Species::Sheep;
        let mob = Mob::new(kind, 0.0);
        let synced = MobSyncedWork::for_mob(&mob, None);
        (mob, synced)
    }

    fn items() -> Items {
        Items::for_tests(std::collections::HashMap::from([(
            "minecraft:sheep_wool_dyes".to_owned(),
            ["test:custom_dye".to_owned(), "minecraft:red_dye".to_owned()]
                .into_iter()
                .collect(),
        )]))
    }

    #[test]
    fn client_repeats_without_consuming_or_predicting_the_color() {
        let (mut mob, synced) = sheep();
        let mut stack = ItemStack::new("minecraft:red_dye", 2);
        for _ in 0..2 {
            assert!(interact(
                &items(),
                &mut mob,
                synced.read(),
                &mut stack,
                true
            ));
            assert_eq!(mob.extra.color, 0);
            assert_eq!(stack.count, 2);
        }
        assert!(interact(
            &items(),
            &mut mob,
            synced.read(),
            &mut stack,
            false
        ));
        assert_eq!(mob.extra.color, 14);
        assert_eq!(stack.count, 1);
        assert!(!interact(
            &items(),
            &mut mob,
            synced.read(),
            &mut stack,
            true
        ));
        assert!(!interact(
            &items(),
            &mut mob,
            synced.read(),
            &mut stack,
            false
        ));
    }

    #[test]
    fn component_patch_controls_color_but_does_not_make_a_stone_a_dye_item() {
        let mut stack = ItemStack::new("minecraft:red_dye", 1);
        stack
            .data_mut()
            .set_other("minecraft:dye", Some(Tag::String("blue".into())));
        let items = items();
        assert_eq!(color(&items, &stack), Some(11));
        stack
            .data_mut()
            .set_other("!minecraft:dye", Some(Tag::Compound(Default::default())));
        assert_eq!(color(&items, &stack), None);
        let mut stone = ItemStack::new("minecraft:stone", 1);
        stone
            .data_mut()
            .set_other("minecraft:dye", Some(Tag::String("red".into())));
        assert_eq!(color(&items, &stone), None);
    }

    #[test]
    fn custom_tagged_item_needs_dye_component_and_untagged_item_is_rejected() {
        let items = items();
        let mut custom = ItemStack::new("test:custom_dye", 1);
        custom
            .data_mut()
            .set_other("minecraft:dye", Some(Tag::String("blue".into())));
        assert_eq!(color(&items, &custom), Some(11));
        let mut untagged = ItemStack::new("test:untagged", 1);
        untagged
            .data_mut()
            .set_other("minecraft:dye", Some(Tag::String("blue".into())));
        assert_eq!(color(&items, &untagged), None);
    }
}
