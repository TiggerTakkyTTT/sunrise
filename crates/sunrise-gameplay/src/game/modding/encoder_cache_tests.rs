//! A component registered with `cached_encoding`, through the saves and `/data` reads of a world.
use crate::game::native_entity_refs::tests::with_uncached_game;
use crate::game::native_guest_turn_tests::{add_fixture_guest_listening, open_fixture_hub};
use crate::game::server_side::{ServerAt, ServerAtRef, ServerTurn};
use mod_api::{EncodingKey, ItemStack, Tag};
use sunrise_gameplay_common::game::{
    chat_common::ChatCommonGameExt1 as _,
    commands_common::{CommandsCommonGameExt1 as _, Target},
    resident_memory::resolve_entity_key,
};
use sunrise_items::item_data::encoder_cache::with_cached_encodings_for_tests;

const GUEST: u32 = 14;
const ENGINE: &str = "test:engine";

/// An engine whose Java `equals` compares its serial alone.
struct Engine;
impl mod_api::Component for Engine {
    type Value = i32;
    fn id(&self) -> &str {
        ENGINE
    }
    fn decode(&self, value: &Tag) -> Option<i32> {
        match value.get("energy") {
            Some(Tag::Int(energy)) => Some(*energy),
            _ => None,
        }
    }
    fn encode(&self, energy: i32) -> Tag {
        Tag::compound([("serial", Tag::Int(1)), ("energy", Tag::Int(energy))])
    }
}

fn energy(stack: &Tag) -> i32 {
    match stack
        .get("components")
        .and_then(|all| all.get(ENGINE)?.get("energy"))
    {
        Some(Tag::Int(energy)) => *energy,
        other => panic!("no energy: {other:?}"),
    }
}

/// The energy that `/data get` reads of the item entity, that its chunk's save writes, and that
/// `/data get` reads of the guest's inventory.
fn read(game: &mut crate::game::ServerGame<'_>, lp: &mut ServerTurn, item: u32) -> (i32, i32, i32) {
    let entity = game.command_target_nbt(lp, Target::Item(item)).unwrap();
    let saved = game.entity_chunks(lp, &std::iter::once((0, 0)).collect(), false);
    let saved = saved[0]
        .1
        .iter()
        .find(|tag| tag.get("Item").is_some())
        .unwrap();
    let guest = game.command_target_nbt(lp, Target::Guest(GUEST)).unwrap();
    let Some(Tag::List(inventory)) = guest.get("Inventory") else {
        panic!("no inventory: {guest:?}");
    };
    (
        energy(entity.get("Item").unwrap()),
        energy(saved.get("Item").unwrap()),
        energy(&inventory[0]),
    )
}

fn with_an_engine(
    cached: &[(&str, EncodingKey)],
    test: impl FnOnce(
        &mut crate::game::ServerGame<'_>,
        &mut ServerTurn,
        u32,
        &dyn Fn(&mut ServerAt<'_, '_>, i32),
    ),
) {
    with_an_engine_and_packets(cached, |game, lp, item, set_energy, _| {
        test(game, lp, item, set_energy);
    });
}

