//! `OldMinecartBehavior.pushAndPickupEntities` through the entity walk. The expected motions are a vanilla 26.3 server's.
use super::*;
use crate::game::server_side::entity_io::encode_entity_with_children;
use crate::game::{
    ServerGame,
    native_entity_refs::tests::{bind_local_player, with_resident_game},
    native_guest_turn_tests::{
        add_fixture_guest_listening, give_admitted_guest_body, open_fixture_hub, with_guest_body,
    },
};
use sunrise_core::nbt::Tag;
use sunrise_gameplay_common::game::commands_common::CommandsCommonGameExt2 as _;
use sunrise_sim::store::codec::TopEncode;

/// A straight north-south track through the chunk's corner column.
fn lay_track(game: &ServerGame<'_>, lp: &mut ServerTurn) {
    let registry = &game.pack.assets.registry;
    let stone = registry.default_state("minecraft:stone").unwrap();
    let rail = registry.default_state("minecraft:rail").unwrap();
    for z in -8..10 {
        lp.common.lv.world.set(0, 199, z, stone).unwrap();
        lp.common.lv.world.set(0, 200, z, rail).unwrap();
    }
}

/// Summon a minecart on the track at `z` with the entity data `nbt`.
fn summon_cart(game: &mut ServerGame<'_>, lp: &mut ServerTurn, z: f64, nbt: &str) -> EntityKey {
    let at = [0.5, 200.0625, z];
    game.summon_with_nbt(lp, "minecraft:minecart", at, nbt)
        .unwrap()
        .expect("summon the minecart");
    let carts = &lp.common.lv.bodies.carts;
    carts.iter().last().expect("the summoned minecart").0
}

/// Whether the cart meets mobs is decided once, by its speed before any push: an empty minecart too slow for that when it bumps into one carrying a pig is sped up by the other cart in tick 6, and the pig does not slow it down again in the same pass.
#[test]
#[ignore = "daily"]
fn a_cart_sped_up_by_the_cart_it_pushes_does_not_meet_its_passenger() {
    with_resident_game(|game| {
        game.with_turn(|game, lp| {
            lay_track(game, lp);
            let pig = r#"{Passengers:[{id:"minecraft:pig",NoAI:1b}]}"#;
            let carrying = summon_cart(game, lp, 1.5, pig);
            let empty = summon_cart(game, lp, -0.5, "{Motion:[0d,0d,0.3d]}");
            for (tick, carrying_z, empty_z) in [
                (1, 0.0, 0.288),
                (2, 0.0, 0.27647999999999995),
                (3, 0.0, 0.2154207992549419),
                (4, 0.15174309015256787, 0.05249139345016983),
                (5, 0.20263428403601705, 0.08751375887759198),
                (6, 0.22734633905821297, 0.11590116858946381),
                (7, 0.22666430004103832, 0.11126512184588526),
                (8, 0.22598430714091522, 0.10681451697204984),
            ] {
                game.tick_entities_walk(lp, true).unwrap();
                assert_eq!(
                    [cart_velocity(lp, carrying).z, cart_velocity(lp, empty).z],
                    [carrying_z, empty_z],
                    "tick {tick}"
                );
            }
        });
    });
}

/// Summon `kind` on the track at `z`, held at its height, with the entity data `nbt`.
fn summon(
    game: &mut ServerGame<'_>,
    lp: &mut ServerTurn,
    kind: &str,
    z: f64,
    nbt: &str,
) -> EntityKey {
    let nbt = format!("{{NoGravity:1b,NoAI:1b,{nbt}}}");
    let kind = format!("minecraft:{kind}");
    let target = game
        .summon_with_nbt(lp, &kind, [0.5, 200.0625, z], &nbt)
        .unwrap()
        .expect("summon the entity");
    let id = sunrise_gameplay_common::game::commands_common::target_id(target).unwrap();
    live_key_of_wire(lp, id).unwrap()
}

/// What `key` carries, by entity type.
fn riders(lp: &ServerTurn, key: EntityKey) -> Vec<EntityKey> {
    let riding = lp.common.lv.store.riding();
    riding
        .passengers_of(ServerOccupant::Entity(key))
        .iter()
        .filter_map(|rider| rider.entity_key())
        .collect()
}

