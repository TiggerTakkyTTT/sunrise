//! The item rules a container entity's part answers, for each engine path that moves an item in
//! or out of a cart or a chest boat. The expected asks and moves are `HopperBlockEntity`'s,
//! `DropperBlock`'s and `CrafterBlock`'s, for an entity overriding `Container`'s two rules.
use super::mod_minecart_tests::{FILES, clear, ground, only_cart};
use mod_api::{
    AttachmentHolder, ENTITY_AUTOMATION, ENTITY_ITEMS, EntityCanPlaceItemEvent,
    EntityCanTakeItemEvent, EntityPart, EntityRef, Host, HostTransaction as _, ItemResource,
    ModEntry, Mods, Registrar, RegistrationContext,
};
use std::sync::{Arc, Mutex};
use sunrise_core::{geometry::Direction, position::BlockPos};
use sunrise_gameplay::game::ServerGame;
use sunrise_gameplay::game::server_side::{ServerAt, ServerTurn};
use sunrise_gameplay_common::game::{Dim, tables::WorldTablesExt as _};
use sunrise_items::items::ItemStack;
use sunrise_level::containers::BlockEntity;
use sunrise_sim::store::key::EntityKey;

const ABOVE: (i32, i32, i32) = (5, 201, 5);
const BELOW: (i32, i32, i32) = (5, 199, 5);

/// What the item rules were asked, and their answers: `minecraft:dirt` and `minecraft:oak_planks`
/// never go in, nothing goes in slot 0, slot 1 keeps what it holds, and a taker already holding
/// dirt gets nothing.
#[derive(Clone, Default)]
struct Rules {
    asked: Arc<Mutex<Vec<String>>>,
    /// Where the entity was at each ask.
    at: Arc<Mutex<Vec<[f64; 3]>>>,
}

impl Rules {
    fn asked(&self) -> Vec<String> {
        std::mem::take(&mut self.asked.lock().unwrap())
    }
    fn at(&self) -> Vec<[f64; 3]> {
        std::mem::take(&mut self.at.lock().unwrap())
    }
    fn hear(&self, host: &dyn Host, ask: String, entity: EntityRef, held: usize) {
        let kind = entity.kind(host).unwrap().id(host).unwrap();
        let ask = format!("{ask} of {held} in {}", kind.as_str());
        self.asked.lock().unwrap().push(ask);
        self.at.lock().unwrap().push(entity.position(host).unwrap());
    }
}

fn key(id: &str) -> mod_api::ItemKey {
    mod_api::__private::item_key(id).unwrap()
}

fn resource(id: &str) -> ItemResource {
    ItemResource::of(&mod_api::ItemStack::of(key(id)))
}

#[mod_api::sunrise_part]
impl EntityPart for Rules {
    fn entity_can_place_item(
        &self,
        host: &dyn Host,
        event: &mut EntityCanPlaceItemEvent<'_>,
    ) -> Option<bool> {
        self.hear(
            host,
            format!("place {} {:?}", event.slot, event.face),
            event.entity,
            event.items.iter().count(),
        );
        let refused = ["minecraft:dirt", "minecraft:oak_planks"].map(key);
        (event.slot == 0 || refused.contains(&event.stack.item())).then_some(false)
    }
    fn entity_can_take_item(
        &self,
        host: &dyn Host,
        event: &mut EntityCanTakeItemEvent<'_>,
    ) -> Option<bool> {
        let resident = event.items.get(event.slot as u32).unwrap();
        assert_eq!(
            (resident.item(), resident.count()),
            (event.stack.item(), event.stack.count())
        );
        let into = event.into.as_ref().map(|into| match into.holder {
            AttachmentHolder::BlockEntity(block) => format!("{:?}", block.position(host).unwrap()),
            AttachmentHolder::Entity(entity) => {
                let kind = entity.kind(host).unwrap().id(host).unwrap();
                kind.as_str().to_owned()
            }
            other => panic!("{other:?} takes no items"),
        });
        self.hear(
            host,
            format!("take {} {:?} into {into:?}", event.slot, event.face),
            event.entity,
            event.items.iter().count(),
        );
        let full = event.into.as_ref().is_some_and(|into| {
            into.items
                .iter()
                .any(|(_, held)| held.item() == key("minecraft:dirt"))
        });
        (event.slot == 1 || full).then_some(false)
    }
}

