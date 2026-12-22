//! Vanilla 26.4 data-driven block sound sets (`minecraft:block_sound_set`) and their tags
//! (`tags/block_sound_set/`, notably `#minecraft:sounds_wooden`).
//!
//! Mirrors `net.minecraft.world.level.block.sounds.BlockSoundSet` (`DIRECT_CODEC`),
//! `net.minecraft.tags.BlockSoundSetTags`, and `RegistryDataLoader` loading under
//! `data/<namespace>/block_sound_set/<path>.json` and
//! `data/<namespace>/tags/block_sound_set/<path>.json`.

use mod_vocab::{BlockSoundCause, BlockSoundType, BlockSoundTypeIdentity, SoundEventKey};
use serde_json::Value;
use std::fs;
use std::path::Path;
use sunrise_core::fast_hash::{FxHashMap, FxHashSet};
use sunrise_world::level::data::BlockSound;

/// `BlockSoundSetTags.SOUNDS_WOODEN` (`#minecraft:sounds_wooden`).
pub const TAG_SOUNDS_WOODEN: &str = "minecraft:sounds_wooden";

/// Minimum valid `BlockSoundSet.volume` and `BlockSoundSet.pitch` (`ExtraCodecs.floatRange`).
pub const MIN_LEVEL: f32 = 1.0e-5;
/// Maximum valid `BlockSoundSet.volume` (`ExtraCodecs.floatRange(1.0E-5F, 10.0F)`).
pub const MAX_VOLUME: f32 = 10.0;
/// Maximum valid `BlockSoundSet.pitch` (`ExtraCodecs.floatRange(1.0E-5F, 2.0F)`).
pub const MAX_PITCH: f32 = 2.0;

/// Returns `true` when `key` represents an omitted/silent block sound event slot.
#[inline]
pub fn is_silent_sound_event(key: &SoundEventKey) -> bool {
    let s = key.as_str();
    s.is_empty() || s == "minecraft:"
}

/// Canonicalizes a resource identifier, defaulting an omitted namespace to `minecraft:`.
/// Strips a leading `#` if present (for tag references).
pub fn canonical_id(raw: &str) -> Option<String> {
    let trimmed = raw.strip_prefix('#').unwrap_or(raw);
    let key = SoundEventKey::parse(trimmed)?;
    let s = key.as_str();
    if s.ends_with(':') {
        return None;
    }
    Some(s.to_owned())
}

/// One sound event reference decoded via Vanilla's `SoundEvent.CODEC`:
/// either a resource identifier string (`"minecraft:block.wood.break"`) or an object
/// (`{ "sound_id": "minecraft:block.fire.extinguish", "range": 16.0 }`).
#[derive(Clone, Debug, PartialEq)]
pub struct BlockSoundEvent {
    pub id: SoundEventKey,
    /// Optional fixed range from `SoundEvent.DIRECT_CODEC`.
    pub range: Option<f32>,
}

impl BlockSoundEvent {
    /// Decodes a `SoundEvent.CODEC` JSON value.
    pub fn from_json(value: &Value, field: &str) -> Result<Self, String> {
        match value {
            Value::String(raw) => {
                let id = parse_non_empty_sound_key(raw, field)?;
                Ok(Self { id, range: None })
            }
            Value::Object(map) => {
                let raw = map
                    .get("sound_id")
                    .and_then(Value::as_str)
                    .ok_or_else(|| format!("{field}: missing string field `sound_id`"))?;
                let id = parse_non_empty_sound_key(raw, field)?;
                let range = match map.get("range") {
                    None | Some(Value::Null) => None,
                    Some(v) => {
                        let r = v
                            .as_f64()
                            .ok_or_else(|| format!("{field}.range: expected finite number"))?
                            as f32;
                        if !r.is_finite() {
                            return Err(format!("{field}.range: must be finite"));
                        }
                        Some(r)
                    }
                };
                Ok(Self { id, range })
            }
            _ => Err(format!(
                "{field}: expected sound event string or object with `sound_id`"
            )),
        }
    }
}

