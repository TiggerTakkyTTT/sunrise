//! A block entity type that keeps its item's shared value while the block stands and gives it back
//! to the drop and the picked item (`BlockEntity.applyImplicitComponents`,
//! `collectImplicitComponents`).
use super::loot_context_tests::with_tables_at;
use crate::game::ServerGame;
use crate::game::native_entity_refs::tests::run_fresh_cases;
use crate::game::native_guest_turn_tests::{
    add_fixture_guest, add_fixture_guest_listening, give_admitted_guest_body, open_fixture_hub,
};
use crate::game::server_side::{ServerAt, ServerTurn, dedicated::Lists};
use mod_api::{DimensionKey, LevelHost, SharedComponent, Tag};
use std::{
    borrow::Cow,
    collections::HashMap,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use sunrise_core::prepared_test_support::{SERVER_INPUTS, WORLDGEN_INPUTS};
use sunrise_core::{game_mode::GameMode, geometry::Vec3, position::ChunkPos};
use sunrise_gameplay_common::game::{
    Dim, block_items::BlockItemsGameExt1 as _, commands_common::Target, mods::register_components,
};
use sunrise_items::items::ItemStack;
use sunrise_level::{
    chunk::Chunk,
    chunk_streamer::ChunkStreamer,
    containers::{
        BlockEntity, ItemContainer, ItemContainerKind, ModBlockEntity, ModBlockEntityFields,
    },
    testgen::TestTerrain,
};
use sunrise_protocol::packets::play::{PickItemFromBlock, Serverbound};
use sunrise_server_files::user_lists::{BanList, IpBanList, OpList, WhiteList};
use sunrise_sim::{
    motion::PlayerMotion,
    save::{Persistent, SaveDir},
};

const AT: [i32; 3] = [4, 100, 4];
const GUEST: u32 = 14;
/// Given back with `set_shared`.
const CHARGE: &str = "example:charge";
/// Given back with `set`, so the item gets a value of its own.
const GAUGE: &str = "example:gauge";
/// Given back with `set_shared`, and saved through the encoder cache.
const STEW: &str = "example:stew";
const COMPONENTS: [&str; 3] = [CHARGE, GAUGE, STEW];

struct Int(&'static str);
impl mod_api::Component for Int {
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

/// The handles of each placed block.
type Held = Arc<Mutex<HashMap<(DimensionKey, [i32; 3]), Vec<SharedComponent>>>>;

/// A pick without Ctrl builds its item from the block's handles, as the collect callback does.
struct EngineBlock(Held);
#[mod_api::sunrise_part]
impl mod_api::BlockPart for EngineBlock {
    fn clone_item_stack(
        &self,
        host: &dyn mod_api::Host,
        event: &mut mod_api::CloneItemStackEvent<'_>,
    ) -> Option<mod_api::ItemStack> {
        if event.include_data {
            return None;
        }
        let item = mod_api::__private::item_key("minecraft:barrel").unwrap();
        let mut stack = mod_api::ItemStack::new(item, 1).unwrap();
        let level = host.level(event.dimension.key().id()).unwrap();
        let at = [event.pos.x, event.pos.y, event.pos.z];
        for shared in &self.0.lock().unwrap()[&(level.dimension(), at)] {
            if shared.id().as_str() == GAUGE {
                let value = shared.get(&Int(GAUGE)).unwrap();
                stack.set(&Int(GAUGE), value).unwrap();
            } else {
                stack.set_shared(shared.clone());
            }
        }
        Some(stack)
    }
}

struct Engines(Held);
#[mod_api::__subscriptions]
impl mod_api::Hooks for Engines {
    fn component_types(
        &self,
        _: &mod_api::RegistrationContext,
        event: &mut mod_api::ComponentTypesEvent<'_>,
    ) {
        for id in COMPONENTS {
            let mut component = mod_api::ComponentType::new(id).shared_value();
            if id == STEW {
                let key = mod_api::EncodingKey::whole_value().hashed_by(["id", "components"]);
                component = component
                    .encoding_key(key.hashed_at_creation())
                    .cached_encoding();
            }
            event.register(component);
        }
    }
    fn register(&self, r: &mut dyn mod_api::Registrar, _: &mod_api::RegistrationContext) {
        let barrel = r.block_key("minecraft:barrel");
        r.block_part(barrel, EngineBlock(self.0.clone()));
        let (kept, given) = (self.0.clone(), self.0.clone());
        r.block_entity_type("engine")
            .apply_implicit_components(
                move |host: &dyn LevelHost,
                      event: &mut mod_api::ApplyImplicitComponentsEvent<'_, '_>| {
                    let ids = COMPONENTS.into_iter();
                    let shared = ids.filter_map(|id| event.components.shared(id)).collect();
                    let block = (host.dimension().unwrap(), event.pos);
                    kept.lock().unwrap().insert(block, shared);
                },
            )
            .collect_implicit_components(
                move |event: &mod_api::CollectImplicitComponentsEvent<'_>,
                      output: &mut mod_api::ImplicitComponentOutput| {
                    let block = (event.dimension.unwrap(), event.pos);
                    for shared in given.lock().unwrap()[&block].clone() {
                        if shared.id().as_str() == GAUGE {
                            output.set(GAUGE, shared.value());
                        } else {
                            output.set_shared(shared);
                        }
                    }
                },
            )
            .build();
    }
}

const TABLE: &str = r#"{"type":"minecraft:block","pools":[{"rolls":1,"entries":[
    {"type":"minecraft:item","name":"minecraft:barrel","modifier":[
        {"type":"minecraft:copy_components","source":"block_entity",
         "include":["example:charge","example:gauge","example:stew"]}]}]}]}"#;
