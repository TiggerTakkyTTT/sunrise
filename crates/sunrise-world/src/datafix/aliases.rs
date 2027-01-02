//! Retired registry IDs in current-version data, renamed through the schema that reads it.
//!
//! Everything that decodes saved or typed-in data calls this first, so no alias passes that boundary and the next save
//! writes the registered IDs.
use super::dynamic::{as_str, namespaced, string};
use super::schema::{BLOCK_PARTICLES, Key, Ty, key, walk_every_id};
use serde_json::Value;
use std::borrow::Cow;
use sunrise_core::json_nbt::json_to_tag;
use sunrise_core::nbt::{Compound, Tag};
use sunrise_core::registry_aliases::{AliasRegistry, any, any_in, target};

const SCHEMA: Key = key(super::CURRENT as u32, 9);

/// Rename every aliased ID under `data`, a value of type `root` in the current format.
pub fn rename(root: Ty, data: &mut Tag) {
    let mut each = |ty, rename: &mut dyn FnMut(&mut Tag)| {
        walk_every_id(root, data, SCHEMA, ty, rename).expect("a rename cannot fail");
    };
    if any() {
        each(Ty::DataComponents, &mut qualify_components);
    }
    if any_in(AliasRegistry::BlockEntityType) {
        each(Ty::BlockEntity, &mut |entity| {
            if let Some(id) = entity.get_mut("id") {
                rename_id(AliasRegistry::BlockEntityType, id);
            }
        });
    }
    if any_in(AliasRegistry::Item) {
        each(Ty::ItemName, &mut |id| rename_id(AliasRegistry::Item, id));
        // An `ItemStackTemplate` may be a plain item ID.
        each(Ty::ItemStack, &mut |stack| {
            rename_id(AliasRegistry::Item, stack);
        });
    }
    if any_in(AliasRegistry::Block) {
        each(Ty::BlockName, &mut |id| rename_id(AliasRegistry::Block, id));
        each(Ty::BlockState, &mut |state| match state {
            Tag::Compound(_) => {
                if let Some(id) = state.get_mut("id") {
                    rename_id(AliasRegistry::Block, id);
                }
            }
            _ => rename_id(AliasRegistry::Block, state),
        });
        each(Ty::FlatBlockState, &mut |state| {
            if let Some(text) = as_str(Some(state))
                && let (id, properties) = text.split_at(text.find('[').unwrap_or(text.len()))
                && let Some(to) = target(AliasRegistry::Block, id)
            {
                *state = string(&format!("{to}{properties}"));
            }
        });
        each(Ty::DataComponents, &mut rename_debug_stick_blocks);
    }
}

/// Rename every aliased ID in the data of an entity or block entity of type `kind`, whatever `id` it has.
pub fn rename_as(root: Ty, kind: &str, data: &mut Tag) {
    let Tag::Compound(fields) = data else { return };
    if !any() {
        return;
    }
    let mut written = fields.insert("id".into(), string(kind));
    if let (Ty::BlockEntity, Some(id)) = (root, &mut written) {
        rename_id(AliasRegistry::BlockEntityType, id);
    }
    rename(root, data);
    if let Tag::Compound(fields) = data {
        match written {
            Some(id) => fields.insert("id".into(), id),
            None => fields.remove_str("id"),
        };
    }
}

/// The components of an item stack, with every aliased ID renamed.
pub fn renamed_components(components: &Compound) -> Cow<'_, Compound> {
    renamed_compound(Ty::DataComponents, components)
}

/// `compound`, a value of type `root`, with every aliased ID renamed.
pub fn renamed_compound(root: Ty, compound: &Compound) -> Cow<'_, Compound> {
    if !any() {
        return Cow::Borrowed(compound);
    }
    let mut renamed = Tag::Compound(compound.clone());
    rename(root, &mut renamed);
    match renamed {
        Tag::Compound(renamed) => Cow::Owned(renamed),
        _ => unreachable!("renaming keeps a compound"),
    }
}

/// The value of the component `id`, with every aliased ID renamed.
pub fn renamed_component<'a>(id: &str, value: &'a Tag) -> Cow<'a, Tag> {
    if !any() {
        return Cow::Borrowed(value);
    }
    let mut components = Tag::compound([(id, value.clone())]);
    rename(Ty::DataComponents, &mut components);
    let renamed = components.get(id).cloned();
    Cow::Owned(renamed.expect("renaming keeps every component"))
}