const RULED: [&str; 3] = [
    "ruby:sorter",
    "minecraft:chest_minecart",
    "minecraft:oak_chest_boat",
];

struct RulesMod(Rules);
#[mod_api::__subscriptions]
impl mod_api::Hooks for RulesMod {
    fn register(&self, r: &mut dyn Registrar, _: &RegistrationContext) {
        for kind in RULED {
            r.entity_part(kind, self.0.clone());
        }
    }
}

/// Runs `body` with the rules on the `RULED` entity types.
fn with_rules(test: &str, body: impl FnOnce(&mut ServerGame<'_>, &mut ServerTurn, &Rules)) {
    let test = format!("cut_layout::game::minecarts::entity_item_rules_tests::{test}");
    sunrise_gameplay_common::game::in_own_process(&test, || {
        mod_platform::__private::test_platform::install();
        let rules = Rules::default();
        let mods: Mods = vec![ModEntry::new("rules", Box::new(RulesMod(rules.clone())))].into();
        mod_platform::testing::with_registered_mods(mods, || {
            crate::game::creatures::mod_arrow_tests::with_ruby_game(&FILES, |game| {
                game.with_turn(|game, lp| {
                    game.native_lifecycle
                        .begin_open(Some(mod_api::Authority::IntegratedServer));
                    game.native_level_opened(lp, Dim::Overworld);
                    game.resolve_parts(lp).unwrap();
                    body(game, lp, &rules);
                });
            });
        })
        .unwrap();
    });
}

fn slots(items: &[Option<ItemStack>]) -> Vec<Option<(String, u32)>> {
    items
        .iter()
        .map(|slot| slot.as_ref().map(|s| (s.item.to_string(), s.count)))
        .collect()
}

fn items(lp: &ServerTurn, key: EntityKey) -> Vec<Option<(String, u32)>> {
    slots(&lp.common.lv.bodies.carts.get(key).unwrap().items)
}

fn one(item: &str, count: u32) -> Option<(String, u32)> {
    Some((item.to_owned(), count))
}

fn set_container(lp: &mut ServerTurn, at: (i32, i32, i32), size: usize, held: &[(usize, &str)]) {
    let mut slots = vec![None; size];
    for &(slot, item) in held {
        slots[slot] = Some(ItemStack::new(item, 1));
    }
    let entities = &mut lp.common.lv.world.block_entities;
    entities.insert(at, BlockEntity::Chest(slots.into()));
}

/// How many items the container at `at` holds.
fn held_at(lp: &ServerTurn, at: (i32, i32, i32)) -> u32 {
    let entity = lp.common.lv.world.block_entities.get(&at).unwrap();
    entity.slots().iter().flatten().map(|s| s.count).sum()
}

/// Clears the level and summons the cart `kind` between `ABOVE` and `BELOW`.
fn cart(game: &mut ServerGame<'_>, lp: &mut ServerTurn, kind: &str, items: &str) -> EntityKey {
    clear(game, lp);
    assert!(game.run_command(
        lp,
        &format!("summon {kind} 5.5 200 5.5 {{NoGravity:1b,Items:[{items}]}}")
    ));
    only_cart(lp).1
}

/// Summons a chest boat between `ABOVE` and `BELOW`, in place of any other.
fn boat(game: &mut ServerGame<'_>, lp: &mut ServerTurn, data: &str) -> EntityKey {
    clear(game, lp);
    assert!(game.run_command(
        lp,
        &format!("summon oak_chest_boat 5.5 200 5.5 {{NoGravity:1b{data}}}")
    ));
    let mut boats = lp.common.lv.bodies.boats.iter();
    let (key, _) = boats.next().unwrap();
    assert!(boats.next().is_none());
    key
}

fn boat_items(lp: &ServerTurn, key: EntityKey) -> Vec<Option<(String, u32)>> {
    slots(&lp.common.lv.bodies.boats.get(key).unwrap().items)
}

fn dispense(game: &mut ServerGame<'_>, lp: &mut ServerTurn, (x, y, z): (i32, i32, i32)) {
    let state = lp.common.lv.world.block(x, y, z);
    game.dispense_from(lp, BlockPos::new(x, y, z), state)
        .unwrap();
}

#[test]
#[ignore = "daily"]
fn a_hopper_above_or_below_asks_the_carts_rules_with_its_face() {
    with_rules(
        "a_hopper_above_or_below_asks_the_carts_rules_with_its_face",
        |game, lp, rules| {
            assert!(game.run_command(lp, "setblock 5 201 5 hopper"));
            // `ejectItems` into the cart's top: slot 0 refuses, slot 1 takes it.
            let sorter = cart(game, lp, "ruby:sorter", "");
            set_container(lp, ABOVE, 5, &[(0, "minecraft:stone")]);
            game.tick_hopper(lp, ABOVE);
            assert_eq!(
                rules.asked(),
                [
                    "place 0 Some(Up) of 0 in ruby:sorter",
                    "place 1 Some(Up) of 0 in ruby:sorter"
                ]
            );
            assert_eq!(
                items(lp, sorter),
                [None, one("minecraft:stone", 1), None, None, None]
            );
            assert_eq!(held_at(lp, ABOVE), 0);
            // Refused everywhere, the item stays in the hopper.
            set_container(lp, ABOVE, 5, &[(0, "minecraft:dirt")]);
            lp.lv.hoppers.clear();
            game.tick_hopper(lp, ABOVE);
            assert_eq!(rules.asked().len(), 5);
            assert_eq!(held_at(lp, ABOVE), 1);
            // Vanilla's own cart, and a mod's with no part, admit all and are not asked.
            for kind in ["minecraft:hopper_minecart", "ruby:relay"] {
                let plain = cart(game, lp, kind, "");
                lp.lv.hoppers.clear();
                set_container(lp, ABOVE, 5, &[(0, "minecraft:dirt")]);
                game.tick_hopper(lp, ABOVE);
                assert_eq!(items(lp, plain)[0], one("minecraft:dirt", 1), "{kind}");
            }
            assert_eq!(rules.asked(), [""; 0]);

            // `suckInItems` from the cart above: slot 1 keeps its item, slot 2 gives one.
            assert!(game.run_command(lp, "setblock 5 201 5 air"));
            assert!(game.run_command(lp, "setblock 5 199 5 hopper"));
            let sorter = cart(
                game,
                lp,
                "ruby:sorter",
                "{Slot:1b,id:\"minecraft:stone\",count:3},{Slot:2b,id:\"minecraft:dirt\",count:3}",
            );
            set_container(lp, BELOW, 5, &[]);
            lp.lv.hoppers.clear();
            game.tick_hopper(lp, BELOW);
            assert_eq!(
                rules.asked(),
                [
                    "take 1 Down into Some(\"[5, 199, 5]\") of 2 in ruby:sorter",
                    "take 2 Down into Some(\"[5, 199, 5]\") of 2 in ruby:sorter"
                ]
            );
            assert_eq!(items(lp, sorter)[1], one("minecraft:stone", 3));
            assert_eq!(items(lp, sorter)[2], one("minecraft:dirt", 2));
            assert_eq!(held_at(lp, BELOW), 1);
        },
    );
}

#[test]
#[ignore = "daily"]
fn a_take_rule_reads_the_container_taking_the_item() {
    with_rules(
        "a_take_rule_reads_the_container_taking_the_item",
        |game, lp, rules| {
            const STONE: &str = "{Slot:2b,id:\"minecraft:stone\",count:3}";
            assert!(game.run_command(lp, "setblock 5 199 5 hopper"));
            // The rule refuses a hopper holding dirt, as `ChiseledBookShelfBlockEntity.canTakeItem`
            // looks into its target.
            for (held, left) in [(None, 2), (Some((4, "minecraft:dirt")), 3)] {
                let sorter = cart(game, lp, "ruby:sorter", STONE);
                set_container(lp, BELOW, 5, held.as_slice());
                lp.lv.hoppers.clear();
                game.tick_hopper(lp, BELOW);
                assert_eq!(items(lp, sorter)[2], one("minecraft:stone", left));
            }
            assert!(game.run_command(lp, "setblock 5 199 5 air"));

            // A hopper minecart is the taker by its own handle, its slots lent while it pulls.
            for (held, left) in [("", 2), ("{Slot:4b,id:\"minecraft:dirt\",count:1}", 3)] {
                let sorter = cart(game, lp, "ruby:sorter", STONE);
                assert!(game.run_command(
                    lp,
                    &format!("summon hopper_minecart 5.5 199 5.5 {{NoGravity:1b,Items:[{held}]}}")
                ));
                assert!(game.run_command(
                    lp,
                    "data merge entity @e[type=ruby:sorter,limit=1] {Enabled:0b}"
                ));
                rules.asked();
                game.tick_entities_walk(lp, true).unwrap();
                let holding = usize::from(!held.is_empty());
                assert_eq!(
                    rules.asked(),
                    ["take 2 Down into Some(\"minecraft:hopper_minecart\") of 1 in ruby:sorter"],
                    "taker holding {holding}"
                );
                assert_eq!(items(lp, sorter)[2], one("minecraft:stone", left));
            }
        },
    );
}

#[test]
#[ignore = "daily"]
fn a_rule_on_one_type_leaves_an_unknown_item_in_another_alone() {
    with_rules(
        "a_rule_on_one_type_leaves_an_unknown_item_in_another_alone",
        |game, lp, rules| {
            const GONE: &str = "gone:item";
            assert!(mod_api::__private::item_key(GONE).is_none());
            for (kind, moves) in [("minecraft:hopper_minecart", true), ("ruby:sorter", false)] {
                assert!(game.run_command(lp, "setblock 5 199 5 air"));
                assert!(game.run_command(lp, "setblock 5 201 5 hopper"));
                let key = cart(game, lp, kind, "");
                set_container(lp, ABOVE, 5, &[(0, GONE)]);
                lp.lv.hoppers.clear();
                game.tick_hopper(lp, ABOVE);
                assert_eq!(held_at(lp, ABOVE), u32::from(!moves), "into {kind}");
                assert_eq!(items(lp, key)[0].is_some(), moves, "into {kind}");

                assert!(game.run_command(lp, "setblock 5 201 5 air"));
                assert!(game.run_command(lp, "setblock 5 199 5 hopper"));
                lp.common.lv.bodies.carts.get_mut(key).unwrap().items[2] =
                    Some(ItemStack::new(GONE, 1));
                lp.common.lv.bodies.carts.get_mut(key).unwrap().items[0] = None;
                set_container(lp, BELOW, 5, &[]);
                lp.lv.hoppers.clear();
                game.tick_hopper(lp, BELOW);
                assert_eq!(held_at(lp, BELOW), u32::from(moves), "out of {kind}");
            }
            assert_eq!(rules.asked(), [""; 0], "a part never sees an unknown item");
        },
    );
}

#[test]
#[ignore = "daily"]
fn a_dropper_and_a_crafter_ask_a_chest_boats_rules() {
    with_rules(
        "a_dropper_and_a_crafter_ask_a_chest_boats_rules",
        |game, lp, rules| {
            const ASKED: [&str; 2] = [
                "place 0 Some(Down) of 0 in minecraft:oak_chest_boat",
                "place 1 Some(Down) of 0 in minecraft:oak_chest_boat",
            ];
            // `DropperBlock.dispenseFrom`: one item, and a refused one stays in the dropper.
            assert!(game.run_command(lp, "setblock 5 199 5 dropper[facing=up]"));
            let key = boat(game, lp, "");
            set_container(lp, BELOW, 9, &[(3, "minecraft:stone")]);
            dispense(game, lp, BELOW);
            assert_eq!(rules.asked(), ASKED);
            assert_eq!(boat_items(lp, key)[..2], [None, one("minecraft:stone", 1)]);
            assert_eq!(held_at(lp, BELOW), 0);
            set_container(lp, BELOW, 9, &[(3, "minecraft:dirt")]);
            dispense(game, lp, BELOW);
            assert_eq!(rules.asked().len(), 27);
            assert_eq!(held_at(lp, BELOW), 1);
            assert!(ground(lp).is_empty());

            // `CrafterBlock.dispenseItem`: the whole result, and a refused one is thrown out.
            for (log, planks, inside) in [
                ("birch_log", "minecraft:birch_planks", true),
                ("oak_log", "minecraft:oak_planks", false),
            ] {
                let key = boat(game, lp, "");
                assert!(game.run_command(lp, "setblock 5 199 5 air"));
                assert!(game.run_command(
                    lp,
                    &format!(
                        "setblock 5 199 5 crafter[orientation=up_north]\
                         {{Items:[{{Slot:0b,id:\"minecraft:{log}\",count:1}}]}}"
                    )
                ));
                rules.asked();
                dispense(game, lp, BELOW);
                let held = boat_items(lp, key);
                if inside {
                    assert_eq!(rules.asked(), ASKED);
                    assert_eq!(held[..2], [None, one(planks, 4)]);
                    assert!(ground(lp).is_empty());
                } else {
                    assert_eq!(rules.asked().len(), 27);
                    assert!(held.iter().all(Option::is_none));
                    assert_eq!(ground(lp), [ItemStack::new(planks, 4)]);
                }
                assert_eq!(held_at(lp, BELOW), 0);
            }

            // `suckInItems` from the boat above a hopper.
            assert!(game.run_command(lp, "setblock 5 199 5 air"));
            assert!(game.run_command(lp, "setblock 5 199 5 hopper"));
            let key = boat(
                game,
                lp,
                ",Items:[{Slot:1b,id:\"minecraft:stone\",count:3},\
                 {Slot:2b,id:\"minecraft:gravel\",count:3}]",
            );
            set_container(lp, BELOW, 5, &[]);
            rules.asked();
            lp.lv.hoppers.clear();
            game.tick_hopper(lp, BELOW);
            assert_eq!(
                rules.asked(),
                [1, 2].map(|slot| format!(
                    "take {slot} Down into Some(\"[5, 199, 5]\") of 2 in minecraft:oak_chest_boat"
                ))
            );
            assert_eq!(boat_items(lp, key)[1], one("minecraft:stone", 3));
            assert_eq!(boat_items(lp, key)[2], one("minecraft:gravel", 2));
            assert_eq!(held_at(lp, BELOW), 1);
        },
    );
}

#[test]
#[ignore = "daily"]
fn a_cart_pulling_or_picking_up_asks_its_rules_with_no_face() {
    with_rules(
        "a_cart_pulling_or_picking_up_asks_its_rules_with_no_face",
        |game, lp, rules| {
            game.options.dedicated = Some(Vec::new());
            assert!(game.run_command(lp, "setblock 5 200 5 rail"));
            assert!(game.run_command(lp, "setblock 5 201 5 chest"));
            assert!(game.run_command(lp, "summon ruby:sorter 5.5 200.0625 5.5"));
            let key = only_cart(lp).1;
            // One item a tick, as vanilla's cart: dirt is passed over for stone.
            set_container(
                lp,
                ABOVE,
                27,
                &[
                    (0, "minecraft:dirt"),
                    (1, "minecraft:stone"),
                    (2, "minecraft:stone"),
                ],
            );
            game.tick_entities_walk(lp, true).unwrap();
            let mut expected: Vec<_> = (0..5)
                .map(|slot| format!("place {slot} None of 0 in ruby:sorter"))
                .collect();
            expected.extend((0..2).map(|slot| format!("place {slot} None of 0 in ruby:sorter")));
            assert_eq!(rules.asked(), expected);
            assert_eq!(items(lp, key)[1], one("minecraft:stone", 1));
            assert_eq!(held_at(lp, ABOVE), 2);
            game.tick_entities_walk(lp, true).unwrap();
            assert_eq!(items(lp, key)[1], one("minecraft:stone", 2));
            assert_eq!(held_at(lp, ABOVE), 1);

            // Dropped items: the refused stack stays on the ground whole.
            assert!(game.run_command(lp, "setblock 5 201 5 air"));
            for item in ["dirt", "gravel"] {
                assert!(game.run_command(
                    lp,
                    &format!(
                        "summon item 5.5 200.5 5.5 {{NoGravity:1b,\
                         Item:{{id:\"minecraft:{item}\",count:6}}}}"
                    )
                ));
            }
            rules.asked();
            for _ in 0..2 {
                game.tick_entities_walk(lp, true).unwrap();
            }
            assert!(rules.asked().iter().all(|ask| ask.contains(" None of ")));
            assert_eq!(items(lp, key)[2], one("minecraft:gravel", 6));
            assert_eq!(ground(lp), [ItemStack::new("minecraft:dirt", 6)]);
        },
    );
}

#[test]
#[ignore = "daily"]
fn a_cart_asks_its_rules_from_where_its_tick_moved_it() {
    with_rules(
        "a_cart_asks_its_rules_from_where_its_tick_moved_it",
        |game, lp, rules| {
            game.options.dedicated = Some(Vec::new());
            for x in 4..8 {
                for block in ["200 5 rail[shape=east_west]", "201 5 chest"] {
                    assert!(game.run_command(lp, &format!("setblock {x} {block}")));
                }
                set_container(lp, (x, 201, 5), 27, &[(0, "minecraft:stone")]);
            }
            assert!(game.run_command(
                lp,
                "summon ruby:sorter 5.5 200.0625 5.5 {Motion:[0.3d,0.0d,0.0d]}"
            ));
            let key = only_cart(lp).1;
            let x = |lp: &ServerTurn| lp.common.lv.store.base(key).unwrap().position().x;
            let from = x(lp);
            game.tick_entities_walk(lp, true).unwrap();
            assert!(x(lp) > from + 0.1);
            // `MinecartHopper.tick` moves in `super.tick`, then pulls.
            let asked: Vec<_> = rules.at().iter().map(|at| at[0]).collect();
            assert_eq!(asked, [x(lp); 2]);
        },
    );
}

#[test]
#[ignore = "daily"]
fn entity_automation_asks_the_rules_and_a_plain_slot_write_does_not() {
    with_rules(
        "entity_automation_asks_the_rules_and_a_plain_slot_write_does_not",
        |game, lp, rules| {
            assert!(game.run_command(lp, "summon ruby:sorter 5.5 200 5.5 {NoGravity:1b}"));
            let (id, key, _) = only_cart(lp);
            // `/item` is `Container.setItem`.
            for (slot, item) in [(0, "dirt"), (1, "stone"), (2, "stone")] {
                assert!(game.run_command(
                    lp,
                    &format!(
                        "item replace entity @e[type=ruby:sorter] container.{slot} with {item} 4"
                    )
                ));
            }
            assert_eq!(rules.asked(), [""; 0]);
            assert_eq!(items(lp, key)[0], one("minecraft:dirt", 4));
            let entity = entity_ref(game, id);
            let (stone, dirt) = (resource("minecraft:stone"), resource("minecraft:dirt"));
            let host: &mut dyn mod_api::ServerHost = &mut ServerAt { g: game, lp };
            let up = Some(Direction::Up);
            let sided = entity.capability(host, &ENTITY_AUTOMATION, up).unwrap();
            let unsided = entity.capability(host, &ENTITY_AUTOMATION, None).unwrap();
            let plain = entity.capability(host, &ENTITY_ITEMS, ()).unwrap();
            let moved = host
                .transaction(|host, tx| {
                    let moved = [
                        sided.insert_at(host, tx, 3, &stone, 2).unwrap(),
                        sided.extract_at(host, tx, 1, &stone, 1).unwrap(),
                        sided.extract_at(host, tx, 2, &stone, 1).unwrap(),
                        unsided.insert_at(host, tx, 4, &dirt, 1).unwrap(),
                        unsided.extract_at(host, tx, 1, &stone, 1).unwrap(),
                        plain.extract_at(host, tx, 1, &stone, 1).unwrap(),
                    ];
                    Ok::<_, ()>(moved)
                })
                .unwrap();
            assert_eq!(moved, [2, 0, 1, 0, 1, 1]);
            assert_eq!(
                rules.asked(),
                [
                    "place 3 Some(Up) of 3 in ruby:sorter",
                    "take 1 Up into None of 4 in ruby:sorter",
                    "take 2 Up into None of 4 in ruby:sorter",
                    "place 4 None of 4 in ruby:sorter",
                ]
            );
            assert_eq!(
                items(lp, key),
                [
                    one("minecraft:dirt", 4),
                    one("minecraft:stone", 2),
                    one("minecraft:stone", 3),
                    one("minecraft:stone", 2),
                    None
                ]
            );
        },
    );
}

fn entity_ref(game: &ServerGame<'_>, id: u32) -> EntityRef {
    EntityRef::new(
        game.lend_epoch(),
        mod_api::EntityId::new(id).unwrap(),
        mod_api::Incarnation::ENTITY,
    )
}

#[test]
#[ignore = "daily"]
fn a_pending_loot_table_is_unpacked_before_automation_asks() {
    with_rules(
        "a_pending_loot_table_is_unpacked_before_automation_asks",
        |game, lp, rules| {
            const LOOT: &str = "LootTable:\"minecraft:chests/simple_dungeon\",LootTableSeed:73L";
            for kind in ["minecraft:chest_minecart", "minecraft:oak_chest_boat"] {
                let fresh = |game: &mut ServerGame<'_>, lp: &mut ServerTurn| {
                    clear(game, lp);
                    let summon = format!("summon {kind} 5.5 200 5.5 {{NoGravity:1b,{LOOT}}}");
                    assert!(game.run_command(lp, &summon));
                    let store = &lp.common.lv.store;
                    let bodies = &lp.common.lv.bodies;
                    let mut carts = bodies.carts.iter().map(|(key, _)| key);
                    let mut boats = bodies.boats.iter().map(|(key, _)| key);
                    let key = carts.next().or_else(|| boats.next()).unwrap();
                    let id = store.base(key).unwrap().id.get();
                    entity_ref(game, id)
                };
                // The same seed fills each one alike: this one says what the others hold.
                let entity = fresh(game, lp);
                let host: &mut dyn mod_api::ServerHost = &mut ServerAt { g: game, lp };
                let plain = entity.capability(host, &ENTITY_ITEMS, ()).unwrap();
                let filled: Vec<_> = (0..plain.size(host))
                    .filter_map(|slot| Some((slot, plain.resource(host, slot)?)))
                    .collect();
                let (slot, held) = filled.iter().find(|(slot, _)| *slot != 1).unwrap();
                assert_eq!(rules.asked(), [""; 0]);

                // `Container.getItem` unpacks before `canTakeItem` and `canPlaceItem` run.
                let up = Some(Direction::Up);
                for take in [true, false] {
                    let entity = fresh(game, lp);
                    let host: &mut dyn mod_api::ServerHost = &mut ServerAt { g: game, lp };
                    let sided = entity.capability(host, &ENTITY_AUTOMATION, up).unwrap();
                    let moved = host
                        .transaction(|host, tx| {
                            Ok::<_, ()>(if take {
                                sided.extract_at(host, tx, *slot, held, 1).unwrap()
                            } else {
                                sided.insert_at(host, tx, 0, held, 1).unwrap()
                            })
                        })
                        .unwrap();
                    assert_eq!(moved, u32::from(take));
                    let ask = if take {
                        format!("take {slot} Up into None")
                    } else {
                        "place 0 Some(Up)".to_owned()
                    };
                    assert_eq!(
                        rules.asked(),
                        [format!("{ask} of {} in {kind}", filled.len())]
                    );
                }
            }
        },
    );
}
