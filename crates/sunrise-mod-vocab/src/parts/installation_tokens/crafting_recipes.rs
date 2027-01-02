//! Cold engine lookup of registered crafting recipe owners.
use crate::__private::InstalledRecipeSerializer;

/// Enabled kind IDs, including kinds whose last recipe disappeared on reload.
pub fn crafting_recipe_kinds() -> Vec<String> {
    crate::parts::installed_crafting_recipe_kinds()
}

/// A registered serializer's produced recipe type and retained owner.
pub fn recipe_serializer(name: &str) -> Option<(String, InstalledRecipeSerializer)> {
    crate::parts::installed_recipe_serializer(name)
}

/// Whether the engine matches a mod's recipes of this vanilla recipe type.
pub fn is_station_recipe_type(recipe_type: &str) -> bool {
    crate::parts::is_station_recipe_type(recipe_type)
}

/// All enabled serializers and the independently registered types they produce.
pub fn recipe_serializers() -> Vec<(String, String)> {
    crate::parts::installed_recipe_serializers()
}

/// Whether an enabled mod registered `name` as a recipe type.
pub fn has_recipe_type(name: &str) -> bool {
    crate::parts::has_installed_recipe_type(name)
}

/// Visit each enabled mod-registered recipe type ID.
pub fn visit_recipe_types(
    visit: &mut dyn FnMut(&str) -> std::ops::ControlFlow<()>,
) -> std::ops::ControlFlow<()> {
    crate::parts::visit_installed_recipe_types(visit)
}
