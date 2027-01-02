use super::entity_sounds::EntitySounds;
use super::{ARROW_TEMPLATE, LIVING_TEMPLATES, MINECART_TEMPLATES, MenuType};
use serde::Deserialize;
use std::collections::BTreeMap;

/// How a minecart type's `item` places the cart when it is used on a rail.
#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum MinecartPlacement {
    /// `MinecartItem.useOn`, as the vanilla minecart items: `AbstractMinecart.createMinecart`
    /// gives the cart the stack's custom name and entity data.
    #[default]
    Vanilla,
    /// The cart appears on the rail at the same height, without the stack's name or
    /// data: an item that constructs its cart and adds it to the level itself.
    Bare,
    /// The item does nothing on a rail by itself; the mod's own code places the cart.
    #[serde(rename = "none")]
    Unplaced,
}

/// an entity type the mod adds: a copy of a vanilla template's. A thrown one
/// is thrown from `item` and drawn as it; an arrow is shot as `item` and
/// drawn with its own texture; a living one is its template's mob with other
/// `attributes`; a minecart rolls, holds and moves items as its template, with
/// its own items, displayed block and menu.
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct EntityType {
    /// `<mod id>:<path>`.
    #[serde(skip)]
    pub id: String,
    /// one of [`super::ENTITY_TEMPLATES`].
    pub template: String,
    /// `EntityType.Builder.clientTrackingRange`: how far away, in chunks, clients are told of
    /// the type, 0 to 255. Zero never tells them. Omitted inherits the template.
    #[serde(default, deserialize_with = "deserialize_tracking_range")]
    pub client_tracking_range: Option<u8>,
    /// `EntityType.Builder.updateInterval`: the ticks between two updates to clients, at
    /// least 1. `i32::MAX` is `noUpdateInterval`. Omitted inherits the template.
    #[serde(default, deserialize_with = "deserialize_update_interval")]
    pub update_interval: Option<u32>,
    /// Translation key of a fixed `Entity.getDisplayName`: wherever the game shows the
    /// entity's display name, this unstyled text stands in for its custom name and its
    /// team's formatting. Omitted is vanilla's own answer.
    #[serde(default)]
    pub display_name: Option<String>,
    /// Whether a living type may spawn and remain in Peaceful. Omitted inherits the template.
    #[serde(default, deserialize_with = "deserialize_peaceful_setting")]
    pub allowed_in_peaceful: Option<bool>,
    /// Renderer shadow overrides; omitted values inherit the template.
    #[serde(default, deserialize_with = "deserialize_shadow")]
    pub shadow_radius: Option<f32>,
    #[serde(default, deserialize_with = "deserialize_shadow")]
    pub shadow_strength: Option<f32>,
    /// a thrown type's: one of the mod's own items, which throws it; an
    /// arrow's: the mod's own item that is it as ammo and that picking it up
    /// gives; a minecart's: what it drops when destroyed (`getDropItem`), which also
    /// places it as `placement` says and dispenses it if `dispensable`. A minecart item
    /// that does neither may be any item. A living type has none.
    #[serde(default)]
    pub item: Option<String>,
    /// a thrown type's: what a hit deals to an entity, as `thrown` damage.
    #[serde(default)]
    pub damage: f32,
    /// an arrow's `AbstractArrow.baseDamage`, which its speed multiplies on
    /// a hit; omitted is vanilla's 2.0.
    #[serde(default)]
    pub base_damage: Option<f64>,
    /// a living type's default attribute values that differ from its
    /// template's, by attribute id (`minecraft:max_health`): the template's
    /// own attributes only, checked against its row in `entity-types.json`
    /// when the content root builds.
    #[serde(default)]
    pub attributes: BTreeMap<String, f64>,
    /// a living type's or a minecart's passenger attachment points
    /// (`passenger_attachments`). A living type that omits them has its template's, a
    /// minecart the top of its box, as an `EntityType.Builder` that sets none.
    #[serde(default, deserialize_with = "deserialize_passenger_attachments")]
    pub passenger_attachments: Vec<[f32; 3]>,
    /// Omitted slots inherit the template selection.
    #[serde(default)]
    pub sounds: EntitySounds,
    /// a minecart's `getPickResult`, the middle-click item; omitted is the template's
    /// own item, as `MinecartHopper` answers for a subclass that overrides only
    /// `getDropItem`.
    #[serde(default)]
    pub pick_item: Option<String>,
    /// Whether a dispenser puts the minecart on a rail (`MinecartDispenseItemBehavior`).
    /// Omitted is `false`: vanilla registers that behavior item by item, not for every
    /// `MinecartItem`, so any other cart item is thrown out as an item.
    #[serde(default)]
    pub dispensable: Option<bool>,
    /// How a minecart's `item` places it; omitted is [`MinecartPlacement::Vanilla`].
    #[serde(default)]
    pub placement: Option<MinecartPlacement>,
    /// a minecart's `getDefaultDisplayBlockState`: the block whose default state it
    /// carries; omitted is the template's.
    #[serde(default)]
    pub display_block: Option<String>,
    /// Whether a minecart always shows `display_block`, as one overriding
    /// `getDisplayBlockState` does: a saved `DisplayState` is kept but not shown.
    #[serde(default)]
    pub display_block_fixed: Option<bool>,
    /// a minecart's `getDefaultDisplayOffset`, in sixteenths of a block; omitted is
    /// the template's.
    #[serde(default)]
    pub display_offset: Option<i32>,
    /// Translation key of a minecart's menu title, whatever the cart is named;
    /// omitted is `display_name`, else the title the template's menu has.
    #[serde(default)]
    pub title: Option<String>,
    /// The menu a minecart opens: the template's (also when omitted), or one of the
    /// mod's own with exactly the cart's slots and nothing a block backs.
    #[serde(default)]
    pub menu: Option<String>,
}