/// A moving empty minecart, `others` beside it in both orders of summoning, one walk later: the cart's motion, who rides it, each other's motion.
fn met(
    cart_nbt: &str,
    kind: &str,
    others: &[(&str, f64, &str)],
) -> [(f64, Option<usize>, Vec<f64>); 2] {
    [true, false].map(|cart_first| {
        let mut out = None;
        with_resident_game(|game| {
            game.with_turn(|game, lp| {
                lay_track(game, lp);
                let early = cart_first.then(|| summon(game, lp, kind, 0.5, cart_nbt));
                let keys: Vec<_> = others
                    .iter()
                    .map(|&(kind, z, nbt)| summon(game, lp, kind, z, nbt))
                    .collect();
                let cart = early.unwrap_or_else(|| summon(game, lp, kind, 0.5, cart_nbt));
                game.tick_entities_walk(lp, true).unwrap();
                let aboard = riders(lp, cart);
                out = Some((
                    cart_velocity(lp, cart).z,
                    keys.iter().position(|key| aboard.contains(key)),
                    keys.iter().map(|&key| cart_velocity(lp, key).z).collect(),
                ));
            });
        });
        out.unwrap()
    })
}

const MOVING: &str = "Motion:[0d,0d,0.2d]";

/// A moving empty minecart takes any boat aboard in its cart's turn, whichever of the two was summoned first, and is not slowed down by it.
#[test]
#[ignore = "daily"]
fn an_empty_moving_cart_picks_up_every_kind_of_boat() {
    for boat in [
        "oak_boat",
        "bamboo_raft",
        "oak_chest_boat",
        "bamboo_chest_raft",
    ] {
        for result in met(MOVING, "minecart", &[(boat, 1.95, "")]) {
            assert_eq!(result, (0.192, Some(0), vec![0.0]), "{boat}");
        }
    }
}

/// A boat that carries a pig boards the cart with the pig in it, and all three move as one.
#[test]
#[ignore = "daily"]
fn a_boat_boards_a_cart_with_its_own_passenger() {
    with_resident_game(|game| {
        game.with_turn(|game, lp| {
            lay_track(game, lp);
            let cart = summon(game, lp, "minecart", 0.5, MOVING);
            let pig = r#"Passengers:[{id:"minecraft:pig",NoAI:1b}]"#;
            let boat = summon(game, lp, "oak_boat", 1.95, pig);
            let rider = riders(lp, boat);
            assert_eq!(rider.len(), 1);
            for z in [0.7, 0.844] {
                game.tick_entities_walk(lp, true).unwrap();
                assert_eq!(riders(lp, cart), [boat]);
                assert_eq!(riders(lp, boat), rider);
                assert_eq!(
                    [cart, boat, rider[0]].map(|key| cart_position(lp, key).z),
                    [z; 3]
                );
            }
            // The cart's own passengers, at any depth, take no push from it.
            assert_eq!(cart_velocity(lp, cart).z, 0.191424);
            assert_eq!(cart_velocity(lp, rider[0]).z, 0.0);
        });
    });
}

/// A boat a cart picked up is saved with the cart and rides it again after a load, with the pig in it.
#[test]
#[ignore = "daily"]
fn a_picked_up_boat_is_loaded_back_onto_its_cart() {
    let mut saved = None;
    with_resident_game(|game| {
        game.with_turn(|game, lp| {
            lay_track(game, lp);
            let cart = summon(game, lp, "minecart", 0.5, MOVING);
            let pig = r#"Passengers:[{id:"minecraft:pig",NoAI:1b}]"#;
            let boat = summon(game, lp, "oak_boat", 1.95, pig);
            game.tick_entities_walk(lp, true).unwrap();
            assert_eq!(riders(lp, cart), [boat]);
            saved = encode_entity_with_children(game, lp, cart, TopEncode::Save, None);
        });
    });
    let saved = saved.unwrap();
    with_resident_game(|game| {
        game.with_turn(|game, lp| {
            lay_track(game, lp);
            let id = game
                .load_entity_recursive(lp, "minecraft:minecart", saved.clone(), |game, lp, tag| {
                    game.load_cart(lp, tag, None, "minecraft:minecart");
                    Ok(())
                })
                .unwrap();
            let cart = live_key_of_wire(lp, id.unwrap()).unwrap();
            let [boat] = riders(lp, cart)[..] else {
                panic!("no boat on the loaded cart");
            };
            assert!(lp.common.lv.bodies.boats.contains(boat));
            let [pig] = riders(lp, boat)[..] else {
                panic!("no pig in the loaded boat");
            };
            assert!(lp.common.lv.bodies.mobs.contains(pig));
            let again = encode_entity_with_children(game, lp, cart, TopEncode::Save, None);
            let count = |tag: &Tag| match tag.get("Passengers") {
                Some(Tag::List(riders)) => riders.len(),
                _ => 0,
            };
            assert_eq!(again.as_ref().map(count), Some(1));
        });
    });
}

