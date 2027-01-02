//! Runtime block-state IDs imported from a version-pinned registry data export.
//! This supplies identities and default properties, not block behavior.
mod data;
mod facts;
mod intern;
mod json;
pub(crate) mod snapshot;
pub use json::BlockStateJsonCodec;
pub(crate) use json::java_integer;
use std::{
    collections::{BTreeMap, BTreeSet},
    hash::{DefaultHasher, Hash, Hasher},
    io,
    sync::{
        RwLock,
        atomic::{AtomicUsize, Ordering},
    },
};
use sunrise_core::fast_hash::FxHashMap;
use {
    crate::{DATA_VERSION, chunk::BlockState, compression::invalid},
    sunrise_core::nbt::Tag,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct BlockStateId(pub u32);

pub struct BlockRegistry {
    /// Game-owned, immutable mod worker metadata for this numeric registry snapshot.
    /// Filled at resource resolution before any worker can use it. Registries that share one
    /// interned payload may share this value (see [`Self::share_worker_resource`]); otherwise it is never shared.
    pub mod_worker_resource: std::sync::OnceLock<std::sync::Arc<dyn std::any::Any + Send + Sync>>,
    /// Optional higher-layer template data transform, frozen before placement workers start.
    pub structure_block_entity_transform: std::sync::OnceLock<
        std::sync::Arc<
            dyn crate::worldgen::structure::block_entity_transform::BlockEntityTransform,
        >,
    >,
    data: std::sync::Arc<data::Data>,
    /// Worker resources already built for this payload, by the owner's key; one pool per
    /// interned payload, so installations whose resources are equal build them once.
    shared_workers: intern::SharedWorkers,
    /// Saved palette entries by the NBT they came from ([`Self::saved_state_id`]).
    /// A saved area repeats the same dozen states in every section of every
    /// column; this outlives one column, unlike the cache it replaces.
    saved_states: RwLock<FxHashMap<Tag, Option<BlockStateId>>>, // LOOKUP
    /// Integer-valued block properties by block id, computed lazily on non-canonical fallback.
    integer_properties: std::sync::OnceLock<BTreeMap<String, BTreeSet<String>>>, // LOOKUP
}
// Bound retained cache entries across all registries, even registries leaked by
// asset loading. Slots are not reclaimed when a registry is dropped.
static SAVED_STATE_SLOTS: AtomicUsize = AtomicUsize::new(0);

fn reserve_saved_state_slot() -> bool {
    let mut count = SAVED_STATE_SLOTS.load(Ordering::Relaxed);
    while count < 8192 {
        match SAVED_STATE_SLOTS.compare_exchange_weak(
            count,
            count + 1,
            Ordering::Relaxed,
            Ordering::Relaxed,
        ) {
            Ok(_) => return true,
            Err(actual) => count = actual,
        }
    }
    false
}

// Bound both the count and size of cached keys. Unusual or oversized NBT is
// resolved normally without retaining it for the lifetime of the registry.
fn cacheable_saved_state(tag: &Tag) -> bool {
    fn short_string(tag: &Tag) -> bool {
        matches!(tag, Tag::String(s) if s.0.len() <= 128)
    }
    match tag {
        Tag::String(_) => short_string(tag),
        // ORDER-FREE: all() over pure predicates is order-free
        Tag::Compound(map) if map.len() <= 2 => map.iter().all(|(key, value)| {
            if key.0.iter().copied().eq("id".encode_utf16()) {
                short_string(value)
            } else if key.0.iter().copied().eq("properties".encode_utf16()) {
                matches!(value, Tag::Compound(props) if props.len() <= 16 && props.iter().all(|(k, v)| k.0.len() <= 128 && short_string(v)))
            } else {
                false
            }
        }),
        _ => false,
    }
}
/// The hash [`BlockRegistry`] indexes states by (fixed keys: the same in
/// every process).
fn state_key(state: &BlockState) -> u64 {
    let mut hasher = DefaultHasher::new();
    state.name.hash(&mut hasher);
    for (key, value) in &state.properties {
        key.hash(&mut hasher);
        value.hash(&mut hasher);
    }
    hasher.finish()
}
fn alias_target(name: &str) -> Option<&'static str> {
    use sunrise_core::registry_aliases::{AliasRegistry, target};
    target(AliasRegistry::Block, name)
}

