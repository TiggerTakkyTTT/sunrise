use super::*;
use crate::__private::game::edit_item_components;
use crate::testing::FakeHost;
use crate::wire::{Reader, Writer};
use crate::{Components, ItemKey, ItemResource, ItemStack, ItemStackView};
use std::hash::{BuildHasher, RandomState};
use sunrise_core::nbt::Compound;

struct Int(&'static str);
impl Component for Int {
    type Value = i32;
    fn id(&self) -> &str {
        self.0
    }
    fn decode(&self, value: &Tag) -> Option<i32> {
        match value {
            Tag::Int(value) => Some(*value),
            _ => None,
        }
    }
    fn encode(&self, value: i32) -> Tag {
        Tag::Int(value)
    }
}

const CHARGE: Int = Int("test:charge");
const PLAIN: Int = Int("test:plain");

fn charged(value: i32) -> ItemStack {
    let mut stack = ItemStack::of(ItemKey(3));
    stack.set(&CHARGE, value).unwrap();
    stack
}

fn set_in_place(stack: &ItemStack, value: i32) {
    let shared = stack.shared(&CHARGE).expect("a shared value");
    shared
        .mutate(&mut FakeHost::new(), &CHARGE, |charge| *charge = value)
        .unwrap();
}

#[test]
fn a_value_keeps_what_it_was_made_with() {
    with_shared_components(&["test:charge"], || {
        let stack = charged(1);
        let first = |stack: &ItemStack| first_shared_value(&stack.shared(&CHARGE).unwrap());
        assert_eq!(first(&stack), Tag::Int(1));
        for value in [2, 3] {
            set_in_place(&stack, value);
            assert_eq!(first(&stack.clone()), Tag::Int(1));
        }
        let mut anew = stack.clone();
        anew.set(&CHARGE, 3).unwrap();
        assert_eq!(first(&anew), Tag::Int(3), "set anew");
        let mut detached = crate::__private::shared_components(&stack).clone();
        detached.detach();
        let detached = detached.get("test:charge").unwrap();
        assert_eq!(first_shared_value(detached), Tag::Int(3), "a new identity");
    });
}

#[test]
fn copies_share_a_value_changed_in_place() {
    with_shared_components(&["test:charge"], || {
        let stack = charged(1);
        let copy = stack.clone();
        let equal = charged(1);
        set_in_place(&copy, 2);
        assert_eq!(stack.get(&CHARGE), Some(2));
        assert_eq!(copy, stack);
        assert_eq!(equal.get(&CHARGE), Some(1), "an equal value is its own");
        assert_ne!(equal, stack);

        let mut anew = stack.clone();
        anew.set(&CHARGE, 2).unwrap();
        assert_eq!(anew, stack);
        assert!(
            !anew
                .shared(&CHARGE)
                .unwrap()
                .is_same(&stack.shared(&CHARGE).unwrap())
        );
        set_in_place(&stack, 3);
        assert_eq!(anew.get(&CHARGE), Some(2));
    });
}

#[test]
fn a_handle_set_on_another_stack_shares_its_value() {
    with_shared_components(&["test:charge"], || {
        let source = charged(1);
        let held = source.shared(&CHARGE).unwrap();
        let mut built = ItemStack::of(ItemKey(4));
        built.remove_component_value(CHARGE.id(), true);
        built.set_shared(held.clone());
        let mut own = ItemStack::of(ItemKey(4));
        own.set(&CHARGE, held.get(&CHARGE).unwrap()).unwrap();
        assert_eq!(built, own);
        assert!(built.shared(&CHARGE).unwrap().is_same(&held));

        set_in_place(&source, 2);
        assert_eq!(built.clone().get(&CHARGE), Some(2));
        assert_eq!(own.get(&CHARGE), Some(1), "a set value is its own");

        built.set_shared(charged(7).shared(&CHARGE).unwrap());
        assert_eq!(built.get(&CHARGE), Some(7));
        assert_eq!(source.get(&CHARGE), Some(2), "the old value stays");
    });
}

#[test]
fn a_component_that_did_not_opt_in_copies_by_value() {
    with_shared_components(&["test:charge"], || {
        let mut stack = charged(1);
        stack.set(&PLAIN, 5).unwrap();
        assert!(stack.shared(&PLAIN).is_none());
        let mut copy = stack.clone();
        copy.set(&PLAIN, 6).unwrap();
        assert_eq!(stack.get(&PLAIN), Some(5));
        copy.set(&PLAIN, 5).unwrap();
        assert_eq!(copy, stack);
    });
    with_shared_components(&[], || assert!(charged(1).shared(&CHARGE).is_none()));
}

#[test]
fn mutate_refuses_another_components_descriptor_and_a_value_it_cannot_decode() {
    with_shared_components(&["test:charge"], || {
        let mut stack = ItemStack::of(ItemKey(3));
        let patch: Compound = [("test:charge".into(), Tag::Byte(1))].into_iter().collect();
        stack.set_components(patch).unwrap();
        let shared = stack.shared(&CHARGE).unwrap();
        for descriptor in [PLAIN, CHARGE] {
            assert_eq!(
                shared.mutate(&mut FakeHost::new(), &descriptor, |_| panic!("no value")),
                Err(StackError::InvalidComponent {
                    id: ComponentId::new("test:charge").unwrap()
                })
            );
        }
        assert_eq!(shared.value(), Tag::Byte(1));
    });
}

#[test]
fn copying_and_editing_a_component_keeps_or_replaces_the_shared_value() {
    with_shared_components(&["test:charge"], || {
        let source = charged(1);
        let shared = source.shared(&CHARGE).unwrap();
        let mut copied = ItemStack::of(ItemKey(4));
        copied.copy_component_from(&source, "test:charge");
        assert!(copied.shared(&CHARGE).unwrap().is_same(&shared));
        let view = ItemStackView::from_stack(&copied);
        assert!(view.shared(&CHARGE).unwrap().is_same(&shared));

        let edit = |stack: &ItemStack, edit: &dyn Fn(&mut crate::ItemComponentEditor<'_>)| {
            let read = |id: &str| stack.component_value(id).map(std::borrow::Cow::into_owned);
            let edits = edit_item_components(ItemStackView::from_stack(stack), &read, |editor| {
                edit(editor);
            });
            let mut edited = stack.clone();
            edits.apply_to(&mut edited);
            edited
        };
        let plain = ItemStack::of(ItemKey(5));
        let edited = edit(&plain, &|editor| {
            editor.copy_component_from(&source, "test:charge");
            assert_eq!(editor.get(&CHARGE), Some(1));
        });
        assert!(edited.shared(&CHARGE).unwrap().is_same(&shared));
        let edited = edit(&source, &|editor| editor.set(&CHARGE, 1).unwrap());
        assert_eq!(edited, source);
        assert!(!edited.same_shared(&source));
        let edited = edit(&source, &|editor| editor.remove(&CHARGE));
        assert!(edited.shared(&CHARGE).is_none() && edited.components().is_none());

        copied.remove(&CHARGE);
        assert!(copied.shared(&CHARGE).is_none());
        assert_eq!(source.get(&CHARGE), Some(1));
    });
}

#[test]
fn every_read_of_a_stack_sees_the_value_as_it_is_now() {
    with_shared_components(&["test:charge"], || {
        let mut stack = charged(1);
        stack.set(&PLAIN, 5).unwrap();
        set_in_place(&stack, 2);
        let mut expected = Compound::new();
        expected.insert("test:charge".into(), Tag::Int(2));
        expected.insert("test:plain".into(), Tag::Int(5));
        assert_eq!(Compound::from(stack.components().unwrap()), expected);

        let mut out = Writer::new();
        out.put(stack.components().unwrap());
        let bytes = out.into_bytes();
        let received = Reader::decode::<Components>(&bytes).unwrap();
        assert_eq!(Compound::from(&received), expected);
        assert_eq!(&received, stack.components().unwrap());

        let mut read = ItemStack::of(ItemKey(3));
        read.set_components(expected).unwrap();
        assert_eq!(read, stack);
        assert!(!read.same_shared(&stack));

        let resource = ItemResource::of(&stack);
        assert_eq!(
            resource.component(&ComponentId::new("test:charge").unwrap()),
            Some(Tag::Int(2))
        );
        let hasher = RandomState::new();
        assert_eq!(
            hasher.hash_one(&resource),
            hasher.hash_one(ItemResource::of(&read))
        );
        let mut kinds = std::collections::HashMap::from([(resource, 7)]);
        set_in_place(&stack, 3);
        assert_eq!(kinds.remove(&ItemResource::of(&stack)), Some(7));
    });
}

struct Craft;
impl crate::LoopContext for Craft {
    fn is_in_tag(&self, _: ItemKey, _: crate::TagKey<ItemKey>) -> Option<bool> {
        None
    }
    fn items_in_tag(&self, _: crate::TagKey<ItemKey>) -> Option<&[ItemKey]> {
        None
    }
    fn side(&self) -> crate::LoopSide {
        crate::LoopSide::Server
    }
    fn registry(&self, _: &str) -> Option<&[String]> {
        None
    }
    fn setting(&self, _: &str, _: &str) -> Option<&str> {
        None
    }
    fn mods(&self) -> &crate::LoadedMods {
        unreachable!("not used by this fixture")
    }
    fn mod_recipe_property_contains(&self, _: &str, _: ItemKey) -> bool {
        false
    }
}
impl CraftingRemainders for Craft {
    fn default_remainder(&self, _: u32) -> Option<ItemStack> {
        None
    }
}

#[test]
fn a_craft_changes_the_value_as_a_server_host_does() {
    with_shared_components(&["test:charge"], || {
        let stack = charged(4);
        let copy = stack.clone();
        let shared = stack.shared(&CHARGE).unwrap();
        shared
            .mutate_in_craft(&Craft, &CHARGE, |charge| *charge -= 1)
            .unwrap();
        assert_eq!(copy.get(&CHARGE), Some(3));
        assert_eq!(
            shared.mutate_in_craft(&Craft, &PLAIN, |_| panic!("no value")),
            Err(StackError::InvalidComponent {
                id: ComponentId::new("test:charge").unwrap()
            })
        );
    });
}

#[test]
fn a_lent_stack_is_untouched_only_with_the_shared_values_it_came_with() {
    use crate::__private::stack_untouched;
    with_shared_components(&["test:charge"], || {
        let lent = charged(1);
        assert!(stack_untouched(None, None));
        assert!(stack_untouched(Some(&lent), Some(&lent.clone())));
        assert!(!stack_untouched(None, Some(&lent)));
        assert!(!stack_untouched(Some(&lent), None));
        assert!(!stack_untouched(Some(&charged(2)), Some(&lent)));
        let anew = charged(1);
        assert_eq!(anew, lent);
        assert!(!stack_untouched(Some(&anew), Some(&lent)), "set anew");
        let original = lent.clone();
        set_in_place(&lent, 5);
        assert!(stack_untouched(Some(&lent), Some(&original)), "in place");
        let plain = ItemStack::of(ItemKey(3));
        assert!(stack_untouched(Some(&plain), Some(&plain.clone())));
        assert!(!stack_untouched(Some(&plain), Some(&lent)), "taken off");
    });
}