fn deserialize_passenger_attachments<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> Result<Vec<[f32; 3]>, D::Error> {
    use serde_json::Value;
    match Value::deserialize(d)? {
        Value::Number(n) => Ok(vec![[0.0, n.as_f64().unwrap_or(0.0) as f32, 0.0]]),
        Value::Array(a) if a.len() == 3 && a.iter().all(|v| v.is_number()) => {
            let p = [
                a[0].as_f64().unwrap_or(0.0) as f32,
                a[1].as_f64().unwrap_or(0.0) as f32,
                a[2].as_f64().unwrap_or(0.0) as f32,
            ];
            Ok(vec![p])
        }
        Value::Array(a) => a
            .into_iter()
            .map(|v| match v {
                Value::Number(n) => Ok([0.0, n.as_f64().unwrap_or(0.0) as f32, 0.0]),
                Value::Array(coords) if coords.len() == 3 => Ok([
                    coords[0]
                        .as_f64()
                        .ok_or_else(|| serde::de::Error::custom("expected float"))?
                        as f32,
                    coords[1]
                        .as_f64()
                        .ok_or_else(|| serde::de::Error::custom("expected float"))?
                        as f32,
                    coords[2]
                        .as_f64()
                        .ok_or_else(|| serde::de::Error::custom("expected float"))?
                        as f32,
                ]),
                _ => Err(serde::de::Error::custom(
                    "expected attachment point [x, y, z] or height y",
                )),
            })
            .collect(),
        _ => Err(serde::de::Error::custom(
            "expected attachment point or list",
        )),
    }
}

impl EntityType {
    /// whether the type copies a living mob ([`LIVING_TEMPLATES`]).
    pub fn is_living(&self) -> bool {
        LIVING_TEMPLATES.contains(&self.template.as_str())
    }
    /// whether the type copies the arrow ([`ARROW_TEMPLATE`]).
    pub fn is_arrow(&self) -> bool {
        self.template == ARROW_TEMPLATE
    }
    /// whether the type copies a minecart ([`MINECART_TEMPLATES`]).
    pub fn is_minecart(&self) -> bool {
        MINECART_TEMPLATES.contains(&self.template.as_str())
    }
    /// How a minecart's `item` places it.
    pub fn placement(&self) -> MinecartPlacement {
        self.placement.unwrap_or_default()
    }
    /// whether using, shooting or dispensing `item` makes this type, so no other type
    /// may have the same item. A minecart that only drops its item leaves it free.
    pub(super) fn claims_item(&self) -> bool {
        !self.is_minecart()
            || self.placement() != MinecartPlacement::Unplaced
            || self.dispensable == Some(true)
    }
}