/// The JSON `value` of the component `id`, with every aliased ID renamed.
pub fn renamed_component_json(id: &str, mut value: Value) -> Value {
    if any() {
        let mut components = Value::Object([(id.to_owned(), value)].into_iter().collect());
        rename_json(Ty::DataComponents, &mut components);
        value = components[id].take();
    }
    value
}

/// The JSON text component `text`, with every aliased ID in it renamed.
pub fn renamed_text(text: Value) -> Value {
    renamed_component_json("minecraft:custom_name", text)
}

/// `data`, whose only item and block IDs are in its text components, with every aliased one renamed.
pub fn renamed_texts(data: &Tag) -> Cow<'_, Tag> {
    renamed_component("sunrise:texts", data)
}

/// Rename every aliased ID in the JSON of a data-driven registry entry: item and block holder sets, block states, item
/// stacks and component maps.
pub fn rename_definition(definition: &mut Value) {
    fn ids(registry: AliasRegistry, value: &mut Value) {
        match value {
            Value::String(id) => {
                if let Some(to) = target(registry, id) {
                    *id = to.to_owned();
                }
            }
            Value::Array(members) => members.iter_mut().for_each(|member| ids(registry, member)),
            Value::Object(set) => {
                for (field, value) in set {
                    match field.as_str() {
                        "value" | "values" | "base" | "subtract" => ids(registry, value),
                        _ => walk(field, value),
                    }
                }
            }
            _ => {}
        }
    }
    /// A block state object; a string is one only where the field can't name a state provider.
    fn states(value: &mut Value, provider: bool) {
        match value {
            Value::String(_) if !provider => ids(AliasRegistry::Block, value),
            Value::Array(states_in) => states_in
                .iter_mut()
                .for_each(|state| states(state, provider)),
            Value::Object(state) => {
                if !state.contains_key("type")
                    && let Some(id) = state.get_mut("id")
                {
                    ids(AliasRegistry::Block, id);
                }
                fields(state);
            }
            _ => {}
        }
    }
    fn walk(field: &str, value: &mut Value) {
        match field {
            "items" | "supported_items" | "primary_items" => ids(AliasRegistry::Item, value),
            "blocks" | "immune_blocks" | "infiniburn" => ids(AliasRegistry::Block, value),
            "states" | "default_state" | "low_states" | "high_states" | "data" => {
                states(value, false);
            }
            "block_state" | "block_state_provider" | "source" | "then" | "fallback" => {
                states(value, true);
            }
            "block" if value.is_string() => ids(AliasRegistry::Block, value),
            "components" if value.is_object() => rename_json(Ty::DataComponents, value),
            "hover_event" if value["action"] == "show_item" => rename_json(Ty::ItemStack, value),
            "minecraft:custom_data" | "custom_data" => {}
            _ => match value {
                Value::Object(object) => fields(object),
                Value::Array(values) => values.iter_mut().for_each(|value| walk("", value)),
                _ => {}
            },
        }
    }
    fn fields(object: &mut serde_json::Map<String, Value>) {
        let kind = object
            .get("type")
            .and_then(Value::as_str)
            .map(|kind| kind.trim_start_matches("minecraft:"));
        let simple = kind == Some("simple");
        let item = kind == Some("item");
        let block_particle = kind.is_some_and(|kind| BLOCK_PARTICLES.contains(&kind));
        for (field, value) in object {
            match field.as_str() {
                "state" => states(value, !simple),
                "block_state" if block_particle => states(value, false),
                "item" if item => rename_json(Ty::ItemStack, value),
                field => walk(field, value),
            }
        }
    }
    if any() {
        walk("", definition);
    }
}