const BOX_TABLE: &str = r#"{"type":"minecraft:block","pools":[{"rolls":1,"entries":[
    {"type":"minecraft:item","name":"minecraft:shulker_box","modifier":[
        {"type":"minecraft:copy_components","source":"block_entity",
         "include":["minecraft:container"]}]}]}]}"#;

fn with_engines(test: impl FnOnce(&mut ServerGame<'_>, &mut ServerTurn, &Held)) {
    let held = Held::default();
    let entries = vec![mod_api::ModEntry::new(
        "example",
        Box::new(Engines(held.clone())),
    )];
    let prepared = crate::prepared_test_root::prepared_root(&[SERVER_INPUTS, WORLDGEN_INPUTS]);
    mod_platform::testing::with_mods(entries.into(), || {
        register_components(&prepared).unwrap();
        mod_platform::__private::part_tests::install_parts_fixture(mod_api::__private::mods())
            .unwrap();
        mod_api::__private::resolve_block_entity_types(["example:engine"], |_| Some(())).unwrap();
        let tables = [
            ("minecraft/blocks/barrel", TABLE),
            ("minecraft/blocks/shulker_box", BOX_TABLE),
        ];
        with_tables_at(prepared, "shared-component", &tables, |game, lp| {
            test(game, lp, &held);
        });
    });
}

fn engine(charge: i32) -> ItemStack {
    let mut stack = ItemStack::new("minecraft:barrel", 1);
    for id in [CHARGE, GAUGE] {
        stack.data_mut().set_other(id, Some(Tag::Int(charge)));
    }
    stack
}

fn handle(stack: &ItemStack, id: &str) -> SharedComponent {
    let shared = stack.data().and_then(|data| data.shared().get(id).cloned());
    shared.unwrap_or_else(|| panic!("{id} of {stack:?}"))
}

fn read(stack: &ItemStack, id: &str) -> Option<Tag> {
    stack.data()?.value(id).map(Cow::into_owned)
}

fn place(game: &mut ServerGame<'_>, lp: &mut ServerTurn, stack: &ItemStack) {
    let barrel = game.pack.assets.registry.default_state("minecraft:barrel");
    let world = &mut lp.common.lv.world;
    world.set(AT[0], AT[1], AT[2], barrel.unwrap()).unwrap();
    let entity = ModBlockEntity::new("example:engine".into(), ModBlockEntityFields::default());
    world
        .block_entities
        .insert((AT[0], AT[1], AT[2]), BlockEntity::Mod(Box::new(entity)));
    game.apply_placed_item(lp, AT, stack, false);
}

fn by_command(game: &mut ServerGame<'_>, lp: &mut ServerTurn) -> ItemStack {
    let before = lp.common.lv.bodies.items.iter().len();
    assert!(game.run_command(lp, "setblock 4 100 4 air destroy"));
    game.flush_spill(lp);
    let drops: Vec<_> = lp.common.lv.bodies.items.iter().skip(before).collect();
    assert_eq!(drops.len(), 1);
    drops[0].1.stack.clone()
}

fn by_player(game: &mut ServerGame<'_>, lp: &mut ServerTurn) -> ItemStack {
    let mut kept = Vec::new();
    assert!(game.player_break_block(lp, AT, Some(&mut kept)).unwrap());
    assert_eq!(kept.len(), 1);
    kept.remove(0)
}

#[test]
#[ignore = "daily"]
fn a_placed_blocks_drop_and_pick_hold_the_value_its_item_shared() {
    // Component types are registered once per process.
    if run_fresh_cases(
        "game::server_side::spill::shared_component_block_tests::a_placed_blocks_drop_and_pick_hold_the_value_its_item_shared",
        "SUNRISE_SHARED_COMPONENT_BLOCK_CHILD",
        &["break_and_pick"],
    ) {
        return;
    }
    with_engines(|game, lp, held| {
        let set =
            |game: &mut ServerGame<'_>, lp: &mut ServerTurn, shared: &SharedComponent, id, to| {
                let host = &mut ServerAt { g: game, lp };
                shared.mutate(host, &Int(id), |value| *value = to).unwrap();
            };
        for destroy in [by_command, by_player] {
            let placed = engine(4);
            let hand = placed.clone();
            place(game, lp, &placed);
            drop(placed);
            let block = (lp.common.lv.dim().key(), AT);
            let handles = held.lock().unwrap()[&block].clone();
            let [charge, gauge] = &handles[..] else {
                panic!("not both values: {handles:?}");
            };
            assert!(charge.is_same(&handle(&hand, CHARGE)));
            for (shared, id) in [(charge, CHARGE), (gauge, GAUGE)] {
                set(game, lp, shared, id, 9);
                assert_eq!(read(&hand, id), Some(Tag::Int(9)));
            }

            let picked = game.picked_stack(lp, AT, true).expect("a picked item");
            let dropped = destroy(game, lp);
            for stack in [&picked, &dropped] {
                assert_eq!(&*stack.item, "minecraft:barrel");
                assert_eq!(read(stack, CHARGE), Some(Tag::Int(9)));
                assert_eq!(read(stack, GAUGE), Some(Tag::Int(9)));
                assert!(handle(stack, CHARGE).is_same(charge));
                assert!(!handle(stack, GAUGE).is_same(gauge));
            }
            set(game, lp, &handle(&dropped, CHARGE), CHARGE, 2);
            set(game, lp, gauge, GAUGE, 2);
            assert_eq!(read(&hand, CHARGE), Some(Tag::Int(2)));
            assert_eq!(read(&hand, GAUGE), Some(Tag::Int(2)));
            for stack in [&picked, &dropped] {
                assert_eq!(read(stack, CHARGE), Some(Tag::Int(2)));
                assert_eq!(read(stack, GAUGE), Some(Tag::Int(9)), "its own value");
            }
        }
    });
}

