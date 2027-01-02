//! A mod's smithing recipe from a data pack at a smithing table a player uses, beside the
//! vanilla recipes. The fixture needs prepared resources.
use crate::game::native_entity_refs::tests::with_game_at;
use crate::game::native_guest_turn_tests::{add_fixture_guests, open_fixture_hub};
use crate::game::server_side::ServerTurn;
use std::sync::{Arc, Mutex};
use sunrise_gameplay_common::game::native_entity_refs_common::NativeEntityRefsCommonGameExt1;
use sunrise_gameplay_common::game::stations_common::{Kind as StationKind, Station};
use sunrise_items::items::ItemStack;
use sunrise_protocol::packets::play::{ContainerClick, Serverbound};

const CONN: u32 = 12;
const POS: [i32; 3] = [1, 64, 1];
type Game<'a> = crate::game::ServerGame<'a>;
type Smithed = Arc<Mutex<Vec<([Option<u32>; 3], u32)>>>;

/// A stick, a worn sword and diamonds make the sword whole; its data is how worn at least.
struct Repair;
impl mod_api::SmithingRecipeKind for Repair {
    type Value = u32;
    fn decode(&self, json: &str) -> Result<u32, String> {
        let value: serde_json::Value = serde_json::from_str(json).map_err(|e| e.to_string())?;
        let worn = value["worn"].as_u64().ok_or("worn must be a number")?;
        u32::try_from(worn).map_err(|e| e.to_string())
    }
    fn write(&self, worn: &u32) -> Result<String, String> {
        Ok(format!("{{\"worn\":{worn}}}"))
    }
    fn matches(
        &self,
        _: &dyn mod_api::LoopContext,
        worn: &u32,
        input: &mod_api::SmithingInput,
    ) -> bool {
        let is = |slot: &Option<mod_api::ItemStack>, id| {
            slot.as_ref()
                .is_some_and(|s| Some(s.item()) == mod_api::__private::item_key(id))
        };
        is(&input.template, "minecraft:stick")
            && is(&input.addition, "minecraft:diamond")
            && is(&input.base, "minecraft:diamond_sword")
            && input.base.as_ref().is_some_and(|s| s.damage() >= *worn)
    }
    fn assemble(
        &self,
        _: &dyn mod_api::LoopContext,
        _: &u32,
        input: &mod_api::SmithingInput,
    ) -> Option<mod_api::ItemStack> {
        let mut sword = input.base.clone()?;
        sword.set_damage(0);
        Some(sword)
    }
}

struct Mod(Smithed);
#[mod_api::__subscriptions]
impl mod_api::Hooks for Mod {
    fn register(&self, r: &mut dyn mod_api::Registrar, _: &mod_api::RegistrationContext) {
        r.register_smithing_recipe_serializer("repair", Repair);
    }
    fn data_pack_files(
        &self,
        _: &mut dyn mod_api::ServerHost,
        event: &mut mod_api::DataPackFilesEvent<'_>,
    ) {
        event.files.push((
            "recipe/smithy:repair".into(),
            br#"{"type":"smithy:repair","worn":100}"#.to_vec(),
        ));
    }
    fn recipe_property_sets(
        &self,
        _: &dyn mod_api::DataLoadContext,
        event: &mut mod_api::RecipePropertySetsEvent<'_>,
    ) {
        for (set, item) in [
            ("smithing_template", "minecraft:stick"),
            ("smithing_addition", "minecraft:diamond"),
        ] {
            event.register(mod_api::RecipePropertyAddition::new(set, vec![item.into()]));
        }
    }
    fn player_item_smithed(
        &self,
        _: &mut dyn mod_api::ServerHost,
        event: &mut mod_api::PlayerItemSmithedEvent<'_>,
    ) {
        let counts = event
            .inputs
            .each_ref()
            .map(|slot| slot.as_ref().map(|s| s.count()));
        let taken = (counts, event.result.count());
        self.0.lock().unwrap().push(taken);
    }
}

fn click(game: &mut Game<'_>, lp: &mut ServerTurn, slot: i16) {
    let station = &game.guest_menus(lp, CONN).unwrap().station;
    let container = station.as_ref().unwrap().window;
    let packet = ContainerClick {
        container,
        state: 0,
        slot,
        button: 0,
        input: 0,
        changed: Vec::new(),
        carried: None,
    };
    game.lan_guest_packet(lp, CONN, Serverbound::ContainerClick(packet));
}

fn carried<'g>(game: &'g mut Game<'_>) -> &'g mut Option<ItemStack> {
    let key = game.server.lan.as_ref().unwrap().hub.guests[0].player;
    &mut game.server.players.get_mut(key).unwrap().common.carried
}

/// Puts `stacks` in the input slots by clicks, then the count each slot of the table holds and
/// its error flag (`hasRecipeError`).
fn fill(
    game: &mut Game<'_>,
    lp: &mut ServerTurn,
    stacks: [ItemStack; 3],
) -> ([Option<u32>; 4], i32) {
    for (slot, stack) in stacks.into_iter().enumerate() {
        *carried(game) = Some(stack);
        click(game, lp, slot as i16);
        *carried(game) = None;
    }
    table(game, lp)
}