fn parse_non_empty_sound_key(raw: &str, field: &str) -> Result<SoundEventKey, String> {
    let key = SoundEventKey::parse(raw)
        .ok_or_else(|| format!("{field}: invalid sound event identifier {raw:?}"))?;
    if is_silent_sound_event(&key) {
        return Err(format!("{field}: empty sound event identifier {raw:?}"));
    }
    Ok(key)
}

/// Vanilla 26.4 `net.minecraft.world.level.block.sounds.BlockSoundSet`.
#[derive(Clone, Debug, PartialEq)]
pub struct BlockSoundSet {
    pub volume: f32,
    pub pitch: f32,
    pub break_sound: Option<BlockSoundEvent>,
    pub step_sound: Option<BlockSoundEvent>,
    pub place_sound: Option<BlockSoundEvent>,
    pub hit_sound: Option<BlockSoundEvent>,
    pub fall_sound: Option<BlockSoundEvent>,
}

impl Default for BlockSoundSet {
    fn default() -> Self {
        Self::EMPTY
    }
}

impl BlockSoundSet {
    /// `BlockSoundSet.EMPTY`: volume 1.0, pitch 1.0, all five event slots absent.
    pub const EMPTY: Self = Self {
        volume: 1.0,
        pitch: 1.0,
        break_sound: None,
        step_sound: None,
        place_sound: None,
        hit_sound: None,
        fall_sound: None,
    };

    /// Decodes a `BlockSoundSet` according to `BlockSoundSet.DIRECT_CODEC`.
    pub fn from_json(value: &Value) -> Result<Self, String> {
        let map = value
            .as_object()
            .ok_or_else(|| "BlockSoundSet: expected JSON object".to_owned())?;
        let volume = decode_ranged_float(map.get("volume"), "volume", 1.0, MIN_LEVEL, MAX_VOLUME)?;
        let pitch = decode_ranged_float(map.get("pitch"), "pitch", 1.0, MIN_LEVEL, MAX_PITCH)?;
        let break_sound = decode_optional_sound(map.get("break_sound"), "break_sound")?;
        let step_sound = decode_optional_sound(map.get("step_sound"), "step_sound")?;
        let place_sound = decode_optional_sound(map.get("place_sound"), "place_sound")?;
        let hit_sound = decode_optional_sound(map.get("hit_sound"), "hit_sound")?;
        let fall_sound = decode_optional_sound(map.get("fall_sound"), "fall_sound")?;
        Ok(Self {
            volume,
            pitch,
            break_sound,
            step_sound,
            place_sound,
            hit_sound,
            fall_sound,
        })
    }

    /// Returns the optional sound event metadata for `cause`.
    pub fn sound(&self, cause: BlockSoundCause) -> Option<&BlockSoundEvent> {
        match cause {
            BlockSoundCause::Break => self.break_sound.as_ref(),
            BlockSoundCause::Step => self.step_sound.as_ref(),
            BlockSoundCause::Place => self.place_sound.as_ref(),
            BlockSoundCause::Dig => self.hit_sound.as_ref(),
            BlockSoundCause::Fall => self.fall_sound.as_ref(),
            _ => None,
        }
    }

    /// Returns the optional sound event key for `cause`.
    pub fn event(&self, cause: BlockSoundCause) -> Option<&SoundEventKey> {
        self.sound(cause).map(|sound| &sound.id)
    }

    /// Resolves a playable [`BlockSound`] for `cause`, or `None` when that slot is omitted/silent.
    pub fn to_block_sound(&self, cause: BlockSoundCause) -> Option<BlockSound> {
        let event = self.event(cause)?;
        if is_silent_sound_event(event) {
            return None;
        }
        Some(BlockSound {
            event: event.clone(),
            volume: self.volume,
            pitch: self.pitch,
        })
    }

    /// Projects this sound set into the legacy `BlockSoundType` carrier used by `BlockPart::sound_type`.
    /// Omitted slots are encoded as the silent sentinel (`minecraft:`) so consumers skip them cleanly.
    pub fn to_block_sound_type(&self, identity: BlockSoundTypeIdentity) -> BlockSoundType {
        let silent = || SoundEventKey::parse("").expect("empty sound sentinel is valid");
        let slot =
            |s: &Option<BlockSoundEvent>| s.as_ref().map(|e| e.id.clone()).unwrap_or_else(silent);
        BlockSoundType {
            identity,
            volume: self.volume,
            pitch: self.pitch,
            break_sound: slot(&self.break_sound),
            step: slot(&self.step_sound),
            place: slot(&self.place_sound),
            hit: slot(&self.hit_sound),
            fall: slot(&self.fall_sound),
        }
    }
}

