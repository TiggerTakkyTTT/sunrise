//! Vanilla ordered dispenser-behavior list codecs, shared by item components and datapacks.
use crate::worldgen::value_provider::FloatProvider;
use serde_json::Value;
use std::sync::Arc;
use sunrise_core::identifier::Identifier;

pub const REGISTRY: &str = "minecraft:dispense_behavior";

#[derive(Debug)]
pub enum Behavior {
    DropItem,
    ChargeRespawnAnchor,
    SpawnTnt,
    EquipSulfurCube,
    Equip,
    GrowPlant,
    Shear,
    ShootProjectile(Box<Projectile>),
    PlaceArmorStand,
    FillBucket,
    EquipChest,
    Ignite,
    BrushArmadillo,
    EmptyBucket,
    PlaceBoat,
    PlaceMinecart,
    FillBottle,
    SpawnGolemFromCarvedPumpkin,
    ConvertToMud,
    SpawnWitherFromWitherSkeletonSkull,
    InsertIntoContainer,
    PlaceBlock,
    SpawnMob,
    TransformBlock(Identifier),
    /// A Vanilla behavior whose independent execution contract has not been ported.
    Unported(Identifier),
}

#[derive(Debug)]
pub struct Projectile {
    pub offset: [f64; 3],
    pub scale: f64,
    pub uncertainty: f32,
    pub power: f32,
    pub sound: Option<Arc<ProjectileSound>>,
}

#[derive(Debug)]
pub struct ProjectileSound {
    pub event: Identifier,
    /// `SoundEvent.CODEC` holder form: inline event IDs stay direct even when
    /// the same name is present in the synchronized sound registry.
    pub direct: bool,
    pub fixed_range: Option<f32>,
    pub volume: FloatProvider,
    pub pitch: FloatProvider,
}

pub fn decode_list(value: &Value) -> Result<Vec<Behavior>, String> {
    let entries = value.as_array().ok_or("expected a behavior array")?;
    entries
        .iter()
        .enumerate()
        .map(|(index, entry)| decode(entry).map_err(|error| format!("behavior[{index}]: {error}")))
        .collect()
}

fn identifier(value: &str) -> Result<Identifier, String> {
    Identifier::parse(value)
        .ok()
        .filter(|id| !id.path().is_empty())
        .ok_or_else(|| format!("invalid identifier {value:?}"))
}

fn decode(entry: &Value) -> Result<Behavior, String> {
    let kind = identifier(
        entry
            .get("type")
            .and_then(Value::as_str)
            .ok_or("expected behavior type")?,
    )?;
    Ok(match kind.as_str() {
        "minecraft:drop_item" => Behavior::DropItem,
        "minecraft:charge_respawn_anchor" => Behavior::ChargeRespawnAnchor,
        "minecraft:spawn_tnt" => Behavior::SpawnTnt,
        "minecraft:equip_sulfur_cube" => Behavior::EquipSulfurCube,
        "minecraft:equip" => Behavior::Equip,
        "minecraft:grow_plant" => Behavior::GrowPlant,
        "minecraft:shear" => Behavior::Shear,
        "minecraft:shoot_projectile" => {
            Behavior::ShootProjectile(Box::new(Projectile::decode(entry)?))
        }
        "minecraft:place_armor_stand" => Behavior::PlaceArmorStand,
        "minecraft:fill_bucket" => Behavior::FillBucket,
        "minecraft:equip_chest" => Behavior::EquipChest,
        "minecraft:ignite" => Behavior::Ignite,
        "minecraft:brush_armadillo" => Behavior::BrushArmadillo,
        "minecraft:empty_bucket" => Behavior::EmptyBucket,
        "minecraft:place_boat" => Behavior::PlaceBoat,
        "minecraft:place_minecart" => Behavior::PlaceMinecart,
        "minecraft:fill_bottle" => Behavior::FillBottle,
        "minecraft:spawn_golem_from_carved_pumpkin" => Behavior::SpawnGolemFromCarvedPumpkin,
        "minecraft:convert_to_mud" => Behavior::ConvertToMud,
        "minecraft:spawn_wither_from_wither_skeleton_skull" => {
            Behavior::SpawnWitherFromWitherSkeletonSkull
        }
        "minecraft:insert_into_container" => Behavior::InsertIntoContainer,
        "minecraft:place_block" => Behavior::PlaceBlock,
        "minecraft:spawn_mob" => Behavior::SpawnMob,
        "minecraft:transform_block" => Behavior::TransformBlock(identifier(
            entry
                .get("transformer")
                .and_then(Value::as_str)
                .ok_or("transform_block: expected transformer holder")?,
        )?),
        _ => return Err(format!("unknown type {kind}")),
    })
}