/// Iron golems, minecarts and a boat that rides something are pushed by an empty moving cart, and the cart is slowed down.
#[test]
#[ignore = "daily"]
fn an_empty_moving_cart_pushes_golems_carts_and_a_boat_that_rides() {
    let [golem, _] = met(MOVING, "minecart", &[("iron_golem", 1.95, "")]);
    assert_eq!(
        golem,
        (0.14199999925494194, None, vec![0.05000000074505806])
    );
    let [cart, _] = met(MOVING, "minecart", &[("minecart", 1.75, "")]);
    assert_eq!(cart, (0.08678095167137329, None, vec![0.1436190483286267]));
    with_resident_game(|game| {
        game.with_turn(|game, lp| {
            lay_track(game, lp);
            let cart = summon(game, lp, "minecart", 0.5, MOVING);
            let boat = r#"Passengers:[{id:"minecraft:oak_boat"}]"#;
            let carrier = summon(game, lp, "chest_minecart", 4.5, boat);
            let boat = riders(lp, carrier)[0];
            // Beside the moving cart, away from its carrier, which would be pushed too.
            let at = Vec3::new(0.5, 200.0625, 1.95);
            let boat_at = ServerOccupant::Entity(boat);
            let _ = game.edit_server(lp).set_position(boat_at, at);
            assert_eq!(cart_position(lp, boat), at);
            game.tick_entities_walk(lp, true).unwrap();
            assert_eq!(cart_velocity(lp, cart).z, 0.14199999925494194);
            assert_eq!(riders(lp, cart), []);
            assert_eq!(riders(lp, carrier), [boat]);
        });
    });
}

/// A boat beside a cart that is too slow, holds a chest or already carries a pig is not picked up; only the occupied cart pushes it itself.
#[test]
#[ignore = "daily"]
fn slow_chest_and_occupied_carts_leave_boats_on_the_ground() {
    let slow = "Motion:[0d,0d,0.05d]";
    // Out of the boat's own reach, which would push the cart.
    let [far, _] = met(slow, "minecart", &[("oak_boat", 1.95, "")]);
    assert_eq!(far, (0.048, None, vec![0.0]));
    let [near, _] = met(slow, "minecart", &[("oak_boat", 1.75, "")]);
    assert_eq!(
        near,
        (-0.0020000007450580726, None, vec![0.050000000745058074])
    );
    let [chest, _] = met(MOVING, "chest_minecart", &[("oak_boat", 1.95, "")]);
    assert_eq!(
        chest,
        (0.14900000020861626, None, vec![0.05000000074505806])
    );
    let pig = r#"Motion:[0d,0d,0.2d],Passengers:[{id:"minecraft:pig",NoAI:1b}]"#;
    let [occupied, _] = met(pig, "minecart", &[("oak_boat", 1.85, "")]);
    assert_eq!(
        occupied,
        (0.19940000000000002, None, vec![0.09500000022351737])
    );
}

/// Mobs, boats and carts are met in one pass in the level's order: the first that can ride boards, and those before it slow the cart down while those after it do not.
#[test]
#[ignore = "daily"]
fn an_old_cart_meets_boats_mobs_and_carts_in_level_order() {
    let pig = ("pig", 1.7, "");
    let boat = ("oak_boat", 1.95, "");
    let raft = ("bamboo_raft", 1.96, "");
    let cart = ("minecart", 1.75, "");
    let golem = ("iron_golem", 1.95, "");
    let first = |others: &[(&str, f64, &str)]| met(MOVING, "minecart", others)[0].clone();
    let (motion, aboard, _) = first(&[pig, boat]);
    assert_eq!((motion, aboard), (0.192, Some(0)));
    let (motion, aboard, _) = first(&[boat, pig]);
    assert_eq!((motion, aboard), (0.192, Some(0)));
    let (motion, aboard, others) = first(&[boat, raft]);
    assert_eq!(
        (motion, aboard, others[1]),
        (0.192, Some(0), 0.1495000009164214)
    );
    let (motion, aboard, others) = first(&[raft, boat]);
    assert_eq!(
        (motion, aboard, others[1]),
        (0.192, Some(0), 0.14050000102072951)
    );
    let (motion, aboard, others) = first(&[cart, boat]);
    assert_eq!(
        (motion, aboard, others[0]),
        (0.07501166955069122, Some(1), 0.1296288269646647)
    );
    // The golem costs the cart speed only while the seat is still free.
    let (motion, aboard, _) = first(&[golem, boat]);
    assert_eq!((motion, aboard), (0.14199999925494194, Some(1)));
    let (motion, aboard, _) = first(&[boat, golem]);
    assert_eq!((motion, aboard), (0.192, Some(0)));
}

