//! Load-owned aliases from retired block, item and block entity type IDs.
use super::*;

/// Aliases from retired IDs to registered entries, declared during registration. Only blocks, items
/// and block entity types have them.
///
/// Saved worlds, player data, commands, data packs and key lookups that name the
/// alias use the registered entry instead, and the next save writes the entry's own ID. The alias
/// is never listed: command suggestions, creative tabs and synchronized registries show only the
/// registered entry, so clients need no declaration of their own.
///
/// `from` and `to` are paths in the registering mod's namespace, or explicit `namespace:path` IDs
/// in any namespace. `to` may name a vanilla entry, an entry of any loaded mod, or another alias,
/// which is followed to its registered entry. Repeating an identical alias is accepted.
///
/// An invalid ID, an alias of itself, a second target for the same `from`, a `from` that is a
/// built-in entry, and a declaration after registration closed return an error and refuse the
/// mod's installation, even when the returned error is ignored. After every mod's content has
/// registered, startup also refuses a `from` that is a registered entry of any mod, a `to` that is
/// not a registered entry, and aliases that form a loop. The error names the declaring mod. An alias
/// to an entry of an optional mod stops the game when that mod is absent, so declare it only when
/// [`RegistrationContext::mods`](crate::RegistrationContext::mods) lists the mod.
pub trait RegistryAliasesRegistrar {
    /// Load the block `from` as the block `to`. A saved block state keeps every property value `to`
    /// allows; the other properties take `to`'s defaults. The block's item is a separate entry: declare
    /// [`item_alias`](Self::item_alias) for it too.
    fn block_alias(&mut self, from: &str, to: &str) -> Result<(), crate::DeclarationError>;
    /// Load stacks of the item `from` as stacks of `to`, with the same count and components.
    fn item_alias(&mut self, from: &str, to: &str) -> Result<(), crate::DeclarationError>;
    /// Load block entities of the type `from` as `to`, with the same saved data.
    fn block_entity_type_alias(
        &mut self,
        from: &str,
        to: &str,
    ) -> Result<(), crate::DeclarationError>;
}

/// Every accepted alias declaration, in declaration order.
// hidden: engine registry installation; mods declare aliases through Registrar.
#[doc(hidden)]
pub fn registry_alias_declarations() -> &'static [sunrise_core::registry_aliases::RegistryAlias] {
    installed().map_or(&[], |parts| &parts.registry_aliases)
}