impl Projectile {
    fn decode(entry: &Value) -> Result<Self, String> {
        let double = |value: &Value| value.as_f64().filter(|n| n.is_finite());
        let bounded = |field: &str| {
            double(&entry[field])
                .map(|n| n as f32)
                .filter(|n| (0.0..=128.0).contains(n))
                .ok_or_else(|| format!("{field}: expected a float in [0, 128]"))
        };
        let offset = entry["offset"]
            .as_array()
            .and_then(|v| {
                let [x, y, z] = v.as_slice() else {
                    return None;
                };
                Some([double(x)?, double(y)?, double(z)?])
            })
            .ok_or("offset: expected three numbers")?;
        let scale = double(&entry["scale"]).ok_or("scale: expected a number")?;
        let sound = entry
            .get("sound")
            .map(ProjectileSound::decode)
            .transpose()?
            .map(Arc::new);
        Ok(Self {
            offset,
            scale,
            uncertainty: bounded("uncertainty")?,
            power: bounded("power")?,
            sound,
        })
    }
}

impl ProjectileSound {
    fn decode(entry: &Value) -> Result<Self, String> {
        let sound = &entry["sound"];
        let (event, direct, fixed_range) = match sound {
            Value::String(id) => (identifier(id)?, false, None),
            Value::Object(sound) => {
                let id = sound
                    .get("sound_id")
                    .and_then(Value::as_str)
                    .ok_or("sound.sound_id: expected a sound-event registry id")?;
                // SoundEvent.DIRECT_CODEC's lenientOptionalFieldOf("range")
                // treats a malformed optional field as absent.
                let range = sound
                    .get("range")
                    .and_then(Value::as_f64)
                    .map(|n| n as f32)
                    .filter(|n| n.is_finite());
                (identifier(id)?, true, range)
            }
            _ => return Err("sound: expected a registry id or inline sound event".into()),
        };
        let provider = |field: &str| {
            let value = entry
                .get(field)
                .ok_or_else(|| format!("sound missing {field}"))?;
            FloatProvider::from_json(&value.to_string()).map_err(|e| e.to_string())
        };
        Ok(Self {
            event,
            direct,
            fixed_range,
            volume: provider("volume")?,
            pitch: provider("pitch")?,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{Behavior, decode_list};

    #[test]
    fn boat_and_minecart_are_known_ordered_behaviors() {
        let list = decode_list(&serde_json::json!([
            {"type":"minecraft:place_boat"},
            {"type":"minecraft:place_minecart"},
            {"type":"minecraft:spawn_golem_from_carved_pumpkin"}
        ]))
        .unwrap();
        assert!(matches!(list[0], Behavior::PlaceBoat));
        assert!(matches!(list[1], Behavior::PlaceMinecart));
        assert!(matches!(list[2], Behavior::SpawnGolemFromCarvedPumpkin));
        let wither = decode_list(&serde_json::json!([
            {"type":"minecraft:spawn_wither_from_wither_skeleton_skull"}
        ]))
        .unwrap();
        assert!(matches!(
            wither[0],
            Behavior::SpawnWitherFromWitherSkeletonSkull
        ));
        let remaining = decode_list(&serde_json::json!([
            {"type":"minecraft:insert_into_container"},
            {"type":"minecraft:place_block"},
            {"type":"minecraft:spawn_mob"},
            {"type":"minecraft:transform_block", "transformer":"minecraft:honeycomb"}
        ]))
        .unwrap();
        assert!(matches!(remaining[0], Behavior::InsertIntoContainer));
        assert!(matches!(remaining[1], Behavior::PlaceBlock));
        assert!(matches!(remaining[2], Behavior::SpawnMob));
        assert!(matches!(
            &remaining[3],
            Behavior::TransformBlock(kind) if kind.as_str() == "minecraft:honeycomb"
        ));
        assert!(
            decode_list(&serde_json::json!([
                {"type":"minecraft:transform_block"}
            ]))
            .is_err()
        );
    }

    #[test]
    fn projectile_sound_keeps_inline_holder_form_and_ignores_invalid_optional_range() {
        let list = decode_list(&serde_json::json!([{
            "type":"minecraft:shoot_projectile",
            "offset":[0.0, 0.0, 0.0], "scale":1.0,
            "uncertainty":0.0, "power":1.0,
            "sound":{
                "sound":{"sound_id":"test:asset", "range":"not-a-float"},
                "volume":1.0, "pitch":1.0
            }
        }]))
        .unwrap();
        let Behavior::ShootProjectile(projectile) = &list[0] else {
            panic!("projectile behavior")
        };
        let sound = projectile.sound.as_ref().unwrap();
        assert_eq!(sound.event.as_str(), "test:asset");
        assert!(sound.direct);
        assert_eq!(sound.fixed_range, None);

        let named = decode_list(&serde_json::json!([{
            "type":"minecraft:shoot_projectile",
            "offset":[0.0, 0.0, 0.0], "scale":1.0,
            "uncertainty":0.0, "power":1.0,
            "sound":{"sound":"test:asset", "volume":1.0, "pitch":1.0}
        }]))
        .unwrap();
        let Behavior::ShootProjectile(projectile) = &named[0] else {
            panic!("projectile behavior")
        };
        assert!(!projectile.sound.as_ref().unwrap().direct);
    }
}