/// The motion of a minecart that rolls into the host at `z` = 1.6 after `prepare`, whether a boat at `boat_z` boarded it, and the host's motion.
fn met_host(
    cart_nbt: &str,
    boat_z: f64,
    player_first: bool,
    prepare: impl Fn(&mut ServerGame<'_>, &mut ServerTurn),
) -> (f64, bool, f64) {
    let mut out = None;
    with_resident_game(|game| {
        game.with_turn(|game, lp| {
            lay_track(game, lp);
            let cart = summon(game, lp, "minecart", 0.5, cart_nbt);
            let place_host = |game: &mut ServerGame<'_>, lp: &mut ServerTurn| {
                let at = Vec3::new(0.5, 200.0625, 1.6);
                let player = sunrise_sim::motion::PlayerMotion::new(game.motion, at);
                game.hold_console_body(lp, Box::new(player));
                bind_local_player(game, lp, 500, 500);
            };
            if player_first {
                place_host(game, lp);
            }
            let boat = summon(game, lp, "oak_boat", boat_z, "");
            if !player_first {
                place_host(game, lp);
            }
            prepare(game, lp);
            game.tick_entities_walk(lp, true).unwrap();
            out = Some((
                cart_velocity(lp, cart).z,
                riders(lp, cart) == [boat],
                lp.common.pl.player.as_ref().unwrap().velocity.z,
            ));
        });
    });
    out.unwrap()
}

/// A player is pushed by an empty moving minecart and never boards it, in section order with mobs and boats; one who climbs, sleeps or is on a team without collisions is not met.
#[test]
#[ignore = "daily"]
fn an_empty_moving_cart_pushes_players_and_takes_the_boat_behind_them() {
    let alone = met_host(MOVING, 4.5, true, |_, _| {});
    assert_eq!(alone, (0.14456583439065018, false, 0.04743416560934983));
    // Player ahead of the boat in section order slows the empty cart before the boat boards.
    let (motion, boarded, _) = met_host(MOVING, 1.95, true, |_, _| {});
    assert_eq!((motion, boarded), (0.14456583439065018, true));
    // Boat ahead of the player in section order boards first, so the cart keeps full speed.
    let (motion, boarded, _) = met_host(MOVING, 1.95, false, |_, _| {});
    assert_eq!((motion, boarded), (0.192, true));
    // Same when an earlier mob in section order boards before the player.
    with_resident_game(|game| {
        game.with_turn(|game, lp| {
            lay_track(game, lp);
            let cart = summon(game, lp, "minecart", 0.5, MOVING);
            let pig = summon(game, lp, "pig", 1.7, "");
            let at = Vec3::new(0.5, 200.0625, 1.6);
            let player = sunrise_sim::motion::PlayerMotion::new(game.motion, at);
            game.hold_console_body(lp, Box::new(player));
            bind_local_player(game, lp, 500, 500);
            game.tick_entities_walk(lp, true).unwrap();
            assert_eq!(cart_velocity(lp, cart).z, 0.192);
            assert_eq!(riders(lp, cart), [pig]);
            assert_eq!(
                lp.common.pl.player.as_ref().unwrap().velocity.z,
                0.04743416560934983
            );
        });
    });
    let unmet = (0.192, false, 0.0);
    let climbing = met_host(MOVING, 4.5, true, |game, lp| {
        let ladder = game.pack.assets.registry.default_state("minecraft:ladder");
        lp.common.lv.world.set(0, 200, 1, ladder.unwrap()).unwrap();
    });
    assert_eq!(climbing, unmet);
    let sleeping = met_host(MOVING, 4.5, true, |_, lp| {
        lp.common.pl.sleeping = Some([0, 200, 1])
    });
    assert_eq!(sleeping, unmet);
    let calm = met_host(MOVING, 4.5, true, |game, lp| {
        for command in ["team add calm", "team modify calm collisionRule never"] {
            assert!(game.as_console(lp, |g, lp| g.run_command(lp, command)));
        }
        let join = format!("team join calm {}", game.acting_player_name(lp));
        assert!(game.as_console(lp, |g, lp| g.run_command(lp, &join)));
    });
    assert_eq!(calm, unmet);
    // An occupied cart pushes the player but keeps its own speed.
    let pig = r#"Motion:[0d,0d,0.2d],Passengers:[{id:"minecraft:pig",NoAI:1b}]"#;
    let occupied = met_host(pig, 4.5, true, |_, _| {});
    assert_eq!((occupied.0, occupied.1), (0.19940000000000002, false));
    assert!(occupied.2 > 0.0);
}