/// [`rename`] a JSON value in place, keeping every other scalar as it is written.
fn rename_json(root: Ty, json: &mut Value) {
    fn copy(json: &mut Value, tag: &Tag) {
        match (json, tag) {
            (Value::String(text), Tag::String(renamed)) => *text = renamed.to_string_lossy(),
            (Value::Array(values), Tag::List(tags)) => {
                values
                    .iter_mut()
                    .zip(tags)
                    .for_each(|(v, tag)| copy(v, tag));
            }
            (Value::Object(object), Tag::Compound(_)) => {
                *object = std::mem::take(object)
                    .into_iter()
                    .map(|(key, mut value)| {
                        let to = |key: &str| {
                            let block = target(AliasRegistry::Block, key).map(str::to_owned);
                            let renamed = [Some(key.to_owned()), Some(namespaced(key)), block];
                            let mut renamed = renamed.into_iter().flatten();
                            renamed.find(|key| tag.get(key).is_some())
                        };
                        let key = to(&key).expect("a rename keeps every field");
                        copy(&mut value, tag.get(&key).expect("the key was just found"));
                        (key, value)
                    })
                    .collect();
            }
            _ => {}
        }
    }
    // The entry's own decoder refuses JSON that NBT can't hold.
    if let Ok(mut tag) = json_to_tag(json) {
        rename(root, &mut tag);
        copy(json, &tag);
    }
}

/// A saved block entity with every aliased ID renamed. `items_path` leads to the stack list of a mod's block entity,
/// which no schema types.
pub fn renamed_block_entity<'a>(entity: &'a Tag, items_path: &[String]) -> Cow<'a, Tag> {
    if !any() {
        return Cow::Borrowed(entity);
    }
    let mut renamed = entity.clone();
    rename(Ty::BlockEntity, &mut renamed);
    let list = items_path
        .iter()
        .try_fold(&mut renamed, |at, key| at.get_mut(key));
    if let Some(Tag::List(stacks)) = list {
        for stack in stacks {
            rename(Ty::ItemStack, stack);
        }
    }
    Cow::Owned(renamed)
}

/// Give each component its full ID, which the schema finds it by.
fn qualify_components(components: &mut Tag) {
    let Tag::Compound(components) = components else {
        return;
    };
    let bare: Vec<_> = components
        .keys()
        .map(|key| key.to_string_lossy())
        .filter(|key| !key.contains(':') && !key.starts_with('!'))
        .collect();
    for key in bare {
        let id = namespaced(&key);
        if components.get_str(&id).is_none()
            && let Some(value) = components.remove_str(&key)
        {
            components.insert(id.as_str().into(), value);
        }
    }
}

/// The per-block keys of `minecraft:debug_stick_state`.
fn rename_debug_stick_blocks(components: &mut Tag) {
    if let Some(Tag::Compound(states)) = components.get_mut("minecraft:debug_stick_state") {
        *states = std::mem::take(states)
            .into_iter()
            .map(|(block, property)| {
                let to = target(AliasRegistry::Block, &block.to_string_lossy());
                (to.map_or(block, Into::into), property)
            })
            .collect();
    }
}

