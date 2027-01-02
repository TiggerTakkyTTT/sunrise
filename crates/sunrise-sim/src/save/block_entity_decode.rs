use super::*;
use sunrise_world::datafix::aliases::renamed_block_entity;

/// A live block entity's `current` encoding over the `original` NBT it was loaded from:
/// what the game left unchanged keeps its original form, what it changed or cleared takes the
/// current value, and keys Sunrise never models (a stored `components` patch, a mod's
/// fields) stay. The chunk save and a loot roll's `saveWithFullMetadata` both write this.
/// `original` must have the entity's own id.
pub fn overlay_block_entity_source(
    original: &Tag,
    e: &crate::containers::BlockEntity,
    block: &str,
    current: &Tag,
    items: &crate::items::Items,
) -> Tag {
    // `original` is read as a live entity saves it: a legacy top-level list sits at the declared
    // path, a modeled row is in full form, `components` is a compound and `keepPacked` is the
    // writer's own.
    let path = block_entity_encode::mod_items_path(block);
    let migrated = match original {
        Tag::Compound(map) => {
            let mut map = map.clone();
            if matches!(e, crate::containers::BlockEntity::Mod(_)) {
                crate::block_entity_nbt::lift_items(&mut map, path);
                spell_out_modeled_rows(&mut map, block_mod_item_slots(block), items);
                crate::block_entity_nbt::nest_items(&mut map, path);
            }
            if map
                .get_str("components")
                .is_some_and(|tag| !matches!(tag, Tag::Compound(_)))
            {
                map.insert("components".into(), Tag::Compound(Compound::new()));
            }
            if map.get_str("keepPacked").is_some() {
                map.insert("keepPacked".into(), Tag::Byte(0));
            }
            Some(Tag::Compound(map))
        }
        _ => None,
    };
    let original = migrated.as_ref().unwrap_or(original);
    let hopper_cooldown = (block == "minecraft:hopper")
        .then(|| number(original.get("TransferCooldown")).unwrap_or(-1) as i32);
    let items_are_payload =
        matches!(e, crate::containers::BlockEntity::Mod(_)) && block_mod_item_slots(block) == 0;
    let loaded = decode_block_entity_with_history(original, None, Some(block), items).map_or_else(
        || current.clone(),
        |(q, e)| {
            // External name removal must win over the source overlay.
            let custom_name = (!matches!(
                e,
                crate::containers::BlockEntity::Banner(_)
                    | crate::containers::BlockEntity::Sign(_)
                    | crate::containers::BlockEntity::Mod(_)
            ))
            .then(|| {
                original
                    .get("CustomName")
                    .and_then(crate::block_entity_nbt::component)
            })
            .flatten();
            // The encoder cache could answer the current value for the loaded one.
            sunrise_items::item_data::encoder_cache::encoding_live(|| {
                block_entity_encode::encode_with(
                    q,
                    &e,
                    block,
                    block_entity_encode::DataFields {
                        lock: original.get("lock"),
                        custom_name: custom_name.as_ref(),
                        pending: randomizable_container(&e, block)
                            .then(|| PendingContainerLoot::from_tag(original))
                            .flatten()
                            .as_ref(),
                        hopper_cooldown,
                    },
                    items,
                    |_| None,
                )
            })
        },
    );
    merge_block_entity(
        original,
        &loaded,
        current,
        items_are_payload,
        block_entity_encode::mod_items_path(block),
    )
}
/// An encoded stack as the item codec writes it; Java encodes only the live one, through its cache.
fn admit_stack(tag: &Tag, items: &crate::items::Items) -> Option<Tag> {
    let stack = item_from_nbt(&crate::block_entity_nbt::stack(tag)?, items)?;
    Some(sunrise_items::item_data::encoder_cache::encoding_live(
        || item_to_nbt(&stack, items),
    ))
}
/// The chunk save over an overlaid block entity: only the fields vanilla saves, as it saves them.
pub fn admit_saved_fields(saved: &mut Tag, items: &crate::items::Items, live_items: Option<Tag>) {
    let Some(mut canonical) = crate::block_entity_nbt::canonical_with_stack(
        saved,
        &|tag| admit_stack(tag, items),
        live_items,
    ) else {
        return;
    };
    if let Tag::Compound(map) = &mut *saved
        && canonical.keys().all(|key| map.contains_key(key))
    {
        map.retain(|key, value| {
            if let Some(admitted) = canonical.remove(key) {
                *value = admitted;
                true
            } else {
                false
            }
        });
    } else {
        *saved = Tag::Compound(canonical);
    }
}
/// An overlaid block entity's view: a vanilla type keeps what vanilla saves in a fresh
/// `Compound` without chunk-only `keepPacked` (preserving Java `HashMap` bucket order),
/// while a declared mod type keeps its own payload.
pub fn admit_viewed_fields(view: &mut Tag, items: &crate::items::Items) {
    let id = crate::block_entity_nbt::id(view);
    if !id.is_some_and(|id| crate::block_entity_types::declared(&id)) {
        let stack = |tag: &Tag| admit_stack(tag, items);
        if let Some(canonical) = crate::block_entity_nbt::viewed_with_stack(view, &stack) {
            *view = Tag::Compound(canonical);
            return;
        }
    }
    // `keepPacked` is chunk-only, for mod types and any unrecognized fallback.
    if let Tag::Compound(fields) = view {
        fields.remove(&"keepPacked".into());
    }
}
/// `block_entity_nbt::overlay`, then a container that now holds items loses its
/// loot table (vanilla clears it when the loot is generated into the container).
pub(super) fn merge_block_entity(
    original: &Tag,
    loaded: &Tag,
    current: &Tag,
    items_are_payload: bool,
    items_path: &[String],
) -> Tag {
    let mut merged = crate::block_entity_nbt::overlay(original, loaded, current, items_are_payload);
    let mut live = current.clone();
    if let Tag::Compound(map) = &mut live {
        crate::block_entity_nbt::lift_items(map, items_path);
    }
    let has_items = !items_are_payload
        && matches!(live.get("Items"), Some(Tag::List(items)) if !items.is_empty());
    if has_items
        && current.get("LootTable").is_none()
        && let Tag::Compound(map) = &mut merged
    {
        map.remove(&"LootTable".into());
        map.remove(&"LootTableSeed".into());
    }
    merged
}
/// `BannerBlockEntity.loadAdditional` (and the `components` a block entity keeps).
pub fn decode_banner(tag: &Tag) -> crate::containers::Banner {
    crate::containers::Banner {
        layers: crate::banner::layers_from_nbt(tag.get("patterns")),
        name: text(tag.get("CustomName")),
        components: match tag.get("components") {
            Some(Tag::Compound(c)) => c.clone(),
            _ => Compound::new(),
        },
    }
}
/// `TheEndGatewayBlockEntity.loadAdditional`.
pub fn decode_end_gateway(tag: &Tag) -> crate::containers::EndGateway {
    crate::containers::EndGateway {
        age: number(tag.get("Age")).unwrap_or(0),
        exit_portal: tag
            .get("exit_portal")
            .and_then(crate::block_entity_nbt::gateway_exit),
        exact_teleport: crate::entity_nbt::flag(tag, "ExactTeleport"),
    }
}
/// The row a chunk load reads: the item or component of a mod that is not installed stays.
fn saved_item_row(row: &Tag) -> Option<Tag> {
    sunrise_items::item_nbt::readable_item_row(
        row,
        |component| !component.starts_with("minecraft:"),
        |_| true,
    )
}
/// `tag` with only the `Items` rows `ContainerHelper.loadAllItems` puts into the container of
/// `block`, each as `read` leaves it; None for a mod's block entity without item slots.
fn with_readable_rows(tag: &Tag, block: &str, read: impl Fn(&Tag) -> Option<Tag>) -> Option<Tag> {
    let is_mod = test_declared()
        || text(tag.get("id")).is_some_and(|id| crate::block_entity_types::declared(&id));
    let slots = is_mod.then(|| block_mod_item_slots(block));
    let Tag::Compound(map) = tag else {
        return None;
    };
    if slots == Some(0) {
        return None;
    }
    let mut map = map.clone();
    if is_mod {
        crate::block_entity_nbt::lift_items(&mut map, block_entity_encode::mod_items_path(block));
    }
    if let Some(Tag::List(rows)) = map.get_str_mut("Items") {
        rows.retain_mut(|row| {
            let in_range = slots.is_none_or(|slots| {
                crate::block_entity_nbt::saved_item_slot(row).is_some_and(|slot| slot < slots)
            });
            match read(row).filter(|_| in_range) {
                Some(readable) => {
                    *row = readable;
                    true
                }
                None => false,
            }
        });
    }
    Some(Tag::Compound(map))
}
/// The stack of an `Items` row, settled against `catalog`; None for a row that holds none.
fn row_stack(raw: &Tag, catalog: &crate::items::Items) -> Option<crate::items::ItemStack> {
    let row = saved_item_row(raw)?;
    let mut stack = sunrise_items::item_nbt::item_from_persistent_nbt_with(
        &row,
        |component| !component.starts_with("minecraft:"),
        |_| true,
    )
    .ok()
    .or_else(|| item_from_nbt_as_written(&row))?;
    stack.settle(catalog);
    Some(stack)
}
/// Each modeled slot's row index and stack: its last row that holds one.
fn modeled_rows(
    entries: &[Tag],
    slots: usize,
    catalog: &crate::items::Items,
) -> std::collections::BTreeMap<usize, (usize, crate::items::ItemStack)> {
    let mut last = std::collections::BTreeMap::new();
    for (index, raw) in entries.iter().enumerate() {
        if let Some(slot) =
            crate::block_entity_nbt::saved_item_slot(raw).filter(|slot| *slot < slots)
            && let Some(stack) = row_stack(raw, catalog)
        {
            last.insert(slot, (index, stack));
        }
    }
    last
}
/// Reduce the top-level `Items` to one row for each modeled slot, as a save of its stack, so a
/// merge with the live rows restores nothing the load dropped: no short component name
/// (`damage`) beside its full one (`minecraft:damage`), and no component equal to the item's own.
fn spell_out_modeled_rows(map: &mut Compound, slots: usize, catalog: &crate::items::Items) {
    if slots == 0 {
        return;
    }
    if let Some(Tag::List(entries)) = map.get_str_mut("Items") {
        let modeled = modeled_rows(entries, slots, catalog);
        let mut indices = 0..;
        // Not from the encoder cache, as the loaded baseline.
        sunrise_items::item_data::encoder_cache::encoding_live(|| {
            entries.retain_mut(|row| {
                let index = indices.next();
                let Some((slot, (kept, stack))) = crate::block_entity_nbt::saved_item_slot(row)
                    .and_then(|slot| modeled.get_key_value(&slot))
                else {
                    return false;
                };
                if index != Some(*kept) {
                    return false;
                }
                if let Some(saved) = block_entity_encode::mod_item_row(*slot, stack, catalog) {
                    *row = saved;
                }
                true
            });
        });
    }
}
/// A mod's block entity: its compound without `id`, the position, the chunk-only `keepPacked`
/// and an empty `components` patch (save writes them back), and
/// (when `mod_item_slots > 0`) the `Items` rows within `0..mod_item_slots`
/// that `ItemStackWithSlot.CODEC` reads as a stack as modeled slots, the last one of each slot.
/// Slotless holders (`mod_item_slots == 0`) keep `Items` verbatim in `nbt`,
/// and rows outside `0..mod_item_slots` and rows of a slot no stack takes stay verbatim in `nbt`
/// (a load into a running world drops them first: [`with_readable_rows`]).
/// A declared nested `items_path` is lifted to the top-level `Items` first.
/// The game sizes the modeled vector to its declared container when the entity loads.
pub(super) fn decode_mod_block_entity(
    id: String,
    tag: &Tag,
    mod_item_slots: usize,
    items_path: &[String],
    catalog: &crate::items::Items,
) -> Option<crate::containers::ModBlockEntity> {
    let Tag::Compound(map) = tag else {
        return None;
    };
    let mut nbt = map.clone();
    for key in ["id", "x", "y", "z", "keepPacked"] {
        nbt.remove(&key.into());
    }
    if matches!(nbt.get_str("components"), Some(Tag::Compound(patch)) if patch.is_empty()) {
        nbt.remove_str("components");
    }
    if mod_item_slots > 0 {
        crate::block_entity_nbt::lift_items(&mut nbt, items_path);
    }
    // The published shapes are no field of the mod's: saved data that does not check is dropped.
    let shapes = nbt
        .remove(&crate::containers::SHAPES_KEY.into())
        .and_then(|tag| crate::containers::PublishedShapes::from_tag(&tag));
    let mut items = Vec::new();
    if mod_item_slots > 0 {
        let key = "Items".into();
        if let Some(Tag::List(entries)) = nbt.get_mut(&key) {
            let modeled = modeled_rows(entries, mod_item_slots, catalog);
            entries.retain(|row| {
                crate::block_entity_nbt::saved_item_slot(row)
                    .is_none_or(|slot| !modeled.contains_key(&slot))
            });
            if let Some((last, _)) = modeled.last_key_value() {
                items.resize(last + 1, None);
            }
            for (slot, (_, stack)) in modeled {
                items[slot] = Some(stack);
            }
            if entries.is_empty() && !items.is_empty() {
                nbt.remove(&key);
            }
        }
    }
    let mut entity = crate::containers::ModBlockEntity::new(
        id,
        crate::containers::ModBlockEntityFields {
            nbt,
            items,
            data: Vec::new(),
        },
    );
    entity.set_shapes(shapes.map(std::sync::Arc::new));
    if !entity.lockable() {
        entity.nbt.remove_str("lock");
    }
    Some(entity)
}
/// Compact unsigned-byte slot count (`0..=255`) decoded when a mod block's
/// declared container shape is unknown (`decode_block_entity`).
const COMPACT_MOD_ITEM_SLOTS: usize = 256;

