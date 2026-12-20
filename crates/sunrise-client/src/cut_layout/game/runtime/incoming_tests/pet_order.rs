//! `Wolf::mobInteract` and `Cat::mobInteract` collar-dye tag and `minecraft:dye` component tests (#6908).
#![cfg(feature = "client")]
use super::*;
use std::sync::Arc;
use sunrise_core::nbt::Tag;

pub(crate) const WOLF: u32 = 50;
pub(crate) const CAT: u32 = 51;

#[allow(unused_imports)]
pub(crate) use crate::game::client_side::core_tests_client::pet_order_tests::game;

fn entity_key(
    lp: &sunrise_gameplay::game::server_side::ServerTurn,
    id: u32,
) -> Option<sunrise_sim::store::key::EntityKey> {
    lp.common
        .lv
        .store
        .by_id(mod_api::EntityId::new(id)?)?
        .entity_key()
}

/// Use `stack` on the pet `id`: (sitting, collar colour, item count left).
fn use_on(
    game: &mut sunrise_gameplay::game::ServerGame<'_>,
    lp: &mut sunrise_gameplay::game::server_side::ServerTurn,
    id: u32,
    stack: ItemStack,
) -> (bool, u8, u32) {
    lp.common.pl.inventory[0] = Some(stack);
    let target = Some(InteractTarget {
        id: id as i32,
        location: [0.0, 0.5, 0.0],
    });
    lp.common
        .pl
        .player
        .set_live(sunrise_sim::motion::PlayerMotion::new(
            game.motion,
            sunrise_core::geometry::Vec3::new(0.5, 64.0, 0.5),
        ));
    game.interact_mob(lp, target).unwrap();
    let _ = lp.common.pl.player.take_live();
    let mob = lp
        .common
        .lv
        .bodies
        .mobs
        .get(entity_key(lp, id).unwrap())
        .unwrap();
    let left = lp.common.pl.inventory[0].as_ref().map_or(0, |s| s.count);
    (mob.extra.sitting, mob.extra.color, left)
}

pub(crate) fn use_on_wolf(
    game: &mut sunrise_gameplay::game::ServerGame<'_>,
    lp: &mut sunrise_gameplay::game::server_side::ServerTurn,
    item: &str,
) -> (bool, u8, u32) {
    use_on(game, lp, WOLF, ItemStack::new(item, 1))
}

#[test]
#[ignore = "daily"]
fn the_collars_own_dye_leaves_a_wolf_as_it_was() {
    let mut resources = None;
    let mut game = game(&mut resources);
    game.with_turn(|game, lp| {
        let red = lp
            .common
            .lv
            .bodies
            .mobs
            .get(entity_key(lp, WOLF).unwrap())
            .unwrap()
            .extra
            .color;
        assert_eq!(
            sunrise_level::dyes::DYE_NAMES[usize::from(red)],
            "red",
            "a tamed wolf's collar starts red"
        );
        // The colour it already has: toggles sitting and leaves the dye (#8195).
        assert_eq!(use_on_wolf(game, lp, "minecraft:red_dye"), (true, red, 1));
        // Another colour dyes the collar and is used up; the wolf keeps sitting.
        let (sitting, color, left) = use_on_wolf(game, lp, "minecraft:blue_dye");
        assert!(sitting);
        assert_eq!(sunrise_level::dyes::DYE_NAMES[usize::from(color)], "blue");
        assert_eq!(left, 0);
        // Any other item still makes the owner's wolf stand.
        assert!(!use_on_wolf(game, lp, "minecraft:stick").0);
        // And the collar's own dye makes a standing wolf sit without consuming it.
        assert_eq!(
            use_on_wolf(game, lp, "minecraft:blue_dye"),
            (true, color, 1)
        );
    });
}

#[test]
#[ignore = "daily"]
fn collar_dye_plays_dye_use_sound_only_on_recolor() {
    let mut resources = None;
    let mut game = game(&mut resources);
    game.server.audio_capture_active = true;
    game.with_turn(|game, lp| {
        for (id, label) in [(WOLF, "wolf"), (CAT, "cat")] {
            let key = entity_key(lp, id).unwrap();
            let pos =
                sunrise_sim::mobs::mob_read(&lp.common.lv.bodies.mobs, &lp.common.lv.store, key)
                    .unwrap()
                    .base
                    .position();
            let feet = [pos.x, pos.y, pos.z];

            // Same-color dye emits no recolor sound and consumes nothing.
            game.server.bound_sounds.clear();
            let (sitting, color, left) =
                use_on(game, lp, id, ItemStack::new("minecraft:red_dye", 1));
            assert!(sitting, "same-color dye toggles sitting on {label}");
            assert_eq!(color, 14);
            assert_eq!(left, 1);
            assert!(
                game.server.bound_sounds.is_empty(),
                "same-color dye must not play dye.use on {label}"
            );

            // Different-color dye by owner plays item.dye.use at the pet's feet.
            game.server.bound_sounds.clear();
            let (_, color, left) = use_on(game, lp, id, ItemStack::new("minecraft:blue_dye", 1));
            assert_eq!(color, 11);
            assert_eq!(left, 0);
            assert_eq!(
                game.server.bound_sounds.len(),
                1,
                "recoloring {label} must emit one bound sound"
            );
            let sound = &game.server.bound_sounds[0];
            assert_eq!(sound.name, "minecraft:item.dye.use");
            assert_eq!(sound.source, mod_api::SoundSource::Players);
            assert_eq!(sound.volume, 1.0);
            assert_eq!(sound.pitch, 1.0);
            assert_eq!(sound.emitter, id);
            assert_eq!(sound.at, feet);
            assert!(sound.except.is_none());

            // Non-owner holding a different-color dye emits no recolor sound and leaves collar alone.
            lp.common.lv.bodies.mobs.get_mut(key).unwrap().extra.owner = Some([0, 0, 0, 99]);
            game.server.bound_sounds.clear();
            let (_, color, left) = use_on(game, lp, id, ItemStack::new("minecraft:green_dye", 1));
            assert_eq!(color, 11);
            assert_eq!(left, 1);
            assert!(
                game.server.bound_sounds.is_empty(),
                "non-owner dye must not play dye.use on {label}"
            );
        }
    });
}

