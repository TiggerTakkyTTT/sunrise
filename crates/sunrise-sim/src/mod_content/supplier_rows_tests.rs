use super::super::test_fixtures::{block_base, folder_mod, manifest, resource_root_fixture};
use sunrise_world::attributes::entity::Catalog;

/// The attribute catalog of a content root knows a living mod type by its template's supplier and
/// its own declared bases, and has no supplier for a type that isn't living.
#[test]
fn a_living_mod_type_has_a_supplier_in_the_attribute_catalog() {
    use serde_json::json;
    let bits = |v: f64| format!("{:016x}", v.to_bits());
    let ranged = |id: &str, max: f64| json!({"id": id, "default": bits(0.0), "min": bits(0.0), "max": bits(max), "syncable": true});
    let (base, _) = block_base("entity-suppliers", &[]);
    let write = |name: &str, value: serde_json::Value| {
        std::fs::write(base.join(name), value.to_string()).unwrap();
    };
    std::fs::create_dir_all(base.join("assets/minecraft/blockstates")).unwrap();
    write("assets/minecraft/blockstates/test.json", json!({}));
    write("sunrise-resources.json", json!({}));
    write(
        "command-registries.json",
        json!({"blocks": ["minecraft:test"], "items": ["minecraft:test"], "entity_types": ["minecraft:snowball", "minecraft:zombie"]}),
    );
    write(
        "registries.json",
        json!({
            "minecraft:item": {"entries": {"minecraft:test": {"protocol_id": 0}}},
            "minecraft:block": {"entries": {"minecraft:test": {"protocol_id": 0}}},
            "minecraft:entity_type": {"entries": {"minecraft:snowball": {"protocol_id": 0}, "minecraft:zombie": {"protocol_id": 1}}},
        }),
    );
    write(
        "entity-types.json",
        json!({
            "minecraft:snowball": {"category": "misc"},
            "minecraft:zombie": {"category": "monster", "attributes": {"minecraft:armor": 2.0, "minecraft:max_health": 20.0}},
        }),
    );
    write(
        "attributes.json",
        json!({
            "data_version": sunrise_world::DATA_VERSION,
            "attributes": [ranged("minecraft:armor", 30.0), ranged("minecraft:max_health", 1024.0)],
            "entities": {"minecraft:zombie": {"minecraft:armor": bits(2.0), "minecraft:max_health": bits(20.0)}},
        }),
    );
    let scratch = base.parent().unwrap();
    let ruby = folder_mod(
        &scratch.join("ruby"),
        &[
            ("sunrise-mod.toml", &manifest("ruby", "")),
            (
                "data/ruby/sunrise/item/gem.json",
                r#"{"template": "minecraft:test"}"#,
            ),
            (
                "data/ruby/sunrise/entity_type/plain.json",
                r#"{"template": "minecraft:zombie"}"#,
            ),
            (
                "data/ruby/sunrise/entity_type/ghoul.json",
                r#"{"template": "minecraft:zombie", "attributes": {"minecraft:max_health": 40.3}}"#,
            ),
            (
                "data/ruby/sunrise/entity_type/bolt.json",
                r#"{"template": "minecraft:snowball", "item": "ruby:gem"}"#,
            ),
        ],
    );
    let root = resource_root_fixture(
        &base,
        std::path::Path::new(""),
        &[ruby],
        &scratch.join("cache"),
    )
    .unwrap();
    let catalog =
        Catalog::from_json(&sunrise_world::json_file::read(&root.join("attributes.json")).unwrap())
            .unwrap();
    let supplier = |entity: &str| {
        let row = catalog.entity_row(entity)?;
        Some([row["minecraft:armor"], row["minecraft:max_health"]])
    };
    assert_eq!(supplier("minecraft:zombie"), Some([2.0, 20.0]));
    assert_eq!(supplier("ruby:plain"), Some([2.0, 20.0]));
    assert_eq!(supplier("ruby:ghoul"), Some([2.0, 40.3]));
    assert_eq!(supplier("ruby:bolt"), None);
    std::fs::remove_dir_all(scratch).unwrap();
}