// A test's stand-in for a block's declared container: its slot count and items path.
#[cfg(test)]
thread_local! {
    pub(super) static TEST_CONTAINER: std::cell::Cell<Option<(usize, &'static [String])>> =
        const { std::cell::Cell::new(None) };
}

/// Whether a test declared a container, which makes every unregistered id a mod's.
fn test_declared() -> bool {
    #[cfg(test)]
    return TEST_CONTAINER.get().is_some();
    #[cfg(not(test))]
    false
}

/// The declared item slot count owned by a mod block's stock container.
pub fn block_mod_item_slots(block: &str) -> usize {
    #[cfg(test)]
    if let Some((slots, _)) = TEST_CONTAINER.get() {
        return slots;
    }
    mod_api::__private::parts_installation::block_container(block)
        .map_or(0, |container| container.slots)
}

/// Whether a mod block's block entity is a `RandomizableContainer`: it declares slots, not for its handler only.
fn mod_randomizable(block: &str) -> bool {
    block_mod_item_slots(block) > 0
        && !mod_api::__private::parts_installation::block_container(block)
            .is_some_and(|container| container.handler_only)
}

/// The container's size is its declaration's (`NonNullList.withSize`), not the last
/// occupied slot's: a saved `Items` list is sparse, so every reader (a menu, a loot
/// fill) must see the declared list. Rows past the declaration stay where they are.
pub(super) fn pad_declared_slots(items: &mut Vec<Option<crate::items::ItemStack>>, slots: usize) {
    if items.len() < slots {
        items.resize(slots, None);
    }
}

/// A `RandomizableContainer`: a chest, barrel, shulker box, dispenser or hopper, or a mod
/// block entity whose block declares container slots that are not for its item handler only.
/// Its `LootTable` and `LootTableSeed` wait beside it until its first access rolls them.
pub fn randomizable_container(e: &crate::containers::BlockEntity, block: &str) -> bool {
    match e {
        // EnderChestBlockEntity is no container, and reads no table.
        crate::containers::BlockEntity::Chest(_) => !crate::containers::is_ender_chest(block),
        crate::containers::BlockEntity::Mod(_) => mod_randomizable(block),
        _ => false,
    }
}

/// `RandomizableContainerBlockEntity.loadAdditional` for a container with a valid
/// `LootTable` (`tryLoadLootTable`): the inventory starts empty and `Items` is not read. The
/// table and seed leave the payload too, to wait beside the block entity. None without a
/// valid table.
fn without_container_loot(tag: &Tag, items_path: &[String]) -> Option<Tag> {
    PendingContainerLoot::from_tag(tag)?;
    let Tag::Compound(map) = tag else {
        return None;
    };
    let mut map = map.clone();
    crate::block_entity_nbt::lift_items(&mut map, items_path);
    for key in ["Items", "LootTable", "LootTableSeed"] {
        map.remove(&key.into());
    }
    Some(Tag::Compound(map))
}

/// Decode an entity at a known block, refusing undeclared IDs and invalid native membership.
/// Canonical membership wins; blocks absent from the table use vanilla membership.
pub fn decode_block_entity_for_block(
    tag: &Tag,
    block: &str,
    items: &crate::items::Items,
) -> Option<((i32, i32, i32), crate::containers::BlockEntity)> {
    decode_renamed_block_entity(&renamed_at_block(tag, block), block, None, items)
}

/// Like [`decode_block_entity_for_block`] for NBT loaded into a running world: `Items` rows are
/// read against the live registries, and an existing trial spawner keeps its mutable set history.
pub fn decode_block_entity_replacing(
    tag: &Tag,
    block: &str,
    previous: Option<&crate::containers::BlockEntity>,
    items: &crate::items::Items,
) -> Option<((i32, i32, i32), crate::containers::BlockEntity)> {
    let renamed = renamed_at_block(tag, block);
    let registered = with_readable_rows(&renamed, block, |row| {
        sunrise_items::item_nbt::readable_item_row(
            row,
            |component| sunrise_protocol::item::custom::id(component).is_some(),
            |item| items.get(item).is_some(),
        )
    });
    decode_renamed_block_entity(
        registered.as_ref().unwrap_or(&renamed),
        block,
        previous,
        items,
    )
}

/// The saved `tag` of an entity at `block`, with every aliased registry ID renamed.
pub(super) fn renamed_at_block<'a>(tag: &'a Tag, block: &str) -> std::borrow::Cow<'a, Tag> {
    renamed_block_entity(tag, block_entity_encode::mod_items_path(block))
}

