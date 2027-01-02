//! The IDs that the data fixers' schemas leave untyped, which only [`super::walk_every_id`] visits.
use super::{Ty, Walker, as_str};
use sunrise_core::nbt::Tag;

/// The entities whose `Item` is a stack that the schemas leave untyped.
pub(in crate::datafix) const THROWN_ITEMS: [&str; 7] = [
    "minecraft:egg",
    "minecraft:ender_pearl",
    "minecraft:experience_bottle",
    "minecraft:eye_of_ender",
    "minecraft:fireball",
    "minecraft:small_fireball",
    "minecraft:snowball",
];

/// The particle types with a `BlockParticleOption`, whose `block_state` may be a plain block ID.
pub(in crate::datafix) const BLOCK_PARTICLES: [&str; 5] = [
    "block",
    "block_marker",
    "falling_dust",
    "dust_pillar",
    "block_crumble",
];

/// The components the schemas type, and the ones whose data belongs to no registry.
const TYPED_COMPONENTS: [&str; 17] = [
    "minecraft:bees",
    "minecraft:block_entity_data",
    "minecraft:bucket_entity_data",
    "minecraft:bundle_contents",
    "minecraft:can_break",
    "minecraft:can_place_on",
    "minecraft:charged_projectiles",
    "minecraft:container",
    "minecraft:custom_data",
    "minecraft:custom_name",
    "minecraft:entity_data",
    "minecraft:item_name",
    "minecraft:lore",
    "minecraft:pot_decorations",
    "minecraft:sulfur_cube_content",
    "minecraft:use_remainder",
    "minecraft:written_book_content",
];

impl Walker<'_> {
    pub(super) fn untyped_components(&mut self, components: &mut Tag) {
        if let Tag::Compound(components) = components {
            components.for_each_mut(|id, value| {
                if !TYPED_COMPONENTS.contains(&id.to_string_lossy().as_str()) {
                    self.untyped(value);
                }
            });
        }
    }

    /// The arguments of a translated text, and the dialog a click opens.
    pub(super) fn untyped_text(&mut self, text: &mut Tag) {
        self.list(Ty::TextComponent, text, "with");
        if let Some(click) = text.get_mut("click_event") {
            self.untyped(click);
        }
    }

    /// An inline dimension type, and the blocks of inline noise settings.
    pub(super) fn untyped_dimension(&mut self, dimension: &mut Tag) {
        if let Some(kind) = dimension.get_mut("type") {
            self.untyped(kind);
        }
        if let Some(settings) = dimension
            .get_mut("generator")
            .and_then(|generator| generator.get_mut("settings"))
        {
            self.noise_blocks(settings);
        }
    }

    fn noise_blocks(&mut self, settings: &mut Tag) {
        match settings {
            Tag::List(values) => values.iter_mut().for_each(|v| self.noise_blocks(v)),
            Tag::Compound(fields) => {
                fields.for_each_mut(|field, value| match field.to_string_lossy().as_str() {
                    "default_block" | "default_fluid" | "result_state" => {
                        self.walk(Ty::BlockState, value);
                    }
                    _ => self.noise_blocks(value),
                });
            }
            _ => {}
        }
    }

    /// Any other value, by its field names: item and block predicates, particles, text components and dialogs.
    pub(super) fn untyped(&mut self, value: &mut Tag) {
        let fields = match value {
            Tag::List(values) => return values.iter_mut().for_each(|value| self.untyped(value)),
            Tag::Compound(_) => value,
            _ => return,
        };
        let text = |field| as_str(fields.get(field)).unwrap_or_default();
        if text("action") == "show_item" {
            return self.walk(Ty::ItemStack, fields);
        }
        let kind = text("type");
        let kind = kind.strip_prefix("minecraft:").unwrap_or(&kind);
        let Tag::Compound(fields) = fields else {
            return;
        };
        fields.for_each_mut(|field, value| match field.to_string_lossy().as_str() {
            "items" if !matches!(value, Tag::Compound(_)) => self.holder_set(Ty::ItemName, value),
            "blocks" | "infiniburn" => self.holder_set(Ty::BlockName, value),
            "components" => self.walk(Ty::DataComponents, value),
            "item" if kind == "item" => self.walk(Ty::ItemStack, value),
            "block_state" if BLOCK_PARTICLES.contains(&kind) => self.walk(Ty::BlockState, value),
            "nbt" | "minecraft:custom_data" | "custom_data" => {}
            _ => self.untyped(value),
        });
    }

    /// One ID, a `#tag` or a list of IDs.
    fn holder_set(&mut self, ty: Ty, ids: &mut Tag) {
        match ids {
            Tag::List(_) => self.list_in(ty, ids),
            id => self.walk(ty, id),
        }
    }
}