fn with_an_engine_and_packets(
    cached: &[(&str, EncodingKey)],
    test: impl FnOnce(
        &mut crate::game::ServerGame<'_>,
        &mut ServerTurn,
        u32,
        &dyn Fn(&mut ServerAt<'_, '_>, i32),
        &std::sync::mpsc::Receiver<sunrise_sim::lan::Out>,
    ),
) {
    mod_api::testing::with_shared_components(&[ENGINE], || {
        with_cached_encodings_for_tests(cached, || {
            let _publication = sunrise_sim::datapack_net::isolate_server_publication();
            // Uncached: fixtures that share resources share their encoder cache.
            with_uncached_game(|game| {
                game.with_turn(open_fixture_hub);
                let packets = add_fixture_guest_listening(game, GUEST);
                game.with_turn(|game, lp| {
                    open_world(game, lp);
                    let chunk = sunrise_level::chunk::Chunk::empty(0, 0);
                    let chunk = std::sync::Arc::new(chunk);
                    lp.common.lv.world.chunks.insert((0, 0), chunk);
                    let nbt = r#"{Item:{id:"minecraft:stone",count:1,components:{"test:engine":{serial:1,energy:10}}}}"#;
                    let Some(Target::Item(item)) = game
                        .summon_with_nbt(lp, "minecraft:item", [8.5, 65.0, 8.5], nbt)
                        .unwrap()
                    else {
                        panic!("the summon answers the item");
                    };
                    let key = resolve_entity_key(&lp.common.lv.store, item).unwrap();
                    let stack = &lp.common.lv.bodies.items.get(key).unwrap().stack;
                    let engine = stack.data().unwrap().shared().get(ENGINE).unwrap().clone();

                    let player = mod_api::Players::server_players(&ServerAtRef { g: game, lp })
                        .into_iter()
                        .find(|player| player.uuid() == u128::from(GUEST))
                        .unwrap();
                    let stone = mod_api::__private::item_key("minecraft:stone").unwrap();
                    let mut other = ItemStack::new(stone, 1).unwrap();
                    other.set(&Engine, 99).unwrap();
                    player
                        .set_inventory_slot(&mut ServerAt { g: game, lp }, 9, Some(other))
                        .unwrap();
                    let set_energy = |host: &mut ServerAt<'_, '_>, energy| {
                        engine.mutate(host, &Engine, |now| *now = energy).unwrap();
                    };
                    test(game, lp, item, &set_energy, &packets);
                });
            });
        });
    });
}

fn open_world(game: &mut crate::game::ServerGame<'_>, lp: &mut ServerTurn) {
    let staged = stage(game, lp, false);
    game.open_world_tables(lp, staged).unwrap();
}

fn stage(
    game: &mut crate::game::ServerGame<'_>,
    lp: &mut ServerTurn,
    reload: bool,
) -> crate::game::server_side::condition_reload_state::StagedWorldTables {
    let root = game.options.resources.clone();
    let world = std::env::temp_dir().join("sunrise-encoder-cache-world");
    let packs = crate::game::server_side::functions::pack_stack(
        &world,
        &root,
        &sunrise_assets::resource_source::ResourceSource::directory(root.clone()),
        &Default::default(),
        false,
        &[],
        &[],
    );
    game.stage_world_tables(lp, &packs, reload, &root).unwrap()
}

/// The first save writes the value as it is. After it every save and `/data` read of an equal key
/// writes that form, another stack's included, through a reload until another world opens.
#[test]
#[ignore = "daily"]
fn saves_and_data_reads_reuse_the_first_encoding_until_another_world_opens() {
    with_an_engine(&by_serial(), |game, lp, item, set_energy| {
        set_energy(&mut ServerAt { g: game, lp }, 20);
        assert_eq!(read(game, lp, item), (20, 20, 20));
        set_energy(&mut ServerAt { g: game, lp }, 30);
        assert_eq!(read(game, lp, item), (20, 20, 20));
        game.server.world_tables.0 = stage(game, lp, true).tables;
        game.load_server_loot();
        assert_eq!(read(game, lp, item), (20, 20, 20), "reloaded");
        open_world(game, lp);
        assert_eq!(read(game, lp, item), (30, 30, 30));
    });
}

#[test]
#[ignore = "daily"]
fn saves_and_data_reads_of_a_component_that_did_not_opt_in_write_its_value() {
    with_an_engine(&[], |game, lp, item, set_energy| {
        assert_eq!(read(game, lp, item), (10, 10, 99));
        set_energy(&mut ServerAt { g: game, lp }, 20);
        assert_eq!(read(game, lp, item), (20, 20, 99));
        assert_eq!(game.common.res.items().encoder_cache().len(), 0);
    });
}