/// [`decode_block_entity_replacing`] of a tag [`renamed_at_block`] returned.
pub(super) fn decode_renamed_block_entity(
    tag: &Tag,
    block: &str,
    previous: Option<&crate::containers::BlockEntity>,
    items: &crate::items::Items,
) -> Option<((i32, i32, i32), crate::containers::BlockEntity)> {
    let slots = block_mod_item_slots(block);
    let loot_first = mod_randomizable(block)
        .then(|| without_container_loot(tag, block_entity_encode::mod_items_path(block)))
        .flatten();
    let tag = loot_first.as_ref().unwrap_or(tag);
    let mut decoded = decode_block_entity_with_history(tag, previous, Some(block), items)?;
    let saved_id = text(tag.get("id"))?;
    let valid = match &mut decoded.1 {
        crate::containers::BlockEntity::Mod(m) => {
            if crate::block_entity_types::valid(block, m.id()) != Some(true) {
                return None;
            }
            // Any saved stacks past the declared size stay out of the menu but on disk.
            pad_declared_slots(&mut m.items, slots);
            // `loadWithComponents` loads onto the same object: its menu's `ContainerData`, which
            // nothing saves, is still what it was.
            if let Some(crate::containers::BlockEntity::Mod(old)) = previous
                && old.id() == m.id()
            {
                m.data.clone_from(&old.data);
            }
            true
        }
        _ => crate::block_entity_types::valid(block, &saved_id)
            .unwrap_or_else(|| decoded.1.fits(block)),
    };
    valid.then_some(decoded)
}

