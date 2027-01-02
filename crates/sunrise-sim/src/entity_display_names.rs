//! The content entity types whose `Entity.getDisplayName` is fixed: vanilla's formats the
//! entity's name for its team and adds the hover event and insertion, and an override
//! answers its own component instead.
use std::sync::OnceLock;

use sunrise_mod_package::content::EntityType;

use crate::{fast_hash::FxHashMap, text::Text};

static NAMES: OnceLock<FxHashMap<String, String>> = OnceLock::new(); // LOOKUP

fn declared<'a>(types: impl IntoIterator<Item = &'a EntityType>) -> FxHashMap<String, String> /* LOOKUP */
{
    types
        .into_iter()
        .filter_map(|t| Some((t.id.clone(), t.display_name.clone()?)))
        .collect()
}

/// Registers the `display_name`s among the content mods' entity types, once per process.
/// Whether the registered names are those of `types`.
pub fn register<'a>(types: impl IntoIterator<Item = &'a EntityType>) -> bool {
    let types = declared(types);
    *NAMES.get_or_init(|| types.clone()) == types
}

/// Whether any type has a fixed display name.
pub fn any() -> bool {
    NAMES.get().is_some_and(|names| !names.is_empty())
}

/// The fixed `getDisplayName` of entity type `id`; `None` when it is vanilla's.
pub fn display_name(id: &str) -> Option<Text> {
    let key = NAMES.get()?.get(id)?;
    Some(Text::translate(key, &[]))
}
