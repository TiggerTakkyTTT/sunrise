use super::*;
use serde_json::json;

struct Declares;
#[mod_api::__subscriptions]
impl mod_api::Hooks for Declares {
    fn register(&self, r: &mut dyn mod_api::Registrar, _: &mod_api::RegistrationContext) {
        r.register_world_clock("dungeon");
        r.register_block_state_provider_type("altitude", Altitude);
    }
}

struct Altitude;
impl mod_api::BlockStateProviderType for Altitude {
    fn decode(
        &self,
        _: &dyn mod_api::BlockStateProviderDecodeContext,
        _: &mod_api::Tag,
    ) -> std::result::Result<Arc<dyn mod_api::BlockStateProvider>, mod_api::FeatureError> {
        unreachable!("no file is read")
    }
}

fn items() -> Items {
    let mut items = Items::empty();
    let registry = |id: &str| json!({"ids": [id], "tags": []});
    items.component_registry = Arc::new(sunrise_game_data::registries::Registries::from_export(
        &json!({"by_registry": {
            "minecraft:block": registry("minecraft:stone"),
            "minecraft:item": registry("minecraft:stick"),
            "minecraft:sound_event": registry("minecraft:ui.button.click"),
            "minecraft:trigger_type": registry("minecraft:tick"),
            "minecraft:worldgen/feature_type": registry("minecraft:tree"),
            "minecraft:worldgen/block_state_provider_type": registry("minecraft:simple_state_provider"),
        }}),
    ));
    items
}

#[test]
fn aliased_block_and_item_names_are_known() {
    use sunrise_core::registry_aliases::{AliasRegistry, scope};

    let items = items();
    let _aliases = scope(&[
        (AliasRegistry::Block, "sample:old_stone", "minecraft:stone"),
        (AliasRegistry::Item, "sample:old_stick", "minecraft:stick"),
    ]);
    assert_eq!(
        known_without_file(&items, false, "block", "sample:old_stone"),
        Some(true)
    );
    assert_eq!(
        known_without_file(&items, false, "item", "sample:old_stick"),
        Some(true)
    );
    assert_eq!(
        known_without_file(&items, false, "item", "sample:missing"),
        Some(false)
    );
}

/// A sound or a trigger a mod names is in no list, so any name may be a mod's once there is one.
#[test]
fn names_of_mods_are_known_only_with_mods() {
    let items = items();
    for (kind, own) in [
        ("item", "minecraft:stick"),
        ("sound_event", "minecraft:ui.button.click"),
        ("trigger_type", "minecraft:tick"),
        ("worldgen/feature_type", "minecraft:tree"),
    ] {
        let loose = matches!(kind, "sound_event" | "trigger_type");
        for modded in [false, true] {
            let known = |id| known_without_file(&items, modded, kind, id);
            assert_eq!(known(own), Some(true), "{kind}");
            let other = (!modded || !loose).then_some(false);
            assert_eq!(known("sample:other"), other, "{kind}");
        }
    }
}

#[test]
fn what_a_mod_registers_is_known() {
    let registered = [
        ("world_clock", "sample:dungeon"),
        ("worldgen/block_state_provider_type", "sample:altitude"),
    ];
    let known = |kind, id: &str| known_without_file(&items(), true, kind, id) == Some(true);
    for (kind, id) in registered {
        assert!(!known(kind, id), "{kind}");
    }
    let mods = vec![mod_api::ModEntry::new("sample", Box::new(Declares))].into();
    mod_platform::testing::with_registered_mods(mods, || {
        for (kind, id) in registered {
            assert!(known(kind, id), "{kind}");
            assert!(!known(kind, "sample:other"), "{kind}");
        }
    })
    .unwrap();
}