fn by_serial() -> [(&'static str, EncodingKey); 1] {
    [(ENGINE, EncodingKey::fields(["serial"]))]
}

fn energy_of(stack: &sunrise_items::items::ItemStack) -> i32 {
    let value = stack.data().unwrap().value(ENGINE).unwrap().into_owned();
    mod_api::Component::decode(&Engine, &value).unwrap()
}

/// A decorated pot's slot is a live stack in Java: what was saved as 10 and is 30 comes out as 30, and another stack of its serial as itself.
#[test]
#[ignore = "daily"]
fn a_decorated_pot_holds_its_stack_as_it_is() {
    with_an_engine(&by_serial(), |game, lp, item, set_energy| {
        assert_eq!(read(game, lp, item), (10, 10, 10));
        let entries = game.common.res.items().encoder_cache().len();
        set_energy(&mut ServerAt { g: game, lp }, 30);
        let key = resolve_entity_key(&lp.common.lv.store, item).unwrap();
        let engine = lp.common.lv.bodies.items.get(key).unwrap().stack.clone();
        let mut other = engine.clone();
        let own = mod_api::Component::encode(&Engine, 99);
        other.data_mut().set_other(ENGINE, Some(own));

        let at = [4, 65, 4];
        let pot = (game.pack.assets.registry).default_state("minecraft:decorated_pot");
        let pot = pot.unwrap();
        lp.common.lv.world.set(at[0], at[1], at[2], pot).unwrap();
        let pos = (at[0], at[1], at[2]);
        for (stack, energy) in [(&engine, 30), (&other, 99)] {
            let used = game.as_player(lp, GUEST, |game, lp| {
                lp.common.pl.inventory[lp.common.pl.selected] = Some(stack.clone());
                let branch = sunrise_world::level::UseBranch::ItemOn;
                game.use_decorated_pot(lp, at, pot, Some(stack), branch)
            });
            assert_eq!(used, Some(Some(mod_api::InteractionResult::Success)));
            let by_hand = game.pot_take_one(lp, pos).unwrap();
            assert_eq!(energy_of(&by_hand), energy, "by hand");
            game.pot_put_back(lp, pos, stack.clone());
            let by_hopper = game.pot_take_one(lp, pos).unwrap();
            assert_eq!(energy_of(&by_hopper), energy, "by a hopper");
            assert!(game.pot_take_one(lp, pos).is_none());
        }
        assert_eq!(game.common.res.items().encoder_cache().len(), entries);
    });
}

/// A box broken in Creative and a box picked with its data hold its stacks, not a save of them.
#[test]
#[ignore = "daily"]
fn a_boxs_item_holds_its_stacks_as_they_are() {
    use sunrise_gameplay_common::game::block_items::BlockItemsGameExt1 as _;
    use sunrise_items::items::ItemStack;
    with_an_engine(&by_serial(), |game, lp, item, set_energy| {
        assert_eq!(read(game, lp, item), (10, 10, 10));
        set_energy(&mut ServerAt { g: game, lp }, 30);
        let key = resolve_entity_key(&lp.common.lv.store, item).unwrap();
        let engine = lp.common.lv.bodies.items.get(key).unwrap().stack.clone();

        let at = [4, 65, 4];
        let shulker = (game.pack.assets.registry).default_state("minecraft:shulker_box");
        let shulker = shulker.unwrap();
        lp.common
            .lv
            .world
            .set(at[0], at[1], at[2], shulker)
            .unwrap();
        let mut slots = sunrise_level::containers::ItemContainer::empty(
            sunrise_level::containers::ItemContainerKind::ShulkerBox,
        );
        slots[0] = Some(engine);
        let entity = sunrise_level::containers::BlockEntity::Chest(slots);
        let pos = (at[0], at[1], at[2]);
        lp.common.lv.world.block_entities.insert(pos, entity);
        let held = |stack: &ItemStack| {
            let all = sunrise_items::item_data::component_snapshot(stack).unwrap();
            let Some(Tag::List(slots)) = all.get("minecraft:container") else {
                panic!("no container: {all:?}");
            };
            energy(slots[0].get("item").unwrap())
        };

        let picked = game.picked_stack(lp, at, true).unwrap();
        assert_eq!(held(&picked), 30, "picked");
        assert_eq!(read(game, lp, item), (10, 10, 10), "saved as before");
        game.drop_creative_shulker(lp, at);
        let dropped = (lp.common.lv.bodies.items.iter())
            .map(|(_, item)| &item.stack)
            .find(|stack| *stack.item == *"minecraft:shulker_box")
            .expect("the box drops");
        assert_eq!(held(dropped), 30, "dropped");
    });
}

fn name_engine_in_commands(game: &mut crate::game::ServerGame<'_>) {
    game.build_registries();
    let known = &mut game.common.ui.registries;
    known.persistent_components.push(ENGINE.to_owned());
    let types = known
        .by_registry
        .entry("minecraft:data_component_type".into());
    types.or_default().ids.push(ENGINE.to_owned());
}

/// `/setblock` and `/fill` with a tag, on the block that is already there.
#[test]
#[ignore = "daily"]
fn a_block_command_loads_a_changed_value_of_an_equal_encoder_cache_key() {
    with_an_engine(&by_serial(), |game, lp, _, _| {
        name_engine_in_commands(game);
        let place = |game: &mut crate::game::ServerGame<'_>, lp: &mut ServerTurn, energy| {
            let tag = format!(
                r#"{{Items:[{{Slot:0b,id:"minecraft:stone",count:1,components:{{"{ENGINE}":{{serial:1,energy:{energy}}}}}}}]}}"#
            );
            let changed = game.load_block_entity_nbt(lp, [4, 65, 4], &tag);
            let Some(sunrise_level::containers::BlockEntity::Chest(slots)) =
                lp.common.lv.world.block_entities.get(&(4, 65, 4))
            else {
                panic!("no chest");
            };
            (changed, energy_of(slots[0].as_ref().unwrap()))
        };
        let chest = (game.pack.assets.registry).default_state("minecraft:chest");
        let chest = chest.unwrap();
        lp.common.lv.world.set(4, 65, 4, chest).unwrap();
        let empty = sunrise_level::containers::BlockEntity::Chest(vec![None; 27].into());
        lp.common.lv.world.block_entities.insert((4, 65, 4), empty);
        assert_eq!(place(game, lp, 10), (true, 10));
        assert_eq!(place(game, lp, 30), (true, 30));
        assert_eq!(place(game, lp, 30), (false, 30));
    });
}

