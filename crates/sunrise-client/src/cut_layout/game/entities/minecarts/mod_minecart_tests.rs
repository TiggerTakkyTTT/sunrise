//! A content mod's own hopper minecart: each engine path that knows a cart by its type. The
//! expected answers are `MinecartHopper`'s, with the getters a Java subclass overrides.
use crate::game::server_side::native_chat_recipients_tests::{packets, two_guests};
use std::{collections::HashSet, ops::ControlFlow, sync::mpsc};
use sunrise_core::{
    geometry::{Direction, Vec3},
    nbt::Tag,
};
use sunrise_game_data::scoreboard::{comp_text, tag_to_json};
use sunrise_gameplay::game::server_side::{ServerTurn, minecarts_server::CartHit};
use sunrise_gameplay::game::{ServerGame, persist::EntitySnapshot};
use sunrise_gameplay_common::game::{
    Hit,
    commands_common::{CommandsCommonGameExt2 as _, Target},
    minecarts::display_offset,
    pick_entity_common::PickEntityCommonGameExt1 as _,
};
use sunrise_items::items::ItemStack;
use sunrise_protocol::packets::play::Clientbound;
#[cfg(feature = "client")]
use sunrise_protocol::packets::play::{RemoveEntities, Serverbound};
use sunrise_sim::{
    lan::Out,
    store::{key::EntityKey, occupant::ServerOccupant},
};