impl BlockRegistry {
    pub fn from_nbt(tag: &Tag) -> io::Result<Self> {
        if tag.get("DataVersion") != Some(&Tag::Int(DATA_VERSION)) {
            return Err(invalid("block registry DataVersion mismatch"));
        }
        let Some(Tag::List(entries)) = tag.get("states") else {
            return Err(invalid("missing registry states"));
        };
        let Some(Tag::Compound(defaults)) = tag.get("defaults") else {
            return Err(invalid("missing registry defaults"));
        };
        let states = entries
            .iter()
            .map(BlockState::from_nbt)
            .collect::<io::Result<_>>()?;
        let defaults = defaults
            .iter()
            .map(|(name, id)| {
                let name = name.to_string().map_err(|e| invalid(e.to_string()))?;
                let Tag::Int(id) = id else {
                    return Err(invalid("default state ID is not an int"));
                };
                Ok((name, i64::from(*id)))
            })
            .collect::<io::Result<_>>()?;
        Self::from_states(states, defaults)
    }

    /// The registry of a resources `facts.json` (`{"states": [[..., ..., ...,
    /// ..., state], ...], "defaults": {name: id}}`), read as it streams: no
    /// JSON or NBT tree of the whole file is built. For a pack of 190,000
    /// states the two trees were several hundred megabytes at startup.
    pub fn from_facts_json(reader: impl io::Read) -> io::Result<Self> {
        Ok(Self::from_facts_json_with_flags(reader)?.0)
    }

    /// [`Self::from_facts_json`], with each state's `(air, fluid)` columns.
    pub fn from_facts_json_with_flags(
        reader: impl io::Read,
    ) -> io::Result<(Self, Vec<(bool, bool)>)> {
        let facts: facts::Facts =
            facts::with_shared_strings(|| serde_json::from_reader(io::BufReader::new(reader)))
                .map_err(|e| invalid(e.to_string()))?;
        Self::from_facts(facts)
    }

    /// [`Self::from_facts_json_with_flags`] over bytes already in memory.
    ///
    /// `serde_json` cannot borrow out of a reader, so `from_reader` copies
    /// every string it parses; over one slice it borrows instead. The facts
    /// are about 10 MB and sit at the head of the start, before anything
    /// else in the core bundle can begin, so the difference is on the
    /// critical path.
    pub fn from_facts_json_bytes(bytes: &[u8]) -> io::Result<(Self, Vec<(bool, bool)>)> {
        let facts: facts::Facts = facts::with_shared_strings(|| serde_json::from_slice(bytes))
            .map_err(|e| invalid(e.to_string()))?;
        Self::from_facts(facts)
    }

    fn from_facts(facts: facts::Facts) -> io::Result<(Self, Vec<(bool, bool)>)> {
        let flags = facts.states.iter().map(|r| (r.air, r.fluid)).collect();
        let states = facts.states.into_iter().map(|r| r.state).collect();
        Ok((Self::from_states(states, facts.defaults)?, flags))
    }

