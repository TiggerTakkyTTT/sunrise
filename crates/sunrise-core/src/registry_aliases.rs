//! Retired block, item and block entity type IDs that name a registered entry.
//!
//! An alias is not a registry entry: nothing lists it, saves it or sends it. A lookup that misses the registry
//! asks here for the entry its ID now names.
use crate::fast_hash::FxHashMap;
use crate::identifier::{Identifier, IdentifierError};
use std::sync::OnceLock;

/// A registry whose IDs can be aliased.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AliasRegistry {
    Block,
    Item,
    BlockEntityType,
}

impl AliasRegistry {
    pub const ALL: [Self; 3] = [Self::Block, Self::Item, Self::BlockEntityType];

    /// The registry's own ID.
    pub const fn id(self) -> &'static str {
        match self {
            Self::Block => "minecraft:block",
            Self::Item => "minecraft:item",
            Self::BlockEntityType => "minecraft:block_entity_type",
        }
    }

    /// The aliasable registry named `id`, with or without its default namespace.
    pub fn from_id(id: &str) -> Option<Self> {
        let path = id.strip_prefix("minecraft:").unwrap_or(id);
        Self::ALL
            .into_iter()
            .find(|registry| registry.id()["minecraft:".len()..] == *path)
    }
}

/// One declaration by the mod `mod_id`: `from` loads as `to`. Both IDs are fully qualified.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RegistryAlias {
    pub mod_id: &'static str,
    pub registry: AliasRegistry,
    pub from: String,
    pub to: String,
}

/// Validated aliases. Every target is a registered entry: chains are already followed.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RegistryAliases {
    targets: [FxHashMap<String, String>; AliasRegistry::ALL.len()], // LOOKUP
}

impl RegistryAliases {
    /// Check `declared` against the finished registries (`contains`) and follow alias chains to their entries.
    /// The error lists every refused declaration in declaration order.
    pub fn new(
        declared: &[RegistryAlias],
        contains: impl Fn(AliasRegistry, &str) -> bool,
    ) -> Result<Self, Vec<String>> {
        let mut links: [FxHashMap<&str, &str>; AliasRegistry::ALL.len()] = Default::default(); // LOOKUP
        let mut refused = Vec::new();
        let mut refuse = |alias: &RegistryAlias, reason: String| {
            let RegistryAlias {
                mod_id,
                registry,
                from,
                to,
            } = alias;
            refused.push(format!(
                "mod {mod_id} {} alias {from:?} -> {to:?}: {reason}",
                registry.id()
            ));
        };
        for alias in declared {
            let (from, to) = (alias.from.as_str(), alias.to.as_str());
            if contains(alias.registry, from) {
                refuse(alias, format!("{from:?} is a registered entry"));
                continue;
            }
            let previous = *links[alias.registry as usize].entry(from).or_insert(to);
            if previous != to {
                refuse(
                    alias,
                    format!("{from:?} is already an alias of {previous:?}"),
                );
            }
        }
        let mut targets: [FxHashMap<String, String>; AliasRegistry::ALL.len()] = Default::default(); // LOOKUP
        for alias in declared {
            let links = &links[alias.registry as usize];
            if links.get(alias.from.as_str()) != Some(&alias.to.as_str()) {
                continue;
            }
            let mut target = alias.to.as_str();
            // A chain visits each alias at most once unless it loops.
            let mut steps = links.len();
            while let Some(next) = links.get(target).filter(|_| steps > 0) {
                target = next;
                steps -= 1;
            }
            if links.contains_key(target) {
                refuse(alias, "the aliases form a loop".to_owned());
            } else if !contains(alias.registry, target) {
                refuse(alias, format!("{target:?} is not a registered entry"));
            } else {
                targets[alias.registry as usize].insert(alias.from.clone(), target.to_owned());
            }
        }
        if refused.is_empty() {
            Ok(Self { targets })
        } else {
            Err(refused)
        }
    }

    fn is_empty(&self) -> bool {
        self.targets.iter().all(FxHashMap::is_empty) // ORDER-FREE: all() of an array
    }

    fn get(&self, registry: AliasRegistry, id: &str) -> Option<&str> {
        let targets = &self.targets[registry as usize];
        if targets.is_empty() {
            return None;
        }
        match id.contains(':') {
            true => targets.get(id),
            false => targets.get(&format!("minecraft:{id}")),
        }
        .map(String::as_str)
    }
}

