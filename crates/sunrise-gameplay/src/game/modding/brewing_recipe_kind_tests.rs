//! A mod's brewing recipe from a data pack in a placed brewing stand, beside the vanilla
//! recipes. The fixture needs prepared resources.
use crate::game::native_entity_refs::tests::with_game_at;
use crate::game::server_side::ServerTurn;
use std::sync::Arc;
use sunrise_core::nbt::Tag;
use sunrise_items::items::ItemStack;
use sunrise_level::{brewing::BrewingStand, containers::BlockEntity};

const POS: (i32, i32, i32) = (8, 64, 8);
type Game<'a> = crate::game::ServerGame<'a>;

/// Amethyst turns the potion its data names into honey.
struct Sweeten;
impl mod_api::BrewingRecipeKind for Sweeten {
    type Value = String;
    fn decode(&self, json: &str) -> Result<String, String> {
        let value: serde_json::Value = serde_json::from_str(json).map_err(|e| e.to_string())?;
        let potion = value["potion"].as_str().ok_or("potion must be an id")?;
        Ok(potion.to_owned())
    }
    fn write(&self, potion: &String) -> Result<String, String> {
        Ok(serde_json::json!({"potion": potion}).to_string())
    }
    fn matches(
        &self,
        _: &dyn mod_api::LoopContext,
        potion: &String,
        input: &mod_api::BrewingInput,
    ) -> bool {
        let amethyst = mod_api::__private::item_key("minecraft:amethyst_shard");
        let patch = input.input.components();
        let contents = patch.and_then(|p| p.as_nbt().get_str("minecraft:potion_contents"));
        let held = Tag::compound([("potion", Tag::String(potion.as_str().into()))]);
        Some(input.reagent.item()) == amethyst && contents == Some(&held)
    }
    fn assemble(
        &self,
        _: &dyn mod_api::LoopContext,
        _: &String,
        input: &mod_api::BrewingInput,
    ) -> Option<mod_api::ItemStack> {
        let honey = mod_api::__private::item_key("minecraft:honey_bottle")?;
        mod_api::ItemStack::new(honey, input.input.count())
    }
}

struct Mod;
#[mod_api::__subscriptions]
impl mod_api::Hooks for Mod {
    fn register(&self, r: &mut dyn mod_api::Registrar, _: &mod_api::RegistrationContext) {
        r.register_brewing_recipe_serializer("sweeten", Sweeten);
    }
    fn data_pack_files(
        &self,
        _: &mut dyn mod_api::ServerHost,
        event: &mut mod_api::DataPackFilesEvent<'_>,
    ) {
        event.files.push((
            "recipe/brewery:sweeten".into(),
            br#"{"type":"brewery:sweeten","potion":"minecraft:awkward"}"#.to_vec(),
        ));
    }
    fn recipe_property_sets(
        &self,
        _: &dyn mod_api::DataLoadContext,
        event: &mut mod_api::RecipePropertySetsEvent<'_>,
    ) {
        event.register(mod_api::RecipePropertyAddition::new(
            "brewing_reagent",
            vec!["minecraft:amethyst_shard".into()],
        ));
    }
}

fn potion(id: &str) -> Option<ItemStack> {
    Some(ItemStack::new("minecraft:potion", 1).with_potion(id))
}

/// Ticks a stand of `potions` over two of `reagent` until it brews, or 500 times. The ticks
/// after the one that started the brew, and the slots.
fn brew(
    game: &mut Game<'_>,
    lp: &mut ServerTurn,
    potions: [&str; 3],
    reagent: &str,
) -> (Option<i32>, [Option<ItemStack>; 5]) {
    let registry = &game.pack.assets.registry;
    let state = registry.default_state("minecraft:brewing_stand").unwrap();
    let (x, y, z) = POS;
    lp.common.lv.world.set(x, y, z, state).unwrap();
    let [a, b, c] = potions.map(potion);
    let mut stand = BrewingStand::new();
    stand.items = [a, b, c, Some(ItemStack::new(reagent, 2)), None];
    stand.fuel = 5;
    let entities = &mut lp.common.lv.world.block_entities;
    entities.insert(POS, BlockEntity::Brewing(Box::new(stand)));
    let mut brewed = None;
    for tick in 0..500 {
        game.tick_brewing_stand(lp, POS).unwrap();
        let entity = lp.common.lv.world.block_entities.get(&POS);
        let Some(BlockEntity::Brewing(stand)) = entity else {
            panic!("no brewing stand");
        };
        if stand.items[3].as_ref().map(|s| s.count) == Some(1) {
            brewed = Some(tick);
            break;
        }
    }
    let entity = lp.common.lv.world.block_entities.get(&POS);
    let Some(BlockEntity::Brewing(stand)) = entity else {
        panic!("no brewing stand");
    };
    (brewed, stand.items.clone())
}

#[test]
#[ignore = "daily"]
fn a_placed_stand_brews_a_mods_recipe_and_a_vanilla_one() {
    let mods: mod_api::Mods = vec![mod_api::ModEntry::new("brewery", Box::new(Mod))].into();
    let root = crate::prepared_test_root::prepared_root(&[]);
    sunrise_gameplay_common::game::api_values::install_parts(&mods).unwrap();
    mod_platform::testing::with_mods(mods, || {
        with_game_at(root, |game| {
            game.with_turn(|game, lp| {
                let world = tempfile::tempdir().unwrap();
                game.server.session.install_fixture_root(world.path());
                game.reload_datapacks(lp, false, &[]).unwrap();
                let chunk = sunrise_level::chunk::Chunk::empty(0, 0);
                lp.common.lv.world.chunks.insert((0, 0), Arc::new(chunk));

                let [awkward, water] = ["minecraft:awkward", "minecraft:water"];
                let amethyst = "minecraft:amethyst_shard";
                let (ticks, slots) = brew(game, lp, [awkward, water, awkward], amethyst);
                assert_eq!(ticks, Some(400));
                let honey = Some(ItemStack::new("minecraft:honey_bottle", 1));
                assert_eq!(slots[..3], [honey.clone(), potion(water), honey]);

                // Only the potion the recipe names brews.
                let (ticks, slots) = brew(game, lp, [water; 3], amethyst);
                assert_eq!(ticks, None);
                assert_eq!(slots[..3], [potion(water), potion(water), potion(water)]);

                let (ticks, slots) = brew(game, lp, [water; 3], "minecraft:nether_wart");
                assert_eq!(ticks, Some(400));
                let brewed = slots[..3].iter().flatten().map(ItemStack::potion);
                assert_eq!(brewed.collect::<Vec<_>>(), [Some(awkward); 3]);
            });
        });
    });
}