/// The chat lines sent since the last call, as SNBT.
fn chat(rx: &std::sync::mpsc::Receiver<sunrise_sim::lan::Out>) -> Vec<String> {
    use sunrise_protocol::ids::play::clientbound::SYSTEM_CHAT;
    rx.try_iter()
        .flat_map(|out| match out {
            sunrise_sim::lan::Out::Packet(body) => vec![body],
            sunrise_sim::lan::Out::Packets(bodies) => bodies,
            _ => Vec::new(),
        })
        .filter_map(|body| {
            let mut reader = sunrise_protocol::buf::Reader::new(&body);
            let line = reader.varint().unwrap() == SYSTEM_CHAT;
            line.then(|| sunrise_world::snbt_text::to_snbt(&reader.nbt().unwrap()))
        })
        .collect()
}

/// `/item replace` and `/give` name the stack in their feedback. `HoverEvent.ShowItem` encodes it once the line is sent, so a line that nobody receives leaves the value to the save after it.
#[test]
#[ignore = "daily"]
fn a_stack_named_in_feedback_is_encoded_once_the_line_is_sent() {
    let engine = r#"minecraft:stone[test:engine={serial:1,energy:10}]"#;
    let replace = format!("item replace entity @s hotbar.0 with {engine}");
    let give = format!("give @s {engine}");
    for command in [replace, give] {
        for (sent, saved) in [(true, 10), (false, 30)] {
            with_an_engine_and_packets(&by_serial(), |game, lp, _, _, packets| {
                let rules = &mut game.common.ui.rules;
                let on = sunrise_game_data::gamerules::Value::Bool(sent);
                assert!(rules.set("send_command_feedback", on));
                name_engine_in_commands(game);
                let hotbar = |game: &mut crate::game::ServerGame<'_>, lp: &mut ServerTurn| {
                    let slot = |_: &mut _, lp: &mut ServerTurn| lp.common.pl.inventory[0].clone();
                    game.as_player(lp, GUEST, slot).unwrap()
                };
                game.as_player(lp, GUEST, |_, lp| lp.common.pl.inventory[9] = None);
                let run = |game: &mut crate::game::ServerGame<'_>, lp: &mut ServerTurn| {
                    chat(packets);
                    let told = game.run_guest_command_told(
                        lp,
                        sunrise_gameplay_common::game::lan_actions::GuestCommand {
                            conn: GUEST,
                            command: command.clone(),
                            permission: 4,
                            integrated: false,
                            quiet: false,
                        },
                    );
                    let (ok, lines) = told.unwrap();
                    assert!(ok, "{command}: {lines:?}");
                    chat(packets)
                };
                let entries = |game: &crate::game::ServerGame<'_>| {
                    game.common.res.items().encoder_cache().len()
                };

                let lines = run(game, lp);
                assert_eq!(lines.len(), usize::from(sent), "{lines:?}");
                let shown = lines.iter().all(|line| line.contains("energy:10"));
                assert!(shown, "{lines:?}");
                assert_eq!(entries(game), usize::from(sent), "{command}");
                let stack = hotbar(game, lp).unwrap();
                let shared = stack.data().unwrap().shared().get(ENGINE).unwrap().clone();
                let host = &mut ServerAt { g: game, lp };
                shared.mutate(host, &Engine, |now| *now = 30).unwrap();

                let shown = game.stack_display_name(&stack);
                game.server.admin_feedback.push((shown, None));
                game.send_admin_feedback();
                assert_eq!(entries(game), usize::from(sent), "no operator hears it");

                let guest = game.command_target_nbt(lp, Target::Guest(GUEST)).unwrap();
                let Some(Tag::List(inventory)) = guest.get("Inventory") else {
                    panic!("no inventory: {guest:?}");
                };
                assert_eq!(energy(&inventory[0]), saved, "{command}, sent: {sent}");
                assert_eq!(energy_of(&stack), 30);
            });
        }
    }
}