impl EntityType {
    /// Checks the keys every template takes.
    pub(super) fn validate_shared_keys(&self, name: &str) -> Result<(), String> {
        if self.display_name.as_deref() == Some("") {
            return Err(format!("{name}: display_name is a translation key"));
        }
        if !self
            .passenger_attachments
            .iter()
            .flatten()
            .all(|f| f.is_finite())
        {
            return Err(format!("{name}: passenger attachments are finite numbers"));
        }
        Ok(())
    }

    /// Refuses a minecart's keys on any other type.
    pub(super) fn validate_minecart_keys(&self, name: &str) -> Result<(), String> {
        let declared = [
            ("pick_item", self.pick_item.is_some()),
            ("dispensable", self.dispensable.is_some()),
            ("placement", self.placement.is_some()),
            ("display_block", self.display_block.is_some()),
            ("display_block_fixed", self.display_block_fixed.is_some()),
            ("display_offset", self.display_offset.is_some()),
            ("title", self.title.is_some()),
            ("menu", self.menu.is_some()),
        ];
        match declared.iter().find(|(_, set)| *set) {
            Some((key, _)) if !self.is_minecart() => Err(format!(
                "{name}: only a minecart has {key} (its template is {})",
                self.template
            )),
            _ => Ok(()),
        }
    }

    /// Checks a minecart's own keys. `items` and `blocks` say whether an id is one of the
    /// mod's items or blocks, and `owned` whether its namespace is one of the mod's.
    pub(super) fn validate_minecart(
        &self,
        name: &str,
        owned: impl Fn(&str) -> bool,
        items: impl Fn(&str) -> bool,
        blocks: impl Fn(&str) -> bool,
    ) -> Result<(), String> {
        let Some(item) = &self.item else {
            return Err(format!(
                "{name}: a minecart names the item it drops when destroyed"
            ));
        };
        // An id in the mod's namespace must be declared; any other belongs to vanilla or
        // to a mod this package cannot see.
        let known = |key: &str, id: &str, what: &str, own: &dyn Fn(&str) -> bool| {
            let Some((namespace, path)) = id.split_once(':') else {
                return Err(format!(
                    "{name}: {key} {id:?} is not an id (namespace:path)"
                ));
            };
            if namespace.is_empty() || path.is_empty() {
                return Err(format!(
                    "{name}: {key} {id:?} is not an id (namespace:path)"
                ));
            }
            if owned(namespace) && !own(id) {
                return Err(format!(
                    "{name}: {key} {id:?} is not one of this mod's {what}"
                ));
            }
            Ok(())
        };
        if self.claims_item() {
            // its own item, so no vanilla item loses its use to it.
            if !items(item) {
                return Err(format!(
                    "{name}: item {item:?} is not one of this mod's items"
                ));
            }
        } else {
            known("item", item, "items", &items)?;
        }
        if let Some(pick) = &self.pick_item {
            known("pick_item", pick, "items", &items)?;
        }
        if let Some(block) = &self.display_block {
            known("display_block", block, "blocks", &blocks)?;
        }
        if self.title.as_deref() == Some("") {
            return Err(format!("{name}: title is a translation key"));
        }
        Ok(())
    }

    /// Checks a minecart's `menu` against the mod's own `menus`: the cart's slots are the
    /// menu's, so their counts match, and nothing in the menu may need a block entity.
    pub(super) fn validate_minecart_menu(
        &self,
        name: &str,
        menus: &[MenuType],
    ) -> Result<(), String> {
        /// `MinecartHopper.createMenu`'s `HopperMenu`, and `getContainerSize`.
        const TEMPLATE_MENU: (&str, u16) = ("minecraft:hopper", 5);
        let Some(id) = self.menu.as_deref().filter(|id| *id != TEMPLATE_MENU.0) else {
            return Ok(());
        };
        let Some(menu) = menus.iter().find(|m| m.id == id) else {
            return Err(format!(
                "{name}: menu {id:?} is neither {} nor one of this mod's menus",
                TEMPLATE_MENU.0
            ));
        };
        if menu.slots != TEMPLATE_MENU.1 {
            return Err(format!(
                "{name}: menu {id} has {} slots, the minecart {}",
                menu.slots, TEMPLATE_MENU.1
            ));
        }
        if menu.crafting.is_some()
            || menu.links.is_some()
            || menu.owned_slots.is_some()
            || menu.player_equipment
            || menu.data_slots != 0
        {
            return Err(format!(
                "{name}: menu {id} has crafting, links, owned_slots, player_equipment or \
                 data_slots, which a minecart cannot back"
            ));
        }
        Ok(())
    }

