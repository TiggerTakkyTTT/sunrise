//! A component registered with `shared_value`, through real inventories of LAN guests.
use crate::game::native_guest_turn_tests::{
    add_fixture_guest_listening, with_guests, with_guests_at,
};
use crate::game::server_side::{ServerAt, ServerAtRef, ServerTurn, players::ServerPlayers};
use mod_api::{HostTransaction, ItemPlace, ItemStack, PlayerRef, ServerHost, Tag};
use sunrise_protocol::packets::play::Clientbound;

const GUEST: u32 = 14;
const CHARGE: &str = "test:charge";

struct Charge;
impl mod_api::Component for Charge {
    type Value = i32;
    fn id(&self) -> &str {
        CHARGE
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

/// Run a guest's tick sync and take the inventory slots it was sent.
fn sent(
    game: &mut crate::game::ServerGame<'_>,
    lp: &mut crate::game::server_side::ServerTurn,
    rx: &std::sync::mpsc::Receiver<sunrise_sim::lan::Out>,
) -> Vec<i16> {
    let level = lp.lv.hub_level();
    let hub = &mut game.server.lan.as_mut().unwrap().hub;
    let mut players = ServerPlayers::new(&mut game.server.players, &mut lp.common.pl, &mut lp.pl);
    hub.sync_guest_after_tick(level, GUEST, &mut players);
    rx.try_iter()
        .flat_map(|out| match out {
            sunrise_sim::lan::Out::Packet(body) => vec![body],
            sunrise_sim::lan::Out::Packets(bodies) => bodies,
            _ => Vec::new(),
        })
        .filter_map(|body| {
            let mut reader = sunrise_protocol::buf::Reader::new(&body);
            let id = reader.varint().unwrap();
            match Clientbound::decode(id, reader.rest()) {
                Ok(Clientbound::ContainerSetSlot(set)) => Some(set.slot),
                _ => None,
            }
        })
        .collect()
}

fn charge(host: &ServerAtRef<'_, '_>, player: PlayerRef, slot: u32) -> Option<i32> {
    player.with_inventory(host, |view| view.get(slot)?.get(&Charge))?
}

/// A mod changes the value through the slot's handle: every stack sharing it reads the change,
/// and no slot is sent until the component is set anew.
#[test]
#[ignore = "daily"]
fn a_mod_changes_a_shared_value_in_place_and_sends_no_slot_until_it_is_set_anew() {
    mod_api::testing::with_shared_components(&[CHARGE], || {
        with_guests(|game| {
            let rx = add_fixture_guest_listening(game, GUEST);
            game.with_turn(|game, lp| {
                let player = mod_api::Players::server_players(&ServerAtRef { g: game, lp })
                    .into_iter()
                    .find(|player| player.uuid() == u128::from(GUEST))
                    .unwrap();
                let key = mod_api::__private::item_key("minecraft:stone").unwrap();
                let mut stack = ItemStack::new(key, 5).unwrap();
                stack.set(&Charge, 1).unwrap();
                sent(game, lp, &rx);
                for slot in [10, 11] {
                    let mut host = ServerAt { g: game, lp };
                    player
                        .set_inventory_slot(&mut host, slot, Some(stack.clone()))
                        .unwrap();
                }
                assert_eq!(sent(game, lp, &rx), [10, 11]);

                let read = ServerAtRef { g: game, lp };
                let shared = player
                    .with_inventory(&read, |view| view.get(10)?.shared(&Charge))
                    .flatten()
                    .expect("the slot's shared value");
                shared
                    .mutate(&mut ServerAt { g: game, lp }, &Charge, |charge| *charge = 2)
                    .unwrap();
                let read = ServerAtRef { g: game, lp };
                for slot in [10, 11] {
                    assert_eq!(charge(&read, player, slot), Some(2), "slot {slot}");
                }
                assert_eq!(stack.get(&Charge), Some(2));
                assert!(sent(game, lp, &rx).is_empty());

                let place = ItemPlace::PlayerSlot {
                    player: u128::from(GUEST),
                    slot: 10,
                };
                let host: &mut dyn ServerHost = &mut ServerAt { g: game, lp };
                host.transaction(|host, tx| {
                    place.edit(host, tx, |editor| editor.set(&Charge, 3).unwrap())
                })
                .unwrap();
                assert_eq!(sent(game, lp, &rx), [10]);
                let read = ServerAtRef { g: game, lp };
                assert_eq!(charge(&read, player, 10), Some(3));
                assert_eq!(charge(&read, player, 11), Some(2), "it kept the old value");
            });
        });
    });
}

/// `Container.setItem` stores the stack it is given, so a later change of that stack's value shows in the slot even where the slot held an equal one.
#[test]
#[ignore = "daily"]
fn a_slot_takes_the_shared_value_of_an_equal_stack_written_to_it() {
    use crate::game::server_side::native_hooks_server::block_entity_tick::ResidentBlockEntityAccess;
    use sunrise_level::containers::{BlockEntity, ModBlockEntity, ModContainer};
    const AT: (i32, i32, i32) = (4, 65, 4);
    mod_api::testing::with_shared_components(&[CHARGE], || {
        with_guests(|game| {
            game.with_turn(|game, lp| {
                let chunk = std::sync::Arc::new(sunrise_level::chunk::Chunk::empty(0, 0));
                let world = &mut lp.common.lv.world;
                world.chunks.insert((0, 0), chunk);
                let barrel = game.pack.assets.registry.default_state("minecraft:barrel");
                let barrel = barrel.unwrap();
                world.set(AT.0, AT.1, AT.2, barrel).unwrap();
                let machine = ModBlockEntity::new("test:machine".into(), Default::default());
                let machine = BlockEntity::Mod(Box::new(machine));
                world.block_entities.insert(AT, machine);
                let slots = ModContainer {
                    slots: 1,
                    ..Default::default()
                };
                let containers = [(barrel.0, std::sync::Arc::new(slots))];
                world
                    .block_entities
                    .set_mod_containers(containers.into_iter().collect());

                let key = mod_api::__private::item_key("minecraft:stone").unwrap();
                let stone = || {
                    let mut stack = ItemStack::new(key, 1).unwrap();
                    stack.set(&Charge, 1).unwrap();
                    stack
                };
                let (entity, state) = game.resident_block_entity_target(lp, AT).unwrap();
                for through_the_handle in [true, false] {
                    let mut write = |stack: ItemStack| {
                        if through_the_handle {
                            let host: &mut dyn ServerHost = &mut ServerAt { g: game, lp };
                            let write = host.transaction(|host, tx| {
                                entity.set_item_slot(host, tx, 0, Some(stack))
                            });
                            return write.unwrap();
                        }
                        let mut access =
                            ResidentBlockEntityAccess::for_handle(lp, game, entity, state);
                        mod_api::BlockEntityScope::new(&mut access)
                            .with_view(|mut view| view.set_item_slot(0, Some(stack)))
                            .unwrap()
                            .unwrap()
                    };
                    let (first, second) = (stone(), stone());
                    assert!(write(first.clone()));
                    assert!(!write(first), "the slot holds that very value");
                    assert!(write(second.clone()), "handle: {through_the_handle}");
                    let host = &mut ServerAt { g: game, lp };
                    let shared = second.shared(&Charge).unwrap();
                    shared.mutate(host, &Charge, |charge| *charge = 7).unwrap();
                    let Some(BlockEntity::Mod(machine)) =
                        lp.common.lv.world.block_entities.get(&AT)
                    else {
                        panic!("no machine");
                    };
                    let held = machine.items[0].as_ref().unwrap();
                    let value = held.data().unwrap().value(CHARGE).unwrap();
                    assert_eq!(*value, Tag::Int(7), "handle: {through_the_handle}");
                }
            });
        });
    });
}

/// What the quick move part below does with the stack it is lent.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Move {
    Nothing,
    ChangeInPlace,
    TakeOne,
    SetAnew,
    TakeOneAndSetAnew,
    TakeAll,
    /// Leaves the lent stack and writes an equal one of its own to the clicked slot.
    WriteTheSlot,
}
thread_local! {
    static MOVE: std::cell::Cell<Move> = const { std::cell::Cell::new(Move::Nothing) };
    /// The shared value of the stack the part left.
    static LEFT: std::cell::RefCell<Option<mod_api::SharedComponent>> =
        const { std::cell::RefCell::new(None) };
}

struct QuickMovePart;
#[mod_api::sunrise_part]
impl mod_api::BlockPart for QuickMovePart {}
#[mod_api::sunrise_part]
impl mod_api::BlockEntityPart for QuickMovePart {
    fn menu_quick_move(&self, event: &mut mod_api::MenuQuickMoveEvent<'_>) -> mod_api::Flow {
        let act = MOVE.get();
        let stack = event.stack.as_mut().unwrap();
        if matches!(act, Move::TakeOne | Move::TakeOneAndSetAnew) {
            stack.set_count(stack.count() - 1).unwrap();
        }
        if matches!(act, Move::SetAnew | Move::TakeOneAndSetAnew) {
            stack.set(&Charge, 1).unwrap();
        }
        let shared = stack.shared(&Charge).unwrap();
        LEFT.set(Some(shared.clone()));
        match act {
            Move::ChangeInPlace => shared
                .mutate(event.subject.host(), &Charge, |charge| *charge = 7)
                .unwrap(),
            Move::TakeAll => *event.stack = None,
            Move::WriteTheSlot => {
                let mut own = stack.clone();
                own.set(&Charge, 1).unwrap();
                let slot = u32::try_from(event.slot).unwrap();
                let written = event
                    .subject
                    .with_view(|mut entity| entity.set_item_slot(slot, Some(own)));
                assert!(written.unwrap().unwrap());
            }
            _ => {}
        }
        mod_api::Flow::Cancel
    }
}
struct QuickMoveListener;
#[mod_api::__subscriptions]
impl mod_api::Hooks for QuickMoveListener {
    fn register(&self, r: &mut dyn mod_api::Registrar, _: &mod_api::RegistrationContext) {
        let kind = r.block_entity_type("box").blocks(&[]).build();
        r.block_entity_part(&kind, QuickMovePart).unwrap();
    }
}

/// `quickMoveStack` edits the clicked slot's own stack, so a component set anew stays in it.
#[test]
#[ignore = "daily"]
fn a_quick_move_leaves_the_clicked_slot_the_shared_value_the_mod_set() {
    use crate::game::slot_rules_tests::{open_live_rules_fixture, with_mods};
    use sunrise_gameplay_common::game::api_values::TryIntoEngine as _;
    use sunrise_level::containers::{BlockEntity, ModCrafting, ModLinks, ModMenuType};
    const VIEWER: u32 = 12;
    const BOX: (i32, i32, i32) = (1, 64, 1);
    const LINKED: (i32, i32, i32) = (1, 64, 2);
    const OWN_SLOT: i16 = 0;
    const LINKED_SLOT: i16 = 1;
    const RESULT_SLOT: i16 = 6;
    /// The first main slot of the inventory, after the menu's nine.
    const PLAYER_SLOT: i16 = 9;
    let menu_type: &'static ModMenuType = Box::leak(Box::new(ModMenuType {
        id: "minecraft:generic_9x1",
        owner: "test",
        slots: 9,
        player_inventory: true,
        player_equipment: false,
        data_slots: 0,
        owned_slots: None,
        results: Vec::new(),
        inputs: Vec::new(),
        crafting: Some(ModCrafting {
            grid: 2,
            size: 2,
            result: RESULT_SLOT as usize,
        }),
        links: Some(ModLinks { from: 1, count: 1 }),
    }));
    let test = |game: &mut crate::game::ServerGame<'_>, lp: &mut ServerTurn| {
        let key = mod_api::__private::item_key("minecraft:stone").unwrap();
        open_live_rules_fixture(game, lp, menu_type, vec![None; 9]);
        let chest = BlockEntity::Chest(vec![None].into());
        lp.common.lv.world.block_entities.insert(LINKED, chest);
        let hub = &mut game.server.lan.as_mut().unwrap().hub;
        let window = hub
            .update_guest(VIEWER, |guest| {
                let menu = guest.menu.as_mut().unwrap();
                menu.links.push(LINKED);
                menu.window
            })
            .unwrap();
        let mut run = |slot: i16, act: Move| {
            let case = format!("slot {slot}, {act:?}");
            let mut stack = ItemStack::new(key, 5).unwrap();
            stack.set(&Charge, 1).unwrap();
            let clicked = stack.try_into_engine(game.common.res.items()).unwrap();
            let entities = &mut lp.common.lv.world.block_entities;
            let host = game.server.lan.as_mut().unwrap();
            let put = Some(clicked.clone());
            match slot {
                PLAYER_SLOT => {
                    let record = game.server.players.by_conn_mut(host, VIEWER).unwrap();
                    record.common.inventory[9] = put;
                }
                RESULT_SLOT => {
                    let craft = sunrise_sim::lan::menu::ModCraft {
                        grid: vec![None; 4],
                        result: put,
                    };
                    let shown = host.hub.update_guest(VIEWER, |guest| {
                        guest.menu.as_mut().unwrap().craft = Some(craft);
                    });
                    shown.unwrap();
                }
                _ => {
                    let at = if slot == LINKED_SLOT { LINKED } else { BOX };
                    *entities.get_mut(&at).unwrap().slot_mut(0).unwrap() = put;
                }
            }
            MOVE.set(act);
            let click = sunrise_protocol::packets::play::ContainerClick {
                container: window,
                state: 0,
                slot,
                button: 0,
                input: 1,
                changed: Vec::new(),
                carried: None,
            };
            let taken = game.lan_machine_click(lp, VIEWER, &click);
            assert_eq!(taken, Some(act != Move::WriteTheSlot), "{case}");

            let entities = &lp.common.lv.world.block_entities;
            let host = game.server.lan.as_ref().unwrap();
            let held = match slot {
                PLAYER_SLOT => {
                    let record = game.server.players.by_conn_mut(host, VIEWER).unwrap();
                    record.common.inventory[9].clone()
                }
                RESULT_SLOT => {
                    let menu = host.hub.guest(VIEWER).unwrap().menu.as_ref().unwrap();
                    menu.craft.as_ref().unwrap().result.clone()
                }
                _ => {
                    let at = if slot == LINKED_SLOT { LINKED } else { BOX };
                    entities.get(&at).unwrap().slots()[0].clone()
                }
            };
            if act == Move::TakeAll {
                assert_eq!(held, None, "{case}");
                return;
            }
            let held = held.unwrap_or_else(|| panic!("{case}: the slot is empty"));
            let took = matches!(act, Move::TakeOne | Move::TakeOneAndSetAnew);
            assert_eq!(held.count, if took { 4 } else { 5 }, "{case}");
            let value = held.data().unwrap().shared().get(CHARGE).unwrap();
            let charge = if act == Move::ChangeInPlace { 7 } else { 1 };
            assert_eq!(value.value(), Tag::Int(charge), "{case}");
            assert!(
                value.is_same(&LEFT.take().unwrap()),
                "{case}: another value"
            );
            let anew = matches!(act, Move::SetAnew | Move::TakeOneAndSetAnew);
            assert_eq!(held.same_shared(&clicked), !anew, "{case}");
        };
        for slot in [OWN_SLOT, LINKED_SLOT, RESULT_SLOT, PLAYER_SLOT] {
            for act in [
                Move::Nothing,
                Move::ChangeInPlace,
                Move::TakeOne,
                Move::SetAnew,
                Move::TakeOneAndSetAnew,
                Move::TakeAll,
            ] {
                run(slot, act);
            }
        }
        // The slot no longer holds the clicked stack: the move is refused and its write undone.
        run(OWN_SLOT, Move::WriteTheSlot);
    };
    let mods = vec![mod_api::ModEntry::new("test", Box::new(QuickMoveListener))];
    mod_api::testing::with_shared_components(&[CHARGE], || {
        let root = crate::prepared_test_root::prepared_root(&[]);
        with_mods(mods, || with_guests_at(root, |game| game.with_turn(test)));
    });
}