/// The carts: `sorter` overrides everything a subclass can, `relay` only its drop, `loose`
/// leaves its item to the mod's code, `crate`'s item names a block too, `larder` fixes its display
/// name and `perch` its seat. `ghoul` and `ember` are a mob and a thrown item with a fixed display
/// name.
pub(super) const FILES: [(&str, &str); 13] = [
    (
        "entity_type/larder.json",
        r#"{"template":"minecraft:hopper_minecart","item":"minecraft:barrel","placement":"none",
            "display_name":"name.ruby.larder"}"#,
    ),
    (
        "entity_type/perch.json",
        r#"{"template":"minecraft:hopper_minecart","item":"minecraft:barrel","placement":"none",
            "passenger_attachments":[[0.25,1.25,-0.5],[0.0,2.0,0.0]]}"#,
    ),
    (
        "entity_type/ghoul.json",
        r#"{"template":"minecraft:zombie","display_name":"name.ruby.ghoul"}"#,
    ),
    ("item/ember.json", r#"{"template":"minecraft:stick"}"#),
    (
        "entity_type/ember.json",
        r#"{"template":"minecraft:snowball","item":"ruby:ember","display_name":"name.ruby.ember"}"#,
    ),
    (
        "item/crate_cart.json",
        r#"{"template":"minecraft:stick","block":"minecraft:gold_block"}"#,
    ),
    (
        "entity_type/crate.json",
        r#"{"template":"minecraft:hopper_minecart","item":"ruby:crate_cart"}"#,
    ),
    ("item/sorter_cart.json", r#"{"template":"minecraft:stick"}"#),
    ("item/relay_cart.json", r#"{"template":"minecraft:stick"}"#),
    ("item/loose_cart.json", r#"{"template":"minecraft:stick"}"#),
    (
        "entity_type/sorter.json",
        r#"{"template":"minecraft:hopper_minecart","item":"ruby:sorter_cart",
            "pick_item":"ruby:sorter_cart","placement":"bare","dispensable":true,
            "display_block":"minecraft:gold_block","display_block_fixed":true,
            "display_offset":9,"title":"container.ruby.sorter",
            "client_tracking_range":5,"update_interval":2}"#,
    ),
    (
        "entity_type/relay.json",
        r#"{"template":"minecraft:hopper_minecart","item":"ruby:relay_cart"}"#,
    ),
    (
        "entity_type/loose.json",
        r#"{"template":"minecraft:hopper_minecart","item":"ruby:loose_cart","placement":"none",
            "client_tracking_range":0}"#,
    ),
];

fn with_carts(test: &str, body: impl FnOnce(&mut ServerGame<'_>, &mut ServerTurn)) {
    in_own_process(test, || {
        crate::game::creatures::mod_arrow_tests::with_ruby_game(&FILES, |game| {
            game.with_turn(body);
        });
    });
}

fn in_own_process(test: &str, body: impl FnOnce()) {
    sunrise_gameplay_common::game::in_own_process(
        &format!("cut_layout::game::minecarts::mod_minecart_tests::{test}"),
        body,
    );
}

/// Every cart in the level, by wire id, oldest first.
fn carts(lp: &ServerTurn) -> Vec<(u32, EntityKey)> {
    let mut found: Vec<_> = lp
        .common
        .lv
        .bodies
        .carts
        .iter()
        .map(|(key, _)| (lp.common.lv.store.base(key).unwrap().id.get(), key))
        .collect();
    found.sort_unstable_by_key(|&(id, _)| id);
    found
}

/// The one cart in the level: its wire id, key and entity type.
pub(super) fn only_cart(lp: &ServerTurn) -> (u32, EntityKey, &'static str) {
    let [(id, key)] = carts(lp)[..] else {
        panic!("expected one cart");
    };
    let cart = lp.common.lv.bodies.carts.get(key).unwrap();
    let kind = lp.common.lv.store.base(key).unwrap().kind;
    assert_eq!(
        Some(kind),
        mod_api::__private::resolved_entity_type_key(cart.id()),
        "the store and the body name one type"
    );
    (id, key, cart.id())
}

/// Takes every cart and item entity out of the level, with what a killed cart spills.
pub(super) fn clear(game: &mut ServerGame<'_>, lp: &mut ServerTurn) {
    game.run_command(lp, "kill @e[type=!player]");
    assert!(carts(lp).is_empty());
    game.run_command(lp, "kill @e[type=item]");
    assert!(ground(lp).is_empty());
}

fn custom_name(game: &mut ServerGame<'_>, lp: &mut ServerTurn, id: u32) -> Option<Tag> {
    let tag = game.entity_nbt_in_level(lp, Target::Cart(id)).unwrap();
    tag.get("CustomName").cloned()
}

fn named(item: &str) -> ItemStack {
    let mut stack = ItemStack::new(item, 2);
    stack.data_mut().custom_name = Some(Tag::String("Bob".into()));
    stack
}

/// What lies on the ground: each item entity's stack.
pub(super) fn ground(lp: &ServerTurn) -> Vec<ItemStack> {
    let items = lp.common.lv.bodies.items.iter();
    items.map(|(_, item)| item.stack.clone()).collect()
}

#[test]
#[ignore = "daily"]
fn an_item_places_its_cart_as_the_type_says() {
    with_carts("an_item_places_its_cart_as_the_type_says", |game, lp| {
        assert!(game.run_command(lp, "setblock 5 200 5 rail"));
        lp.common.pl.creative = false;
        let mut use_on_rail = |item: &str| {
            let hit = Hit {
                pos: [5, 200, 5],
                inside: false,
                face: [0, 1, 0],
                point: [5.5, 200.1, 5.5],
            };
            game.server.forced_hit = Some(hit);
            *game.held_mut(&mut lp.common) = Some(named(item));
            game.use_hand(lp, Some(&hit)).unwrap();
            let left = game
                .held_mut(&mut lp.common)
                .take()
                .map_or(0, |held| held.count);
            let placed = (!carts(lp).is_empty()).then(|| {
                let (id, key, kind) = only_cart(lp);
                let at = lp.common.lv.store.base(key).unwrap().position();
                assert_eq!(at, Vec3::new(5.5, 200.0625, 5.5), "{item}");
                (kind, custom_name(game, lp, id).is_some())
            });
            clear(game, lp);
            (placed, left)
        };
        // Vanilla's own item, unchanged: `createDefaultStackConfig` names the cart.
        let vanilla = Some(("minecraft:hopper_minecart", true));
        assert_eq!(use_on_rail("minecraft:hopper_minecart"), (vanilla, 1));
        assert_eq!(
            use_on_rail("ruby:relay_cart"),
            (Some(("ruby:relay", true)), 1)
        );
        assert_eq!(
            use_on_rail("ruby:sorter_cart"),
            (Some(("ruby:sorter", false)), 1)
        );
        assert_eq!(use_on_rail("ruby:loose_cart"), (None, 2));
    });
}

/// The use packets one click with two of `item` sends, whether the arm swings, and the count left.
#[cfg(feature = "client")]
fn click(
    game: &mut sunrise_client_gameplay::game::ClientGame<'_>,
    lp: &mut sunrise_client_gameplay::game::ClientTurn,
    peer: &mut sunrise_protocol::connection::ConnReader,
    item: &str,
) -> (Vec<Serverbound>, bool, u32) {
    lp.common.pl.inventory[0] = Some(ItemStack::new(item, 2));
    lp.common.pl.offhand = Some(ItemStack::new("minecraft:snowball", 16));
    lp.common.pl.selected = 0;
    while peer.recv().is_ok() {}
    let swings = lp.common.pl.swings_started;
    game.remote_use(lp, mod_api::InteractionAttempt::Press);
    let mut sent = Vec::new();
    while let Ok((id, bytes)) = peer.recv() {
        let packet = Serverbound::decode(id, &bytes);
        sent.extend(packet.ok().filter(|packet| {
            matches!(packet, Serverbound::UseItemOn(_) | Serverbound::UseItem(_))
        }));
    }
    let left = lp.common.pl.inventory[0].as_ref().map_or(0, |s| s.count);
    (sent, lp.common.pl.swings_started != swings, left)
}

/// How often guest 12 was told to swing its own arm since the last call.
#[cfg(feature = "client")]
fn self_swings(receiver: &std::sync::mpsc::Receiver<sunrise_sim::lan::Out>) -> usize {
    crate::game::server_side::commands::misc::random_command_tests::packets(receiver)
        .iter()
        .filter(|body| {
            let mut reader = sunrise_protocol::buf::Reader::new(body);
            let id = reader.varint().unwrap();
            matches!(
                Clientbound::decode(id, reader.rest()),
                Ok(Clientbound::SwingAnimation(swing)) if swing.id == 12
            )
        })
        .count()
}

/// `Minecraft.startUseItem` ends the click at `MinecartItem.useOn`'s SUCCESS (a rail) or FAIL, on the client and on the server.
#[cfg(feature = "client")]
#[test]
#[ignore = "daily"]
fn a_click_with_a_cart_never_reaches_the_off_hand() {
    use crate::game::remote::{
        interaction_event_tests::{hit, setup_interaction_guest},
        tests::{
            client_admission_tests::{add_entity, deliver},
            connect_menu_test,
        },
    };
    use std::sync::Arc;
    use sunrise_client_gameplay::game::client_side::native_entity_refs::tests::with_game_role_client;
    use sunrise_core::game_mode::GameMode;
    use sunrise_gameplay_common::game::{
        execution_role::ExecutionRole,
        minecarts::{CartKind, Minecart, cart_key},
        pick_ray::PickRayGameExt1 as _,
    };
    use sunrise_level::chunk::Chunk;
    use sunrise_sim::{motion::PlayerMotion, store::cold::ColdBase};

    struct Click {
        item: &'static str,
        block: &'static str,
        /// Under `minecart_improvements`, with a cart on the block already.
        taken: bool,
        /// The cart it places there.
        cart: Option<&'static str>,
        ends: bool,
    }
    const fn on(item: &'static str, block: &'static str, cart: Option<&'static str>) -> Click {
        Click {
            item,
            block,
            taken: false,
            cart,
            ends: true,
        }
    }
    const RAIL: &str = "minecraft:rail";
    const STONE: &str = "minecraft:stone";
    const CLICKS: [Click; 13] = [
        on("minecraft:minecart", RAIL, Some("minecraft:minecart")),
        on(
            "minecraft:chest_minecart",
            "minecraft:powered_rail",
            Some("minecraft:chest_minecart"),
        ),
        on("ruby:relay_cart", RAIL, Some("ruby:relay")),
        on("ruby:sorter_cart", RAIL, Some("ruby:sorter")),
        on("ruby:crate_cart", RAIL, Some("ruby:crate")),
        on("minecraft:minecart", STONE, None),
        on("ruby:relay_cart", STONE, None),
        on("ruby:crate_cart", STONE, None),
        // No `MinecartItem`: the click goes on to the off hand.
        Click {
            ends: false,
            ..on("ruby:loose_cart", RAIL, None)
        },
        Click {
            ends: false,
            ..on("minecraft:stick", RAIL, None)
        },
        Click {
            taken: true,
            ..on("minecraft:minecart", RAIL, None)
        },
        Click {
            taken: true,
            ..on("ruby:relay_cart", RAIL, None)
        },
        // A bare placement has no overlap test.
        Click {
            taken: true,
            ..on("ruby:sorter_cart", RAIL, Some("ruby:sorter"))
        },
    ];
    let features = |taken: bool| {
        let new_carts = taken.then_some("minecraft:minecart_improvements");
        std::iter::once("minecraft:vanilla")
            .chain(new_carts)
            .map(str::to_owned)
            .collect::<Arc<[String]>>()
    };
    in_own_process("a_click_with_a_cart_never_reaches_the_off_hand", || {
        crate::game::creatures::mod_arrow_tests::with_ruby_root(&FILES, |root| {
            let mut clicks = Vec::new();
            with_game_role_client(root.to_owned(), ExecutionRole::Client, |game| {
                game.with_here(|game, lp| {
                    let (mut peer, _writer) = connect_menu_test(game, lp);
                    peer.set_read_timeout(Some(std::time::Duration::from_millis(50)))
                        .unwrap();
                    game.set_local_mode(lp, sunrise_command::args::GameMode::Survival);
                    let player = PlayerMotion::new(game.motion, Vec3::new(0.5, 64.0, 3.5));
                    lp.common.pl.player.set_live(player);
                    let world = &mut lp.common.lv.world;
                    world.chunks.insert((0, 0), Arc::new(Chunk::empty(0, 0)));
                    game.set_test_forced_hit(Some(hit()));
                    for Click {
                        item,
                        block,
                        taken,
                        cart,
                        ends,
                    } in CLICKS
                    {
                        game.client.remote.as_mut().unwrap().features = features(taken);
                        if taken {
                            let there = [0.5, 64.1, 0.5];
                            let there = add_entity(game, 90, 90, "minecraft:minecart", there);
                            deliver(game, lp, there);
                        }
                        let state = game.pack.assets.registry.default_state(block).unwrap();
                        lp.common.lv.world.set(0, 64, 0, state).unwrap();
                        let (sent, swung, left) = click(game, lp, &mut peer, item);
                        let case = format!("{item} on {block}, taken: {taken}");
                        let off_hand = sent.iter().any(|packet| match packet {
                            Serverbound::UseItemOn(on) => on.hand == 1,
                            Serverbound::UseItem(item) => item.hand == 1,
                            _ => unreachable!(),
                        });
                        assert_eq!(off_hand, !ends, "{case}: {sent:?}");
                        assert_eq!(swung && ends, cart.is_some(), "{case}: the arm");
                        assert_eq!(left, if cart.is_some() { 1 } else { 2 }, "{case}");
                        if ends {
                            assert!(matches!(sent[..], [Serverbound::UseItemOn(_)]), "{case}");
                        }
                        clicks.push(sent);
                        if taken {
                            let ids = vec![90];
                            let gone = Clientbound::RemoveEntities(RemoveEntities { ids });
                            deliver(game, lp, gone);
                        }
                    }
                });
            });
            sunrise_gameplay::game::native_entity_refs::tests::with_game_at(
                root.to_owned(),
                |game| {
                    let receiver = game.with_turn(|game, lp| {
                        game.options.dedicated = Some(Vec::new());
                        game.set_allow_commands(true);
                        let mut chunk = Chunk::empty(0, 0);
                        chunk.lit = true;
                        lp.common.lv.world.chunks.insert((0, 0), Arc::new(chunk));
                        setup_interaction_guest(game, lp)
                    });
                    game.with_turn(|game, lp| {
                        let key = game.server.lan.as_ref().unwrap().hub.guests[0].player;
                        let air = lp.common.lv.world.block(0, 65, 0);
                        for (click, sent) in CLICKS.into_iter().zip(clicks) {
                            let Click {
                                item,
                                block,
                                taken,
                                cart,
                                ends,
                            } = click;
                            game.level.enabled_features = features(taken).into();
                            if taken {
                                let at = Vec3::new(0.5, 64.1, 0.5);
                                let cart = CartKind::Rideable;
                                let base = super::base_at(500, cart_key(cart), at, Vec3::ZERO);
                                let cart = Minecart::new(cart, at);
                                game.admit_new_cart(lp, base, ColdBase::new(), cart);
                            }
                            let there = carts(lp);
                            let state = game.pack.assets.registry.default_state(block).unwrap();
                            lp.common.lv.world.set(0, 64, 0, state).unwrap();
                            let record = game.server.players.get_mut(key).unwrap();
                            record.mode_parts().set_mode(GameMode::Survival);
                            let selected = record.common.selected;
                            record.common.inventory[selected] = Some(ItemStack::new(item, 2));
                            record.common.offhand = Some(ItemStack::new("minecraft:snowball", 16));
                            self_swings(&receiver);
                            for packet in sent {
                                game.lan_guest_packet(lp, 12, packet);
                            }
                            let case = format!("{item} on {block}, taken: {taken}");
                            let placed: Vec<_> = carts(lp)
                                .into_iter()
                                .filter(|cart| !there.contains(cart))
                                .map(|(_, key)| lp.common.lv.bodies.carts.get(key).unwrap().id())
                                .collect();
                            assert_eq!(placed, Vec::from_iter(cart), "{case}");
                            assert_eq!(lp.common.lv.world.block(0, 65, 0), air, "{case}");
                            if ends {
                                assert_eq!(self_swings(&receiver), 0, "{case}: a second swing");
                            }
                            let record = game.server.players.get_mut(key).unwrap();
                            let count = |stack: &Option<ItemStack>| {
                                stack.as_ref().map_or(0, |stack| stack.count)
                            };
                            assert_eq!(
                                (
                                    count(&record.common.inventory[selected]),
                                    count(&record.common.offhand)
                                ),
                                (
                                    if cart.is_some() { 1 } else { 2 },
                                    if ends { 16 } else { 15 }
                                ),
                                "{case}"
                            );
                            let thrown = lp.common.lv.bodies.projectiles.iter().len();
                            assert_eq!(thrown, usize::from(!ends), "{case}");
                            clear(game, lp);
                            assert_eq!(lp.common.lv.bodies.projectiles.iter().len(), 0);
                        }
                    });
                },
            );
        });
    });
}

#[test]
#[ignore = "daily"]
fn a_dispenser_places_only_a_dispensable_cart() {
    with_carts("a_dispenser_places_only_a_dispensable_cart", |game, lp| {
        assert!(game.run_command(lp, "setblock 6 200 5 rail"));
        let mut dispense = |item: &str| {
            let left = game
                .dispense_item(lp, (5, 200, 5), Direction::East, ItemStack::new(item, 1))
                .unwrap();
            assert!(matches!(left, ControlFlow::Continue(None)), "{item}");
            let cart = (!carts(lp).is_empty()).then(|| only_cart(lp).2);
            let thrown: Vec<_> = ground(lp).iter().map(|s| s.item.to_string()).collect();
            clear(game, lp);
            (cart, thrown)
        };
        // `DispenseItemBehavior.bootStrap` gives vanilla's own items the cart behavior...
        assert_eq!(
            dispense("minecraft:hopper_minecart"),
            (Some("minecraft:hopper_minecart"), vec![])
        );
        assert_eq!(dispense("ruby:sorter_cart"), (Some("ruby:sorter"), vec![]));
        // ...and a mod's `MinecartItem` none.
        assert_eq!(
            dispense("ruby:relay_cart"),
            (None, vec!["ruby:relay_cart".to_owned()])
        );
    });
}

#[test]
#[ignore = "daily"]
fn a_broken_or_picked_cart_answers_its_own_items() {
    with_carts(
        "a_broken_or_picked_cart_answers_its_own_items",
        |game, lp| {
            let mut answers = |kind: &str, drops: bool| {
                game.run_command(lp, &format!("gamerule entity_drops {drops}"));
                assert!(game.run_command(
                    lp,
                    &format!("summon {kind} 5.5 200 5.5 {{CustomName:\"Bob\"}}")
                ));
                let (id, key, _) = only_cart(lp);
                let picked = game.pick_result_of(lp, id as i32).unwrap().item.to_string();
                assert!(game.hurt_cart_result(lp, key, 100.0, false, false, CartHit::default()));
                assert!(carts(lp).is_empty());
                let dropped: Vec<_> = ground(lp)
                    .iter()
                    .map(|s| {
                        (
                            s.item.to_string(),
                            s.extra.as_ref().is_some_and(|d| d.custom_name.is_some()),
                        )
                    })
                    .collect();
                clear(game, lp);
                (picked, dropped)
            };
            let vanilla = "minecraft:hopper_minecart".to_owned();
            let sorter = "ruby:sorter_cart".to_owned();
            assert_eq!(
                answers("minecraft:hopper_minecart", true),
                (vanilla.clone(), vec![(vanilla.clone(), true)])
            );
            assert_eq!(
                answers("ruby:sorter", true),
                (sorter.clone(), vec![(sorter.clone(), true)])
            );
            assert_eq!(answers("ruby:sorter", false), (sorter, vec![]));
            // `getPickResult` stays `MinecartHopper`'s when only `getDropItem` is overridden.
            assert_eq!(
                answers("ruby:relay", true),
                (vanilla, vec![("ruby:relay_cart".to_owned(), true)])
            );
        },
    );
}

#[test]
#[ignore = "daily"]
fn a_mod_cart_keeps_its_type_and_display_through_commands_and_a_save() {
    with_carts(
        "a_mod_cart_keeps_its_type_and_display_through_commands_and_a_save",
        |game, lp| {
            assert!(game.run_command(
                lp,
                "summon ruby:sorter 5.5 200 5.5 \
                 {NoGravity:1b,DisplayState:{id:\"minecraft:tnt\"},\
                 Items:[{Slot:3b,id:\"minecraft:stone\",count:7}]}"
            ));
            assert!(game.run_command(lp, "execute if entity @e[type=ruby:sorter]"));
            assert!(!game.run_command(lp, "execute if entity @e[type=minecraft:hopper_minecart]"));
            let check = |game: &mut ServerGame<'_>, lp: &mut ServerTurn| {
                let (id, key, kind) = only_cart(lp);
                assert_eq!(kind, "ruby:sorter");
                // Tracked as declared, where the hopper minecart has 8 chunks and 3 ticks.
                let kind = lp.common.lv.store.base(key).unwrap().kind;
                assert_eq!(
                    sunrise_sim::lan::track::settings_for_kind(kind),
                    (5, 2, true)
                );
                let cart = lp.common.lv.bodies.carts.get(key).unwrap();
                assert_eq!(cart.items.len(), 5);
                assert_eq!(cart.items[3], Some(ItemStack::new("minecraft:stone", 7)));
                assert_eq!(display_offset(cart), 9.0);
                let tag = game.entity_nbt_in_level(lp, Target::Cart(id)).unwrap();
                assert_eq!(tag.get("id"), Some(&Tag::String("ruby:sorter".into())));
                // Kept although the type never shows it, and the default offset is not written.
                assert!(tag.get("DisplayState").is_some());
                assert!(tag.get("DisplayOffset").is_none());
            };
            check(game, lp);
            assert!(game.run_command(
                lp,
                "data merge entity @e[type=ruby:sorter,limit=1] {CustomDisplayTile:1b}"
            ));
            game.tick_entities_walk(lp, true).unwrap();
            check(game, lp);
            let keys = HashSet::from([(0, 0)]);
            let (chunks, _) = game.snapshot_entity_chunks(lp, &keys, EntitySnapshot::Save);
            let saved: Vec<Tag> = chunks
                .iter()
                .flat_map(|(_, tags)| tags.iter())
                .filter(|tag| tag.get("id") == Some(&Tag::String("ruby:sorter".into())))
                .cloned()
                .collect();
            assert_eq!(saved.len(), 1);
            clear(game, lp);
            lp.common.lv.world.queue_entity_nbt((0, 0), saved);
            game.spawn_loaded_entities(lp);
            check(game, lp);
        },
    );
}

/// `SpectateCommand` refuses an entity whose type has a `clientTrackingRange` of 0.
#[test]
#[ignore = "daily"]
fn a_cart_with_no_tracking_range_cannot_be_spectated() {
    with_carts(
        "a_cart_with_no_tracking_range_cannot_be_spectated",
        |game, lp| {
            lp.common.pl.creative = false;
            assert!(game.run_command(lp, "gamemode spectator"));
            for (kind, spectated) in [("loose", false), ("relay", true)] {
                let summon = format!("summon ruby:{kind} 5.5 200 5.5 {{NoGravity:1b}}");
                assert!(game.run_command(lp, &summon));
                let spectate = format!("spectate @e[type=ruby:{kind},limit=1]");
                assert_eq!(game.run_command(lp, &spectate), spectated, "{kind}");
            }
        },
    );
}

/// The sender and message of the `/say` lines a player was sent, as components.
fn heard(ear: &mpsc::Receiver<Out>) -> Vec<(serde_json::Value, String)> {
    packets(ear)
        .filter_map(|packet| match packet {
            Clientbound::DisguisedChat(chat) => Some((
                tag_to_json(&chat.chat_type.name),
                comp_text(&tag_to_json(&chat.message)).plain(),
            )),
            _ => None,
        })
        .collect()
}

/// Runs `line` and answers what the chat shows of it.
fn said(game: &mut ServerGame<'_>, lp: &mut ServerTurn, line: &str) -> Vec<String> {
    let earlier = game.server.chat_capture.replace(Vec::new());
    assert!(game.run_command(lp, line), "{line}");
    let lines = std::mem::replace(&mut game.server.chat_capture, earlier).unwrap();
    lines.iter().map(|line| line.plain()).collect()
}

/// `KillCommand`, `EntityDataAccessor`, `DamageCommand`, `CommandSourceStack` and selector
/// components show `Entity.getDisplayName`: an override's own component, else the custom name in
/// its team's formatting.
#[test]
#[ignore = "daily"]
fn commands_show_a_fixed_display_name_whatever_the_custom_name_and_team() {
    with_carts(
        "commands_show_a_fixed_display_name_whatever_the_custom_name_and_team",
        |game, lp| {
            let (ear, _other) = two_guests(game, lp);
            assert!(game.run_command(lp, "team add reds"));
            assert!(game.run_command(lp, "team modify reds color red"));
            assert!(game.run_command(lp, "team modify reds prefix \"[R] \""));
            for (kind, shown, killed) in [
                ("ruby:larder", "name.ruby.larder", "name.ruby.larder"),
                ("ruby:ghoul", "name.ruby.ghoul", "name.ruby.ghoul"),
                ("ruby:ember", "name.ruby.ember", "name.ruby.ember"),
                // `Scoreboard.entityRemoved` has taken the dead cart off its team.
                ("ruby:relay", "[R] Larder", "Larder"),
                ("minecraft:hopper_minecart", "[R] Larder", "Larder"),
            ] {
                assert!(game.run_command(
                    lp,
                    &format!(
                        "summon {kind} 5.5 200 5.5 {{NoGravity:1b,NoAI:1b,CustomName:\"Larder\"}}"
                    )
                ));
                let it = format!("@e[type={kind},limit=1]");
                // The scoreboard holds no projectiles.
                if kind != "ruby:ember" {
                    assert!(game.run_command(lp, &format!("team join reds {it}")));
                }
                assert_eq!(
                    said(game, lp, &format!("data get entity {it} CustomName")),
                    [format!("{shown} has the following entity data: \"Larder\"")]
                );
                heard(&ear);
                assert!(game.run_command(lp, &format!("execute as {it} run say hi {it}")));
                let [(sender, message)] = &heard(&ear)[..] else {
                    panic!("one line");
                };
                assert_eq!(comp_text(sender).plain(), shown);
                assert_eq!(message, &format!("hi {shown}"));
                if shown == killed {
                    assert_eq!(sender, &serde_json::json!({"translate": shown}));
                }
                // `name=` matches `getPlainTextName`, which stays the custom name.
                assert!(game.run_command(
                    lp,
                    &format!("execute if entity @e[type={kind},name=Larder]")
                ));
                // `ThrowableItemProjectile` takes no damage.
                if kind != "ruby:ember" {
                    assert_eq!(
                        said(game, lp, &format!("damage {it} 1")),
                        [format!("Applied 1.0 damage to {shown}")]
                    );
                }
                assert_eq!(
                    said(game, lp, &format!("kill {it}")),
                    [format!("Killed {killed}")]
                );
                clear(game, lp);
            }
        },
    );
}

/// The component itself: an override's is its own, without the team's color and the hover event
/// and insertion `Entity.getDisplayName` adds.
#[test]
#[ignore = "daily"]
fn a_fixed_display_name_is_unstyled() {
    with_carts("a_fixed_display_name_is_unstyled", |game, lp| {
        assert!(game.run_command(lp, "team add reds"));
        assert!(game.run_command(lp, "team modify reds color red"));
        let mut shown = |kind: &str| {
            assert!(game.run_command(
                lp,
                &format!("summon {kind} 5.5 200 5.5 {{NoGravity:1b,CustomName:\"Larder\"}}")
            ));
            assert!(game.run_command(lp, &format!("team join reds @e[type={kind}]")));
            let id = only_cart(lp).0;
            let name = game.target_name(lp, Target::Cart(id)).component();
            clear(game, lp);
            name
        };
        assert_eq!(
            shown("ruby:larder"),
            serde_json::json!({"translate": "name.ruby.larder"})
        );
        let plain = shown("ruby:relay");
        assert_eq!(plain["color"], "red");
        assert_eq!(plain["hover_event"]["id"], "ruby:relay");
        assert!(plain["insertion"].is_string());
    });
}

/// Where a rider's feet are, less where its cart's are.
fn assert_seat(at: Vec3, cart: Vec3, expected: [f64; 3], what: &str) {
    let seat = [at.x - cart.x, at.y - cart.y, at.z - cart.z];
    for (seat, expected) in seat.iter().zip(expected) {
        assert!((seat - expected).abs() < 1.0e-6, "{what}: {seat:?}");
    }
}

/// `EntityAttachments`: the points the type's builder sets, turned with the cart, by the rider's
/// place; the top of the 0.7 box when it sets none; and vanilla's own 0.1875. `yaw` is 90.
const SEATS: [(&str, [f64; 3]); 3] = [
    ("ruby:relay", [0.0, 0.7_f32 as f64, 0.0]),
    ("ruby:perch", [0.5, 1.25, 0.25]),
    ("minecraft:hopper_minecart", [0.0, 0.1875, 0.0]),
];

#[test]
#[ignore = "daily"]
fn a_mod_cart_seats_its_riders_at_its_own_attachments_on_the_server() {
    with_carts(
        "a_mod_cart_seats_its_riders_at_its_own_attachments_on_the_server",
        |game, lp| {
            let at = Vec3::new(5.5, 200.0, 5.5);
            for (kind, seat) in SEATS {
                let summon = |game: &mut ServerGame<'_>, lp: &mut ServerTurn| {
                    clear(game, lp);
                    assert!(game.run_command(
                        lp,
                        &format!(
                            "summon {kind} 5.5 200 5.5 {{NoGravity:1b,Rotation:[90.0f,0.0f]}}"
                        )
                    ));
                    only_cart(lp).1
                };
                let ride = |game: &mut ServerGame<'_>, lp: &mut ServerTurn, mob: &str| {
                    let key = summon(game, lp);
                    assert!(game.run_command(lp, &format!("summon {mob} 2.5 200 5.5 {{NoAI:1b}}")));
                    let mount =
                        format!("ride @e[type={mob},limit=1] mount @e[type={kind},limit=1]");
                    assert!(game.run_command(lp, &mount));
                    game.server_position_riders(lp, ServerOccupant::Entity(key));
                    let riding = lp.common.lv.store.riding();
                    let [rider] = riding.passengers_of(ServerOccupant::Entity(key))[..] else {
                        panic!("one rider");
                    };
                    let rider = rider.entity_key().unwrap();
                    lp.common.lv.store.base(rider).unwrap().position()
                };
                assert_seat(ride(game, lp, "cow"), at, seat, kind);
                // `LOWERED_PASSENGER_ATTACHMENT`, on any `AbstractMinecart`.
                assert_seat(ride(game, lp, "villager"), at, [0.0; 3], kind);
                // The player sits `DEFAULT_VEHICLE_ATTACHMENT` lower.
                summon(game, lp);
                assert!(game.run_command(lp, &format!("ride @p mount @e[type={kind},limit=1]")));
                assert!(game.tick_cart_riding(lp, Default::default()));
                let key = only_cart(lp).1;
                let cart = lp.common.lv.store.base(key).unwrap().position();
                let player = lp.common.pl.player.as_ref().unwrap().position;
                assert_seat(player, cart, [seat[0], seat[1] - 0.6, seat[2]], kind);
                assert!(game.run_command(lp, "ride @p dismount"));
            }
        },
    );
}

