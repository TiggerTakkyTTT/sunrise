//! `RideCommand.mount` calls `startRiding(vehicle, true, true)`: every type that `Entity.startRiding`
//! lets carry a passenger takes one, and `force` skips `canAddPassenger`.
use mod_api::StartRidingRefusal;
use std::collections::HashSet;
use sunrise_core::geometry::Vec3;
use sunrise_core::nbt::Tag;
use sunrise_core::position::ChunkPos;
use sunrise_gameplay::game::{ServerGame, server_side::ServerTurn};
use sunrise_gameplay_common::game::chat_common::ChatCommonGameExt1 as _;
use sunrise_gameplay_common::game::commands_common::Target;
use sunrise_gameplay_common::game::native_entity_refs_common::{
    NativeEntityRefsCommonGameExt1 as _, NativeEntityRefsCommonGameExt5 as _,
};
use sunrise_sim::entity_nbt;
use sunrise_sim::{motion::PlayerMotion, store::key::EntityKey, store::occupant::ServerOccupant};

/// The entity numbers of the pigs and of the vehicle they board.
const RIDER: i32 = 1;
const SECOND: i32 = 2;
const VEHICLE: i32 = 9;

/// Runs `test` over a stone floor whose top is y 64, with a pig as entity `RIDER` over it.
fn scene(test: impl FnOnce(&mut ServerGame<'_>, &mut ServerTurn)) {
    floor(|game, lp| {
        summon(game, lp, RIDER, "pig", "NoAI:1b");
        test(game, lp);
    });
}

/// Runs `test` over a stone floor whose top is y 64.
fn floor(test: impl FnOnce(&mut ServerGame<'_>, &mut ServerTurn)) {
    sunrise_gameplay::game::native_entity_refs::tests::with_game(|game| {
        game.with_turn(|game, lp| {
            sunrise_gameplay::game::native_entity_refs::tests::prepare_entity_ticking_neighborhood(
                game,
                lp,
                ChunkPos::new(0, 0),
            );
            game.build_registries();
            game.set_allow_commands(true);
            game.hold_console_body(
                lp,
                Box::new(PlayerMotion::new(game.motion, Vec3::new(2.5, 64.0, 2.5))),
            );
            assert!(game.run_command(lp, "forceload add 0 0"));
            game.sync_tick_chunks(lp);
            assert!(game.run_command(lp, "fill 0 63 0 15 63 15 minecraft:stone"));
            test(game, lp);
        });
    });
}

fn summon(game: &mut ServerGame<'_>, lp: &mut ServerTurn, n: i32, kind: &str, nbt: &str) {
    assert!(
        game.run_command(
            lp,
            &format!(
                "summon minecraft:{kind} 8.5 70 8.5 {{NoGravity:1b,UUID:[I;51774,0,0,{n}],{nbt}}}"
            )
        ),
        "{kind} is summoned"
    );
}

fn ride(game: &mut ServerGame<'_>, lp: &mut ServerTurn, rider: i32) -> bool {
    let uuid = |n: i32| format!("0000ca3e-0000-0000-0000-{n:012x}");
    game.run_command(lp, &format!("ride {} mount {}", uuid(rider), uuid(VEHICLE)))
}

fn key(lp: &ServerTurn, n: i32) -> Option<EntityKey> {
    let store = &lp.common.lv.store;
    let uuid = sunrise_sim::lan::playerdata::ints_uuid([51774, 0, 0, n]);
    store
        .by_uuid(uuid)?
        .entity_key()
        .filter(|&key| store.is_live(key))
}

fn position(lp: &ServerTurn, n: i32) -> Vec3 {
    let key = key(lp, n).expect("a live entity");
    lp.common.lv.store.base(key).unwrap().position()
}

/// The entity numbers aboard the vehicle, in `getPassengers` order.
fn aboard(lp: &ServerTurn) -> Vec<i32> {
    let vehicle = ServerOccupant::Entity(key(lp, VEHICLE).expect("a live vehicle"));
    let store = &lp.common.lv.store;
    store
        .riding()
        .passengers_of(vehicle)
        .iter()
        .map(|rider| store.base(rider.entity_key().unwrap()).unwrap().uuid[3])
        .collect()
}

/// The types with no seat of their own, each with the height its passenger sits at: `EntityTypes`'
/// `sized` height, which `EntityAttachment.PASSENGER` falls back to, and the dragon's declared 3.
const VEHICLES: &[(&str, &str, f32)] = &[
    ("item", "Item:{id:\"minecraft:stone\",count:1}", 0.25),
    ("experience_orb", "Value:1s", 0.5),
    ("arrow", "", 0.5),
    ("spectral_arrow", "", 0.5),
    ("trident", "", 0.5),
    ("tnt", "fuse:80s", 0.98),
    (
        "falling_block",
        "BlockState:{Name:\"minecraft:sand\"},Time:1",
        0.98,
    ),
    ("snowball", "", 0.25),
    ("egg", "", 0.25),
    ("ender_pearl", "", 0.25),
    ("experience_bottle", "", 0.25),
    ("splash_potion", "", 0.25),
    ("lingering_potion", "", 0.25),
    ("firework_rocket", "LifeTime:80", 0.25),
    ("eye_of_ender", "", 0.25),
    ("evoker_fangs", "Warmup:20", 0.8),
    ("shulker_bullet", "", 0.3125),
    ("fireball", "", 1.0),
    ("small_fireball", "", 0.3125),
    ("dragon_fireball", "", 1.0),
    ("wither_skull", "", 0.3125),
    ("wind_charge", "", 0.3125),
    ("breeze_wind_charge", "", 0.3125),
    ("llama_spit", "", 0.25),
    ("end_crystal", "", 2.0),
    ("area_effect_cloud", "Duration:80", 0.5),
    ("armor_stand", "", 1.975),
    ("block_display", "", 0.0),
    ("item_display", "", 0.0),
    ("text_display", "", 0.0),
    ("interaction", "height:1.5f", 1.5),
    ("ender_dragon", "NoAI:1b", 3.0),
];

#[test]
#[ignore = "daily"]
fn the_ride_command_mounts_a_mob_on_every_type_that_takes_a_passenger() {
    for &(kind, nbt, seat) in VEHICLES {
        scene(|game, lp| {
            summon(game, lp, VEHICLE, kind, nbt);
            assert!(ride(game, lp, RIDER), "{kind} takes a passenger");
            assert_eq!(aboard(lp), [RIDER], "{kind}");
            game.tick_entities_walk(lp, true).unwrap();
            assert_eq!(aboard(lp), [RIDER], "{kind} keeps it");
            let (pig, vehicle) = (position(lp, RIDER), position(lp, VEHICLE));
            assert_eq!(
                (pig.x, pig.z),
                (vehicle.x, vehicle.z),
                "the pig sits over the {kind}"
            );
            let height = pig.y - vehicle.y;
            assert!(
                (height - f64::from(seat)).abs() < 1.0e-6,
                "a pig sits {height} above a {kind}, not {seat}"
            );
        });
    }
}

/// `Marker` and `OminousItemSpawner` answer false to `couldAcceptPassenger`; a lightning bolt's type
/// is `noSave()`. `Entity.startRiding` asks both before it reads `force`.
#[test]
#[ignore = "daily"]
fn the_ride_command_is_refused_by_the_types_that_take_no_passenger() {
    for (kind, nbt) in [
        ("marker", ""),
        (
            "ominous_item_spawner",
            "spawn_item_after_ticks:80L,item:{id:\"minecraft:stone\",count:1}",
        ),
        ("lightning_bolt", ""),
    ] {
        scene(|game, lp| {
            summon(game, lp, VEHICLE, kind, nbt);
            assert!(!ride(game, lp, RIDER), "{kind} takes no passenger");
            assert!(aboard(lp).is_empty(), "{kind}");
        });
    }
}

#[test]
#[ignore = "daily"]
fn the_ride_command_seats_a_second_rider_on_a_full_vehicle_and_a_plain_mount_does_not() {
    for (kind, nbt) in [("oak_chest_boat", ""), ("minecart", ""), ("arrow", "")] {
        scene(|game, lp| {
            summon(game, lp, SECOND, "pig", "NoAI:1b");
            summon(game, lp, VEHICLE, kind, nbt);
            assert!(ride(game, lp, RIDER));
            let id = |lp: &ServerTurn, n| {
                let base = lp.common.lv.store.base(key(lp, n).unwrap()).unwrap();
                base.id.get()
            };
            let vehicle = game
                .entity(lp, id(lp, VEHICLE))
                .and_then(|entity| game.native_entity_target(lp, entity))
                .expect("the vehicle's target");
            for rider in [Target::Mob(id(lp, SECOND)), Target::Player] {
                assert_eq!(
                    game.try_start_riding_target(lp, rider, vehicle, false),
                    Err(StartRidingRefusal::Full),
                    "a {kind} with a passenger has no room for {rider:?}"
                );
            }
            assert_eq!(aboard(lp), [RIDER]);
            assert!(ride(game, lp, SECOND), "/ride forces the {kind}");
            assert_eq!(aboard(lp), [RIDER, SECOND]);
            game.tick_entities_walk(lp, true).unwrap();
            assert_eq!(aboard(lp), [RIDER, SECOND], "both stay aboard the {kind}");
        });
    }
}

/// Entity `n`'s own mark that it is a passenger, which it drops as it gets off.
fn is_passenger(lp: &ServerTurn, n: i32) -> bool {
    let key = key(lp, n).expect("a live mob");
    let passenger = lp.common.lv.bodies.mobs.get(key).unwrap().extra.passenger;
    let graph = lp.common.lv.store.riding();
    assert_eq!(passenger, graph.is_passenger(ServerOccupant::Entity(key)));
    passenger
}

/// `Entity.setRemoved` stops its passengers' ride; `getDismountLocationForPassenger` sets one that
/// gets off down on top of the vehicle's box.
#[test]
#[ignore = "daily"]
fn a_mob_leaves_an_item_it_rides_and_one_that_despawns() {
    for despawns in [false, true] {
        scene(|game, lp| {
            let age = if despawns { 5998 } else { 0 };
            let nbt = format!("Age:{age}s,Item:{{id:\"minecraft:stone\",count:1}}");
            summon(game, lp, VEHICLE, "item", &nbt);
            assert!(ride(game, lp, RIDER));
            game.tick_entities_walk(lp, true).unwrap();
            if despawns {
                game.tick_entities_walk(lp, true).unwrap();
                assert!(key(lp, VEHICLE).is_none(), "the item despawned");
            } else {
                assert!(game.run_command(lp, "ride @e[type=pig,limit=1] dismount"));
            }
            assert_eq!(position(lp, RIDER), Vec3::new(8.5, 70.25, 8.5));
            assert!(!is_passenger(lp, RIDER), "despawned: {despawns}");
        });
    }
}

/// The vehicle's turn sets its rider down, though the rider is the older entity, whose slot in the
/// tick is already past.
#[test]
#[ignore = "daily"]
fn an_older_rider_gets_off_in_the_tick_its_vehicle_goes() {
    for (kind, nbt) in [
        ("item", "Age:5990s,Item:{id:\"minecraft:stone\",count:1}"),
        ("experience_orb", "Age:5990s,Value:1s"),
        (
            "falling_block",
            "BlockState:{Name:\"minecraft:sand\"},Time:590",
        ),
        ("firework_rocket", "LifeTime:10"),
        ("eye_of_ender", ""),
        ("evoker_fangs", "Warmup:5"),
        ("area_effect_cloud", "Duration:20,WaitTime:0"),
    ] {
        scene(|game, lp| {
            summon(game, lp, VEHICLE, kind, nbt);
            assert!(ride(game, lp, RIDER));
            for _ in 0..100 {
                assert!(is_passenger(lp, RIDER), "aboard the {kind}");
                game.tick_entities_walk(lp, true).unwrap();
                if key(lp, VEHICLE).is_none() {
                    break;
                }
            }
            assert!(key(lp, VEHICLE).is_none(), "the {kind} is gone");
            assert!(!is_passenger(lp, RIDER), "off the {kind} at once");
        });
    }
}

/// `LivingEntity.dismountVehicle` starts from `Math.max(getY(), vehicle.getY())`: a zombie sits 0.7
/// below the top of its vehicle's box, so below the feet of a low one.
#[test]
#[ignore = "daily"]
fn a_mob_that_sits_below_its_vehicles_feet_gets_off_at_their_height() {
    let seat = |lp: &ServerTurn| position(lp, SECOND).y;
    scene(|game, lp| {
        let nbt = "Age:5998s,Item:{id:\"minecraft:stone\",count:1}";
        summon(game, lp, VEHICLE, "item", nbt);
        summon(game, lp, SECOND, "zombie", "NoAI:1b,IsBaby:0b");
        assert!(ride(game, lp, SECOND));
        game.tick_entities_walk(lp, true).unwrap();
        assert!((seat(lp) - 69.55).abs() < 1.0e-6, "{}", seat(lp));
        game.tick_entities_walk(lp, true).unwrap();
        assert!(key(lp, VEHICLE).is_none(), "the item despawned");
        assert_eq!(position(lp, SECOND), Vec3::new(8.5, 70.0, 8.5));
    });
    for &(kind, nbt, _) in VEHICLES {
        scene(|game, lp| {
            summon(game, lp, VEHICLE, kind, nbt);
            summon(game, lp, SECOND, "zombie", "NoAI:1b,IsBaby:0b");
            assert!(ride(game, lp, SECOND));
            game.tick_entities_walk(lp, true).unwrap();
            let from = seat(lp).max(position(lp, VEHICLE).y);
            assert!(game.run_command(lp, &format!("kill @e[type={kind}]")));
            assert!(key(lp, VEHICLE).is_none(), "the {kind} is gone");
            assert!(!is_passenger(lp, SECOND), "off the {kind}");
            assert_eq!(seat(lp), from, "off the {kind}");
        });
    }
}

/// The passengers a saved vehicle is tested with: a mob, a listed vehicle and a plain object.
const RIDERS: &[(&str, &str)] = &[
    ("pig", "NoAI:1b"),
    ("minecart", ""),
    ("item", "Item:{id:\"minecraft:stick\",count:1}"),
];

/// Saves chunk 0, 0 and takes its entities out of the level; the records it saved.
fn unload(game: &mut ServerGame<'_>, lp: &mut ServerTurn) -> Vec<Tag> {
    let saved = game.entity_chunks(lp, &HashSet::from([(0, 0)]), true);
    for n in [RIDER, SECOND, VEHICLE] {
        assert!(key(lp, n).is_none(), "entity {n} left with its chunk");
    }
    saved.into_iter().flat_map(|(_, tags)| tags).collect()
}

/// Unloads chunk 0, 0 and loads it back; the records it saved.
fn reload(game: &mut ServerGame<'_>, lp: &mut ServerTurn) -> Vec<Tag> {
    let saved = unload(game, lp);
    lp.common.lv.world.queue_entity_nbt((0, 0), saved.clone());
    game.spawn_loaded_entities(lp);
    saved
}

/// Summons a `kind` as entity `VEHICLE` whose passengers have the `Passengers` elements `riders`.
fn summon_ridden(
    game: &mut ServerGame<'_>,
    lp: &mut ServerTurn,
    (kind, nbt): (&str, &str),
    riders: &str,
) {
    let comma = if nbt.is_empty() { "" } else { "," };
    let tree = format!("{nbt}{comma}Passengers:[{riders}]");
    summon(game, lp, VEHICLE, kind, &tree);
}

/// The `Passengers` element of a `kind` that is entity `n`.
fn passenger(n: i32, kind: &str, nbt: &str) -> String {
    format!("{{id:\"minecraft:{kind}\",NoGravity:1b,UUID:[I;51774,0,0,{n}],{nbt}}}")
}

/// Each saved record of this test's entities as its number and its vehicle's.
fn saved_seats(tags: &[Tag], vehicle: Option<i32>, seats: &mut Vec<(i32, Option<i32>)>) {
    for tag in tags {
        let n = match entity_nbt::uuid(tag) {
            Some([51774, 0, 0, n]) => Some(n),
            _ => None,
        };
        seats.extend(n.map(|n| (n, vehicle)));
        if let Some(Tag::List(riders)) = tag.get("Passengers") {
            saved_seats(riders, n, seats);
        }
    }
}

fn seats(tags: &[Tag]) -> Vec<(i32, Option<i32>)> {
    let mut seats = Vec::new();
    saved_seats(tags, None, &mut seats);
    seats
}

fn assert_seated(lp: &ServerTurn, rider: i32, seat: f32, what: &str) {
    let (at, vehicle) = (position(lp, rider), position(lp, VEHICLE));
    assert_eq!((at.x, at.z), (vehicle.x, vehicle.z), "{what}");
    let height = at.y - vehicle.y;
    assert!(
        (height - f64::from(seat)).abs() < 1.0e-6,
        "{what}: seated {height} above it, not {seat}"
    );
}

/// `EntityType.loadPassengersRecursive` seats every saved passenger, whatever the two types are.
#[test]
#[ignore = "daily"]
fn every_vehicle_and_its_passenger_come_back_seated_from_a_save() {
    for &(kind, nbt, seat) in VEHICLES {
        floor(|game, lp| {
            for &(rider, rider_nbt) in RIDERS {
                let what = format!("a {rider} on a {kind}");
                if rider == "pig" {
                    summon(game, lp, RIDER, rider, rider_nbt);
                    summon(game, lp, VEHICLE, kind, nbt);
                    assert!(ride(game, lp, RIDER), "{what}");
                } else {
                    let riders = passenger(RIDER, rider, rider_nbt);
                    summon_ridden(game, lp, (kind, nbt), &riders);
                }
                game.tick_entities_walk(lp, true).unwrap();
                assert_eq!(aboard(lp), [RIDER], "{what}");
                assert_seated(lp, RIDER, seat, &what);
                let expected = [(VEHICLE, None), (RIDER, Some(VEHICLE))];
                // The second save starts from loaded entities, whose kept records must not add a copy.
                for pass in ["first", "second", "chunk border"] {
                    if pass == "chunk border" {
                        // A rider over the next chunk still leaves and saves with its root's chunk.
                        let id = lp.common.lv.store.base(key(lp, RIDER).unwrap()).unwrap().id;
                        let seated = game.entity(lp, id.get()).unwrap();
                        game.entity_set_pos(lp, seated, [17.5, 70.0, 8.5]).unwrap();
                        let next = game.entity_chunks(lp, &HashSet::from([(1, 0)]), true);
                        let next: Vec<Tag> = next.into_iter().flat_map(|(_, tags)| tags).collect();
                        assert_eq!(seats(&next), [], "{what}: the next chunk's save");
                        assert_eq!(aboard(lp), [RIDER], "{what}: the next chunk's unload");
                    }
                    let saved = reload(game, lp);
                    assert_eq!(seats(&saved), expected, "{what}: {pass} save");
                    assert!(key(lp, VEHICLE).is_some(), "{what}: {pass} load, vehicle");
                    assert!(key(lp, RIDER).is_some(), "{what}: {pass} load, rider");
                    assert_eq!(aboard(lp), [RIDER], "{what}: {pass} load");
                    game.tick_entities_walk(lp, true).unwrap();
                    assert_eq!(aboard(lp), [RIDER], "{what}: tick after the {pass} load");
                    assert_seated(lp, RIDER, seat, &what);
                }
                unload(game, lp);
            }
        });
    }
}

/// A forced second passenger is over what `canAddPassenger` allows, which a load does not ask.
#[test]
#[ignore = "daily"]
fn passengers_over_the_vehicles_room_come_back_in_order_from_a_save() {
    for vehicle in [
        ("oak_chest_boat", ""),
        ("minecart", ""),
        ("arrow", ""),
        ("item", "Item:{id:\"minecraft:stone\",count:1}"),
        ("end_crystal", ""),
    ] {
        scene(|game, lp| {
            let kind = vehicle.0;
            summon_ridden(game, lp, vehicle, &passenger(SECOND, "minecart", ""));
            assert!(ride(game, lp, RIDER), "{kind}");
            assert_eq!(aboard(lp), [SECOND, RIDER], "{kind}");
            let saved = reload(game, lp);
            let expected = [
                (VEHICLE, None),
                (SECOND, Some(VEHICLE)),
                (RIDER, Some(VEHICLE)),
            ];
            assert_eq!(seats(&saved), expected, "{kind}");
            assert_eq!(aboard(lp), [SECOND, RIDER], "{kind}");
        });
    }
}

/// `SummonCommand.createEntity` reads the tree through `EntityType.loadEntityRecursive`.
#[test]
#[ignore = "daily"]
fn a_summoned_tree_seats_its_passengers_on_every_vehicle() {
    for &(kind, nbt, seat) in VEHICLES {
        floor(|game, lp| {
            for &(rider, rider_nbt) in RIDERS {
                let what = format!("a {rider} on a {kind}");
                let comma = if rider_nbt.is_empty() { "" } else { "," };
                let nested = passenger(SECOND, "arrow", "");
                let rider_nbt = format!("{rider_nbt}{comma}Passengers:[{nested}]");
                let riders = passenger(RIDER, rider, &rider_nbt);
                summon_ridden(game, lp, (kind, nbt), &riders);
                assert_eq!(aboard(lp), [RIDER], "{what}");
                let middle = ServerOccupant::Entity(key(lp, RIDER).unwrap());
                let top = ServerOccupant::Entity(key(lp, SECOND).expect("the nested rider"));
                let riding = lp.common.lv.store.riding();
                assert_eq!(riding.vehicle_of(top), Some(middle), "{what}");
                game.tick_entities_walk(lp, true).unwrap();
                assert_seated(lp, RIDER, seat, &what);
                unload(game, lp);
            }
        });
    }
}

/// `ServerLevel.tryAddFreshEntityWithPassengers` refuses the whole tree for one UUID the level holds.
#[test]
#[ignore = "daily"]
fn a_summoned_tree_with_a_passengers_uuid_in_use_is_refused_on_every_vehicle() {
    scene(|game, lp| {
        for &(kind, nbt, _) in VEHICLES {
            let comma = if nbt.is_empty() { "" } else { "," };
            let command = format!(
                "summon minecraft:{kind} 8.5 70 8.5 {{UUID:[I;51774,0,0,{VEHICLE}],{nbt}{comma}\
                 Passengers:[{{id:\"minecraft:item\",Item:{{id:\"minecraft:stick\",count:1}},\
                 Passengers:[{{id:\"minecraft:pig\",UUID:[I;51774,0,0,{RIDER}]}}]}}]}}"
            );
            assert!(!game.run_command(lp, &command), "{kind}");
            assert!(key(lp, VEHICLE).is_none(), "no part of the {kind}'s tree");
        }
    });
}