/// The hook that lends the stack below, by the place its answer goes to.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Lent {
    Cursor,
    UsedHand,
    MainHand,
    OffHand,
    GroundItem,
}
thread_local! {
    static LENT: std::cell::Cell<Lent> = const { std::cell::Cell::new(Lent::Cursor) };
}

/// Do what [`MOVE`] says with a lent stack, if it is [`LENT`]'s.
fn hand_back(lent: Lent, stack: &mut Option<ItemStack>) {
    if LENT.get() != lent {
        return;
    }
    let stack = stack.as_mut().unwrap();
    if MOVE.get() == Move::SetAnew {
        stack.set(&Charge, 1).unwrap();
    }
    LEFT.set(stack.shared(&Charge));
}

struct HandBack;
#[mod_api::sunrise_part]
impl mod_api::MenuPart for HandBack {
    fn menu_button_valid(
        &self,
        _: &dyn mod_api::Host,
        _: &mut mod_api::MenuButtonValidEvent<'_>,
    ) -> mod_api::Flow {
        mod_api::Flow::Cancel
    }
    fn menu_button(&self, event: &mut mod_api::MenuButtonEvent<'_>) {
        hand_back(Lent::Cursor, event.carried);
    }
}
#[mod_api::__subscriptions]
impl mod_api::Hooks for HandBack {
    fn register(&self, r: &mut dyn mod_api::Registrar, _: &mod_api::RegistrationContext) {
        r.menu_part("test:box", HandBack);
    }
    fn living_entity_use_item_finish(
        &self,
        _: mod_api::HostSide,
        event: &mut mod_api::LivingEntityUseItemFinishEvent<'_>,
    ) {
        hand_back(Lent::UsedHand, event.result);
    }
    fn player_swap_hands(
        &self,
        _: &mut dyn ServerHost,
        event: &mut mod_api::PlayerSwapHandsEvent<'_>,
    ) -> mod_api::Flow {
        hand_back(Lent::MainHand, event.to_main_hand);
        hand_back(Lent::OffHand, event.to_off_hand);
        mod_api::Flow::Continue
    }
    fn item_picked_up_post(
        &self,
        _: &mut dyn ServerHost,
        event: &mut mod_api::ItemPickedUpPostEvent<'_>,
    ) {
        hand_back(Lent::GroundItem, event.remaining);
    }
}