#[cfg(feature = "client")]
#[test]
#[ignore = "daily"]
fn a_mod_cart_seats_its_riders_at_its_own_attachments_on_the_client() {
    use sunrise_client_gameplay::game::client_side::native_entity_refs::tests::with_game_role_client;
    use sunrise_gameplay_common::game::execution_role::ExecutionRole;
    in_own_process(
        "a_mod_cart_seats_its_riders_at_its_own_attachments_on_the_client",
        || {
            crate::game::creatures::mod_arrow_tests::with_ruby_root(&FILES, |root| {
                with_game_role_client(root.to_owned(), ExecutionRole::Client, |game| {
                    game.with_here(client_seats);
                });
            });
        },
    );
}

#[cfg(feature = "client")]
fn client_seats(
    game: &mut sunrise_client_gameplay::game::ClientGame<'_>,
    lp: &mut sunrise_client_gameplay::game::ClientTurn,
) {
    use sunrise_gameplay_common::game::minecarts::{CartType, Minecart, cart_key};
    use sunrise_sim::{mobs::Mob, motion::PlayerMotion};

    let (client, _server) = sunrise_protocol::connection::Pipe::pair();
    game.connect_local(lp, client, "SeatTest").unwrap();
    crate::game::remote::tests::spawn_menu_test(game, lp);
    let me = game.client.remote.as_ref().unwrap().entity_id;
    let start = Vec3::new(2.5, 200.0, 2.5);
    lp.common
        .pl
        .player
        .set_live(PlayerMotion::new(game.motion, start));
    let at = Vec3::new(5.5, 200.0, 5.5);
    for (n, (kind, seat)) in SEATS.into_iter().enumerate() {
        let wire = 71 + 10 * n as u32;
        let cart = Minecart::new(CartType::from_id(kind).unwrap(), at);
        let key = game.admit_object_replica(
            lp,
            wire,
            cart_key(cart.cart_type()),
            at,
            [90.0, 0.0],
            cart.bounds_at(at),
        );
        lp.common.lv.bodies.carts.insert(key, cart);
        let cow = Mob::new(game.res.mob_types()["minecraft:cow"].clone(), 0.0);
        let cow_key = game.admit_object_replica(
            lp,
            wire + 1,
            mod_api::__private::entity_types::COW,
            start,
            [0.0; 2],
            cow.bounds_at(start),
        );
        lp.common.lv.bodies.mobs.insert(cow_key, cow);

        game.remote_set_passengers(lp, wire as i32, vec![wire as i32 + 1]);
        game.client_position_riders(lp);
        let view = game.client.replica_store.view();
        assert_seat(view.base(cow_key).unwrap().position(), at, seat, kind);

        game.remote_set_passengers(lp, wire as i32, vec![me]);
        assert!(game.remote_ride(lp, Default::default()));
        let player = lp.common.pl.player.as_ref().unwrap().position;
        assert_seat(player, at, [seat[0], seat[1] - 0.6, seat[2]], kind);
        game.remote_set_passengers(lp, wire as i32, vec![]);
    }
}