#[test]
#[ignore = "daily"]
fn blocks_at_the_same_position_of_two_dimensions_each_drop_their_own_shared_value() {
    if run_fresh_cases(
        "game::server_side::spill::shared_component_block_tests::blocks_at_the_same_position_of_two_dimensions_each_drop_their_own_shared_value",
        "SUNRISE_SHARED_COMPONENT_DIMENSION_CHILD",
        &["two_dimensions"],
    ) {
        return;
    }
    with_engines(|game, lp, held| {
        let hands = [(Dim::Overworld, engine(1)), (Dim::Nether, engine(1))];
        for (dim, hand) in &hands {
            game.set_root_dim(lp, *dim).unwrap();
            assert_eq!(lp.common.lv.dim(), *dim);
            if *dim == Dim::Nether {
                let world = &mut lp.common.lv.world;
                world.chunks.insert((0, 0), Arc::new(Chunk::empty(0, 0)));
                let ticks = &mut lp.common.lv.block_ticks;
                ticks.add_empty_chunk(ChunkPos::new(0, 0)).unwrap();
            }
            place(game, lp, hand);
        }
        assert_eq!(held.lock().unwrap().len(), 2);
        for (i, (dim, hand)) in hands.iter().enumerate() {
            game.set_root_dim(lp, *dim).unwrap();
            let picked = game.picked_stack(lp, AT, true).expect("a picked item");
            let dropped = by_player(game, lp);
            for stack in [&picked, &dropped] {
                assert!(handle(stack, CHARGE).is_same(&handle(hand, CHARGE)));
                assert!(!handle(stack, CHARGE).is_same(&handle(&hands[1 - i].1, CHARGE)));
            }
        }
    });
}

fn add_creative_guest(game: &mut ServerGame<'_>, lp: &mut ServerTurn) {
    open_fixture_hub(game, lp);
    add_fixture_guest(game, GUEST);
    let body = PlayerMotion::new(game.motion, Vec3::new(3.0, 100.0, 5.0));
    give_admitted_guest_body(game, lp, GUEST, body, true);
    let lan = game.server.lan.as_ref().unwrap();
    let guest = game.server.players.by_conn_mut(lan, GUEST).unwrap();
    guest.mode_parts().set_mode(GameMode::Creative);
}

fn middle_click(game: &mut ServerGame<'_>, lp: &mut ServerTurn, include_data: bool) {
    let pick = PickItemFromBlock {
        pos: AT,
        include_data,
    };
    game.lan_guest_packet(lp, GUEST, Serverbound::PickItemFromBlock(pick));
}

fn selected_item(game: &mut ServerGame<'_>, lp: &mut ServerTurn) -> ItemStack {
    let held = game.as_player(lp, GUEST, |_, lp| {
        lp.common.pl.inventory[lp.common.pl.selected].clone()
    });
    held.flatten().expect("an item in the selected slot")
}