static TABLE: OnceLock<RegistryAliases> = OnceLock::new();

fn current() -> Option<&'static RegistryAliases> {
    #[cfg(any(test, feature = "test-support"))]
    if let Some(scoped) = SCOPED.get() {
        return Some(scoped);
    }
    TABLE.get()
}

/// Whether any alias is in force. Without one, saved data needs no renaming.
pub fn any() -> bool {
    current().is_some()
}

/// Whether any alias of `registry` is in force.
pub fn any_in(registry: AliasRegistry) -> bool {
    current().is_some_and(|aliases| !aliases.targets[registry as usize].is_empty())
}

/// The registered entry the retired `id` names, or `None` when `id` is not an alias.
pub fn target(registry: AliasRegistry, id: &str) -> Option<&'static str> {
    current()?.get(registry, id)
}

/// `id`, or the registered entry it now names.
pub fn resolve(registry: AliasRegistry, id: &str) -> &str {
    target(registry, id).unwrap_or(id)
}

/// Read an ID of `registry` from a pack, a command or a save: fully qualified, and the registered entry it now names.
pub fn read(registry: AliasRegistry, text: &str) -> Result<Identifier, IdentifierError> {
    let id = Identifier::parse(text)?;
    match target(registry, id.as_str()) {
        Some(entry) => Identifier::parse(entry),
        None => Ok(id),
    }
}

/// Whether the retired `id` names `entry` in the registry called `registry`; false for a registry without aliases.
pub fn names(registry: &str, id: &str, entry: &str) -> bool {
    any()
        && AliasRegistry::from_id(registry)
            .is_some_and(|registry| target(registry, id) == Some(entry))
}

/// Every alias in force as `(registry, from, to)`, sorted, for keys of caches that hold resolved IDs.
pub fn entries() -> Vec<(&'static str, &'static str, &'static str)> {
    let Some(aliases) = current() else {
        return Vec::new();
    };
    let mut entries: Vec<_> = AliasRegistry::ALL
        .iter()
        .flat_map(|&registry| {
            // ORDER-FREE: sorted below
            aliases.targets[registry as usize]
                .iter()
                .map(move |(from, to)| (registry.id(), from.as_str(), to.as_str()))
        })
        .collect();
    entries.sort_unstable();
    entries
}

/// Freeze the aliases before any world or resource is read. An identical table is harmless, and an empty first one
/// leaves every lookup on its alias-free path.
pub fn install(aliases: RegistryAliases) -> Result<(), &'static str> {
    if aliases.is_empty() && TABLE.get().is_none() {
        return Ok(());
    }
    match TABLE.set(aliases) {
        Ok(()) => Ok(()),
        Err(aliases) if TABLE.get() == Some(&aliases) => Ok(()),
        Err(_) => Err("registry aliases changed; restart the game to use them"),
    }
}

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    static SCOPED: std::cell::Cell<Option<&'static RegistryAliases>> =
        const { std::cell::Cell::new(None) };
}