/// A LAN guest slows an empty cart down and receives the reciprocal collision impulse in section order.
#[test]
#[ignore = "daily"]
fn an_empty_moving_cart_pushes_guests() {
    const GUEST: u32 = 40;
    for (boat_z, guest_first, expected_cart_z, expected_guest_z) in [
        (4.5, true, 0.14456583439065018, 0.04743416560934983),
        (1.95, true, 0.14456583439065018, -0.011726633103210905),
        (1.95, false, 0.192, -0.011726633103210905),
    ] {
        with_resident_game(|game| {
            game.with_turn(|game, lp| {
                lay_track(game, lp);
                let cart = summon(game, lp, "minecart", 0.5, MOVING);
                let host = sunrise_sim::motion::PlayerMotion::new(
                    game.motion,
                    Vec3::new(8.5, 200.0625, 8.5),
                );
                game.hold_console_body(lp, Box::new(host));
                bind_local_player(game, lp, 500, 500);
                open_fixture_hub(game, lp);
                let rx = add_fixture_guest_listening(game, GUEST);
                let place_guest = |game: &mut ServerGame<'_>, lp: &mut ServerTurn| {
                    let hub = &mut game.server.lan.as_mut().unwrap().hub;
                    hub.update_guest(GUEST, |g| g.loaded = true).unwrap();
                    let guest_motion = sunrise_sim::motion::PlayerMotion::new(
                        game.motion,
                        Vec3::new(0.5, 200.0625, 1.6),
                    );
                    give_admitted_guest_body(game, lp, GUEST, guest_motion, true);
                };
                if guest_first {
                    place_guest(game, lp);
                }
                let boat = summon(game, lp, "oak_boat", boat_z, "");
                if !guest_first {
                    place_guest(game, lp);
                }
                game.tick_entities_walk(lp, true).unwrap();
                assert_eq!(cart_velocity(lp, cart).z, expected_cart_z);
                assert_eq!(riders(lp, cart) == [boat], boat_z < 2.0);
                let guest_z = with_guest_body(game, GUEST, |guest| {
                    guest.body.motion().expect("guest motion body").velocity.z
                });
                assert_eq!(guest_z, expected_guest_z);
                // Entity.push only marks needsSync for trackers; Java never sends SetEntityMotion to the guest itself.
                let sent_z = rx.try_iter().find_map(|out| match out {
                    sunrise_sim::lan::Out::Packet(packet) => {
                        let mut reader = sunrise_protocol::buf::Reader::new(&packet);
                        let id = reader.varint().ok()?;
                        let sunrise_protocol::packets::play::Clientbound::SetEntityMotion(m) =
                            sunrise_protocol::packets::play::Clientbound::decode(id, reader.rest())
                                .ok()?
                        else {
                            return None;
                        };
                        (m.id == GUEST as i32).then_some(m.velocity[2])
                    }
                    _ => None,
                });
                assert!(
                    sent_z.is_none(),
                    "Entity.push must not send self SetEntityMotion to the guest, got {sent_z:?}"
                );
            });
        });
    }
    // Player riding a boat that boards the cart first in section order is now on the same vehicle and must not be pushed.
    with_resident_game(|game| {
        game.with_turn(|game, lp| {
            lay_track(game, lp);
            let cart = summon(game, lp, "minecart", 0.5, MOVING);
            let boat = summon(game, lp, "oak_boat", 1.95, "");
            let boat_id = lp.common.lv.store.base(boat).unwrap().id.get();
            let at = Vec3::new(0.5, 200.0625, 1.95);
            let player = sunrise_sim::motion::PlayerMotion::new(game.motion, at);
            game.hold_console_body(lp, Box::new(player));
            bind_local_player(game, lp, 500, 500);
            let host_id = game.server_own_entity_id(lp) as u32;
            let rider = game.mint_wire_actor(lp, host_id).expect("host actor");
            let vehicle = game.mint_wire_actor(lp, boat_id).expect("boat actor");
            game.start_riding_actor(
                lp,
                rider,
                vehicle,
                true,
                crate::game::server_side::ride_transitions::RideCause::Load,
            )
            .unwrap();
            game.tick_entities_walk(lp, true).unwrap();
            assert_eq!(cart_velocity(lp, cart).z, 0.192);
            assert_eq!(riders(lp, cart), [boat]);
            assert_eq!(lp.common.pl.player.as_ref().unwrap().velocity.z, 0.0);
        });
    });
}