    fn from_states(states: Vec<BlockState>, defaults: BTreeMap<String, i64>) -> io::Result<Self> {
        if states.is_empty() || states.len() > i32::MAX as usize {
            return Err(invalid("invalid registry size"));
        }
        let mut result = data::Data {
            states: Vec::with_capacity(states.len()),
            ids: FxHashMap::with_capacity_and_hasher(states.len(), Default::default()),
            collided: BTreeMap::new(),
            defaults: BTreeMap::new(),
        };
        // The states' property names and values: a few hundred strings, shared.
        let mut strings = crate::block_state_properties::SharedStrings::default();
        for (i, mut state) in states.into_iter().enumerate() {
            state.properties.share(&mut strings);
            if result.id(&state).is_some() {
                return Err(invalid("duplicate block registry state"));
            }
            match result.ids.entry(state_key(&state)) {
                std::collections::hash_map::Entry::Vacant(slot) => {
                    slot.insert(i as u32);
                }
                std::collections::hash_map::Entry::Occupied(_) => {
                    result
                        .collided
                        .insert(state.clone(), BlockStateId(i as u32));
                }
            }
            result.states.push(state);
        }
        for (name, id) in defaults {
            if id < 0
                || id > i64::from(i32::MAX)
                || result
                    .states
                    .get(id as usize)
                    .is_none_or(|s| s.name != name)
            {
                return Err(invalid("invalid default block state ID"));
            }
            result.defaults.insert(name, BlockStateId(id as u32));
        }
        let names: BTreeSet<_> = result.states.iter().map(|s| &s.name).collect(); // LOOKUP
        if names.len() != result.defaults.len()
            || names
                .iter() // ORDER-FREE: any() is order-free
                .any(|name| !result.defaults.contains_key(*name))
        {
            return Err(invalid("registry is missing block defaults"));
        }
        Ok(Self {
            data: std::sync::Arc::new(result),
            shared_workers: Default::default(),
            mod_worker_resource: std::sync::OnceLock::new(),
            structure_block_entity_transform: std::sync::OnceLock::new(),
            saved_states: RwLock::new(FxHashMap::default()),
            integer_properties: std::sync::OnceLock::new(),
        })
    }
    pub fn len(&self) -> usize {
        self.data.states.len()
    }
    pub fn is_empty(&self) -> bool {
        self.data.states.is_empty()
    }
    pub fn state(&self, id: BlockStateId) -> Option<&BlockState> {
        self.data.states.get(id.0 as usize)
    }
    /// The ID of `state`, or of the same state of the block a registry alias its name stands for.
    pub fn id(&self, state: &BlockState) -> Option<BlockStateId> {
        self.data.id(state).or_else(|| {
            self.data.id(&BlockState {
                name: alias_target(&state.name)?.to_owned(),
                properties: state.properties.clone(),
            })
        })
    }

    /// The ID a saved palette entry resolves to ([`Self::codec_state`]), memoized by the entry's own NBT:
    /// a repeated state costs one hash and one comparison, with no `String` and no UTF-16 decoding.
    pub fn saved_state_id(&self, tag: &Tag) -> Option<BlockStateId> {
        let cacheable = cacheable_saved_state(tag);
        if cacheable
            && let Some(&hit) = self
                .saved_states
                .read()
                .unwrap_or_else(|e| e.into_inner())
                .get(tag)
        {
            return hit;
        }
        let id = self.codec_state(tag);
        if cacheable {
            let mut cache = self.saved_states.write().unwrap_or_else(|e| e.into_inner());
            if !cache.contains_key(tag) && reserve_saved_state_slot() {
                cache.insert(tag.clone(), id);
            }
        }
        id
    }
    /// The default state of the block `name`, or of the block a registry alias `name` stands for.
    pub fn default_state(&self, name: &str) -> Option<BlockStateId> {
        let defaults = &self.data.defaults;
        defaults
            .get(name)
            .or_else(|| defaults.get(alias_target(name)?))
            .copied()
    }

    /// The values `property` takes on `block`, in `Property.getPossibleValues`
    /// order. The state list is in `StateDefinition` order (properties sorted
    /// by name, values in their own order), so a value's first appearance is
    /// that order.
    pub fn property_values(&self, block: &str, property: &str) -> Vec<&str> {
        let block = alias_target(block).unwrap_or(block);
        let mut values: Vec<&str> = Vec::new();
        for state in self
            .data
            .states
            .iter()
            .filter(|state| state.name.as_str() == block)
        {
            if let Some(value) = state.properties.get(property) {
                let value = value.as_str();
                if !values.contains(&value) {
                    values.push(value);
                }
            }
        }
        values
    }