fn decode_ranged_float(
    value: Option<&Value>,
    field: &str,
    default: f32,
    min: f32,
    max: f32,
) -> Result<f32, String> {
    let Some(v) = value else {
        return Ok(default);
    };
    let n = v
        .as_f64()
        .ok_or_else(|| format!("BlockSoundSet.{field}: expected number"))? as f32;
    if !n.is_finite() || n < min || n > max {
        return Err(format!(
            "BlockSoundSet.{field}: value {n} out of range [{min}, {max}]"
        ));
    }
    Ok(n)
}

fn decode_optional_sound(
    value: Option<&Value>,
    field: &str,
) -> Result<Option<BlockSoundEvent>, String> {
    match value {
        None | Some(Value::Null) => Ok(None),
        Some(v) => Ok(Some(BlockSoundEvent::from_json(v, field)?)),
    }
}

/// Maps a legacy `BlockSoundTypeIdentity` to its vanilla `minecraft:block_sound_set` id.
pub fn sound_set_id_for_identity(identity: BlockSoundTypeIdentity) -> Option<&'static str> {
    match identity {
        BlockSoundTypeIdentity::Wood => Some("minecraft:wood"),
        BlockSoundTypeIdentity::NetherWood => Some("minecraft:nether_wood"),
        BlockSoundTypeIdentity::Stem => Some("minecraft:stem"),
        BlockSoundTypeIdentity::CherryWood => Some("minecraft:cherry_wood"),
        BlockSoundTypeIdentity::BambooWood => Some("minecraft:bamboo_wood"),
        _ => None,
    }
}

/// Returns whether `identity` belongs to the built-in vanilla wooden sound sets
/// (used only when no `#minecraft:sounds_wooden` tag data has been loaded).
pub fn is_legacy_wood_identity(identity: BlockSoundTypeIdentity) -> bool {
    matches!(
        identity,
        BlockSoundTypeIdentity::Wood
            | BlockSoundTypeIdentity::NetherWood
            | BlockSoundTypeIdentity::Stem
            | BlockSoundTypeIdentity::CherryWood
            | BlockSoundTypeIdentity::BambooWood
    )
}

#[derive(Clone, Debug)]
enum RawTagEntry {
    Element { id: String, required: bool },
    TagRef { id: String, required: bool },
}

/// Loaded `minecraft:block_sound_set` registry and `tags/block_sound_set/*` memberships.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct BlockSoundSetRegistry {
    sets: FxHashMap<String, BlockSoundSet>,     // LOOKUP
    tags: FxHashMap<String, FxHashSet<String>>, // LOOKUP
}

impl BlockSoundSetRegistry {
    /// Loads block sound sets and block sound set tags from a single `data/` directory.
    pub fn load_data_root(data_dir: &Path) -> Result<Self, String> {
        Self::load_from_data_roots(&[data_dir])
    }

    /// Loads block sound sets and tags across layered `data/` roots in pack order
    /// (later roots override earlier entries and append to or `replace` tags).
    pub fn load_from_data_roots(data_dirs: &[&Path]) -> Result<Self, String> {
        let mut sets: FxHashMap<String, BlockSoundSet> = FxHashMap::default(); // LOOKUP
        let mut raw_tags: FxHashMap<String, Vec<RawTagEntry>> = FxHashMap::default(); // LOOKUP

        for &data_dir in data_dirs {
            if !data_dir.is_dir() {
                continue;
            }
            let namespaces = read_sorted_dir(data_dir)?;
            for ns_path in namespaces {
                if !ns_path.is_dir() {
                    continue;
                }
                let Some(namespace) = ns_path.file_name().and_then(|s| s.to_str()) else {
                    continue;
                };
                let sets_dir = ns_path.join("block_sound_set");
                if sets_dir.is_dir() {
                    load_sets_recursive(&sets_dir, &sets_dir, namespace, &mut sets)?;
                }
                let tags_dir = ns_path.join("tags").join("block_sound_set");
                if tags_dir.is_dir() {
                    load_tags_recursive(&tags_dir, &tags_dir, namespace, &mut raw_tags)?;
                }
            }
        }

        let mut tags: FxHashMap<String, FxHashSet<String>> = FxHashMap::default(); // LOOKUP
        let mut tag_names: Vec<String> = raw_tags.keys().cloned().collect();
        tag_names.sort();
        for tag_id in tag_names {
            let mut visiting: FxHashSet<String> = FxHashSet::default(); // LOOKUP
            let resolved = resolve_tag(&tag_id, &raw_tags, &sets, &mut visiting, &mut tags)?;
            tags.insert(tag_id, resolved);
        }

        Ok(Self { sets, tags })
    }