/// `handlePickItemFromBlock`: the copy a creative player gets holds the block's value, and
/// taking one from the block takes it from the copy, with and without Ctrl.
#[test]
#[ignore = "daily"]
fn a_creative_picks_copy_follows_the_value_the_block_shares() {
    let flag = "SUNRISE_SHARED_COMPONENT_PICK_CHILD";
    if run_fresh_cases(
        "game::server_side::spill::shared_component_block_tests::a_creative_picks_copy_follows_the_value_the_block_shares",
        flag,
        &["plain", "ctrl"],
    ) {
        return;
    }
    let ctrl = std::env::var(flag).unwrap() == "ctrl";
    with_engines(|game, lp, held| {
        place(game, lp, &engine(4));
        add_creative_guest(game, lp);
        middle_click(game, lp, ctrl);
        let copy = selected_item(game, lp);
        assert_eq!(&*copy.item, "minecraft:barrel");
        for id in [CHARGE, GAUGE] {
            assert_eq!(read(&copy, id), Some(Tag::Int(4)));
        }

        let handles = held.lock().unwrap()[&(lp.common.lv.dim().key(), AT)].clone();
        let [charge, gauge] = &handles[..] else {
            panic!("not both values: {handles:?}");
        };
        for (shared, id) in [(charge, CHARGE), (gauge, GAUGE)] {
            let host = &mut ServerAt { g: game, lp };
            shared.mutate(host, &Int(id), |value| *value -= 1).unwrap();
        }
        let copy = selected_item(game, lp);
        assert!(handle(&copy, CHARGE).is_same(charge));
        assert_eq!(read(&copy, CHARGE), Some(Tag::Int(3)));
        assert_eq!(read(&copy, GAUGE), Some(Tag::Int(4)), "its own value");
    });
}

/// A held stack, empty where its count is 0.
struct Stew;
impl mod_api::Component for Stew {
    type Value = i32;
    fn id(&self) -> &str {
        STEW
    }
    fn decode(&self, value: &Tag) -> Option<i32> {
        match (value, value.get("count")) {
            (Tag::Compound(_), None) => Some(0),
            (_, Some(Tag::Int(count))) => Some(*count),
            _ => None,
        }
    }
    fn encode(&self, count: i32) -> Tag {
        if count == 0 {
            return Tag::Compound(Default::default());
        }
        Tag::compound([
            ("id", Tag::String("example:mushrooms".into())),
            ("components", Tag::compound([("hot", Tag::Int(1))])),
            ("count", Tag::Int(count)),
        ])
    }
}

fn stew(count: i32) -> ItemStack {
    let mut stack = ItemStack::new("minecraft:barrel", 1);
    let value = mod_api::Component::encode(&Stew, count);
    stack.data_mut().set_other(STEW, Some(value));
    stack
}

/// The stew's count in the saved form of `item`.
fn saved_count(item: &Tag) -> Option<i32> {
    mod_api::Component::decode(&Stew, item.get("components")?.get(STEW)?)
}

fn set_hotbar(game: &mut ServerGame<'_>, lp: &mut ServerTurn, slot: usize, stack: ItemStack) {
    game.as_player(lp, GUEST, |_, lp| {
        lp.common.pl.inventory[slot] = Some(stack)
    })
    .unwrap();
}

/// The saved stew counts of the guest's hotbar.
fn saved_hotbar(game: &mut ServerGame<'_>, lp: &mut ServerTurn) -> Vec<Option<i32>> {
    let player = game.command_target_nbt(lp, Target::Guest(GUEST)).unwrap();
    let Some(Tag::List(items)) = player.get("Inventory") else {
        panic!("no inventory: {player:?}");
    };
    items.iter().map(saved_count).collect()
}