pub fn decode_block_entity(
    tag: &Tag,
    items: &crate::items::Items,
) -> Option<((i32, i32, i32), crate::containers::BlockEntity)> {
    decode_block_entity_with_history(&renamed_block_entity(tag, &[]), None, None, items)
}

pub(super) fn decode_block_entity_with_history(
    tag: &Tag,
    previous: Option<&crate::containers::BlockEntity>,
    block: Option<&str>,
    items: &crate::items::Items,
) -> Option<((i32, i32, i32), crate::containers::BlockEntity)> {
    use crate::containers::BlockEntity;
    let int = |k: &str| tag.get(k).and_then(crate::nbt_path::int_value); // getIntOr
    let id = text(tag.get("id"))?;
    let pos = (int("x")?, int("y")?, int("z")?);
    // A detached decode can still hold an opaque payload without a known block.
    // At a known block, only an admitted native type gets that representation.
    if crate::block_entity_types::declared(&id)
        || test_declared()
        || (block.is_none() && id.contains(':') && !id.starts_with("minecraft:"))
    {
        return Some((
            pos,
            BlockEntity::Mod(Box::new(decode_mod_block_entity(
                id,
                tag,
                block.map_or(COMPACT_MOD_ITEM_SLOTS, block_mod_item_slots),
                block.map_or(&[], block_entity_encode::mod_items_path),
                items,
            )?)),
        ));
    }
    if block.is_some() && !crate::block_entity_nbt::is_known_type(&id) {
        return None;
    }
    if id == "minecraft:end_gateway" {
        return Some((pos, BlockEntity::EndGateway(decode_end_gateway(tag))));
    }
    if id == "minecraft:jukebox" {
        let record = tag
            .get("RecordItem")
            .and_then(|tag| item_from_nbt(tag, items));
        let clock = number(tag.get("ticks_since_song_started"));
        // The clock as saved: `settle_loaded_song` checks it against the record's song.
        let clocked = record.is_some() && clock.is_some();
        return Some((
            pos,
            BlockEntity::Jukebox(crate::containers::Jukebox {
                items: [record],
                ticks: clock.unwrap_or(0),
                song_clock_present: clocked,
                playing: clocked,
            }),
        ));
    }
    if id == "minecraft:creaking_heart" {
        let heart = crate::containers::CreakingHeart {
            creaking: uuid_from_tag(tag.get("creaking")).map(|uuid| (None, uuid)),
            ..Default::default()
        };
        return Some((pos, BlockEntity::CreakingHeart(Box::new(heart))));
    }
    if id == "minecraft:lectern" {
        // `LecternBlockEntity.loadAdditional`: the page is `Mth.clamp(Page, 0,
        // getPageCount(book) - 1)`, so a stored page before the book's first
        // page or past its last comes back as the page the block holds. No
        // book, or a book with no pages, counts 0 pages: the maximum is then
        // -1, and `Mth.clamp` (`Math.min(Math.max(value, min), max)`) answers
        // it, -1.
        let book = tag.get("Book").and_then(|tag| item_from_nbt(tag, items));
        let count = book.as_ref().map_or(0, crate::menu::book_pages) as i32;
        let lectern = crate::containers::Lectern {
            book,
            page: int("Page").unwrap_or(0).max(0).min(count - 1),
        };
        return Some((pos, BlockEntity::Lectern(lectern)));
    }
    if id == "minecraft:banner" {
        return Some((pos, BlockEntity::Banner(decode_banner(tag))));
    }
    if id == "minecraft:beacon" {
        let beacon = crate::containers::Beacon {
            // BeaconBlockEntity.loadAdditional never reads `Levels`: updateBase sets them.
            primary: text(tag.get("primary_effect")),
            secondary: text(tag.get("secondary_effect")),
            last_check_y: i32::MIN / 2,
            ..Default::default()
        };
        return Some((pos, BlockEntity::Beacon(Box::new(beacon))));
    }
    // A skull's block entity id is not its block's name (every head block).
    if id == "minecraft:skull" {
        return Some((
            pos,
            BlockEntity::Skull(crate::containers::Skull::new(
                tag.get("profile").cloned(),
                text(tag.get("note_block_sound")),
                tag.get("custom_name")
                    .and_then(crate::block_entity_nbt::component),
            )),
        ));
    }
    // A spawner's block entity id is not its block's name.
    let block_name = block;
    let block = match id.as_str() {
        "minecraft:mob_spawner" => "minecraft:spawner",
        other => other,
    };
    let mut entity = BlockEntity::for_block(block)?;
    match &mut entity {
        // EnderChestBlockEntity loads nothing of its own: the items are the player's.
        BlockEntity::Chest(_) if block == "minecraft:ender_chest" => {}
        BlockEntity::Chest(slots) => {
            // Randomizable containers reset their inventory, then load Items only
            // when tryLoadLootTable did not read a valid loot-table key.
            let has_table = text(tag.get("LootTable"))
                .and_then(|id| sunrise_game_data::identifier::normalize_id(&id))
                .is_some();
            if !has_table {
                slots.items = decode_items(tag.get("Items"), slots.len(), items);
            }
        }
        BlockEntity::Furnace(f) => {
            let slots = decode_items(tag.get("Items"), 3, items);
            f.items = [slots[0].clone(), slots[1].clone(), slots[2].clone()];
            f.lit_remaining = int("lit_time_remaining").unwrap_or(0);
            f.lit_total = int("lit_total_time").unwrap_or(0);
            f.cooking_timer = int("cooking_time_spent").unwrap_or(0);
            f.cooking_total = int("cooking_total_time").unwrap_or(0);
            if let Some(speed) = float(tag.get("speed_multiplier")) {
                f.speed = speed as f32;
            }
            // A save without it owes nothing: the field is newer than some worlds.
            if let Some(Tag::Compound(used)) = tag.get("RecipesUsed") {
                for (id, count) in used {
                    let count = match count {
                        Tag::Int(n) => *n,
                        _ => continue,
                    };
                    // Saves from before the key was namespaced hold both forms of an id.
                    *f.recipes_used
                        .entry(crate::containers::recipe_used_key(&id.to_string_lossy()))
                        .or_insert(0) += count.max(0) as u32;
                }
            }
        }
        BlockEntity::Brewing(b) => {
            let slots = decode_items(tag.get("Items"), 5, items);
            b.items = [
                slots[0].clone(),
                slots[1].clone(),
                slots[2].clone(),
                slots[3].clone(),
                slots[4].clone(),
            ];
            b.brew_time = int("BrewTime").unwrap_or(0);
            b.total_brew_time = int("total_brew_time").unwrap_or(400);
            if b.brew_time > 0 {
                b.ingredient = b.items[3].as_ref().map(|s| s.item.clone());
            }
            b.fuel = int("Fuel").unwrap_or(0);
            b.total_fuel = int("total_fuel").unwrap_or(20);
            b.speed = float(tag.get("speed_multiplier")).map_or(1.0, |v| v as f32);
        }
        BlockEntity::Brushable(b) => {
            b.loot_table = tag.get("LootTable").cloned();
            b.table_seed_tag = tag.get("LootTableSeed").cloned();
            b.item = if b.loot_table.is_none() {
                tag.get("item").and_then(|tag| item_from_nbt(tag, items))
            } else {
                None
            };
            b.hit_direction = int("hit_direction").filter(|v| (0..=5).contains(v));
        }
        BlockEntity::Sign(sign) => {
            if let Some((color, glowing)) = block_name
                .filter(|name| !name.starts_with("minecraft:"))
                .and_then(crate::block_entity_types::sign_text)
            {
                sign.decode_with_default(
                    tag,
                    sunrise_level::signs_data::SignText {
                        color,
                        glowing,
                        ..Default::default()
                    },
                );
            } else {
                sign.decode(tag);
            }
        }
        BlockEntity::Sculk(s) => s.load(tag),
        BlockEntity::Shelf(shelf) => {
            for (slot, item) in decode_items(tag.get("Items"), 3, items)
                .into_iter()
                .enumerate()
            {
                shelf.items[slot] = item;
            }
            shelf.align_to_bottom = int("align_items_to_bottom").unwrap_or(0) != 0;
        }
        // ChiseledBookShelfBlockEntity.loadAdditional.
        BlockEntity::ChiseledBookshelf(b) => {
            for (slot, item) in decode_items(tag.get("Items"), 6, items)
                .into_iter()
                .enumerate()
            {
                b.items[slot] = item;
            }
            b.last_slot = int("last_interacted_slot").unwrap_or(-1);
        }
        // CampfireBlockEntity.loadAdditional: missing time arrays stay zeros.
        BlockEntity::Campfire(c) => {
            for (slot, item) in decode_items(tag.get("Items"), 4, items)
                .into_iter()
                .enumerate()
            {
                c.items[slot] = item;
            }
            let ints = |key: &str| match tag.get(key) {
                Some(Tag::IntArray(v)) => std::array::from_fn(|i| v.get(i).copied().unwrap_or(0)),
                _ => [0; 4],
            };
            c.progress = ints("CookingTimes");
            c.total = ints("CookingTotalTimes");
        }
        BlockEntity::Crafter(c) => {
            for (slot, item) in decode_items(tag.get("Items"), 9, items)
                .into_iter()
                .enumerate()
            {
                c.items[slot] = item;
            }
            if let Some(Tag::IntArray(slots)) = tag.get("disabled_slots") {
                for &slot in slots {
                    if (0..9).contains(&slot) && c.items[slot as usize].is_none() {
                        c.disabled[slot as usize] = true;
                    }
                }
            }
            c.triggered = int("triggered").unwrap_or(0);
            c.crafting_ticks = int("crafting_ticks_remaining").unwrap_or(0);
        }
        // PotentSulfurBlockEntity.loadAdditional.
        BlockEntity::PotentSulfur(sulfur) => {
            if let Some(countdown) = int("countdown") {
                sulfur.waiting_countdown = countdown;
            }
        }
        BlockEntity::Jukebox(_)
        | BlockEntity::Beacon(_)
        | BlockEntity::Lectern(_)
        | BlockEntity::Banner(_)
        | BlockEntity::CreakingHeart(_)
        | BlockEntity::EndGateway(_)
        | BlockEntity::Skull(_)
        | BlockEntity::DaylightDetector
        | BlockEntity::Bell
        | BlockEntity::EndPortal
        | BlockEntity::EnchantingTable
        | BlockEntity::Mod(_) => {}
        // ConduitBlockEntity.loadAdditional: EntityReference.read through
        // UUIDUtil.CODEC, an int array of four.
        BlockEntity::Conduit(target) => {
            *target = match tag.get("Target") {
                Some(Tag::IntArray(v)) if v.len() == 4 => Some([v[0], v[1], v[2], v[3]]),
                _ => None,
            };
        }
        // `BlockEntity.loadAdditional`: the components the block entity keeps.
        BlockEntity::CopperGolemStatue(components) => {
            *components = match tag.get("components") {
                Some(Tag::Compound(c)) => c.clone(),
                _ => Compound::new(),
            };
        }
        BlockEntity::Spawner(s) => **s = crate::mobs::spawner::Spawner::load(tag),
        BlockEntity::TrialSpawner(s) => {
            let previous = match previous {
                Some(BlockEntity::TrialSpawner(old)) => Some(old.as_ref()),
                _ => None,
            };
            **s = crate::mobs::trial_spawner::TrialSpawner::load(tag, previous);
        }
        BlockEntity::Vault(v) => **v = crate::vault::Vault::load(tag, items),
        BlockEntity::Beehive(h) => **h = crate::beehive::Beehive::from_nbt(tag),
        BlockEntity::CommandBlock(c) => **c = crate::command_block::CommandBlock::load(tag),
        BlockEntity::StructureBlock(b) => **b = crate::structure_block::StructureBlock::load(tag),
        BlockEntity::TestBlock(b) => **b = crate::test_block::TestBlock::load(tag),
        BlockEntity::TestInstanceBlock(b) => b.load(tag),
        // The state is not known here (Game::decode_block_entity_at applies it).
        BlockEntity::JigsawBlock(b) => {
            **b = crate::jigsaw_block::JigsawBlock::load(
                tag,
                crate::jigsaw_block::JointType::Rollable,
            )
        }
    }
    Some((pos, entity))
}