    pub(super) fn validate_thrown_overrides(&self, name: &str) -> Result<(), String> {
        if !self.attributes.is_empty() {
            return Err(format!(
                "{name}: only a living type has attributes (its template is {})",
                self.template
            ));
        }
        if self.allowed_in_peaceful.is_some() {
            return Err(format!(
                "{name}: only a living type may set allowed_in_peaceful (its template is {})",
                self.template
            ));
        }
        if self.shadow_radius.is_some() || self.shadow_strength.is_some() {
            return Err(format!(
                "{name}: only a living type has renderer shadow overrides"
            ));
        }
        if !self.passenger_attachments.is_empty() && !self.is_minecart() {
            return Err(format!(
                "{name}: only a living type has passenger attachments (its template is {})",
                self.template
            ));
        }
        if self.sounds != EntitySounds::default() {
            return Err(format!(
                "{name}: only a living type has sounds (its template is {})",
                self.template
            ));
        }
        Ok(())
    }
}

/// The builder takes any `int`; no view reaches past 255 chunks, and a negative range tracks
/// nothing, as 0 does.
fn deserialize_tracking_range<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> Result<Option<u8>, D::Error> {
    let chunks = i64::deserialize(d)?;
    u8::try_from(chunks).map(Some).map_err(|_| {
        serde::de::Error::custom(format_args!(
            "client_tracking_range is 0 to 255 chunks, not {chunks}"
        ))
    })
}

/// The builder takes any `int`, but `UpdateInterval.periodic` divides by it.
fn deserialize_update_interval<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> Result<Option<u32>, D::Error> {
    let ticks = i64::deserialize(d)?;
    u32::try_from(ticks)
        .ok()
        .filter(|t| (1..=i32::MAX as u32).contains(t))
        .map(Some)
        .ok_or_else(|| {
            serde::de::Error::custom(format_args!(
                "update_interval is 1 to {} ticks, not {ticks}",
                i32::MAX
            ))
        })
}

fn deserialize_peaceful_setting<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> Result<Option<bool>, D::Error> {
    bool::deserialize(d).map(Some)
}

fn deserialize_shadow<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<f32>, D::Error> {
    let value = f32::deserialize(d)?;
    if !value.is_finite() || value < 0.0 {
        return Err(serde::de::Error::custom(
            "shadow value must be finite and nonnegative",
        ));
    }
    Ok(Some(value))
}

#[cfg(test)]
mod tests {
    use crate::{Package, content::Content};

    #[test]
    fn only_living_types_accept_an_explicit_peaceful_setting() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("peaceful.smod");
        let name = "data/bird/sunrise/entity_type/mob.json";
        let manifest = r#"id = "bird"
name = "Bird"
version = "1.0"
api = "0.2"
side = "both"
capabilities = ["registries"]
"#;
        let read = |declaration: &str| {
            std::fs::write(
                &path,
                Package::write_files(manifest, &[(name, declaration.as_bytes())]).unwrap(),
            )
            .unwrap();
            let package = Package::read(&path).unwrap();
            Content::read(&path, &package.manifest)
        };
        let living =
            read(r#"{"template":"minecraft:wandering_trader","allowed_in_peaceful":false}"#)
                .unwrap();
        assert_eq!(living.entity_types[0].allowed_in_peaceful, Some(false));
        for value in ["false", "true", "null"] {
            let error = read(&format!(
                r#"{{"template":"minecraft:snowball","item":"bird:ball","allowed_in_peaceful":{value}}}"#
            ))
            .unwrap_err();
            assert!(error.contains(name), "{error}");
            if value != "null" {
                assert!(error.contains("allowed_in_peaceful"), "{error}");
            }
        }
        for value in ["null", "\"false\""] {
            let error = read(&format!(
                r#"{{"template":"minecraft:wandering_trader","allowed_in_peaceful":{value}}}"#
            ))
            .unwrap_err();
            assert!(error.contains(name), "{error}");
        }
    }