/// Vanilla lends a listener the stack itself, so a component it sets anew stays in it.
#[test]
#[ignore = "daily"]
fn a_hook_hands_back_the_shared_value_the_mod_set() {
    use crate::game::slot_rules_tests::{open_live_rules_fixture, with_mods};
    use sunrise_gameplay_common::game::api_values::TryIntoEngine as _;
    use sunrise_items::items::ItemStack as EngineStack;
    use sunrise_level::containers::ModMenuType;
    const PLAYER: u32 = 12;
    let menu_type: &'static ModMenuType = Box::leak(Box::new(ModMenuType {
        id: "test:box",
        owner: "test",
        slots: 9,
        player_inventory: true,
        player_equipment: false,
        data_slots: 0,
        owned_slots: None,
        results: Vec::new(),
        inputs: Vec::new(),
        crafting: None,
        links: None,
    }));
    let test = |game: &mut crate::game::ServerGame<'_>, lp: &mut ServerTurn| {
        crate::game::native_guest_turn_tests::register_test_menu(game, lp, "test:box");
        open_live_rules_fixture(game, lp, menu_type, vec![None; 9]);
        let hub = &game.server.lan.as_ref().unwrap().hub;
        let window = hub.guest(PLAYER).unwrap().menu.as_ref().unwrap().window;
        let key = mod_api::__private::item_key("minecraft:stone").unwrap();
        let mut wrong = Vec::new();
        for lent in [
            Lent::Cursor,
            Lent::UsedHand,
            Lent::MainHand,
            Lent::OffHand,
            Lent::GroundItem,
        ] {
            for act in [Move::Nothing, Move::SetAnew] {
                let case = format!("{lent:?}, {act:?}");
                let mut stack = ItemStack::new(key, 5).unwrap();
                stack.set(&Charge, 1).unwrap();
                let before = stack.try_into_engine(game.common.res.items()).unwrap();
                LENT.set(lent);
                MOVE.set(act);
                LEFT.set(None);
                let held: Option<EngineStack> = match lent {
                    Lent::Cursor => {
                        let host = game.server.lan.as_ref().unwrap();
                        let record = game.server.players.by_conn_mut(host, PLAYER).unwrap();
                        record.common.carried = Some(before.clone());
                        game.lan_station_button(lp, PLAYER, window, 1);
                        let host = game.server.lan.as_ref().unwrap();
                        let record = game.server.players.by_conn_mut(host, PLAYER).unwrap();
                        record.common.carried.take()
                    }
                    Lent::UsedHand => game
                        .as_player(lp, PLAYER, |game, lp| {
                            game.common.hand = mod_api::Hand::Main;
                            *game.common.held_mut(&mut lp.common) = Some(before.clone());
                            game.use_item_finished(lp, &before);
                            game.common.held_mut(&mut lp.common).take()
                        })
                        .unwrap(),
                    Lent::MainHand | Lent::OffHand => game
                        .as_player(lp, PLAYER, |game, lp| {
                            let (mut main, mut off) = (Some(before.clone()), Some(before.clone()));
                            let uuid = u128::from(PLAYER);
                            game.native_player_swap_hands(
                                lp, uuid, "", &mut main, &mut off, &mut false,
                            );
                            let (held, other) = match lent {
                                Lent::MainHand => (main, off),
                                _ => (off, main),
                            };
                            assert!(other.unwrap().same_shared(&before), "{case}: other hand");
                            held
                        })
                        .unwrap(),
                    Lent::GroundItem => {
                        let host = game.server.lan.as_ref().unwrap();
                        let record = game.server.players.by_conn_mut(host, PLAYER).unwrap();
                        let dirt = Some(EngineStack::new("minecraft:dirt", 64));
                        record.common.inventory.fill(dirt.clone());
                        record.common.offhand = dirt;
                        let mut room_for_two = before.clone();
                        room_for_two.count = 62;
                        record.common.inventory[0] = Some(room_for_two);
                        game.spawn_item(lp, before.clone(), [3.0, 64.0, 5.0], [0.0; 3], 0);
                        let bodies = &lp.common.lv.bodies.items;
                        let (item, _) = bodies.iter().next().unwrap();
                        let id = lp.common.lv.store.base(item).unwrap().id.get();
                        let mut taken = Vec::new();
                        let uuid = sunrise_sim::lan::playerdata::uuid_ints(u128::from(PLAYER));
                        game.native_guest_pickup(lp, PLAYER, id, uuid, &mut taken);
                        assert_eq!(taken, [(id, 2)], "{case}");
                        let left = lp.common.lv.bodies.items.get(item).unwrap().stack.clone();
                        assert_eq!(left.count, 3, "{case}");
                        game.remove_dropped(lp, item);
                        Some(left)
                    }
                };
                let held = held.unwrap_or_else(|| panic!("{case}: nothing is held"));
                let value = held.data().unwrap().shared().get(CHARGE).unwrap();
                let left = LEFT.take().unwrap_or_else(|| panic!("{case}: not asked"));
                if !value.is_same(&left) || held.same_shared(&before) != (act == Move::Nothing) {
                    wrong.push(case);
                }
            }
        }
        assert!(wrong.is_empty(), "another value: {wrong:?}");
    };
    let mods = vec![mod_api::ModEntry::new("test", Box::new(HandBack))];
    mod_api::testing::with_shared_components(&[CHARGE], || {
        let root = crate::prepared_test_root::prepared_root(&[]);
        with_mods(mods, || {
            mod_api::__private::install_content_owners([], [], [], [("test:box", "test")]);
            with_guests_at(root, |game| game.with_turn(test));
        });
    });
}
