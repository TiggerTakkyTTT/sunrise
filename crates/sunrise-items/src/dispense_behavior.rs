//! The ordered registry/inline holders consumed by the dispenser.
use crate::items::{ItemStack, Items};
use std::{collections::HashMap, sync::Arc};
use sunrise_core::{identifier::Identifier, nbt::Tag};

pub use sunrise_world::dispense_behavior::{Behavior, ProjectileSound, REGISTRY, decode_list};
const REMOVED: &str = "!minecraft:dispense_behavior";

#[derive(Clone)]
struct RegistryEntry {
    list: Arc<[Behavior]>,
}

#[derive(Clone, Default)]
pub(crate) struct Registry {
    entries: Arc<HashMap<String, RegistryEntry>>, // LOOKUP: holders resolve by name.
}

impl Registry {
    fn resolve(&self, tag: &Tag, legacy_stock: bool) -> Result<Option<Arc<[Behavior]>>, String> {
        let list = match tag {
            Tag::String(key) => {
                let id =
                    Identifier::parse(&key.to_string_lossy()).map_err(|error| error.to_string())?;
                let bound = self.entries.get(id.as_str());
                if legacy_stock && self.entries.is_empty() {
                    return Ok(None);
                }
                bound
                    .ok_or_else(|| format!("unknown dispense_behavior {id}"))?
                    .list
                    .clone()
            }
            Tag::List(_) => {
                let inline = sunrise_core::json_nbt::tag_to_json(tag).map_err(|e| e.to_string())?;
                decode_list(&inline)?.into()
            }
            _ => return Err("dispense_behavior: expected a registry id or inline list".into()),
        };
        Ok(Some(list))
    }
}

impl Items {
    /// Install the same admitted entries that will be sent to clients.
    pub fn install_dispense_behaviors(
        &mut self,
        entries: impl IntoIterator<Item = (String, Arc<[Behavior]>, bool)>,
    ) {
        self.dispense_registry = Registry {
            entries: Arc::new(
                entries
                    .into_iter()
                    .map(|(id, list, _overridden)| (id, RegistryEntry { list }))
                    .collect(),
            ),
        };
    }

    /// Resolve the active component patch before the item's prototype. None routes an
    /// unmodified stock holder through its existing built-in implementation.
    pub fn dispense_behaviors(&self, stack: &ItemStack) -> Result<Option<Arc<[Behavior]>>, String> {
        if let Some(patch) = stack.data() {
            if patch.other(REMOVED).is_some() {
                return Ok(Some(Arc::from([])));
            }
            if let Some(value) = patch.other(REGISTRY) {
                return self.dispense_registry.resolve(value, false);
            }
        }
        let Some(info) = self.get(&stack.item) else {
            return Ok(None);
        };
        if let Some(value) = info
            .component_prototype
            .data()
            .and_then(|data| data.other(REGISTRY))
        {
            return self
                .dispense_registry
                .resolve(value, stack.item.starts_with("minecraft:"));
        }
        // Older and synthetic prototypes do not encode the component. Keep their
        // existing behavior; explicit removal above represents Vanilla's empty list.
        Ok(None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_dispense_behavior_uses_legacy_dispatch_even_with_an_active_registry() {
        let mut items = Items::default();
        items.install_dispense_behaviors([(
            "test:ordered".to_owned(),
            Arc::<[Behavior]>::from([Behavior::DropItem]),
            true,
        )]);
        let mut stack = ItemStack::new("test:synthetic", 1);
        assert!(items.dispense_behaviors(&stack).unwrap().is_none());
        stack
            .data_mut()
            .set_other(REMOVED, Some(Tag::compound([] as [(&str, Tag); 0])));
        assert!(
            items
                .dispense_behaviors(&stack)
                .unwrap()
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn stock_holder_runs_ordered_behavior_when_vanilla_registry_is_installed() {
        let mut items = Items::default();
        items.install_dispense_behaviors([(
            "minecraft:spawn_egg".to_owned(),
            Arc::<[Behavior]>::from([Behavior::SpawnMob]),
            false,
        )]);
        let mut stack = ItemStack::new("minecraft:pig_spawn_egg", 1);
        stack
            .data_mut()
            .set_other(REGISTRY, Some(Tag::String("minecraft:spawn_egg".into())));
        assert!(matches!(
            items.dispense_behaviors(&stack).unwrap().unwrap().as_ref(),
            [Behavior::SpawnMob]
        ));
    }

    #[test]
    fn dispense_behavior_component_ingress_preserves_holder_forms_and_rejects_bad_lists() {
        use crate::item_nbt::item_from_snbt;
        let item = |component| {
            item_from_snbt(&format!(
                r#"{{id:"minecraft:stone",count:1,components:{{"{REGISTRY}":{component}}}}}"#
            ))
        };
        let named = item(r#""default""#).unwrap();
        let holder = named.data().unwrap().other(REGISTRY).unwrap();
        assert!(matches!(holder, Tag::String(id) if id.to_string_lossy() == "minecraft:default"));
        let inline = item(r#"[{type:"drop_item"}]"#).unwrap();
        let actual = Items::default()
            .dispense_behaviors(&inline)
            .unwrap()
            .unwrap();
        assert!(matches!(actual.as_ref(), [Behavior::DropItem]));
        let fill_bucket = item(r#"[{type:"fill_bucket"}]"#).unwrap();
        let actual = Items::default()
            .dispense_behaviors(&fill_bucket)
            .unwrap()
            .unwrap();
        assert!(matches!(actual.as_ref(), [Behavior::FillBucket]));
        let equip_chest = item(r#"[{type:"equip_chest"}]"#).unwrap();
        let actual = Items::default()
            .dispense_behaviors(&equip_chest)
            .unwrap()
            .unwrap();
        assert!(matches!(actual.as_ref(), [Behavior::EquipChest]));
        let ignite = item(r#"[{type:"ignite"}]"#).unwrap();
        let actual = Items::default()
            .dispense_behaviors(&ignite)
            .unwrap()
            .unwrap();
        assert!(matches!(actual.as_ref(), [Behavior::Ignite]));
        let projectile = item(
            r#"[{type:"shoot_projectile",offset:[0,0,0],scale:1,uncertainty:0,power:1,sound:{sound:{sound_id:"test:shot",range:24},volume:1,pitch:1}}]"#,
        )
        .unwrap();
        let actual = Items::default()
            .dispense_behaviors(&projectile)
            .unwrap()
            .unwrap();
        assert!(matches!(
            actual.as_ref(),
            [Behavior::ShootProjectile(projectile)]
                if projectile.sound.as_ref().is_some_and(|sound|
                    sound.event.as_str() == "test:shot" && sound.fixed_range == Some(24.0))
        ));
        for invalid in [
            "12",
            "{}",
            r#""test:UpperCase""#,
            r#"[{type:"not_a_behavior"}]"#,
            r#"[{type:"shoot_projectile",offset:[0,0,0],scale:1,uncertainty:0,power:129}]"#,
        ] {
            assert!(item(invalid).is_err(), "{invalid}");
        }
    }
}