fn rename_id(registry: AliasRegistry, id: &mut Tag) {
    if let Some(to) = as_str(Some(id)).and_then(|id| target(registry, &id)) {
        *id = string(to);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sunrise_core::nbt::parse_snbt;
    use sunrise_core::registry_aliases::scope;

    fn tag(snbt: &str) -> Tag {
        parse_snbt(snbt).unwrap().0
    }

    fn aliased() -> impl Drop {
        scope(&[
            (AliasRegistry::Block, "demo:old_stone", "minecraft:stone"),
            (AliasRegistry::Item, "demo:old_stick", "minecraft:stick"),
            (AliasRegistry::Item, "demo:old_box", "minecraft:shulker_box"),
            (
                AliasRegistry::BlockEntityType,
                "demo:old_chest",
                "minecraft:chest",
            ),
        ])
    }

    #[test]
    fn stacks_rename_every_nested_id_and_keep_the_rest() {
        let _aliases = aliased();
        let mut stack = tag(r##"{id:"demo:old_box",count:2,components:{
            "minecraft:container":[{slot:3,item:{id:"demo:old_stick",count:5}}],
            "minecraft:bundle_contents":[{id:"demo:old_stick"}],
            "minecraft:block_entity_data":{id:"demo:old_chest",Items:[{Slot:1b,id:"demo:old_stick",count:1}]},
            "minecraft:can_break":{blocks:["demo:old_stone","#demo:tag"]},
            "minecraft:tool":{rules:[{blocks:"demo:old_stone",speed:2.0f}]},
            "minecraft:repairable":{items:"demo:old_stick"},
            "minecraft:debug_stick_state":{"demo:old_stone":"axis"},
            "minecraft:custom_data":{id:"demo:old_stick"}}}"##);
        rename(Ty::ItemStack, &mut stack);
        assert_eq!(
            stack,
            tag(r##"{id:"minecraft:shulker_box",count:2,components:{
            "minecraft:container":[{slot:3,item:{id:"minecraft:stick",count:5}}],
            "minecraft:bundle_contents":[{id:"minecraft:stick"}],
            "minecraft:block_entity_data":{id:"minecraft:chest",Items:[{Slot:1b,id:"minecraft:stick",count:1}]},
            "minecraft:can_break":{blocks:["minecraft:stone","#demo:tag"]},
            "minecraft:tool":{rules:[{blocks:"minecraft:stone",speed:2.0f}]},
            "minecraft:repairable":{items:"minecraft:stick"},
            "minecraft:debug_stick_state":{"minecraft:stone":"axis"},
            "minecraft:custom_data":{id:"demo:old_stick"}}}"##)
        );
    }

    /// The registered IDs that [`aliased`] gives the old ones in `text`.
    fn renamed(text: &str) -> String {
        [
            ("demo:old_stone", "minecraft:stone"),
            ("demo:old_stick", "minecraft:stick"),
            ("demo:old_box", "minecraft:shulker_box"),
            ("demo:old_chest", "minecraft:chest"),
        ]
        .iter()
        .fold(text.to_owned(), |text, (old, new)| text.replace(old, new))
    }

    /// An item predicate with an old ID in every position.
    const PREDICATE: &str = r##"{items:["demo:old_stick","#demo:tag"],count:{min:1},
        components:{"minecraft:container":[{slot:0,item:{id:"demo:old_stick"}}],
            "minecraft:lock":{items:"demo:old_box"}},
        predicates:{"minecraft:container":{items:{
            contains:[{items:"demo:old_stick"}],count:[{test:{items:["demo:old_box"]},count:1}]}},
            "minecraft:bundle_contents":{items:{contains:[{items:"demo:old_stick"}]}}}}"##;

    /// Text that shows an old ID wherever text can show an item.
    const TEXT: &str = r#"{translate:"demo.text",
        with:[{text:"a",hover_event:{action:"show_item",id:"demo:old_stick"}}],
        extra:[{text:"b",hover_event:{action:"show_text",
            value:{text:"c",hover_event:{action:"show_item",id:"demo:old_box",
                components:{"minecraft:repairable":{items:"demo:old_stick"}}}}}}],
        click_event:{action:"show_dialog",dialog:{type:"minecraft:notice",
            title:{text:"d",hover_event:{action:"show_item",id:"demo:old_stick"}},
            body:[{type:"minecraft:item",item:"demo:old_stick"},{type:"item",item:{id:"demo:old_box"}}]}}}"#;

    #[test]
    fn no_position_of_an_item_or_block_id_keeps_an_alias() {
        let _aliases = aliased();
        let components = [
            r#"use_remainder:"demo:old_stick""#.to_owned(),
            r#"use_remainder:{id:"demo:old_stick",components:{"minecraft:lock":{items:"demo:old_box"}}}"#.into(),
            r#"bundle_contents:["demo:old_stick",{id:"demo:old_box"}]"#.into(),
            r#"charged_projectiles:[{id:"demo:old_stick"}]"#.into(),
            r#"container:[{slot:0,item:{id:"demo:old_stick"}},{slot:1,item:"demo:old_box"}]"#.into(),
            r#"sulfur_cube_content:{id:"demo:old_box"}"#.into(),
            r#"pot_decorations:{back:{id:"demo:old_stick"},front:"demo:old_stick"}"#.into(),
            r#"repairable:{items:["demo:old_stick","minecraft:stone"]}"#.into(),
            r#"tool:{rules:[{blocks:["demo:old_stone"]},{blocks:"demo:old_stone"}]}"#.into(),
            r#"block_entity_data:{id:"demo:old_chest",Items:[{Slot:0b,id:"demo:old_stick"}],lock:{items:"demo:old_stick"}}"#.into(),
            r#"entity_data:{id:"minecraft:area_effect_cloud",custom_particle:{type:"block",block_state:"demo:old_stone"}}"#.into(),
            r#"bees:[{entity_data:{id:"minecraft:bee",equipment:{head:{id:"demo:old_stick"}}}}]"#.into(),
            format!("lock:{PREDICATE}"),
            format!(r#"can_break:{{blocks:"demo:old_stone",predicates:{{"minecraft:container":{{items:{{contains:[{PREDICATE}]}}}}}}}}"#),
            format!(r#"can_place_on:[{{blocks:["demo:old_stone"],components:{{"minecraft:lock":{PREDICATE}}}}}]"#),
            format!("custom_name:{TEXT}"),
            format!("item_name:{TEXT}"),
            format!("lore:[{TEXT}]"),
            format!("written_book_content:{{pages:[{{raw:{TEXT},filtered:{TEXT}}},{TEXT}]}}"),
            format!("attribute_modifiers:[{{id:\"a:b\",display:{{type:\"override\",value:{TEXT}}}}}]"),
            format!("trim:{{material:{{description:{TEXT}}},pattern:\"minecraft:coast\"}}"),
            format!("instrument:{{description:{TEXT}}}"),
        ];
        let stack =
            |components: &str| format!(r#"{{id:"demo:old_box",components:{{{components}}}}}"#);
        let mut positions: Vec<(Ty, String)> = Vec::new();
        for component in &components {
            positions.push((
                Ty::ItemStack,
                stack(&format!(
                    "\"minecraft:{}\"{}",
                    component.split_once(':').unwrap().0,
                    &component[component.find(':').unwrap()..]
                )),
            ));
        }
        let entity = |id: &str, data: &str| format!(r#"{{id:"minecraft:{id}",{data}}}"#);
        for (id, data) in [
            (
                "area_effect_cloud",
                r#"custom_particle:{type:"minecraft:item",item:"demo:old_stick"}"#,
            ),
            (
                "area_effect_cloud",
                r#"custom_particle:{type:"minecraft:dust_pillar",block_state:{id:"demo:old_stone"}}"#,
            ),
            ("block_display", r#"block_state:"demo:old_stone""#),
            ("item_display", r#"item:"demo:old_stick""#),
            ("text_display", &format!("text:{TEXT}")),
            (
                "zombie",
                &format!(r#"CustomName:{TEXT},equipment:{{mainhand:{{id:"demo:old_stick"}}}}"#),
            ),
            (
                "villager",
                r#"Offers:{Recipes:[{buy:{id:"demo:old_stick"},buyB:{id:"demo:old_box"},sell:{id:"demo:old_stick"}}]}"#,
            ),
        ] {
            positions.push((Ty::EntityTree, entity(id, data)));
        }
        for (id, data) in [
            (
                "demo:old_chest",
                format!("lock:{PREDICATE},components:{{\"minecraft:lock\":{PREDICATE}}}"),
            ),
            ("demo:machine", format!("lock:{PREDICATE}")),
            (
                "minecraft:sign",
                format!("front_text:{{messages:[{TEXT}]}}"),
            ),
            (
                "minecraft:decorated_pot",
                r#"sherds:{back:"demo:old_stick"},item:{id:"demo:old_box"}"#.into(),
            ),
        ] {
            positions.push((Ty::BlockEntity, format!(r#"{{id:"{id}",{data}}}"#)));
        }
        positions.push((Ty::WorldGenSettings, r##"{dimensions:{
            "minecraft:overworld":{type:{infiniburn:["demo:old_stone"],attributes:{"minecraft:visual/ambient_particles":[
                {particle:{type:"block_marker",block_state:"demo:old_stone"},probability:0.5f}]}},
                generator:{type:"minecraft:flat",settings:{layers:[{block:"demo:old_stone",height:2}]}}},
            "demo:deep":{generator:{type:"minecraft:noise",settings:{default_block:{id:"demo:old_stone"},default_fluid:"demo:old_stone",
                surface_rule:{type:"minecraft:sequence",sequence:[{type:"minecraft:block",result_state:{id:"demo:old_stone"}}]}}}}}}"##.into()));
        let text = crate::snbt_text::to_snbt;
        let wrong: Vec<_> = positions
            .into_iter()
            .filter_map(|(ty, old)| {
                let mut data = tag(&old);
                rename(ty, &mut data);
                let expected = tag(&renamed(&old));
                (data != expected).then(|| (text(&data), text(&expected)))
            })
            .collect();
        assert!(wrong.is_empty(), "{wrong:#?}");
    }

    #[test]
    fn a_component_named_without_its_namespace_is_renamed_too() {
        let _aliases = aliased();
        let mut components = tag(r#"{lock:{items:"demo:old_stick"},"!tool":{}}"#);
        rename(Ty::DataComponents, &mut components);
        let full = r#"{"minecraft:lock":{items:"minecraft:stick"},"!tool":{}}"#;
        assert_eq!(components, tag(full));
    }

    /// Each value inside the data is renamed once: nesting must not multiply the work.
    #[test]
    fn deeply_nested_data_renames_in_time() {
        let _aliases = aliased();
        let mut nested = tag(r#"{id:"demo:old_stick"}"#);
        for _ in 0..60 {
            let hover = r#"{"minecraft:item_name":{text:"a",hover_event:{action:"show_item"}},"minecraft:lock":{}}"#;
            let mut components = tag(hover);
            let hover = components.get_mut("minecraft:item_name").unwrap();
            let Some(Tag::Compound(hover)) = hover.get_mut("hover_event") else {
                unreachable!()
            };
            hover.insert("id".into(), string("demo:old_stick"));
            hover.insert(
                "components".into(),
                Tag::compound([("minecraft:use_remainder", nested)]),
            );
            nested = tag(r#"{id:"demo:old_box"}"#);
            let Tag::Compound(stack) = &mut nested else {
                unreachable!()
            };
            stack.insert("components".into(), components);
        }
        rename(Ty::ItemStack, &mut nested);
        let text = crate::snbt_text::to_snbt(&nested);
        assert!(!text.contains("demo:old"));
    }

    #[test]
    fn block_entities_rename_their_type_before_its_fields_are_read() {
        let _aliases = aliased();
        let saved = tag(
            r#"{id:"demo:old_chest",x:1,y:2,z:3,Items:[{Slot:0b,id:"demo:old_stick",count:4}],lock:{a:1}}"#,
        );
        assert_eq!(
            *renamed_block_entity(&saved, &[]),
            tag(
                r#"{id:"minecraft:chest",x:1,y:2,z:3,Items:[{Slot:0b,id:"minecraft:stick",count:4}],lock:{a:1}}"#
            )
        );
        let nested = tag(
            r#"{id:"demo:machine",inv:{Stacks:[{Slot:0b,id:"demo:old_stick",count:4}]},Items:"text"}"#,
        );
        assert_eq!(
            *renamed_block_entity(&nested, &["inv".into(), "Stacks".into()]),
            tag(
                r#"{id:"demo:machine",inv:{Stacks:[{Slot:0b,id:"minecraft:stick",count:4}]},Items:"text"}"#
            )
        );
    }

    #[test]
    fn thrown_entities_rename_the_stack_they_show() {
        let _aliases = aliased();
        let ridden = |id: &str, item: &str| {
            tag(&format!(
                r#"{{id:"minecraft:pig",Passengers:[{{id:"{id}",Item:{{id:"{item}",count:1}}}}]}}"#
            ))
        };
        for id in crate::datafix::schema::THROWN_ITEMS
            .into_iter()
            .chain(["snowball"])
        {
            let mut tree = ridden(id, "demo:old_stick");
            rename(Ty::EntityTree, &mut tree);
            assert_eq!(tree, ridden(id, "minecraft:stick"));
        }
        let mut data = tag(r#"{Item:{id:"demo:old_stick",count:1}}"#);
        rename_as(Ty::EntityTree, "minecraft:snowball", &mut data);
        assert_eq!(data, tag(r#"{Item:{id:"minecraft:stick",count:1}}"#));
        let mut data = tag(r#"{id:"demo:old_chest",RecordItem:{id:"demo:old_stick"}}"#);
        rename_as(Ty::BlockEntity, "minecraft:jukebox", &mut data);
        let renamed = r#"{id:"minecraft:chest",RecordItem:{id:"minecraft:stick"}}"#;
        assert_eq!(data, tag(renamed));
    }

    #[test]
    fn registry_definitions_rename_holder_sets_and_block_states_only() {
        use serde_json::json;
        let _aliases = aliased();
        let definition = |stone: &str, stick: &str| {
            json!({
                "supported_items": stick,
                "primary_items": {"type": "neoforge:or", "values": [stick, "#demo:tag"]},
                "attribute_modifiers": [{"id": "demo:old_stone"}],
                "effects": {"minecraft:hit_block": [{
                    "requirements": {"predicate": {"items": [stick], "components": {
                        "minecraft:custom_data": {"items": "demo:old_stick"}}}},
                    "effect": {"block_state": {"id": stone}, "immune_blocks": stone}}]},
                "block_state_provider": {"type": "minecraft:rule_based", "rules": [
                    {"if_true": {"type": "minecraft:matching_blocks", "blocks": [stone]},
                     "then": {"type": "minecraft:copy_properties", "source": {"id": stone}}},
                    {"then": "demo:old_stone"},
                    {"then": {"type": "minecraft:rotated", "state": "demo:old_stone"}},
                    {"then": {"type": "minecraft:simple", "state": stone}},
                    {"then": {"type": "minecraft:weighted", "entries": [{"data": stone, "weight": 1}]}}]}
            })
        };
        let mut value = definition("demo:old_stone", "demo:old_stick");
        rename_definition(&mut value);
        assert_eq!(value, definition("minecraft:stone", "minecraft:stick"));
    }

    #[test]
    fn no_position_of_a_registry_definition_keeps_an_alias() {
        let _aliases = aliased();
        for old in [
            r#"{"effect":{"type":"minecraft:spawn_particles","particle":{"type":"item","item":"demo:old_stick"}}}"#,
            r#"{"particle":{"type":"minecraft:item","item":{"id":"demo:old_box","components":{
                "minecraft:lock":{"items":"demo:old_stick"},"minecraft:enchantment_glint_override":true,
                "debug_stick_state":{"demo:old_stone":"axis"}}}}}"#,
            r#"{"particle":{"type":"block","block_state":"demo:old_stone"}}"#,
            r#"{"small_particle":{"type":"minecraft:falling_dust","block_state":{"id":"demo:old_stone","properties":{"a":"b"}}}}"#,
            r#"{"block_particles":[{"data":{"particle":{"type":"block_crumble","block_state":"demo:old_stone"}},"weight":1}]}"#,
            r#"{"requirements":{"condition":"minecraft:block_state_property","block":"demo:old_stone"}}"#,
            r#"{"predicate":{"items":"demo:old_stick","components":{"minecraft:container":[{"slot":0,"item":{"id":"demo:old_stick","count":1}}]},
                "predicates":{"minecraft:container":{"items":{"contains":[{"items":["demo:old_stick"]}]}}}}}"#,
            r#"{"description":{"text":"a","hover_event":{"action":"show_item","id":"demo:old_stick"}}}"#,
            r#"{"infiniburn":["demo:old_stone"]}"#,
        ] {
            let mut definition = serde_json::from_str(old).unwrap();
            rename_definition(&mut definition);
            let expected: Value = serde_json::from_str(&renamed(old)).unwrap();
            // `rename_json` gives a bare component its full ID.
            let expected = expected
                .to_string()
                .replace("\"debug_stick", "\"minecraft:debug_stick");
            assert_eq!(definition.to_string(), expected);
        }
        // A block state provider by this name is not a block.
        let provider = r#"{"type":"minecraft:replace_block","block_state":"demo:old_stone"}"#;
        let mut definition: Value = serde_json::from_str(provider).unwrap();
        rename_definition(&mut definition);
        assert_eq!(definition["block_state"], "demo:old_stone");
    }

    #[test]
    fn block_states_rename_the_block_and_keep_its_properties() {
        let _aliases = aliased();
        let mut piston = tag(
            r#"{id:"minecraft:piston",blockState:{id:"demo:old_stone",properties:{axis:"x"}}}"#,
        );
        rename(Ty::BlockEntity, &mut piston);
        assert_eq!(
            piston,
            tag(
                r#"{id:"minecraft:piston",blockState:{id:"minecraft:stone",properties:{axis:"x"}}}"#
            )
        );
        let mut jigsaw = tag(r#"{id:"minecraft:jigsaw",final_state:"demo:old_stone[axis=x]"}"#);
        rename(Ty::BlockEntity, &mut jigsaw);
        assert_eq!(
            jigsaw,
            tag(r#"{id:"minecraft:jigsaw",final_state:"minecraft:stone[axis=x]"}"#)
        );
    }
}