/// A stew saved with 4 and emptied while its item stands as a block: the item the creative player
/// kept, the drop and the cache's entry hold one value, so both items still save as 4. An equal
/// value of its own saves empty, and a new stew of 4 finds no entry left for a 4.
#[test]
#[ignore = "daily"]
fn a_value_emptied_in_a_block_drops_and_saves_in_the_form_its_item_was_first_saved_in() {
    if run_fresh_cases(
        "game::server_side::spill::shared_component_block_tests::a_value_emptied_in_a_block_drops_and_saves_in_the_form_its_item_was_first_saved_in",
        "SUNRISE_SHARED_COMPONENT_CACHED_CHILD",
        &["save_place_empty_break"],
    ) {
        return;
    }
    with_engines(|game, lp, held| {
        open_fixture_hub(game, lp);
        let _packets = add_fixture_guest_listening(game, GUEST);
        let lan = game.server.lan.as_ref().unwrap();
        let guest = game.server.players.by_conn_mut(lan, GUEST).unwrap();
        guest.mode_parts().set_mode(GameMode::Creative);
        set_hotbar(game, lp, 0, stew(4));
        let entries = |game: &ServerGame<'_>| game.common.res.items().encoder_cache().len();
        assert_eq!(saved_hotbar(game, lp), [Some(4)]);
        assert_eq!(entries(game), 1);

        let in_hand = |game: &mut ServerGame<'_>, lp: &mut ServerTurn| {
            let held = game.as_player(lp, GUEST, |_, lp| lp.common.pl.inventory[0].clone());
            held.flatten().unwrap()
        };
        let hand = in_hand(game, lp);
        place(game, lp, &hand);
        let handles = held.lock().unwrap()[&(lp.common.lv.dim().key(), AT)].clone();
        let [value] = &handles[..] else {
            panic!("not the stew alone: {handles:?}");
        };
        let host = &mut ServerAt { g: game, lp };
        value.mutate(host, &Stew, |count| *count = 0).unwrap();

        let dropped = by_command(game, lp);
        let empty = Some(Tag::Compound(Default::default()));
        for stack in [&in_hand(game, lp), &dropped] {
            assert_eq!(read(stack, STEW), empty);
            assert!(handle(stack, STEW).is_same(value));
        }
        let (key, _) = lp.common.lv.bodies.items.iter().last().unwrap();
        let id = lp.common.lv.store.base(key).unwrap().id.get();
        let entity = game.command_target_nbt(lp, Target::Item(id)).unwrap();
        assert_eq!(entity.get("Item").and_then(saved_count), Some(4));
        assert_eq!(saved_hotbar(game, lp), [Some(4)]);
        assert_eq!(entries(game), 1, "both found the first entry");

        set_hotbar(game, lp, 1, stew(0));
        assert_eq!(saved_hotbar(game, lp), [Some(4), Some(0)]);
        assert_eq!(entries(game), 2);
        set_hotbar(game, lp, 2, stew(4));
        assert_eq!(saved_hotbar(game, lp), [Some(4), Some(0), Some(4)]);
        assert_eq!(entries(game), 3, "the first entry's value is empty now");
    });
}

/// A copy picked from a placed stew of 4, before one is taken from the block. Saved before that,
/// it still saves as 4 while it holds 3; not saved, its first saved form is 3.
#[test]
#[ignore = "daily"]
fn a_creative_picks_copy_saves_in_the_form_it_was_first_saved_in() {
    let flag = "SUNRISE_SHARED_COMPONENT_PICK_SAVE_CHILD";
    if run_fresh_cases(
        "game::server_side::spill::shared_component_block_tests::a_creative_picks_copy_saves_in_the_form_it_was_first_saved_in",
        flag,
        &["plain_saved", "plain_unsaved", "ctrl_saved", "ctrl_unsaved"],
    ) {
        return;
    }
    let case = std::env::var(flag).unwrap();
    let (click, first) = case.split_once('_').unwrap();
    with_engines(|game, lp, held| {
        place(game, lp, &stew(4));
        add_creative_guest(game, lp);
        middle_click(game, lp, click == "ctrl");
        assert_eq!(read(&selected_item(game, lp), STEW), read(&stew(4), STEW));
        if first == "saved" {
            assert_eq!(saved_hotbar(game, lp), [Some(4)]);
        }

        let handles = held.lock().unwrap()[&(lp.common.lv.dim().key(), AT)].clone();
        let [value] = &handles[..] else {
            panic!("not the stew alone: {handles:?}");
        };
        let host = &mut ServerAt { g: game, lp };
        value.mutate(host, &Stew, |count| *count -= 1).unwrap();

        let copy = selected_item(game, lp);
        assert!(handle(&copy, STEW).is_same(value));
        assert_eq!(read(&copy, STEW), read(&stew(3), STEW));
        let form = if first == "saved" { 4 } else { 3 };
        assert_eq!(saved_hotbar(game, lp), [Some(form)]);
    });
}

fn set_stew(game: &mut ServerGame<'_>, lp: &mut ServerTurn, stack: &ItemStack, count: i32) {
    let host = &mut ServerAt { g: game, lp };
    let value = handle(stack, STEW);
    value.mutate(host, &Stew, |now| *now = count).unwrap();
}

fn by_blast(game: &mut ServerGame<'_>, lp: &mut ServerTurn) -> ItemStack {
    let before = lp.common.lv.bodies.items.iter().len();
    let center = AT.map(|v| f64::from(v) + 0.5);
    let interaction = crate::game::explosion::BlockInteraction::Destroy;
    game.server_explode(lp, center, 2.0, interaction, false)
        .unwrap();
    game.flush_spill(lp);
    let mut drops = lp.common.lv.bodies.items.iter().skip(before);
    let dropped = drops.find(|(_, item)| &*item.stack.item == "minecraft:shulker_box");
    dropped.expect("the box drops").1.stack.clone()
}

