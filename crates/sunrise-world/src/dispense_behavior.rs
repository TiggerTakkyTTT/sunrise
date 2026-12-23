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
        "minecraft:brush_armadillo"
        | "minecraft:convert_to_mud"
        | "minecraft:empty_bucket"
        | "minecraft:equip_chest"
        | "minecraft:fill_bottle"
        | "minecraft:fill_bucket"
        | "minecraft:ignite"
        | "minecraft:insert_into_container"
        | "minecraft:place_armor_stand"
        | "minecraft:place_boat"
        | "minecraft:place_minecart"
        | "minecraft:place_block"
        | "minecraft:spawn_golem_from_carved_pumpkin"
        | "minecraft:spawn_mob"
        | "minecraft:spawn_wither_from_wither_skeleton_skull"
        | "minecraft:transform_block" => Behavior::Unported(kind),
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
        let event = identifier(
            sound
                .as_str()
                .ok_or("sound requires a sound-event registry id")?,
        )?;
        let provider = |field: &str| {
            let value = entry
                .get(field)
                .ok_or_else(|| format!("sound missing {field}"))?;
            FloatProvider::from_json(&value.to_string()).map_err(|e| e.to_string())
        };
        Ok(Self {
            event,
            volume: provider("volume")?,
            pitch: provider("pitch")?,
        })
    }
}