    /// Resolve a saved descriptor, supplying omitted default properties. Unlike
    /// vanilla's lenient logging paths, invalid properties return a typed error.
    pub fn resolve(&self, descriptor: &BlockState) -> io::Result<BlockStateId> {
        let default = self
            .default_state(&descriptor.name)
            .ok_or_else(|| invalid("unknown block name"))?;
        let mut state = self.state(default).unwrap().clone();
        for (key, value) in &descriptor.properties {
            if !state.properties.contains_key(key) {
                return Err(invalid("unknown block property"));
            }
            state.properties.insert(key.clone(), value.clone());
        }
        self.id(&state)
            .ok_or_else(|| invalid("invalid block property value"))
    }

    /// `BlockState.CODEC`: a block name, or `id` with its `properties` (see [`Self::state_with`]).
    pub fn codec_state(&self, tag: &Tag) -> Option<BlockStateId> {
        match tag {
            Tag::String(name) => self.state_with(&name.to_string_lossy(), None),
            Tag::Compound(_) => match tag.get("id") {
                Some(Tag::String(name)) => {
                    self.state_with(&name.to_string_lossy(), tag.get("properties"))
                }
                _ => None,
            },
            _ => None,
        }
    }

    /// `StateDefinition.appendPropertyCodec`: each property alone; a bad or unknown one is skipped.
    pub fn state_with(&self, name: &str, properties: Option<&Tag>) -> Option<BlockStateId> {
        let name = sunrise_core::identifier::Identifier::parse(name).ok()?;
        let default = self.default_state(name.as_str())?;
        let Some(Tag::Compound(properties)) = properties else {
            return Some(default);
        };
        let mut state = self.state(default)?.clone();
        for (key, value) in properties {
            let (Tag::String(value), key) = (value, key.to_string_lossy()) else {
                continue;
            };
            let Some(slot) = state.properties.get_mut(&key) else {
                continue;
            };
            let raw = value.to_string_lossy();
            let previous = std::mem::replace(slot, raw.clone());
            if self.id(&state).is_none() {
                if self.is_integer_property(name.as_str(), &key)
                    && let Some(parsed) = java_integer(&raw)
                {
                    *state.properties.get_mut(&key).unwrap() = parsed.to_string();
                    if self.id(&state).is_some() {
                        continue;
                    }
                }
                *state.properties.get_mut(&key).unwrap() = previous;
            }
        }
        self.id(&state).or(Some(default))
    }

    fn is_integer_property(&self, block: &str, property: &str) -> bool {
        let block = alias_target(block).unwrap_or(block);
        self.integer_properties
            .get_or_init(|| {
                let mut map: BTreeMap<String, BTreeSet<String>> = BTreeMap::new(); // LOOKUP
                // ORDER-FREE: fills sorted sets, so insertion order is lost
                for (name, key) in crate::worldgen::block_feature::integer_properties(self) {
                    map.entry(name).or_default().insert(key);
                }
                map
            })
            .get(block)
            .is_some_and(|props| props.contains(property))
    }
}