/// The stack's `jukebox_playable` component (`JukeboxPlayable`), else the item's default one.
pub fn jukebox_playable(
    record: &crate::items::ItemStack,
    items: &crate::items::Items,
) -> Option<Option<String>> {
    let data = record.data();
    if data
        .and_then(|d| d.other("!minecraft:jukebox_playable"))
        .is_some()
    {
        return None;
    }
    match data.and_then(|d| d.other("minecraft:jukebox_playable")) {
        Some(Tag::String(song)) => Some(sunrise_game_data::identifier::normalize_id(
            &song.to_string_lossy(),
        )),
        Some(_) => Some(None),
        None => Some(Some(items.get(&record.item)?.jukebox_song.clone()?)),
    }
}

/// `JukeboxSong.fromStack`: the song the disc names, by its id.
pub fn song_of_record(
    record: &crate::items::ItemStack,
    items: &crate::items::Items,
) -> Option<String> {
    jukebox_playable(record, items).flatten()
}

/// `JukeboxBlockEntity.loadAdditional` onto `previous`: a finished or songless clock sets nothing, so an unchanged record keeps the song it had.
pub fn settle_loaded_song(
    entity: &mut crate::containers::BlockEntity,
    previous: Option<&crate::containers::BlockEntity>,
    items: &crate::items::Items,
) {
    use crate::containers::BlockEntity;
    let BlockEntity::Jukebox(loaded) = entity else {
        return;
    };
    let unfinished = loaded
        .record()
        .and_then(|record| song_of_record(record, items))
        .and_then(|song| items.songs.get(&song))
        .is_some_and(|song| !song.finished(loaded.ticks));
    if loaded.song_clock_present && unfinished {
        return;
    }
    let kept = match (previous, loaded.record()) {
        (Some(BlockEntity::Jukebox(old)), Some(record)) => Some(old).filter(|old| {
            old.record()
                .is_some_and(|r| r.same_item_same_components_with_prototype(record, items))
        }),
        _ => None,
    };
    loaded.ticks = kept.map_or(0, |old| old.ticks);
    loaded.song_clock_present = kept.is_some_and(|old| old.song_clock_present);
    loaded.playing = kept.is_some_and(|old| old.playing);
}