/// Test fixtures: until the guard drops, this thread resolves `aliases` instead of the process table.
#[cfg(any(test, feature = "test-support"))]
pub fn scope(aliases: &[(AliasRegistry, &str, &str)]) -> impl Drop + use<> {
    struct Restore(
        Option<&'static RegistryAliases>,
        std::marker::PhantomData<std::rc::Rc<()>>,
    );
    impl Drop for Restore {
        fn drop(&mut self) {
            SCOPED.set(self.0);
        }
    }
    let mut table = RegistryAliases::default();
    for &(registry, from, to) in aliases {
        table.targets[registry as usize].insert(from.to_owned(), to.to_owned());
    }
    Restore(
        SCOPED.replace(Some(Box::leak(Box::new(table)))),
        std::marker::PhantomData,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use AliasRegistry::{Block, BlockEntityType, Item};

    fn alias(registry: AliasRegistry, from: &str, to: &str) -> RegistryAlias {
        RegistryAlias {
            mod_id: "demo",
            registry,
            from: from.into(),
            to: to.into(),
        }
    }

    fn build(declared: &[RegistryAlias]) -> Result<RegistryAliases, Vec<String>> {
        RegistryAliases::new(declared, |registry, id| match registry {
            Block => ["minecraft:stone", "demo:machine"].contains(&id),
            Item => ["minecraft:stick", "demo:machine"].contains(&id),
            BlockEntityType => ["minecraft:chest", "demo:machine"].contains(&id),
        })
    }

    #[test]
    fn aliases_resolve_per_registry_and_follow_chains() {
        let table = build(&[
            alias(Block, "demo:first", "demo:second"),
            alias(Block, "demo:second", "demo:machine"),
            alias(Item, "demo:first", "minecraft:stick"),
            alias(Item, "demo:first", "minecraft:stick"),
            alias(BlockEntityType, "minecraft:old", "minecraft:chest"),
        ])
        .unwrap();
        assert_eq!(table.get(Block, "demo:first"), Some("demo:machine"));
        assert_eq!(table.get(Block, "demo:second"), Some("demo:machine"));
        assert_eq!(table.get(Item, "demo:first"), Some("minecraft:stick"));
        assert_eq!(table.get(Item, "demo:second"), None);
        assert_eq!(table.get(BlockEntityType, "old"), Some("minecraft:chest"));
        assert_eq!(table.get(Block, "demo:machine"), None);
    }

    #[test]
    fn a_registered_entry_cannot_become_an_alias() {
        for from in ["minecraft:stone", "demo:machine"] {
            assert_eq!(
                build(&[alias(Block, from, "minecraft:stone")]).unwrap_err(),
                [format!(
                    "mod demo minecraft:block alias {from:?} -> \"minecraft:stone\": {from:?} is a registered entry"
                )]
            );
        }
        build(&[alias(Block, "minecraft:stick", "minecraft:stone")]).unwrap();
    }

    #[test]
    fn conflicting_missing_and_looping_targets_are_refused() {
        assert_eq!(
            build(&[
                alias(Item, "demo:a", "minecraft:stick"),
                RegistryAlias {
                    mod_id: "other",
                    ..alias(Item, "demo:a", "demo:machine")
                },
                alias(Block, "demo:b", "minecraft:stick"),
                alias(Block, "demo:c", "demo:d"),
                alias(Block, "demo:d", "demo:c"),
                alias(Block, "demo:e", "demo:e"),
                alias(Block, "demo:f", "demo:e"),
            ])
            .unwrap_err(),
            [
                "mod other minecraft:item alias \"demo:a\" -> \"demo:machine\": \"demo:a\" is already an alias of \"minecraft:stick\"",
                "mod demo minecraft:block alias \"demo:b\" -> \"minecraft:stick\": \"minecraft:stick\" is not a registered entry",
                "mod demo minecraft:block alias \"demo:c\" -> \"demo:d\": the aliases form a loop",
                "mod demo minecraft:block alias \"demo:d\" -> \"demo:c\": the aliases form a loop",
                "mod demo minecraft:block alias \"demo:e\" -> \"demo:e\": the aliases form a loop",
                "mod demo minecraft:block alias \"demo:f\" -> \"demo:e\": the aliases form a loop",
            ]
        );
    }

    #[test]
    fn a_scope_resolves_on_its_own_thread_until_it_drops() {
        let scope = scope(&[(Item, "demo:old", "minecraft:stick")]);
        assert!(any());
        assert_eq!(resolve(Item, "demo:old"), "minecraft:stick");
        assert_eq!(resolve(Block, "demo:old"), "demo:old");
        std::thread::scope(|threads| {
            threads.spawn(|| assert_eq!(target(Item, "demo:old"), None));
        });
        drop(scope);
        assert!(!any());
    }

    #[test]
    fn a_read_id_is_qualified_and_names_its_entry() {
        let _aliases = scope(&[(Item, "minecraft:old", "demo:machine")]);
        for (registry, text, id) in [
            (Item, "old", "demo:machine"),
            (Item, "minecraft:old", "demo:machine"),
            (Item, "stick", "minecraft:stick"),
            (Block, "old", "minecraft:old"),
        ] {
            assert_eq!(read(registry, text).unwrap().as_str(), id);
        }
        assert!(read(Item, "Not An Id").is_err());
    }

    #[test]
    fn registry_ids_name_their_alias_tables() {
        for registry in AliasRegistry::ALL {
            assert_eq!(AliasRegistry::from_id(registry.id()), Some(registry));
        }
        assert_eq!(AliasRegistry::from_id("item"), Some(Item));
        assert_eq!(AliasRegistry::from_id("minecraft:entity_type"), None);
    }
}
