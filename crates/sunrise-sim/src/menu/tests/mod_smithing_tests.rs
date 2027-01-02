//! A mod's smithing recipe kind in the smithing table's menu (`SmithingMenu`).

use super::*;
use crate::crafting::ResolvedSources;
use crate::stations::StationRecipes;
use serde_json::{Value, json};

/// Matches a base worn by exactly `damage` with a template and an addition, or with `bare` a
/// lone template. The result is a pair worn by the base's damage plus the addition's count,
/// or nothing with `empty`.
struct Temper {
    input: mod_api::ItemKey,
    template: mod_api::ItemKey,
    output: mod_api::ItemKey,
}
impl mod_api::SmithingRecipeKind for Temper {
    type Value = Value;
    fn decode(&self, json: &str) -> std::result::Result<Value, String> {
        serde_json::from_str(json).map_err(|e| e.to_string())
    }
    fn write(&self, value: &Value) -> std::result::Result<String, String> {
        Ok(value.to_string())
    }
    fn matches(
        &self,
        context: &dyn mod_api::LoopContext,
        value: &Value,
        input: &mod_api::SmithingInput,
    ) -> bool {
        assert_eq!(context.side(), mod_api::LoopSide::Server);
        let holds = |slot: &Option<mod_api::ItemStack>, item| {
            slot.as_ref().is_some_and(|stack| stack.item() == item)
        };
        if !holds(&input.template, self.template) {
            return false;
        }
        if value["bare"] == true {
            return input.base.is_none() && input.addition.is_none();
        }
        holds(&input.base, self.input)
            && holds(&input.addition, self.input)
            && input.base.as_ref().map(|s| u64::from(s.damage())) == value["damage"].as_u64()
    }
    fn assemble(
        &self,
        _: &dyn mod_api::LoopContext,
        value: &Value,
        input: &mod_api::SmithingInput,
    ) -> Option<mod_api::ItemStack> {
        if value["empty"] == true {
            return None;
        }
        let mut made = mod_api::ItemStack::new(self.output, 2)?;
        if let (Some(base), Some(addition)) = (&input.base, &input.addition) {
            made.set_damage(base.damage() + addition.count());
        }
        Some(made)
    }
}
struct Mod;
#[mod_api::__subscriptions]
impl mod_api::Hooks for Mod {
    fn register(&self, r: &mut dyn mod_api::Registrar, _: &mod_api::RegistrationContext) {
        let kind = Temper {
            input: r.item_key("test:input"),
            template: r.item_key("test:template"),
            output: r.item_key("test:output"),
        };
        r.register_smithing_recipe_serializer("temper", kind);
    }
}

/// An open smithing table whose recipes are `files`, in that order.
fn with_table(files: &[(&str, Value)], test: impl FnOnce(&Env, &mut Menu)) {
    let entry = || mod_api::ModEntry::new("test", Box::new(Mod));
    mod_platform::testing::with_mods(vec![entry()].into(), || {
        mod_platform::__private::part_tests::install_parts_fixture(&[entry()]).unwrap();
        mod_api::__private::resolve_items(["test:input", "test:template", "test:output"]).unwrap();
        bare_env(|env| {
            let sources = ResolvedSources::resolve_collecting(
                files
                    .iter()
                    .map(|(name, file)| ((*name).to_owned(), file.clone()))
                    .collect(),
                env.items,
                &crate::test_resources::server_load(),
            )
            .unwrap()
            .checked()
            .unwrap();
            let env = Env {
                station_recipes: &StationRecipes::from_sources(env.items, &sources),
                ..*env
            };
            test(&env, &mut Menu::new(Kind::Smithing));
        });
    });
}

fn temper(damage: u32) -> Value {
    json!({"type":"test:temper", "damage":damage})
}

fn vanilla(base: &str) -> Value {
    json!({"type":"minecraft:smithing_transform", "template":"test:template", "base":base,
        "addition":"test:input", "result":"test:vanilla"})
}

fn item(id: &str, count: u32, damage: u32) -> Option<ItemStack> {
    Some(ItemStack {
        damage,
        ..ItemStack::new(id, count)
    })
}

fn fill(env: &Env, menu: &mut Menu, slots: [Option<ItemStack>; 3]) {
    for (slot, stack) in slots.into_iter().enumerate() {
        menu.set_slot(env, slot, stack);
    }
}