    pub fn len(&self) -> usize {
        self.sets.len()
    }

    pub fn is_empty(&self) -> bool {
        self.sets.is_empty()
    }

    /// Inserts or replaces a sound set entry.
    pub fn insert_set(&mut self, id: impl AsRef<str>, set: BlockSoundSet) -> Result<(), String> {
        let canonical = canonical_id(id.as_ref())
            .ok_or_else(|| format!("invalid sound set id {:?}", id.as_ref()))?;
        self.sets.insert(canonical, set);
        Ok(())
    }

    /// Inserts or replaces a tag's resolved members.
    pub fn insert_tag(
        &mut self,
        tag_id: impl AsRef<str>,
        members: impl IntoIterator<Item = String>,
    ) -> Result<(), String> {
        let canonical_tag = canonical_id(tag_id.as_ref())
            .ok_or_else(|| format!("invalid sound set tag id {:?}", tag_id.as_ref()))?;
        let mut set: FxHashSet<String> = FxHashSet::default(); // LOOKUP
        for member in members {
            let canonical_member = canonical_id(&member)
                .ok_or_else(|| format!("invalid sound set member id {member:?}"))?;
            set.insert(canonical_member);
        }
        self.tags.insert(canonical_tag, set);
        Ok(())
    }

    /// Looks up a registered `BlockSoundSet` by id (accepts omitted `minecraft:` namespace).
    pub fn get(&self, id: &str) -> Option<&BlockSoundSet> {
        let canonical = canonical_id(id)?;
        self.sets.get(&canonical)
    }

    /// Resolves an optional sound set id, falling back to `BlockSoundSet::EMPTY` as Vanilla's
    /// `BlockStateBase.getSounds(LevelReader)` does.
    pub fn resolve(&self, id: Option<&str>) -> &BlockSoundSet {
        id.and_then(|key| self.get(key))
            .unwrap_or(&BlockSoundSet::EMPTY)
    }

    /// Returns whether `tag_id` is defined in this registry.
    pub fn has_tag(&self, tag_id: &str) -> bool {
        canonical_id(tag_id).is_some_and(|tag| self.tags.contains_key(&tag))
    }

    /// Returns whether `sound_set_id` is a member of `tag_id` (accepts optional leading `#`).
    pub fn is_in_tag(&self, sound_set_id: &str, tag_id: &str) -> bool {
        let Some(tag) = canonical_id(tag_id) else {
            return false;
        };
        let Some(member) = canonical_id(sound_set_id) else {
            return false;
        };
        self.tags
            .get(&tag)
            .is_some_and(|members| members.contains(&member))
    }

    /// `blockSoundSetHolder.is(BlockSoundSetTags.SOUNDS_WOODEN)` for `AbstractHorse.playStepSound`.
    pub fn sounds_wooden(&self, sound_set_id: &str) -> bool {
        self.is_in_tag(sound_set_id, TAG_SOUNDS_WOODEN)
    }

    /// Checks whether a block's sound set is tagged `#minecraft:sounds_wooden`.
    /// When `#minecraft:sounds_wooden` is loaded in this registry and `sound_set_id` (or a mapped
    /// identity) is known, the tag is authoritative (respecting custom pack overrides/removals).
    /// When no `#minecraft:sounds_wooden` tag is loaded, falls back to the legacy wood identities.
    pub fn is_wooden_sound_type(
        &self,
        sound_set_id: Option<&str>,
        identity: BlockSoundTypeIdentity,
    ) -> bool {
        if self.has_tag(TAG_SOUNDS_WOODEN) {
            let effective_id = sound_set_id.or_else(|| sound_set_id_for_identity(identity));
            return effective_id.is_some_and(|id| self.sounds_wooden(id));
        }
        is_legacy_wood_identity(identity)
    }
}