fn table(game: &mut Game<'_>, lp: &mut ServerTurn) -> ([Option<u32>; 4], i32) {
    let menus = game.guest_menus(lp, CONN).unwrap();
    let menu = &menus.station.as_ref().unwrap().menu;
    let counts = [0, 1, 2, 3].map(|slot| menu.slot(slot).map(|s| s.count));
    (counts, menu.data[0])
}

/// The damage `LevelRef::recipe_for` leaves on a sword worn by `worn`, None without a match.
fn looked_up(game: &mut Game<'_>, lp: &mut ServerTurn, worn: u32) -> Option<u32> {
    let level = game.level(lp, lp.common.lv.dim().id()).unwrap();
    let kind = mod_api::Identifier::parse("minecraft:smithing").unwrap();
    let stack = |id| mod_api::ItemStack::new(mod_api::__private::item_key(id)?, 1);
    let mut base = stack("minecraft:diamond_sword").unwrap();
    base.set_damage(worn);
    let input = mod_api::RecipeInput::Smithing {
        template: stack("minecraft:stick"),
        base: Some(base),
        addition: stack("minecraft:diamond"),
    };
    let host = crate::game::server_side::ServerAtRef { g: game, lp: &*lp };
    let made = level.recipe_for(&host, &kind, &input).unwrap();
    made.map(|made| made.output.damage())
}

fn sword(damage: u32) -> ItemStack {
    ItemStack {
        damage,
        ..ItemStack::new("minecraft:diamond_sword", 1)
    }
}

#[test]
#[ignore = "daily"]
fn a_player_smiths_a_mods_recipe_and_a_vanilla_one() {
    let smithed = Smithed::default();
    let mods: mod_api::Mods = vec![mod_api::ModEntry::new(
        "smithy",
        Box::new(Mod(smithed.clone())),
    )]
    .into();
    let root = crate::prepared_test_root::prepared_root(&[]);
    sunrise_gameplay_common::game::api_values::install_parts(&mods).unwrap();
    mod_platform::testing::with_mods(mods, || {
        with_game_at(root, |game| {
            game.with_turn(|game, lp| {
                let world = tempfile::tempdir().unwrap();
                game.server.session.install_fixture_root(world.path());
                game.reload_datapacks(lp, false, &[]).unwrap();
                open_fixture_hub(game, lp);
                add_fixture_guests(game);
                let chunk = sunrise_level::chunk::Chunk::empty(0, 0);
                lp.common.lv.world.chunks.insert((0, 0), Arc::new(chunk));
                let registry = &game.pack.assets.registry;
                let block = registry.default_state("minecraft:smithing_table").unwrap();
                let [x, y, z] = POS;
                lp.common.lv.world.set(x, y, z, block).unwrap();
                let station = Station::new(StationKind::Smithing, POS);
                assert!(game.lan_open_station(lp, CONN, &station));
                let stack = ItemStack::new;

                // A slot refuses what neither a vanilla recipe nor the mod's sets name there.
                *carried(game) = Some(stack("minecraft:diamond", 1));
                click(game, lp, 0);
                assert_eq!(*carried(game), Some(stack("minecraft:diamond", 1)));
                assert_eq!(table(game, lp), ([None; 4], 0));

                // Worn too little for the recipe: three filled slots and the error arrow.
                let inputs = [
                    stack("minecraft:stick", 2),
                    sword(99),
                    stack("minecraft:diamond", 3),
                ];
                assert_eq!(
                    fill(game, lp, inputs),
                    ([Some(2), Some(1), Some(3), None], 1)
                );
                click(game, lp, 3);
                assert_eq!(*carried(game), None, "there is nothing to take");

                // The worn sword matches; the take uses one of each input.
                click(game, lp, 1);
                *carried(game) = Some(sword(100));
                click(game, lp, 1);
                assert_eq!(table(game, lp), ([Some(2), Some(1), Some(3), Some(1)], 0));
                click(game, lp, 3);
                assert_eq!(*carried(game), Some(sword(0)));
                assert_eq!(table(game, lp), ([Some(1), None, Some(2), None], 0));
                let taken = ([Some(2), Some(1), Some(3)], 1);
                assert_eq!(*smithed.lock().unwrap(), [taken]);
                assert_eq!(looked_up(game, lp, 100), Some(0));
                assert_eq!(looked_up(game, lp, 99), None);

                // A vanilla upgrade at the same table.
                *carried(game) = None;
                click(game, lp, 0);
                *carried(game) = None;
                click(game, lp, 2);
                let inputs = [
                    stack("minecraft:netherite_upgrade_smithing_template", 1),
                    sword(100),
                    stack("minecraft:netherite_ingot", 2),
                ];
                assert_eq!(
                    fill(game, lp, inputs),
                    ([Some(1), Some(1), Some(2), Some(1)], 0)
                );
                click(game, lp, 3);
                let made = carried(game).clone().unwrap();
                assert_eq!(
                    (&*made.item, made.damage),
                    ("minecraft:netherite_sword", 100)
                );
                assert_eq!(table(game, lp), ([None, None, Some(1), None], 0));
            });
        });
    });
}