/// A per-state table (`occlusion.nbt`, `cached-collision.nbt`, ...) whose
/// `states` list, the identity of every state it describes in id order, has
/// been checked against `registry`.
#[derive(Clone, Copy)]
pub struct BlockTable<'t, 'r> {
    tag: &'t Tag,
    registry: &'r BlockRegistry,
    /// How many levels, from this one down, [`BlockTableFile::read`] checked
    /// while reading: their `states` lists are kept empty in the tree.
    read_checked: u8,
}
impl<'t, 'r> BlockTable<'t, 'r> {
    /// Checks that `tag`'s `states` names the registry's states in id order.
    pub fn check(tag: &'t Tag, registry: &'r BlockRegistry, what: &str) -> io::Result<Self> {
        Self {
            tag,
            registry,
            read_checked: 0,
        }
        .checked(what)
    }
    fn checked(self, what: &str) -> io::Result<Self> {
        let Some(Tag::List(states)) = self.tag.get("states") else {
            return Err(invalid(format!("missing {what} state identities")));
        };
        if self.read_checked == 0 {
            if states.len() != self.registry.len() {
                return Err(invalid(format!("{what} registry size mismatch")));
            }
            for (id, state) in states.iter().enumerate() {
                if self.registry.state(BlockStateId(id as u32))
                    != Some(&BlockState::from_nbt(state)?)
                {
                    return Err(invalid(format!("{what} state identities differ")));
                }
            }
        }
        Ok(self)
    }
    /// The table nested under `key` (`block-properties.nbt`'s `occlusion`),
    /// with its own `states`, checked the same way.
    pub fn nested(&self, key: &str, what: &str) -> io::Result<Self> {
        Self {
            tag: self
                .tag
                .get(key)
                .ok_or_else(|| invalid(format!("missing {what}")))?,
            registry: self.registry,
            read_checked: self.read_checked.saturating_sub(1),
        }
        .checked(what)
    }
    pub fn tag(&self) -> &'t Tag {
        self.tag
    }
    pub fn get(&self, key: &str) -> Option<&'t Tag> {
        self.tag.get(key)
    }
    pub fn registry(&self) -> &'r BlockRegistry {
        self.registry
    }
}