fn read_sorted_dir(dir: &Path) -> Result<Vec<std::path::PathBuf>, String> {
    let mut paths: Vec<std::path::PathBuf> = fs::read_dir(dir)
        .map_err(|e| format!("failed to read {}: {e}", dir.display()))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("failed to iterate {}: {e}", dir.display()))?
        .into_iter()
        .map(|entry| entry.path())
        .collect();
    paths.sort();
    Ok(paths)
}

fn resource_path(base: &Path, file: &Path, namespace: &str) -> Result<String, String> {
    let rel = file
        .strip_prefix(base)
        .map_err(|e| format!("failed to strip prefix {}: {e}", base.display()))?;
    let without_ext = rel.with_extension("");
    let joined = without_ext
        .to_str()
        .ok_or_else(|| format!("non-UTF-8 resource path: {}", file.display()))?
        .replace('\\', "/");
    canonical_id(&format!("{namespace}:{joined}"))
        .ok_or_else(|| format!("invalid resource identifier `{namespace}:{joined}`"))
}

fn load_sets_recursive(
    base: &Path,
    dir: &Path,
    namespace: &str,
    out: &mut FxHashMap<String, BlockSoundSet>,
) -> Result<(), String> {
    for path in read_sorted_dir(dir)? {
        if path.is_dir() {
            load_sets_recursive(base, &path, namespace, out)?;
        } else if path.extension().and_then(|s| s.to_str()) == Some("json") {
            let id = resource_path(base, &path, namespace)?;
            let text = fs::read_to_string(&path)
                .map_err(|e| format!("failed to read {}: {e}", path.display()))?;
            let value: Value = serde_json::from_str(&text)
                .map_err(|e| format!("invalid JSON in {}: {e}", path.display()))?;
            let set =
                BlockSoundSet::from_json(&value).map_err(|e| format!("{}: {e}", path.display()))?;
            out.insert(id, set);
        }
    }
    Ok(())
}

fn load_tags_recursive(
    base: &Path,
    dir: &Path,
    namespace: &str,
    out: &mut FxHashMap<String, Vec<RawTagEntry>>,
) -> Result<(), String> {
    for path in read_sorted_dir(dir)? {
        if path.is_dir() {
            load_tags_recursive(base, &path, namespace, out)?;
        } else if path.extension().and_then(|s| s.to_str()) == Some("json") {
            let tag_id = resource_path(base, &path, namespace)?;
            let text = fs::read_to_string(&path)
                .map_err(|e| format!("failed to read {}: {e}", path.display()))?;
            let value: Value = serde_json::from_str(&text)
                .map_err(|e| format!("invalid JSON in {}: {e}", path.display()))?;
            let obj = value
                .as_object()
                .ok_or_else(|| format!("{}: tag file must be a JSON object", path.display()))?;
            let replace = match obj.get("replace") {
                None => false,
                Some(v) => v
                    .as_bool()
                    .ok_or_else(|| format!("{}: `replace` must be a boolean", path.display()))?,
            };
            let values = obj
                .get("values")
                .and_then(Value::as_array)
                .ok_or_else(|| format!("{}: missing `values` array", path.display()))?;

            let entries = out.entry(tag_id).or_default();
            if replace {
                entries.clear();
            }
            for item in values {
                entries.push(parse_tag_entry(item, &path)?);
            }
        }
    }
    Ok(())
}