    /// Every template takes both tracking keys, at the limits too, and refuses what no
    /// `EntityType` can run with.
    #[test]
    fn every_template_takes_a_tracking_range_and_update_interval() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("tracking.smod");
        let name = "data/bird/sunrise/entity_type/mob.json";
        let manifest = r#"id = "bird"
name = "Bird"
version = "1.0"
api = "0.2"
side = "both"
capabilities = ["registries"]
"#;
        let read = |template: &str, keys: &str| {
            let item = if super::LIVING_TEMPLATES.contains(&template) {
                ""
            } else {
                r#","item":"bird:ball""#
            };
            let file = format!(r#"{{"template":"{template}"{item}{keys}}}"#);
            let files: [(&str, &[u8]); 2] = [
                (
                    "data/bird/sunrise/item/ball.json",
                    br#"{"template":"minecraft:stick"}"#,
                ),
                (name, file.as_bytes()),
            ];
            std::fs::write(&path, Package::write_files(manifest, &files).unwrap()).unwrap();
            let package = Package::read(&path).unwrap();
            let content = Content::read(&path, &package.manifest)?;
            let t = &content.entity_types[0];
            Ok::<_, String>((t.client_tracking_range, t.update_interval))
        };
        for template in crate::content::ENTITY_TEMPLATES {
            assert_eq!(read(template, ""), Ok((None, None)), "{template}");
            assert_eq!(
                read(
                    template,
                    r#","client_tracking_range":5,"update_interval":20"#
                ),
                Ok((Some(5), Some(20))),
                "{template}"
            );
        }
        let zombie = |keys: &str| read("minecraft:zombie", keys);
        assert_eq!(
            zombie(r#","client_tracking_range":0,"update_interval":1"#),
            Ok((Some(0), Some(1)))
        );
        assert_eq!(
            zombie(r#","client_tracking_range":255,"update_interval":2147483647"#),
            Ok((Some(255), Some(i32::MAX as u32)))
        );
        for (key, value, why) in [
            (
                "client_tracking_range",
                "-1",
                "client_tracking_range is 0 to 255 chunks, not -1",
            ),
            (
                "client_tracking_range",
                "256",
                "client_tracking_range is 0 to 255 chunks, not 256",
            ),
            ("client_tracking_range", "5.5", "invalid type"),
            ("client_tracking_range", "\"5\"", "invalid type"),
            ("client_tracking_range", "null", "invalid type"),
            (
                "update_interval",
                "0",
                "update_interval is 1 to 2147483647 ticks, not 0",
            ),
            (
                "update_interval",
                "-3",
                "update_interval is 1 to 2147483647 ticks, not -3",
            ),
            (
                "update_interval",
                "2147483648",
                "update_interval is 1 to 2147483647 ticks, not 2147483648",
            ),
            ("update_interval", "3.0", "invalid type"),
            ("update_interval", "null", "invalid type"),
        ] {
            let error = zombie(&format!(r#","{key}":{value}"#)).unwrap_err();
            assert!(
                error.contains(name) && error.contains(why),
                "{key} {value}: {error}"
            );
        }
    }

    #[test]
    fn shadow_admission_rejects_negative_and_nonfinite_values_with_filename() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("shadow.smod");
        let name = "data/bird/sunrise/entity_type/mob.json";
        let manifest = r#"id = "bird"
name = "Bird"
version = "1.0"
api = "0.2"
side = "both"
capabilities = ["registries"]
"#;
        for key in ["shadow_radius", "shadow_strength"] {
            for value in ["-1", "1e100", "1e999", "NaN"] {
                let file = format!(r#"{{"template":"minecraft:zombie","{key}":{value}}}"#);
                std::fs::write(
                    &path,
                    Package::write_files(manifest, &[(name, file.as_bytes())]).unwrap(),
                )
                .unwrap();
                let package = Package::read(&path).unwrap();
                let error = Content::read(&path, &package.manifest).unwrap_err();
                assert!(error.contains(name), "{error}");
            }
        }
    }
}