#[test]
#[ignore = "daily"]
fn the_collars_read_the_stacks_dye_component_through_the_tag() {
    let mut resources = None;
    let mut game = game(&mut resources);
    game.with_turn(|game, lp| {
        // A `minecraft:dye` override colours the collar, consumes one item, and does not sit the pet.
        let mut override_blue = ItemStack::new("minecraft:red_dye", 2);
        override_blue
            .data_mut()
            .set_other("minecraft:dye", Some(Tag::String("blue".into())));
        let (sitting, color, left) = use_on(game, lp, WOLF, override_blue.clone());
        assert!(!sitting, "a colour change never sits a wolf");
        assert_eq!(sunrise_level::dyes::DYE_NAMES[usize::from(color)], "blue");
        assert_eq!(left, 1);
        let (sitting, color, left) = use_on(game, lp, CAT, override_blue);
        assert!(!sitting, "a colour change never sits a cat");
        assert_eq!(sunrise_level::dyes::DYE_NAMES[usize::from(color)], "blue");
        assert_eq!(left, 1);

        // A removed `minecraft:dye` skips wolf armor/cat healing and falls through to sit.
        let mut removed = ItemStack::new("minecraft:red_dye", 2);
        removed
            .data_mut()
            .set_other("!minecraft:dye", Some(Tag::Compound(Default::default())));
        assert_eq!(use_on(game, lp, WOLF, removed.clone()), (true, 11, 2));
        assert_eq!(use_on(game, lp, CAT, removed), (true, 11, 2));

        // A content item added to the collar-dye tag with `minecraft:dye` colours the collar.
        let mut items = game.items().clone();
        for tag in ["minecraft:wolf_collar_dyes", "minecraft:cat_collar_dyes"] {
            items
                .item_tags
                .entry(tag.into())
                .or_default()
                .insert("minecraft:stick".into());
        }
        game.server_items = Some(Arc::new(items));
        let mut tagged = ItemStack::new("minecraft:stick", 2);
        tagged
            .data_mut()
            .set_other("minecraft:dye", Some(Tag::String("green".into())));
        assert_eq!(use_on(game, lp, WOLF, tagged.clone()), (true, 13, 1));
        assert_eq!(use_on(game, lp, CAT, tagged.clone()), (true, 13, 1));

        // Re-applying the current collar colour consumes nothing and toggles sit on both.
        assert_eq!(use_on(game, lp, WOLF, tagged.clone()), (false, 13, 2));
        assert_eq!(use_on(game, lp, CAT, tagged), (false, 13, 2));

        // An item outside the collar-dye tag only toggles sit even with a `minecraft:dye` component.
        let mut outside = ItemStack::new("minecraft:bone", 2);
        outside
            .data_mut()
            .set_other("minecraft:dye", Some(Tag::String("red".into())));
        assert_eq!(use_on(game, lp, WOLF, outside.clone()), (true, 13, 2));
        assert_eq!(use_on(game, lp, CAT, outside), (true, 13, 2));

        // A collar-dye tag hit without a differing dye skips wolf armor equip and cat healing.
        let mut items = game.items().clone();
        items
            .item_tags
            .entry("minecraft:wolf_collar_dyes".into())
            .or_default()
            .insert("minecraft:wolf_armor".into());
        items
            .item_tags
            .entry("minecraft:cat_collar_dyes".into())
            .or_default()
            .insert("minecraft:cod".into());
        game.server_items = Some(Arc::new(items));
        assert_eq!(
            use_on(game, lp, WOLF, ItemStack::new("minecraft:wolf_armor", 1)),
            (false, 13, 1),
            "a wolf collar-dye tag item without dye skips armor equip and toggles sit"
        );
        assert!(
            lp.common
                .lv
                .bodies
                .mobs
                .get(entity_key(lp, WOLF).unwrap())
                .unwrap()
                .extra
                .body_id()
                .is_none()
        );
        let cat = entity_key(lp, CAT).unwrap();
        game.with_mob_synced(lp, cat, |synced| synced.set_health(2.0))
            .expect("the cat is a mob");
        // Breeding cooldown makes `Animal.mobInteract` pass so `Cat.mobInteract` reaches sit toggle.
        lp.common.lv.bodies.mobs.get_mut(cat).unwrap().extra.age = 600;
        assert_eq!(
            use_on(game, lp, CAT, ItemStack::new("minecraft:cod", 1)),
            (false, 13, 1),
            "a cat collar-dye tag item without dye skips healing and toggles sit"
        );
        assert_eq!(
            sunrise_sim::mobs::mob_synced_ref(&lp.common.lv.store, cat)
                .unwrap()
                .health(),
            2.0
        );
    });
}