/// `Block.playerDestroy`, `dropResources` and `onExplosionHit` hand the block entity to the loot
/// without saving it, so the drop holds a stew of 3 that was saved as 4, and no entry is made.
#[test]
#[ignore = "daily"]
fn a_broken_box_drops_its_stacks_as_they_are_and_fills_no_cache() {
    if run_fresh_cases(
        "game::server_side::spill::shared_component_block_tests::a_broken_box_drops_its_stacks_as_they_are_and_fills_no_cache",
        "SUNRISE_SHARED_COMPONENT_BOX_CHILD",
        &["break"],
    ) {
        return;
    }
    with_engines(|game, lp, _| {
        for (way, destroy) in [
            ("command", by_command as fn(&mut _, &mut _) -> _),
            ("player", by_player),
            ("blast", by_blast),
        ] {
            let inside = stew(4);
            let items = game.common.res.items().clone();
            let saved = sunrise_items::item_nbt::item_to_nbt(&inside, &items);
            assert_eq!(saved_count(&saved), Some(4));
            set_stew(game, lp, &inside, 3);
            let shulker = (game.pack.assets.registry).default_state("minecraft:shulker_box");
            let world = &mut lp.common.lv.world;
            world.set(AT[0], AT[1], AT[2], shulker.unwrap()).unwrap();
            let mut slots = ItemContainer::empty(ItemContainerKind::ShulkerBox);
            slots[5] = Some(inside.clone());
            let key = (AT[0], AT[1], AT[2]);
            world.block_entities.insert(key, BlockEntity::Chest(slots));

            let entries = items.encoder_cache().len();
            let dropped = destroy(game, lp);
            assert_eq!(items.encoder_cache().len(), entries, "{way}");
            let [(5, held)] = dropped.container() else {
                panic!("{way}: not one stack: {dropped:?}");
            };
            assert_eq!(read(held, STEW), read(&inside, STEW), "{way}");
        }
    });
}

/// The count `/data get block` reads of the stew in the chest at `at`.
fn viewed_count(game: &ServerGame<'_>, lp: &ServerTurn, at: [i32; 3]) -> Option<i32> {
    let chest = game.block_entity_nbt(lp, at)?;
    match chest.get("Items") {
        Some(Tag::List(items)) => saved_count(items.first()?),
        _ => None,
    }
}

/// The second chest's stew was first encoded as 4, whatever counts the first one's was read with.
#[test]
#[ignore = "daily"]
fn two_loaded_blocks_keep_the_forms_their_shared_values_were_first_saved_in() {
    let flag = "SUNRISE_SHARED_COMPONENT_LOADED_CHILD";
    if run_fresh_cases(
        "game::server_side::spill::shared_component_block_tests::two_loaded_blocks_keep_the_forms_their_shared_values_were_first_saved_in",
        flag,
        &["save_off", "save_off_first_unread", "eager_save"],
    ) {
        return;
    }
    let case = std::env::var(flag).unwrap();
    let (first, second) = ([33, 65, 0], [32, 65, 0]);
    let key = (2, 0);
    with_engines(|game, lp, _| {
        let (registry, biomes) = (game.pack.assets.registry, game.common.res.biomes());
        let items = game.common.res.shared_items();
        let root = game.server.session.fixture_root_path().clone();
        let save = Arc::new(sunrise_sim::save::SaveDir::new(
            root,
            lp.common.lv.world.shape,
            Some(items.clone()),
        ));
        let mut chunk = Chunk::with_layout(key.0, key.1, lp.common.lv.world.layout());
        chunk.lit = true;
        let chest = registry.default_state("minecraft:chest").unwrap();
        for [x, y, z] in [first, second] {
            chunk.set(x & 15, y, z & 15, chest.0);
            let mut slots = vec![None; 27];
            slots[0] = Some(stew(4));
            let entity = BlockEntity::Chest(slots.into());
            chunk.block_entities.push(((x, y, z), entity));
        }
        save.save(&[Arc::new(chunk)], registry, biomes).unwrap();
        items.encoder_cache().clear();
        let mut chunk = save.load(key.0, key.1, registry, biomes).unwrap();
        chunk.lit = true;
        let world = &mut lp.common.lv.world;
        world.install_chunk_block_entities(&mut chunk);
        world.chunks.insert(key, Arc::new(chunk));
        lp.lv.save.0 = save;

        let mut now = std::time::Instant::now();
        let mut eager_save = |game: &mut ServerGame<'_>, lp: &mut ServerTurn| {
            if case == "eager_save" {
                lp.common.lv.world.modified.insert(key);
                game.save_chunks_eagerly_at(lp, now);
                lp.lv.save.0.flush().unwrap();
                now += std::time::Duration::from_secs(11);
            }
        };
        let inside = |lp: &ServerTurn, [x, y, z]: [i32; 3]| match lp
            .common
            .lv
            .world
            .block_entities
            .get(&(x, y, z))
        {
            Some(BlockEntity::Chest(slots)) => slots[0].clone().unwrap(),
            other => panic!("no chest: {other:?}"),
        };
        eager_save(game, lp);
        assert_eq!(viewed_count(game, lp, second), Some(4));
        let mut seen = Vec::new();
        for (at, counts) in [(first, [3, 2, 1, 0].as_slice()), (second, &[3, 2, 1])] {
            let stack = inside(lp, at);
            for &count in counts {
                set_stew(game, lp, &stack, count);
                eager_save(game, lp);
                if at == second || case != "save_off_first_unread" {
                    seen.push(viewed_count(game, lp, at));
                }
            }
        }
        assert_eq!(seen[seen.len() - 3..], [Some(4); 3], "{seen:?}");
        let expected = if case == "save_off_first_unread" {
            1
        } else {
            2
        };
        assert_eq!(
            items.encoder_cache().len(),
            expected,
            "one entry for each stew"
        );
    });
}