/// `SmithingMenu.onTake` over a mod's recipe: the kind sees whole stacks, and the take counts
/// the item, records the inputs and the recipe, then uses one of each input.
#[test]
fn a_take_uses_one_of_each_input_and_awards_the_mods_recipe() {
    with_table(&[("test:edge", temper(7))], |env, menu| {
        menu.item_smithed_hook = true;
        let inputs = [
            item("test:template", 2, 0),
            item("test:input", 1, 7),
            item("test:input", 3, 0),
        ];
        fill(env, menu, inputs.clone());
        let made = item("test:output", 2, 10);
        assert_eq!(menu.slot(3), made.as_ref());
        menu.click(env, 3, 0, Input::Pickup).unwrap();
        assert_eq!(menu.carried, made);
        assert_eq!(menu.item_smithed, [(inputs.clone(), made.unwrap())]);
        assert_eq!(menu.crafted_counts, [("test:output".into(), 2)]);
        assert_eq!(menu.crafted, [("test:edge".into(), inputs.to_vec())]);
        assert!(menu.combined, "the smithing sound plays");
        assert_eq!(menu.slot(0).map(|s| s.count), Some(1));
        assert_eq!(menu.slot(1), None);
        assert_eq!(menu.slot(2).map(|s| s.count), Some(2));
        assert_eq!(menu.slot(3), None, "nothing is left to smith");
    });
}

/// `SmithingMenu.slotsChanged`: the error arrow shows for three filled slots without a result,
/// whether no recipe matched or the matched one makes nothing.
#[test]
fn three_filled_slots_without_a_result_show_the_error_arrow() {
    let empty = json!({"type":"test:temper", "damage":9, "empty":true});
    let files = [("a", temper(7)), ("b", empty), ("c", temper(9))];
    with_table(&files, |env, menu| {
        for (damage, result, error) in [(7, true, 0), (8, false, 1), (9, false, 1), (7, true, 0)] {
            fill(
                env,
                menu,
                [
                    item("test:template", 1, 0),
                    item("test:input", 1, damage),
                    item("test:input", 1, 0),
                ],
            );
            assert_eq!(menu.slot(3).is_some(), result, "damage {damage}");
            assert_eq!(menu.data[0], error, "damage {damage}");
        }
        menu.set_slot(env, 2, None);
        assert_eq!((menu.slot(3), menu.data[0]), (None, 0), "a slot is empty");
    });
}

/// `RecipeInput.isEmpty` alone rules a mod's recipe out: it may match without a base.
#[test]
fn a_mods_recipe_may_leave_the_base_empty() {
    let bare = json!({"type":"test:temper", "bare":true});
    with_table(&[("test:bare", bare)], |env, menu| {
        assert_eq!(menu.slot(3), None);
        menu.set_slot(env, 0, item("test:template", 1, 0));
        assert_eq!(menu.slot(3), item("test:output", 2, 0).as_ref());
        menu.click(env, 3, 0, Input::Pickup).unwrap();
        assert_eq!(menu.crafted[0].0, "test:bare");
        assert_eq!((menu.slot(0), menu.slot(3)), (None, None));
    });
}

/// `RecipeMap.getRecipesFor`: the first match in the order of all recipe files, a vanilla
/// kind's or a mod's.
#[test]
fn vanilla_and_mod_recipes_match_in_one_order() {
    let ours = || ("test:ours", temper(0));
    let theirs = || ("test:theirs", vanilla("test:input"));
    let slots = || {
        [
            item("test:template", 1, 0),
            item("test:input", 1, 0),
            item("test:input", 1, 0),
        ]
    };
    for (files, result) in [
        ([ours(), theirs()], "test:output"),
        ([theirs(), ours()], "test:vanilla"),
    ] {
        with_table(&files, |env, menu| {
            fill(env, menu, slots());
            assert_eq!(menu.slot(3).map(|s| &*s.item), Some(result));
        });
    }
    // A mod's recipe that does not match leaves a vanilla one as it was.
    let files = [("test:other", temper(5)), theirs()];
    with_table(&files, |env, menu| {
        fill(env, menu, slots());
        assert_eq!(menu.slot(3).map(|s| &*s.item), Some("test:vanilla"));
        menu.click(env, 3, 0, Input::Pickup).unwrap();
        assert_eq!(menu.crafted[0].0, "test:theirs");
        assert_eq!([0, 1, 2].map(|slot| menu.slot(slot)), [None; 3]);
        assert_eq!(menu.data[0], 0);
    });
}