const STEW: &str = "test:stew";

/// A held stack, whose Java `equals` compares it all and whose `hashCode` leaves the count out. One of 0 is empty and saves as `{}`.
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
            ("id", Tag::String("test:mushrooms".into())),
            ("components", Tag::compound([("hot", Tag::Int(1))])),
            ("count", Tag::Int(count)),
        ])
    }
}

/// Drop a stone that holds a stew of `count` and answer the stew's shared value.
fn drop_stew(
    game: &mut crate::game::ServerGame<'_>,
    lp: &mut ServerTurn,
    count: i32,
) -> mod_api::SharedComponent {
    let nbt = format!(
        r#"{{Item:{{id:"minecraft:stone",count:1,components:{{"{STEW}":{{id:"test:mushrooms",components:{{hot:1}},count:{count}}}}}}}}}"#
    );
    let Some(Target::Item(item)) = game
        .summon_with_nbt(lp, "minecraft:item", [8.5, 65.0, 8.5], &nbt)
        .unwrap()
    else {
        panic!("the summon answers the item");
    };
    let key = resolve_entity_key(&lp.common.lv.store, item).unwrap();
    let stack = &lp.common.lv.bodies.items.get(key).unwrap().stack;
    stack.data().unwrap().shared().get(STEW).unwrap().clone()
}