/// The slots, and -1 for the cursor, that the guest was sent since the last call.
fn corrected(rx: &std::sync::mpsc::Receiver<sunrise_sim::lan::Out>) -> Vec<i16> {
    use sunrise_protocol::packets::play::Clientbound;
    rx.try_iter()
        .flat_map(|out| match out {
            sunrise_sim::lan::Out::Packet(body) => vec![body],
            sunrise_sim::lan::Out::Packets(bodies) => bodies,
            _ => Vec::new(),
        })
        .flat_map(|body| {
            let mut reader = sunrise_protocol::buf::Reader::new(&body);
            let id = reader.varint().unwrap();
            match Clientbound::decode(id, reader.rest()) {
                Ok(Clientbound::ContainerSetSlot(set)) => vec![set.slot],
                Ok(Clientbound::SetCursorItem(_)) => vec![-1],
                Ok(Clientbound::ContainerSetContent(_)) => panic!("the whole menu"),
                _ => Vec::new(),
            }
        })
        .collect()
}

/// A guest takes a stew of 4 from its slot and puts it back, each time claiming to see a 4. The
/// value falls to 3 in place before both clicks or between them.
#[test]
#[ignore = "daily"]
fn a_click_is_compared_with_the_hash_kept_of_a_value_changed_in_place() {
    use sunrise_protocol::{item::Hashed, packets::play::ContainerClick, registry::SyncedNames};
    if run_fresh_cases(
        "game::server_side::spill::shared_component_block_tests::a_click_is_compared_with_the_hash_kept_of_a_value_changed_in_place",
        "SUNRISE_SHARED_COMPONENT_CLICK_CHILD",
        &["click"],
    ) {
        return;
    }
    with_engines(|game, lp, _| {
        open_fixture_hub(game, lp);
        let packets = add_fixture_guest_listening(game, GUEST);
        for (changed_first, expected) in [(true, [vec![-1], vec![36]]), (false, [vec![], vec![]])] {
            let stack = stew(4);
            set_hotbar(game, lp, 0, stack.clone());
            let hub = &mut game.server.lan.as_mut().unwrap().hub;
            let net = hub.stack(&Some(stack.clone())).unwrap();
            let sync = hub.sync_data();
            let names = SyncedNames {
                builtin: &sync.builtin,
                dynamic: &sync.dynamic,
            };
            let four = Hashed::create(&net, &names).unwrap();
            assert_eq!(four.added.len(), 1, "the stew reaches the client");
            if changed_first {
                set_stew(game, lp, &stack, 3);
            }
            let clicks = [(None, Some(four.clone())), (Some(four), None)];
            let answers = clicks.map(|(slot, carried)| {
                if slot.is_some() && !changed_first {
                    set_stew(game, lp, &stack, 3);
                }
                corrected(&packets);
                let hub = &game.server.lan.as_ref().unwrap().hub;
                let state = hub.guests[0].menu_state;
                let click = ContainerClick {
                    container: 0,
                    state,
                    slot: 36,
                    button: 0,
                    input: sunrise_sim::lan::menu::input::PICKUP,
                    changed: vec![(36, slot)],
                    carried,
                };
                game.lan_guest_packet(lp, GUEST, Serverbound::ContainerClick(click));
                corrected(&packets)
            });
            assert_eq!(answers, expected, "changed first: {changed_first}");
        }
    });
}

