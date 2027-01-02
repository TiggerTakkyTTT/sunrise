//! A mod's brewing recipe kind in the brewing stand (`BrewingStandBlockEntity.serverTick`).
use crate::crafting::{Recipes, ResolvedSources};
use crate::items::{ItemStack, Items};
use crate::stations::StationData;
use serde_json::{Value, json};
use sunrise_level::brewing::{BrewTick, BrewingStand};
use sunrise_level::providers::Providers;
use sunrise_world::loot::PackOverlay;

/// Brews a flask worn by exactly `worn` with a herb into as many elixirs as there are herbs,
/// or into nothing with `empty`, or into more than a stack holds with `huge`. `broken` panics
/// when asked to match, `spilled` when asked to assemble.
struct Steep {
    flask: mod_api::ItemKey,
    herb: mod_api::ItemKey,
    elixir: mod_api::ItemKey,
}
impl mod_api::BrewingRecipeKind for Steep {
    type Value = Value;
    fn decode(&self, json: &str) -> Result<Value, String> {
        serde_json::from_str(json).map_err(|e| e.to_string())
    }
    fn write(&self, value: &Value) -> Result<String, String> {
        Ok(value.to_string())
    }
    fn matches(
        &self,
        context: &dyn mod_api::LoopContext,
        value: &Value,
        input: &mod_api::BrewingInput,
    ) -> bool {
        assert_eq!(context.side(), mod_api::LoopSide::Server);
        assert_ne!(value["broken"], true);
        input.input.item() == self.flask
            && input.reagent.item() == self.herb
            && value["worn"] == input.input.damage()
    }
    fn assemble(
        &self,
        _: &dyn mod_api::LoopContext,
        value: &Value,
        input: &mod_api::BrewingInput,
    ) -> Option<mod_api::ItemStack> {
        assert_ne!(value["spilled"], true);
        if value["empty"] == true {
            return None;
        }
        let huge = value["huge"] == true;
        mod_api::ItemStack::new(self.elixir, if huge { 100 } else { input.reagent.count() })
    }
}
struct Mod;
#[mod_api::__subscriptions]
impl mod_api::Hooks for Mod {
    fn register(&self, r: &mut dyn mod_api::Registrar, _: &mod_api::RegistrationContext) {
        let kind = Steep {
            flask: r.item_key("test:flask"),
            herb: r.item_key("test:herb"),
            elixir: r.item_key("test:elixir"),
        };
        r.register_brewing_recipe_serializer("steep", kind);
    }
}

/// The tables of one load whose recipes are `files`; `reagents` joins the reagent set.
fn with_tables(files: &[(&str, Value)], reagents: &[&str], test: impl FnOnce(&StationData)) {
    let entry = || mod_api::ModEntry::new("test", Box::new(Mod));
    mod_platform::testing::with_mods(vec![entry()].into(), || {
        mod_platform::__private::part_tests::install_parts_fixture(&[entry()]).unwrap();
        mod_api::__private::resolve_items(["test:flask", "test:herb", "test:elixir"]).unwrap();
        let root = tempfile::tempdir().unwrap();
        let items = Items::for_tests(Default::default());
        let sources = files
            .iter()
            .map(|(name, file)| ((*name).to_owned(), file.clone()))
            .collect();
        let load = crate::test_resources::server_load();
        let sources = ResolvedSources::resolve(sources, &items, &load).unwrap();
        let none = &PackOverlay::NONE;
        let recipes = Recipes::from_resolved(root.path(), &items, none, &sources).unwrap();
        let trades = crate::merchant::Trades::load(root.path(), none).unwrap();
        let tables = (&sources, &recipes);
        let mut stations =
            StationData::from_sources(&items, Default::default(), trades, tables).unwrap();
        let added = reagents.iter().map(|id| (*id).to_owned());
        stations.brewing.reagents.extend(added);
        test(&stations);
    });
}

fn steep(worn: u32) -> (&'static str, Value) {
    ("test:steep", json!({"type":"test:steep", "worn":worn}))
}

fn flask(damage: u32) -> Option<ItemStack> {
    Some(ItemStack {
        damage,
        ..ItemStack::new("test:flask", 1)
    })
}

fn stand(bottles: [Option<ItemStack>; 3], herbs: u32) -> BrewingStand {
    let mut stand = BrewingStand::new();
    let [a, b, c] = bottles;
    stand.items = [a, b, c, Some(ItemStack::new("test:herb", herbs)), None];
    stand.fuel = 3;
    stand
}

fn tick(stand: &mut BrewingStand, stations: &StationData) -> BrewTick {
    let context = crate::test_resources::server_loop_context();
    let items = Items::for_tests(Default::default());
    let brewing = &stations.brewing;
    stand.tick(context, brewing, &items, &Providers::empty(), &|_| None)
}