/// The stew counts of the dropped stones, in the order they dropped, as loading their saved chunk reads them.
fn reloaded_counts(game: &mut crate::game::ServerGame<'_>, lp: &mut ServerTurn) -> Vec<i32> {
    let saved = game.entity_chunks(lp, &std::iter::once((0, 0)).collect(), false);
    let items = game.common.res.items();
    saved[0]
        .1
        .iter()
        .filter_map(|entity| sunrise_items::item_nbt::item_from_nbt(entity.get("Item")?, items))
        .map(|stack| {
            let value = stack.data().unwrap().value(STEW).unwrap().into_owned();
            mod_api::Component::decode(&Stew, &value).unwrap()
        })
        .collect()
}

fn set_count(
    game: &mut crate::game::ServerGame<'_>,
    lp: &mut ServerTurn,
    stew: &mod_api::SharedComponent,
    to: i32,
) {
    stew.mutate(&mut ServerAt { g: game, lp }, &Stew, |count| *count = to)
        .unwrap();
}

/// Run `test` in a new world where stews are shared and saved through the encoder cache by `key`.
fn with_stews(
    key: EncodingKey,
    test: impl FnOnce(&mut crate::game::ServerGame<'_>, &mut ServerTurn),
) {
    mod_api::testing::with_shared_components(&[STEW], || {
        with_cached_encodings_for_tests(&[(STEW, key)], || {
            let _publication = sunrise_sim::datapack_net::isolate_server_publication();
            with_uncached_game(|game| {
                game.with_turn(|game, lp| {
                    open_world(game, lp);
                    let chunk = sunrise_level::chunk::Chunk::empty(0, 0);
                    let chunk = std::sync::Arc::new(chunk);
                    lp.common.lv.world.chunks.insert((0, 0), chunk);
                    test(game, lp);
                });
            });
        });
    });
}

/// A stew saved with 4 whose count then falls to 3 in place still saves as 4, and so does another stew of 3 that was never saved before; one of 2 saves as itself, whether it was there all along or came after.
#[test]
#[ignore = "daily"]
fn a_save_finds_an_entry_by_its_first_hash_and_compares_the_value_as_it_is_now() {
    let counts_after = |key: EncodingKey| {
        let mut out = Vec::new();
        with_stews(key, |game, lp| {
            let stew = drop_stew(game, lp, 4);
            drop_stew(game, lp, 2);
            assert_eq!(reloaded_counts(game, lp), [4, 2]);
            set_count(game, lp, &stew, 3);
            drop_stew(game, lp, 3);
            drop_stew(game, lp, 2);
            out = reloaded_counts(game, lp);
            assert_eq!(reloaded_counts(game, lp), out);
        });
        out
    };
    let without_count = EncodingKey::whole_value().hashed_by(["id", "components"]);
    assert_eq!(counts_after(without_count), [4, 2, 4, 2]);
    assert_eq!(counts_after(EncodingKey::whole_value()), [3, 2, 3, 2]);
}

/// A stew saved with 1 and then emptied in place still saves as 1 where its hash was made at its creation; one emptied before any save, or with a live hash, saves empty.
#[test]
#[ignore = "daily"]
fn a_save_finds_an_emptied_value_by_the_hash_of_its_creation() {
    let emptied = |key: EncodingKey, saved_first: bool| {
        let mut out = Vec::new();
        with_stews(key, |game, lp| {
            let stew = drop_stew(game, lp, 1);
            if saved_first {
                assert_eq!(reloaded_counts(game, lp), [1]);
            }
            set_count(game, lp, &stew, 0);
            out = reloaded_counts(game, lp);
        });
        out
    };
    let live = || EncodingKey::whole_value().hashed_by(["id", "components"]);
    assert_eq!(emptied(live().hashed_at_creation(), true), [1]);
    assert_eq!(emptied(live().hashed_at_creation(), false), [0]);
    assert_eq!(emptied(live(), true), [0]);
}