/// Saves a chunk whose two chests each hold a stew of 4 and loads it back as a restart does.
fn reopen_with_two_stews(game: &mut ServerGame<'_>, lp: &mut ServerTurn, at: [[i32; 3]; 2]) {
    let (registry, biomes) = (game.pack.assets.registry, game.common.res.biomes());
    let save = Arc::new(SaveDir::new(
        game.server.session.fixture_root_path().clone(),
        lp.common.lv.world.shape,
        Some(game.common.res.shared_items()),
    ));
    let key = (at[0][0] >> 4, at[0][2] >> 4);
    let mut chunk = Chunk::with_layout(key.0, key.1, lp.common.lv.world.layout());
    chunk.lit = true;
    let chest = registry.default_state("minecraft:chest").unwrap();
    for [x, y, z] in at {
        chunk.set(x & 15, y, z & 15, chest.0);
        let mut slots = vec![None; 27];
        slots[0] = Some(stew(4));
        chunk
            .block_entities
            .push(((x, y, z), BlockEntity::Chest(slots.into())));
    }
    save.save(&[Arc::new(chunk)], registry, biomes).unwrap();
    game.common.res.items().encoder_cache().clear();

    let mut streaming = ChunkStreamer::new(
        Arc::new(Persistent {
            inner: Arc::new(TestTerrain::new(registry, biomes).unwrap()),
            save: save.clone(),
            registry: game.pack.assets.clone(),
            biomes: biomes.clone(),
        }),
        game.pack.chunk_context.clone(),
        1,
    );
    streaming.radius = -1;
    lp.lv.save.0 = save;
    lp.lv.streaming = streaming;
    assert!(game.run_command(lp, &format!("forceload add {} {}", at[0][0], at[0][2])));
    let loaded = |lp: &ServerTurn| {
        let chunk = lp.common.lv.world.chunks.get(&key);
        chunk.is_some_and(|chunk| chunk.lit)
    };
    let started = Instant::now();
    while !loaded(lp) {
        assert!(started.elapsed() < Duration::from_secs(60), "never loaded");
        game.server_update_world(lp);
        lp.lv.streaming.wait(Duration::from_millis(5));
    }
}

/// The count of the stew saved in the chest at `at`.
fn saved_in_chest(lp: &ServerTurn, at: [i32; 3]) -> Option<i32> {
    lp.lv.save.0.flush().unwrap();
    let chunk = lp.lv.save.0.raw_chunk(at[0] >> 4, at[2] >> 4).unwrap();
    let Some(Tag::List(entities)) = chunk.tag.get("block_entities") else {
        panic!("no block entities");
    };
    let chest = entities.iter().find(|entity| {
        ["x", "y", "z"].map(|axis| entity.get(axis).cloned()) == at.map(|v| Some(Tag::Int(v)))
    });
    match chest?.get("Items") {
        Some(Tag::List(items)) => saved_count(items.first()?),
        _ => None,
    }
}

fn in_chest(lp: &ServerTurn, [x, y, z]: [i32; 3]) -> ItemStack {
    match lp.common.lv.world.block_entities.get(&(x, y, z)) {
        Some(BlockEntity::Chest(slots)) => slots[0].clone().unwrap(),
        other => panic!("no chest: {other:?}"),
    }
}

fn set_autosave(game: &mut ServerGame<'_>, autosave: bool) {
    let root = game.server.session.fixture_root_path().clone();
    let lists = Lists {
        ops: OpList::new(root.join("ops.json")),
        white: WhiteList::new(root.join("whitelist.json")),
        bans: BanList::new(root.join("banned-players.json")),
        ip_bans: IpBanList::new(root.join("banned-ips.json")),
        use_whitelist: false,
        enforce_whitelist: false,
        op_level: 4,
        player_idle_timeout: 0,
        stop: false,
        autosave,
    };
    game.server.server_lists.0 = Some(Arc::new(Mutex::new(lists)));
}

/// Of two equal stews, the one the save after the load writes first keeps that save's form.
#[test]
#[ignore = "daily"]
fn a_loaded_chunk_is_saved_before_its_shared_values_change() {
    let flag = "SUNRISE_SHARED_COMPONENT_RELOAD_CHILD";
    if run_fresh_cases(
        "game::server_side::spill::shared_component_block_tests::a_loaded_chunk_is_saved_before_its_shared_values_change",
        flag,
        &["second_written_first", "first_written_first", "save_off"],
    ) {
        return;
    }
    let case = std::env::var(flag).unwrap();
    let (at, expected) = match &*case {
        "second_written_first" => ([[32, 65, 0], [33, 65, 0]], [Some(2), Some(4)]),
        "first_written_first" => ([[36, 100, 4], [37, 100, 4]], [Some(4), Some(3)]),
        _ => ([[32, 65, 0], [33, 65, 0]], [Some(2), Some(3)]),
    };
    with_engines(|game, lp, _| {
        reopen_with_two_stews(game, lp, at);
        set_autosave(game, case != "save_off");
        let now = Instant::now();
        game.save_chunks_eagerly_at(lp, now);
        lp.lv.save.0.flush().unwrap();
        let entries = game.common.res.items().encoder_cache().len();

        for (at, count) in at.into_iter().zip([2, 3]) {
            let stack = in_chest(lp, at);
            assert_eq!(read(&stack, STEW), read(&stew(4), STEW));
            set_stew(game, lp, &stack, count);
        }
        lp.common.lv.world.modified.insert((2, 0));
        game.save_chunks_eagerly_at(lp, now + Duration::from_secs(9));
        let unchanged = [Some(4), Some(4)];
        assert_eq!(at.map(|at| saved_in_chest(lp, at)), unchanged, "too soon");
        assert_eq!(entries, usize::from(case != "save_off"));
        set_autosave(game, true);
        game.save_chunks_eagerly_at(lp, now + Duration::from_secs(11));
        assert_eq!(at.map(|at| saved_in_chest(lp, at)), expected);
    });
}