#[cfg(test)]
mod tests {
    use super::{super::tests::DeclaredContainer, *};
    use crate::{
        containers::{BlockEntity, ModBlockEntity},
        items::ItemStack,
    };

    fn parse(s: &str) -> Tag {
        sunrise_core::nbt::parse_snbt(s).unwrap().0
    }
    fn vault(items: &str) -> Tag {
        parse(&format!(r#"{{id:"test:vault",x:1,y:2,z:3,Items:{items}}}"#))
    }
    fn decode(tag: &Tag) -> ModBlockEntity {
        decode_mod_block_entity("test:vault".into(), tag, 9, &[], &Default::default()).unwrap()
    }
    /// Loaded into the declared container of a block in a running world.
    fn load(tag: &Tag) -> ModBlockEntity {
        decode(&with_readable_rows(tag, "test:vault", saved_item_row).unwrap())
    }
    fn save(entity: &ModBlockEntity) -> Tag {
        block_entity_encode::encode(
            (1, 2, 3),
            &BlockEntity::Mod(Box::new(entity.clone())),
            "test:vault",
            &Default::default(),
        )
    }

    /// `ItemStack.CODEC`: an id without a namespace is `minecraft:`, `count` defaults to 1
    /// and `components` to the empty patch.
    #[test]
    fn short_form_stacks_load_into_a_mod_containers_slots() {
        let _declared = DeclaredContainer::new(9, &[]);
        let loaded = decode(&vault(
            r#"[{Slot:0b,id:"coal"},{Slot:1b,id:"minecraft:stone",components:{}},{Slot:2b,id:"diamond",count:3},{Slot:3b,id:"dirt",count:5b}]"#,
        ));
        let slots = [
            Some(ItemStack::new("minecraft:coal", 1)),
            Some(ItemStack::new("minecraft:stone", 1)),
            Some(ItemStack::new("minecraft:diamond", 3)),
            Some(ItemStack::new("minecraft:dirt", 5)),
        ];
        assert_eq!(loaded.items.as_slice(), slots);
        assert!(loaded.nbt.get_str("Items").is_none());

        // The save writes the full form, which loads into the same slots.
        let saved = save(&loaded);
        assert_eq!(
            saved.get("Items"),
            Some(&parse(
                r#"[{Slot:0b,id:"minecraft:coal",count:1},{Slot:1b,id:"minecraft:stone",count:1},{Slot:2b,id:"minecraft:diamond",count:3},{Slot:3b,id:"minecraft:dirt",count:5}]"#
            ))
        );
        assert_eq!(decode(&saved).items.as_slice(), slots);
    }

    #[test]
    fn short_component_names_load_and_a_mods_component_is_kept() {
        let loaded = decode(&vault(
            r#"[{Slot:0b,id:"diamond_sword",components:{damage:5}},{Slot:1b,id:"stone",components:{"test:charge":{value:5}}}]"#,
        ));
        let sword = loaded.items[0].as_ref().unwrap();
        assert_eq!((&*sword.item, sword.damage), ("minecraft:diamond_sword", 5));
        let stone = loaded.items[1].as_ref().unwrap();
        assert_eq!(
            stone.data().unwrap().other("test:charge"),
            Some(&parse("{value:5}"))
        );
        assert!(loaded.nbt.get_str("Items").is_none());
    }

    /// `ItemStackWithSlot.CODEC` per row (`resultOrPartial`): a refused `count` is 1, a refused
    /// component is left out, and a row without an item or a slot of the container is dropped.
    #[test]
    fn invalid_rows_load_as_vanilla_loads_them() {
        let _declared = DeclaredContainer::new(9, &[]);
        for (row, loaded) in [
            (r#"{Slot:0b,id:"coal",count:0}"#, Some(1)),
            (r#"{Slot:0b,id:"coal",count:100}"#, Some(1)),
            (r#"{Slot:0b,id:"coal",count:"4"}"#, Some(1)),
            (r#"{Slot:0b,id:"coal",count:3,components:5}"#, Some(3)),
            (
                r#"{Slot:0b,id:"minecraft:coal",count:3,components:{"minecraft:no_such_component":1}}"#,
                Some(3),
            ),
            (
                r#"{Slot:0b,id:"coal",count:3,components:{repair_cost:-1,"!nope":{},"Bad Key":1}}"#,
                Some(3),
            ),
            (r#"{Slot:0b,id:"air"}"#, None),
            (r#"{Slot:0b,id:"Not An Id"}"#, None),
            (r#"{Slot:0b,id:5}"#, None),
            (r#"{Slot:0b,energy:5}"#, None),
            (r#"{Slot:9b,id:"coal"}"#, None),
            (r#"{Slot:-1b,id:"coal"}"#, None),
            (r#"{raw:"no slot"}"#, None),
        ] {
            let source = vault(&format!(r#"[{{Slot:1b,id:"stone"}},{row}]"#));
            let live = load(&source);
            let stacks = [
                loaded.map(|count| ItemStack::new("minecraft:coal", count)),
                Some(ItemStack::new("minecraft:stone", 1)),
            ];
            assert_eq!(live.items.as_slice(), stacks, "{row}");
            assert!(live.nbt.get_str("Items").is_none(), "{row}");
            let saved = save(&live);
            let chunk = overlay_block_entity_source(
                &source,
                &BlockEntity::Mod(Box::new(live)),
                "test:vault",
                &saved,
                &Default::default(),
            );
            assert_eq!(load(&chunk).items.as_slice(), stacks, "{row}");
            let Some(Tag::List(rows)) = chunk.get("Items") else {
                panic!("no item list for {row}");
            };
            assert_eq!(rows.len(), stacks.iter().flatten().count(), "{row}");
        }
        // A chunk load leaves the rows that are no stack of the container on disk.
        let opaque = vault(r#"[{Slot:0b,energy:5},{Slot:9b,id:"coal"}]"#);
        assert_eq!(save(&decode(&opaque)).get("Items"), opaque.get("Items"));
    }

    /// `ContainerHelper.loadAllItems`: other keys are ignored and the last stack of a slot wins.
    #[test]
    fn rows_with_other_keys_or_a_repeated_slot_load_as_vanilla_loads_them() {
        let _declared = DeclaredContainer::new(9, &[]);
        for (rows, item, count) in [
            (r#"{Slot:0b,id:"coal",count:2,more:1b}"#, "coal", 2),
            (r#"{Slot:0b,id:"coal",Count:4b}"#, "coal", 1),
            (
                r#"{Slot:0b,id:"coal"},{Slot:0b,id:"stone",count:3}"#,
                "stone",
                3,
            ),
            (
                r#"{Slot:0b,id:"stone",count:3},{Slot:0b,id:"coal",more:1b}"#,
                "coal",
                1,
            ),
            (r#"{Slot:0b,id:"coal"},{Slot:0b,energy:5}"#, "coal", 1),
            (r#"{Slot:0b,id:"coal"},{Slot:0b,id:"air"}"#, "coal", 1),
            (r#"{Slot:0b,energy:5},{Slot:0b,id:"coal"}"#, "coal", 1),
            (r#"{id:"coal",count:2}"#, "coal", 2),
            (r#"{Slot:0,id:"coal"}"#, "coal", 1),
            (r#"{Slot:256,id:"coal"}"#, "coal", 1),
            (r#"{Slot:"x",id:"coal"}"#, "coal", 1),
            (r#"{id:"coal"},{Slot:0b,id:"stone"}"#, "stone", 1),
            (r#"{id:"coal"},{Slot:0,id:"stone"}"#, "stone", 1),
            (r#"{Slot:0b,id:"stone"},{id:"coal"}"#, "coal", 1),
            (r#"{Slot:0b,id:"stone"},{Slot:0.5d,id:"coal"}"#, "coal", 1),
        ] {
            let source = vault(&format!("[{rows}]"));
            let loaded = decode(&source);
            let stack = ItemStack::new(&format!("minecraft:{item}"), count);
            assert_eq!(loaded.items.as_slice(), [Some(stack)], "{rows}");
            assert!(loaded.nbt.get_str("Items").is_none(), "{rows}");

            let saved = save(&loaded);
            let expected = parse(&format!(
                r#"[{{Slot:0b,id:"minecraft:{item}",count:{count}}}]"#
            ));
            assert_eq!(saved.get("Items"), Some(&expected), "{rows}");
            let chunk = overlay_block_entity_source(
                &source,
                &BlockEntity::Mod(Box::new(loaded)),
                "test:vault",
                &saved,
                &Default::default(),
            );
            assert_eq!(chunk.get("Items"), Some(&expected), "{rows}");
        }
    }

    /// `PatchedDataComponentMap.fromPatch` drops a component equal to the item's own, so what a
    /// slot holds next takes nothing from it.
    #[test]
    fn a_replaced_stack_leaves_none_of_its_default_components_on_the_new_one() {
        let _declared = DeclaredContainer::new(9, &[]);
        let root = tempfile::tempdir().unwrap();
        std::fs::write(
            root.path().join("items.json"),
            r#"{"minecraft:stone":{"minecraft:max_stack_size":64},"minecraft:ender_pearl":{"minecraft:max_stack_size":16}}"#,
        )
        .unwrap();
        let items = crate::items::Items::catalog(
            root.path(),
            &sunrise_world::loot::PackOverlay::NONE,
            &sunrise_world::item_defaults::read(root.path()).unwrap(),
        )
        .unwrap();
        for rows in [
            r#"{Slot:0b,id:"minecraft:stone",count:1,components:{"minecraft:max_stack_size":64}}"#,
            r#"{Slot:0b,id:"stone",components:{max_stack_size:64}}"#,
            r#"{Slot:0b,id:"stone",components:{"!food":{}}}"#,
            r#"{Slot:0b,id:"stone",more:1b,components:{max_stack_size:64}}"#,
            r#"{Slot:0b,id:"dirt"},{Slot:0b,id:"stone",components:{max_stack_size:64}}"#,
            r#"{id:"stone",components:{max_stack_size:64}}"#,
            r#"{Slot:256,id:"stone",components:{max_stack_size:64}}"#,
            r#"{Slot:0b,id:"stone",count:100,components:{max_stack_size:64,nope:1}}"#,
            r#"{Slot:0b,id:"stone",components:{max_stack_size:64}},{Slot:0b,id:"air"}"#,
        ] {
            let source = vault(&format!("[{rows}]"));
            let mut live =
                decode_mod_block_entity("test:vault".into(), &source, 9, &[], &items).unwrap();
            assert_eq!(
                live.items.as_slice(),
                [Some(ItemStack::new("minecraft:stone", 1))],
                "{rows}"
            );
            for (id, count) in [("ender_pearl", 16), ("stone", 1), ("stone", 2)] {
                live.items[0] = Some(ItemStack::new(&format!("minecraft:{id}"), count));
                let entity = BlockEntity::Mod(Box::new(live.clone()));
                let current = block_entity_encode::encode((1, 2, 3), &entity, "test:vault", &items);
                let saved =
                    overlay_block_entity_source(&source, &entity, "test:vault", &current, &items);
                assert_eq!(
                    saved.get("Items"),
                    Some(&parse(&format!(
                        r#"[{{Slot:0b,id:"minecraft:{id}",count:{count}}}]"#
                    ))),
                    "{rows}"
                );
            }
        }
    }

    /// A chunk save merges the live rows over the NBT they were loaded from: a short component
    /// name in it must not come back beside the live value.
    #[test]
    fn a_changed_short_form_stack_saves_only_its_live_value() {
        let _declared = DeclaredContainer::new(9, &[]);
        let source = vault(
            r#"[{Slot:0b,id:"diamond_sword",components:{damage:5}},{Slot:1b,id:"coal"},{Slot:2b,id:"coal",note:"mine"},{Slot:3b,raw:"mine"}]"#,
        );
        let mut live = decode(&source);
        let chunk_save = |live: &ModBlockEntity| {
            overlay_block_entity_source(
                &source,
                &BlockEntity::Mod(Box::new(live.clone())),
                "test:vault",
                &save(live),
                &Default::default(),
            )
        };
        assert_eq!(decode(&chunk_save(&live)).items, live.items);
        live.items[0].as_mut().unwrap().damage = 6;
        live.items[1].as_mut().unwrap().count = 7;
        assert_eq!(
            chunk_save(&live).get("Items"),
            Some(&parse(
                r#"[{Slot:0b,id:"minecraft:diamond_sword",count:1,components:{"minecraft:damage":6}},{Slot:1b,id:"minecraft:coal",count:7},{Slot:2b,id:"minecraft:coal",count:1},{Slot:3b,raw:"mine"}]"#
            ))
        );
    }

    /// An aliased item ID in a container row must be renamed before `readable_item_row` checks
    /// the live catalog, so both a chunk load and a running-world command keep the stack.
    #[test]
    fn an_aliased_item_in_a_container_row_survives_load_and_replace() {
        use sunrise_core::registry_aliases::{AliasRegistry, scope};
        let _aliases = scope(&[
            (AliasRegistry::Item, "demo:old_gem", "demo:gem"),
            (
                AliasRegistry::BlockEntityType,
                "test:old_vault",
                "test:vault",
            ),
        ]);
        let root = tempfile::tempdir().unwrap();
        std::fs::write(
            root.path().join("items.json"),
            r#"{"demo:gem":{"minecraft:max_stack_size":64}}"#,
        )
        .unwrap();
        let items = crate::items::Items::catalog(
            root.path(),
            &sunrise_world::loot::PackOverlay::NONE,
            &sunrise_world::item_defaults::read(root.path()).unwrap(),
        )
        .unwrap();

        let chest = parse(
            r#"{id:"minecraft:chest",x:1,y:2,z:3,Items:[{Slot:0b,id:"demo:old_gem",count:3}]}"#,
        );
        for (_, loaded) in [
            decode_block_entity_for_block(&chest, "minecraft:chest", &items).unwrap(),
            decode_block_entity_replacing(&chest, "minecraft:chest", None, &items).unwrap(),
        ] {
            let BlockEntity::Chest(slots) = loaded else {
                panic!("expected chest, got {loaded:?}");
            };
            assert_eq!(slots[0], Some(ItemStack::new("demo:gem", 3)));
        }

        let _declared = DeclaredContainer::new(9, &[]);
        let _types =
            crate::block_entity_types::scope(crate::block_entity_types::BlockEntityTypes::new(
                [("test:vault".into(), "test:vault".into())].into(),
                vec!["test:vault".into()],
                ["test:vault".into()],
            ));
        let mod_vault = parse(
            r#"{id:"test:old_vault",x:1,y:2,z:3,Items:[{Slot:0b,id:"demo:old_gem",count:4}]}"#,
        );
        for (_, loaded) in [
            decode_block_entity_for_block(&mod_vault, "test:vault", &items).unwrap(),
            decode_block_entity_replacing(&mod_vault, "test:vault", None, &items).unwrap(),
        ] {
            let BlockEntity::Mod(vault) = loaded else {
                panic!("expected mod container, got {loaded:?}");
            };
            assert_eq!(vault.id(), "test:vault");
            assert_eq!(vault.items[0], Some(ItemStack::new("demo:gem", 4)));
        }
    }
}