/// The brew costs one fuel use and 400 ticks, then replaces the matching bottles alone and
/// uses one reagent.
#[test]
fn a_mods_recipe_brews_after_400_ticks() {
    with_tables(&[steep(4)], &["test:herb"], |stations| {
        let mut stand = stand([flask(4), flask(5), None], 2);
        tick(&mut stand, stations);
        assert_eq!((stand.brew_time, stand.total_brew_time), (400, 400));
        assert_eq!(stand.fuel, 2);
        for left in (1..400).rev() {
            assert!(!tick(&mut stand, stations).brewed);
            assert_eq!(stand.brew_time, left);
        }
        assert_eq!(stand.items[0], flask(4), "nothing is brewed yet");
        assert!(tick(&mut stand, stations).brewed);
        assert_eq!(stand.items[0], Some(ItemStack::new("test:elixir", 2)));
        assert_eq!(stand.items[1], flask(5), "it matches no recipe");
        assert_eq!(stand.items[2], None);
        assert_eq!(stand.items[3], Some(ItemStack::new("test:herb", 1)));
        tick(&mut stand, stations);
        assert_eq!((stand.brew_time, stand.fuel), (0, 2), "no bottle is left");
    });
}

/// `isBrewable`: a bottle no recipe matches and a reagent outside its set start nothing, and
/// a brew stops when its last matching bottle goes.
#[test]
fn stacks_no_recipe_matches_do_not_brew() {
    for (reagents, bottle) in [(&["test:herb"][..], flask(5)), (&[][..], flask(4))] {
        with_tables(&[steep(4)], reagents, |stations| {
            let mut stand = stand([bottle.clone(), None, None], 1);
            tick(&mut stand, stations);
            assert_eq!((stand.brew_time, stand.fuel), (0, 3), "{bottle:?}");
        });
    }
    with_tables(&[steep(4)], &["test:herb"], |stations| {
        let mut stand = stand([flask(4), None, None], 1);
        tick(&mut stand, stations);
        assert_eq!(stand.brew_time, 400);
        stand.items[0] = flask(5);
        assert!(!tick(&mut stand, stations).brewed);
        assert_eq!((stand.brew_time, stand.fuel), (0, 2));
        assert_eq!(stand.items[0], flask(5));
    });
}

/// `RecipeMap.getRecipesFor`: the first match in the order of all recipe files, a vanilla
/// one's or a mod's.
#[test]
fn vanilla_and_mod_recipes_brew_in_one_order() {
    let vanilla = json!({"type":"minecraft:brewing", "input":{"item":"test:flask"},
        "reagent":{"item":"test:herb"}, "output":{"id":"test:vanilla"}});
    let ours = steep(4).1;
    let made = |id| Some(ItemStack::new(id, 1));
    for (first, second, brewed) in [
        (&ours, &vanilla, "test:elixir"),
        (&vanilla, &ours, "test:vanilla"),
    ] {
        let files = [("test:a", first.clone()), ("test:b", second.clone())];
        with_tables(&files, &[], |stations| {
            let mut stand = stand([flask(4), flask(5), None], 1);
            stand.brew_time = 1;
            stand.ingredient = Some("test:herb".into());
            assert!(tick(&mut stand, stations).brewed);
            let bottles = [made(brewed), made("test:vanilla"), None];
            assert_eq!(stand.items[..3], bottles, "only one flask is the mod's");
        });
    }
    with_tables(&[("test:a", vanilla)], &[], |stations| {
        assert!(stations.brewing.mods.is_none(), "no mod is asked");
    });
}

/// `None` empties the bottle slot, as `assemble` giving `ItemStack.EMPTY` does; a stack no
/// item allows, or a panic, leaves the bottle.
#[test]
fn a_brew_may_empty_its_slot_but_not_overfill_it() {
    for (field, left) in [("empty", None), ("huge", flask(4)), ("spilled", flask(4))] {
        let mut recipe = steep(4);
        recipe.1[field] = true.into();
        with_tables(&[recipe], &["test:herb"], |stations| {
            let mut stand = stand([flask(4), None, None], 1);
            stand.brew_time = 1;
            stand.ingredient = Some("test:herb".into());
            assert!(tick(&mut stand, stations).brewed);
            assert_eq!(stand.items[0], left, "{field}");
            assert_eq!(stand.items[3], None, "the herb is used");
        });
    }
}

/// A kind that panics over a bottle leaves it to the recipes after it.
#[test]
fn a_panicking_recipe_does_not_stop_the_next_one() {
    let mut broken = steep(4);
    broken.0 = "test:broken";
    broken.1["broken"] = true.into();
    with_tables(&[broken, steep(4)], &["test:herb"], |stations| {
        let mut stand = stand([flask(4), None, None], 1);
        tick(&mut stand, stations);
        assert_eq!(stand.brew_time, 400);
        stand.brew_time = 1;
        assert!(tick(&mut stand, stations).brewed);
        assert_eq!(stand.items[0], Some(ItemStack::new("test:elixir", 1)));
    });
}

/// `BrewingRecipe.isSpecial`: `/recipe` does not know a mod's either.
#[test]
fn a_mods_brewing_recipe_is_special() {
    with_tables(&[steep(4)], &[], |stations| {
        assert!(stations.recipe_index.contains("test:steep"));
        assert!(stations.recipe_index.special("test:steep"));
    });
}