fn parse_tag_entry(item: &Value, path: &Path) -> Result<RawTagEntry, String> {
    let (raw, required) = match item {
        Value::String(s) => (s.as_str(), true),
        Value::Object(map) => {
            let id = map.get("id").and_then(Value::as_str).ok_or_else(|| {
                format!("{}: tag entry object missing string `id`", path.display())
            })?;
            let required = match map.get("required") {
                None => true,
                Some(v) => v.as_bool().ok_or_else(|| {
                    format!("{}: tag entry `required` must be a boolean", path.display())
                })?,
            };
            (id, required)
        }
        _ => {
            return Err(format!(
                "{}: tag entry must be a string or object",
                path.display()
            ));
        }
    };
    let is_tag = raw.starts_with('#');
    let id = canonical_id(raw)
        .ok_or_else(|| format!("{}: invalid tag entry id {raw:?}", path.display()))?;
    if is_tag {
        Ok(RawTagEntry::TagRef { id, required })
    } else {
        Ok(RawTagEntry::Element { id, required })
    }
}

fn resolve_tag(
    tag_id: &str,
    raw_tags: &FxHashMap<String, Vec<RawTagEntry>>,
    sets: &FxHashMap<String, BlockSoundSet>,
    visiting: &mut FxHashSet<String>,
    resolved_cache: &mut FxHashMap<String, FxHashSet<String>>,
) -> Result<FxHashSet<String>, String> {
    if let Some(cached) = resolved_cache.get(tag_id) {
        return Ok(cached.clone());
    }
    if !visiting.insert(tag_id.to_owned()) {
        return Err(format!("cyclic block_sound_set tag reference: #{tag_id}"));
    }
    let mut members: FxHashSet<String> = FxHashSet::default(); // LOOKUP
    if let Some(entries) = raw_tags.get(tag_id) {
        for entry in entries {
            match entry {
                RawTagEntry::Element { id, required } => {
                    if sets.contains_key(id) {
                        members.insert(id.clone());
                    } else if *required {
                        return Err(format!(
                            "block_sound_set tag #{tag_id} references unknown sound set {id:?}"
                        ));
                    }
                }
                RawTagEntry::TagRef { id, required } => {
                    if raw_tags.contains_key(id) {
                        let sub = resolve_tag(id, raw_tags, sets, visiting, resolved_cache)?;
                        members.extend(sub);
                    } else if *required {
                        return Err(format!(
                            "block_sound_set tag #{tag_id} references unknown tag #{id}"
                        ));
                    }
                }
            }
        }
    }
    visiting.remove(tag_id);
    resolved_cache.insert(tag_id.to_owned(), members.clone());
    Ok(members)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn codec_defaults_volume_and_pitch_and_allows_optional_events() {
        // Matches Vanilla 26.4 `cactus_flower.json` (omits step, hit, fall, volume, pitch).
        let set = BlockSoundSet::from_json(&json!({
            "break_sound": "minecraft:block.cactus_flower.break",
            "place_sound": "minecraft:block.cactus_flower.place"
        }))
        .unwrap();

        assert_eq!(set.volume, 1.0);
        assert_eq!(set.pitch, 1.0);
        assert_eq!(
            set.event(BlockSoundCause::Break).map(SoundEventKey::as_str),
            Some("minecraft:block.cactus_flower.break")
        );
        assert_eq!(
            set.event(BlockSoundCause::Place).map(SoundEventKey::as_str),
            Some("minecraft:block.cactus_flower.place")
        );
        assert_eq!(set.event(BlockSoundCause::Step), None);
        assert_eq!(set.event(BlockSoundCause::Dig), None);
        assert_eq!(set.event(BlockSoundCause::Fall), None);
        assert!(set.to_block_sound(BlockSoundCause::Step).is_none());
        assert!(set.to_block_sound(BlockSoundCause::Fall).is_none());
        assert!(set.to_block_sound(BlockSoundCause::Break).is_some());
    }

    #[test]
    fn codec_parses_object_sound_event_and_explicit_volume_pitch() {
        // Matches Vanilla 26.4 `fire.json` object syntax plus explicit volume/pitch.
        let set = BlockSoundSet::from_json(&json!({
            "volume": 0.3,
            "pitch": 1.5,
            "break_sound": {
                "sound_id": "minecraft:block.fire.extinguish",
                "range": 16.0
            }
        }))
        .unwrap();

        assert_eq!(set.volume, 0.3);
        assert_eq!(set.pitch, 1.5);
        let brk = set.sound(BlockSoundCause::Break).unwrap();
        assert_eq!(brk.id.as_str(), "minecraft:block.fire.extinguish");
        assert_eq!(brk.range, Some(16.0));
        assert_eq!(set.sound(BlockSoundCause::Step), None);
    }

    #[test]
    fn codec_rejects_out_of_range_volume_pitch_and_bad_sound() {
        assert!(BlockSoundSet::from_json(&json!({ "volume": 0.0 })).is_err());
        assert!(BlockSoundSet::from_json(&json!({ "volume": 10.1 })).is_err());
        assert!(BlockSoundSet::from_json(&json!({ "pitch": 0.0 })).is_err());
        assert!(BlockSoundSet::from_json(&json!({ "pitch": 2.1 })).is_err());
        assert!(BlockSoundSet::from_json(&json!({ "step_sound": "" })).is_err());
        assert!(BlockSoundSet::from_json(&json!({ "step_sound": {} })).is_err());
    }

    #[test]
    fn registry_loads_custom_tags_and_pack_overrides() {
        let base =
            std::env::temp_dir().join(format!("sunrise_bss_test_base_{}", std::process::id()));
        let pack =
            std::env::temp_dir().join(format!("sunrise_bss_test_pack_{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let _ = fs::remove_dir_all(&pack);

        fs::create_dir_all(base.join("minecraft/block_sound_set")).unwrap();
        fs::create_dir_all(base.join("minecraft/tags/block_sound_set")).unwrap();
        fs::write(
            base.join("minecraft/block_sound_set/wood.json"),
            r#"{"break_sound":"minecraft:block.wood.break","step_sound":"minecraft:block.wood.step"}"#,
        )
        .unwrap();
        fs::write(
            base.join("minecraft/block_sound_set/stone.json"),
            r#"{"step_sound":"minecraft:block.stone.step"}"#,
        )
        .unwrap();
        fs::write(
            base.join("minecraft/tags/block_sound_set/sounds_wooden.json"),
            r#"{"values":["minecraft:wood"]}"#,
        )
        .unwrap();

        // Custom datapack adds a custom sound set, a custom tag, and replaces sounds_wooden.
        fs::create_dir_all(pack.join("custom/block_sound_set")).unwrap();
        fs::create_dir_all(pack.join("custom/tags/block_sound_set")).unwrap();
        fs::create_dir_all(pack.join("minecraft/tags/block_sound_set")).unwrap();
        fs::write(
            pack.join("custom/block_sound_set/hollow_log.json"),
            r#"{"volume":0.8,"pitch":1.2}"#,
        )
        .unwrap();
        fs::write(
            pack.join("custom/tags/block_sound_set/resonant.json"),
            r#"{"values":["custom:hollow_log",{"id":"custom:missing_optional","required":false}]}"#,
        )
        .unwrap();
        fs::write(
            pack.join("minecraft/tags/block_sound_set/sounds_wooden.json"),
            r##"{"replace":true,"values":["#custom:resonant"]}"##,
        )
        .unwrap();

        let reg = BlockSoundSetRegistry::load_from_data_roots(&[&base, &pack]).unwrap();
        assert_eq!(reg.len(), 3);
        let hollow = reg.get("custom:hollow_log").unwrap();
        assert_eq!((hollow.volume, hollow.pitch), (0.8, 1.2));
        assert!(hollow.event(BlockSoundCause::Step).is_none());

        assert!(reg.is_in_tag("custom:hollow_log", "#custom:resonant"));
        assert!(reg.sounds_wooden("custom:hollow_log"));
        // Pack replaced #minecraft:sounds_wooden, so minecraft:wood is no longer wooden.
        assert!(!reg.sounds_wooden("minecraft:wood"));
        assert!(!reg.is_wooden_sound_type(Some("minecraft:wood"), BlockSoundTypeIdentity::Wood));
        assert!(reg.is_wooden_sound_type(Some("custom:hollow_log"), BlockSoundTypeIdentity::Other));

        // Missing sound set resolves cleanly to EMPTY without panicking.
        assert_eq!(
            reg.resolve(Some("custom:nonexistent")),
            &BlockSoundSet::EMPTY
        );
        assert_eq!(reg.resolve(None), &BlockSoundSet::EMPTY);

        let _ = fs::remove_dir_all(&base);
        let _ = fs::remove_dir_all(&pack);
    }
}