/// A per-state table read from its file with its state identities checked
/// while reading, so they never exist as a tree: for 190,000 states (a big
/// modpack) that tree took 300-600 MB per table.
pub struct BlockTableFile<'r> {
    tag: Tag,
    registry: &'r BlockRegistry,
}
impl<'r> BlockTableFile<'r> {
    /// [`Self::read`] of the file at `path`.
    pub fn open(path: &std::path::Path, registry: &'r BlockRegistry) -> io::Result<Self> {
        let bytes = std::fs::read(path)?;
        Self::read(&bytes, registry).map_err(|e| invalid(format!("{}: {e}", path.display())))
    }
    /// Reads `bytes`, checking every `states` list of the root compound and
    /// of the compounds directly under it against `registry`.
    pub fn read(bytes: &[u8], registry: &'r BlockRegistry) -> io::Result<Self> {
        let mut visit = |states: &mut sunrise_core::nbt::ListElements<'_, '_, '_>| {
            if states.len() != registry.len() {
                return Err(states.error("table registry size mismatch"));
            }
            let mut id = 0u32;
            while let Some(tag) = states.next_element()? {
                let state =
                    BlockState::from_nbt(&tag).map_err(|_| states.error("invalid table state"))?;
                if registry.state(BlockStateId(id)) != Some(&state) {
                    return Err(states.error("table state identities differ"));
                }
                id += 1;
            }
            Ok(())
        };
        let (named, _) = sunrise_core::nbt::read_named_streaming(
            bytes,
            sunrise_core::nbt::Limits::tables(),
            "states",
            &mut visit,
        )
        .map_err(|e| invalid(e.to_string()))?;
        Ok(Self {
            tag: named.tag,
            registry,
        })
    }
    /// The table, checked (`what` names it in errors).
    pub fn table(&self, what: &str) -> io::Result<BlockTable<'_, 'r>> {
        BlockTable {
            tag: &self.tag,
            registry: self.registry,
            read_checked: 2,
        }
        .checked(what)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sunrise_core::nbt::{Compound, JavaString};

    fn state(name: &str, properties: &[(&str, &str)]) -> Tag {
        let mut map = Compound::new();
        map.insert(JavaString::from("id"), Tag::String(name.into()));
        if !properties.is_empty() {
            let mut props = Compound::new();
            for (key, value) in properties {
                props.insert(JavaString::from(*key), Tag::String((*value).into()));
            }
            map.insert(JavaString::from("properties"), Tag::Compound(props));
        }
        Tag::Compound(map)
    }

    /// A registry with a defaulted block, a block with one property and one
    /// with two.
    fn registry() -> BlockRegistry {
        let states = [
            state("minecraft:air", &[]),
            state("minecraft:stone", &[]),
            state("test:log", &[("axis", "x")]),
            state("test:log", &[("axis", "y")]),
            state("test:log", &[("axis", "z")]),
            state("test:door", &[("facing", "north"), ("open", "false")]),
            state("test:door", &[("facing", "east"), ("open", "false")]),
            state("test:door", &[("facing", "north"), ("open", "true")]),
        ];
        let defaults = [
            ("minecraft:air", 0),
            ("minecraft:stone", 1),
            ("test:log", 3),
            ("test:door", 5),
        ];
        BlockRegistry::from_nbt(&Tag::compound([
            ("DataVersion", Tag::Int(crate::DATA_VERSION)),
            ("states", Tag::List(states.into())),
            (
                "defaults",
                Tag::compound(defaults.into_iter().map(|(name, id)| (name, Tag::Int(id)))),
            ),
        ]))
        .unwrap()
    }

    fn materialized(name: &str, properties: &[(&str, Tag)]) -> Tag {
        let mut map = Compound::new();
        map.insert(JavaString::from("id"), Tag::String(name.into()));
        if !properties.is_empty() {
            let mut props = Compound::new();
            for (key, value) in properties {
                props.insert(JavaString::from(*key), value.clone());
            }
            map.insert(JavaString::from("properties"), Tag::Compound(props));
        }
        Tag::Compound(map)
    }

    #[test]
    fn saved_palette_entries_resolve_as_the_block_state_codec_does() {
        let registry = registry();
        let entries = [
            (state("minecraft:stone", &[]), Some(1)),
            (Tag::String("minecraft:stone".into()), Some(1)),
            (state("test:log", &[("axis", "z")]), Some(4)),
            (state("test:log", &[]), Some(3)),
            (
                state("test:door", &[("facing", "north"), ("open", "false")]),
                Some(5),
            ),
            (
                state("test:door", &[("open", "true"), ("facing", "north")]),
                Some(7),
            ),
            // A missing, unknown or invalid property takes the block's default.
            (state("test:door", &[("open", "true")]), Some(7)),
            (state("test:door", &[("facing", "east")]), Some(6)),
            (
                state("test:door", &[("facing", "up"), ("open", "true")]),
                Some(7),
            ),
            (
                state("test:door", &[("facing", "east"), ("open", "maybe")]),
                Some(6),
            ),
            (state("test:log", &[("bogus", "x")]), Some(3)),
            (state("test:log", &[("axis", "bogus")]), Some(3)),
            (state("test:log", &[("axis", "")]), Some(3)),
            (state("minecraft:stone", &[("bogus", "x")]), Some(1)),
            (
                materialized(
                    "test:door",
                    &[
                        ("facing", Tag::Int(5)),
                        ("open", Tag::String("true".into())),
                    ],
                ),
                Some(7),
            ),
            (
                Tag::compound([
                    ("id", Tag::String("test:log".into())),
                    ("properties", Tag::String("axis=y".into())),
                ]),
                Some(3),
            ),
            // An ignored extra key.
            (
                Tag::compound([
                    ("id", Tag::String("minecraft:stone".into())),
                    ("extra", Tag::Int(7)),
                ]),
                Some(1),
            ),
            // No block at all.
            (
                Tag::compound([("Name", Tag::String("minecraft:stone".into()))]),
                None,
            ),
            (Tag::compound([("id", Tag::Int(1))]), None),
            (Tag::String(JavaString(vec![0xd800])), None),
            (Tag::Compound(Compound::new()), None),
            (state("minecraft:nope", &[]), None),
        ];
        // The first round resolves each entry, the others read the cache.
        for round in 0..3 {
            for (tag, expected) in &entries {
                let id = registry.saved_state_id(tag).map(|id| id.0);
                assert_eq!(id, *expected, "round {round}: {tag:?}");
            }
        }
    }
    #[test]
    fn an_aliased_saved_state_keeps_every_property_value_its_block_allows() {
        use sunrise_core::registry_aliases::{AliasRegistry, scope};
        let mut states = Vec::new();
        for facing in ["north", "south"] {
            for powered in ["true", "false"] {
                states.push(state(
                    "minecraft:lever",
                    &[("facing", facing), ("powered", powered)],
                ));
            }
        }
        let registry = BlockRegistry::from_nbt(&Tag::compound([
            ("DataVersion", Tag::Int(crate::DATA_VERSION)),
            ("states", Tag::List(states)),
            (
                "defaults",
                Tag::compound([("minecraft:lever", Tag::Int(1))]),
            ),
        ]))
        .unwrap();
        let _aliases = scope(&[(AliasRegistry::Block, "demo:old_switch", "minecraft:lever")]);
        for (properties, expected) in [
            ([("facing", "up"), ("powered", "true")], 0),
            ([("facing", "south"), ("powered", "maybe")], 3),
            ([("facing", "south"), ("powered", "true")], 2),
            ([("facing", "up"), ("powered", "maybe")], 1),
        ] {
            assert_eq!(
                registry.saved_state_id(&state("demo:old_switch", &properties)),
                Some(BlockStateId(expected)),
                "{properties:?}"
            );
        }
    }
    #[test]
    fn saved_cache_is_bounded_and_registry_local_under_concurrency() {
        let registry = registry();
        std::thread::scope(|scope| {
            for _ in 0..4 {
                scope.spawn(|| {
                    for i in 0..8300 {
                        let name = format!("unknown:{i}");
                        assert_eq!(registry.saved_state_id(&state(&name, &[])), None);
                    }
                    assert_eq!(
                        registry.saved_state_id(&state("test:log", &[])),
                        Some(BlockStateId(3))
                    );
                });
            }
        });
        assert!(registry.saved_states.read().unwrap().len() <= 8192);
        assert!(SAVED_STATE_SLOTS.load(Ordering::Relaxed) <= 8192);
        let oversized = state(&"x".repeat(129), &[]);
        assert!(!cacheable_saved_state(&oversized));
        let other = BlockRegistry::from_nbt(&Tag::compound([
            ("DataVersion", Tag::Int(crate::DATA_VERSION)),
            ("states", Tag::List(vec![state("test:log", &[])])),
            ("defaults", Tag::compound([("test:log", Tag::Int(0))])),
        ]))
        .unwrap();
        assert_eq!(
            other.saved_state_id(&state("test:log", &[])),
            Some(BlockStateId(0))
        );
    }
    #[test]
    fn codec_state_parses_java_integer_property_strings() {
        let anchor = BlockRegistry::from_nbt(&Tag::compound([
            ("DataVersion", Tag::Int(crate::DATA_VERSION)),
            (
                "states",
                Tag::List(
                    (0..=4)
                        .map(|c| state("minecraft:respawn_anchor", &[("charges", &c.to_string())]))
                        .collect(),
                ),
            ),
            (
                "defaults",
                Tag::compound([("minecraft:respawn_anchor", Tag::Int(0))]),
            ),
        ]))
        .unwrap();
        assert_eq!(
            anchor.codec_state(&state("minecraft:respawn_anchor", &[("charges", "3")])),
            Some(BlockStateId(3))
        );
        assert_eq!(
            anchor.codec_state(&state("minecraft:respawn_anchor", &[("charges", "03")])),
            Some(BlockStateId(3))
        );
        assert_eq!(
            anchor.codec_state(&state("minecraft:respawn_anchor", &[("charges", "+2")])),
            Some(BlockStateId(2))
        );
        assert_eq!(
            anchor.codec_state(&state("minecraft:respawn_anchor", &[("charges", "05")])),
            Some(BlockStateId(0))
        );
        assert_eq!(
            anchor.codec_state(&materialized(
                "minecraft:respawn_anchor",
                &[("charges", Tag::Int(3))]
            )),
            Some(BlockStateId(0))
        );
    }
}
