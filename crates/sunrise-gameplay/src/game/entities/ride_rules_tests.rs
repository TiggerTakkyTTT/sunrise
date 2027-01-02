//! What `Entity.startRiding`, `Entity.removeVehicle` and `Entity.canUsePortal` do for riders of every class.
use crate::game::{
    ServerGame,
    commands::data::entity_key,
    native_entity_refs::tests::with_game,
    native_guest_turn_tests::{give_admitted_guest_body, with_guests},
    sculk_server::TEST_POSTED_EVENTS,
    server_side::{ServerTurn, native_entity_riding::tests::lay_floor},
};
use mod_api::StartRidingRefusal;
use sunrise_core::geometry::Vec3;
use sunrise_gameplay_common::game::chat_common::ChatCommonGameExt1 as _;
use sunrise_gameplay_common::game::commands_common::{CommandsCommonGameExt2 as _, Target};
use sunrise_gameplay_common::game::native_entity_refs_common::NativeEntityRefsCommonGameExt1 as _;
use sunrise_gameplay_common::minecart_seat::dismount_offsets;
use sunrise_sim::{
    mobs::{MobEvent, Who},
    motion::PlayerMotion,
    pose::Pose,
    store::occupant::ServerOccupant,
};

const AT: [f64; 3] = [0.5, 64.0, 0.5];

fn summon(
    game: &mut ServerGame<'_>,
    lp: &mut ServerTurn,
    kind: &str,
    nbt: &str,
    at: [f64; 3],
) -> Target {
    let nbt = format!("{{NoGravity:1b,NoAI:1b,{nbt}}}");
    game.summon_with_nbt(lp, &format!("minecraft:{kind}"), at, &nbt)
        .unwrap_or_else(|e| panic!("{kind}: {e:?}"))
        .unwrap_or_else(|| panic!("{kind} is live"))
}

/// Runs `test` over a stone floor whose top is y 64.
fn floor(test: impl FnOnce(&mut ServerGame<'_>, &mut ServerTurn)) {
    with_game(|game| {
        game.with_turn(|game, lp| {
            lay_floor(game, lp);
            game.build_registries();
            test(game, lp);
        });
    });
}

fn position(lp: &ServerTurn, t: Target) -> Vec3 {
    let key = entity_key(lp, t.entity_id().unwrap()).expect("a live entity");
    lp.common.lv.store.base(key).unwrap().position()
}

fn rides(lp: &ServerTurn, t: Target) -> bool {
    let key = entity_key(lp, t.entity_id().unwrap()).expect("a live entity");
    let riding = lp.common.lv.store.riding();
    riding.is_passenger(ServerOccupant::Entity(key))
}

fn mount(game: &mut ServerGame<'_>, lp: &mut ServerTurn, rider: Target, vehicle: Target) {
    assert!(
        game.start_riding_target(lp, rider, vehicle, true),
        "{rider:?} mounts {vehicle:?}"
    );
}

fn stop(game: &mut ServerGame<'_>, lp: &mut ServerTurn, rider: Target) {
    let entity = game.entity(lp, rider.entity_id().unwrap()).unwrap();
    assert!(game.entity_stop_riding(lp, entity), "{rider:?} gets off");
}

/// The mount and dismount events posted while `f` runs.
fn ride_events<R>(f: impl FnOnce() -> R) -> (R, Vec<(&'static str, [f64; 3])>) {
    TEST_POSTED_EVENTS.with(|events| *events.borrow_mut() = Some(Vec::new()));
    let out = f();
    let posted = TEST_POSTED_EVENTS.with(|events| events.borrow_mut().take().unwrap());
    let rides = ["minecraft:entity_mount", "minecraft:entity_dismount"];
    let posted = posted
        .into_iter()
        .filter(|e| rides.contains(&e.0))
        .map(|e| (e.0, e.1))
        .collect();
    (out, posted)
}

/// `Entity.canUsePortal(false)` refuses a passenger of any class but `ThrowableProjectile`, whose override always answers true.
#[test]
#[ignore = "daily"]
fn no_passenger_uses_a_portal_but_a_throwable() {
    let stone = "Item:{id:\"minecraft:stone\",count:1}";
    floor(|game, lp| {
        for (kind, nbt, free, riding) in [
            ("item", stone, true, false),
            ("experience_orb", "Value:1s", true, false),
            ("armor_stand", "", true, false),
            ("arrow", "", true, false),
            ("trident", "", true, false),
            ("fireball", "", true, false),
            ("wind_charge", "", true, false),
            ("tnt", "fuse:80s", true, false),
            ("falling_block", "Time:1", true, false),
            ("oak_boat", "", true, false),
            ("minecart", "", true, false),
            ("tnt_minecart", "", true, false),
            ("zombie", "", true, false),
            ("snowball", "", true, true),
            ("egg", "", true, true),
            ("ender_pearl", "", true, true),
            ("experience_bottle", "", true, true),
            ("splash_potion", "", true, true),
            ("ender_dragon", "", false, false),
            ("wither", "", false, false),
        ] {
            let asked = |game: &ServerGame<'_>, lp: &ServerTurn, t: Target| {
                let key = entity_key(lp, t.entity_id().unwrap()).unwrap();
                game.can_use_portal(lp, key, lp.common.lv.store.base(key).unwrap())
            };
            let vehicle = summon(game, lp, "pig", "", AT);
            let rider = summon(game, lp, kind, nbt, AT);
            assert_eq!(asked(game, lp, rider), free, "a {kind} on its own");
            mount(game, lp, rider, vehicle);
            assert_eq!(asked(game, lp, rider), riding, "a {kind} on a pig");
            assert!(asked(game, lp, vehicle), "the pig under a {kind}");
            stop(game, lp, rider);
            assert_eq!(asked(game, lp, rider), free, "a {kind} off the pig");
            assert!(game.as_console(lp, |g, lp| g.run_command(lp, "kill @e[type=!player]")));
            game.tick_entities_walk(lp, true).unwrap();
        }
    });
}

/// `Entity.startRiding` posts `ENTITY_MOUNT` and `Entity.removeVehicle` posts `ENTITY_DISMOUNT`, whatever rides, both at the vehicle.
#[test]
#[ignore = "daily"]
fn every_rider_is_heard_mounting_and_getting_off() {
    floor(|game, lp| {
        let vehicle = summon(game, lp, "minecart", "", AT);
        for (kind, nbt) in [
            ("pig", ""),
            ("armor_stand", ""),
            ("item", "Item:{id:\"minecraft:stone\",count:1}"),
            ("arrow", ""),
            ("oak_boat", ""),
            ("tnt", "fuse:80s"),
            ("ender_dragon", ""),
        ] {
            let rider = summon(game, lp, kind, nbt, [2.5, 64.0, 2.5]);
            let ((), heard) = ride_events(|| mount(game, lp, rider, vehicle));
            assert_eq!(heard, [("minecraft:entity_mount", AT)], "a {kind}");
            let ((), heard) = ride_events(|| stop(game, lp, rider));
            assert_eq!(heard, [("minecraft:entity_dismount", AT)], "a {kind}");
        }
        let stand = summon(game, lp, "armor_stand", "Tags:[killme]", [2.5, 64.0, 2.5]);
        let ((), heard) = ride_events(|| mount(game, lp, stand, vehicle));
        assert_eq!(heard, [("minecraft:entity_mount", AT)]);
        let (killed, heard) =
            ride_events(|| game.as_console(lp, |g, lp| g.run_command(lp, "kill @e[tag=killme]")));
        assert!(killed);
        assert_eq!(heard, [("minecraft:entity_dismount", AT)]);
    });
}

/// `EntityType.loadPassengersRecursive` passes `startRiding` false for `sendEventAndTriggers`; `Entity.setRemoved` stops the riders' ride, which is heard.
#[test]
#[ignore = "daily"]
fn a_loaded_rider_is_silent_and_one_whose_vehicle_dies_is_heard() {
    floor(|game, lp| {
        let riders = "Passengers:[{id:\"minecraft:pig\",NoAI:1b},{id:\"minecraft:armor_stand\"}]";
        let (cart, heard) = ride_events(|| summon(game, lp, "minecart", riders, AT));
        assert_eq!(heard, []);
        let entity = game.entity(lp, cart.entity_id().unwrap()).unwrap();
        let (gone, heard) = ride_events(|| game.entity_discard(lp, entity));
        assert!(gone);
        assert_eq!(heard, [("minecraft:entity_dismount", AT); 2]);
    });
}

/// `Entity.removePassenger` starts the rider's `boardingCooldown` of 60 ticks, which `Entity.canRide` reads unless the ride is forced.
#[test]
#[ignore = "daily"]
fn every_rider_waits_out_its_boarding_cooldown_unless_forced() {
    floor(|game, lp| {
        for (kind, nbt) in [
            ("pig", ""),
            ("armor_stand", ""),
            ("item", "Item:{id:\"minecraft:stone\",count:1}"),
            ("minecart", ""),
        ] {
            let vehicle = summon(game, lp, "minecart", "", AT);
            let rider = summon(game, lp, kind, nbt, [2.5, 64.0, 2.5]);
            let plain = |game: &mut ServerGame<'_>, lp: &mut ServerTurn| {
                game.try_start_riding_target(lp, rider, vehicle, false)
            };
            assert_eq!(plain(game, lp), Ok(()), "a {kind} boards");
            stop(game, lp, rider);
            let refused = Err(StartRidingRefusal::CannotRide);
            assert_eq!(plain(game, lp), refused, "a {kind} just off");
            mount(game, lp, rider, vehicle);
            stop(game, lp, rider);
            for _ in 0..59 {
                game.tick_entities_walk(lp, true).unwrap();
            }
            assert_eq!(plain(game, lp), refused, "a {kind} after 59 ticks");
            game.tick_entities_walk(lp, true).unwrap();
            assert_eq!(plain(game, lp), Ok(()), "a {kind} after 60 ticks");
            assert!(game.as_console(lp, |g, lp| g.run_command(lp, "kill @e[type=!player]")));
            game.tick_entities_walk(lp, true).unwrap();
        }
    });
}

/// `WitherBoss.canRide`, `Warden.canRide` and `EnderDragon.canRide` return false.
#[test]
#[ignore = "daily"]
fn a_boss_and_a_warden_ride_only_when_forced() {
    floor(|game, lp| {
        for kind in ["wither", "warden", "ender_dragon"] {
            let vehicle = summon(game, lp, "minecart", "", AT);
            let rider = summon(game, lp, kind, "", [2.5, 64.0, 2.5]);
            let refused = Err(StartRidingRefusal::CannotRide);
            let plain = game.try_start_riding_target(lp, rider, vehicle, false);
            assert_eq!(plain, refused, "a {kind}");
            mount(game, lp, rider, vehicle);
        }
    });
}

/// `LivingEntity.stopRiding` sets the dragon down where its vehicle lets it off.
#[test]
#[ignore = "daily"]
fn a_dragon_gets_off_where_its_vehicle_lets_it() {
    floor(|game, lp| {
        let pig = summon(game, lp, "pig", "", [0.5, 70.0, 0.5]);
        let dragon = summon(game, lp, "ender_dragon", "", [2.5, 70.0, 2.5]);
        mount(game, lp, dragon, pig);
        stop(game, lp, dragon);
        // No floor is in reach of the pig's search, so on top of its box.
        let top = 70.0 + f64::from(0.9_f32);
        assert_eq!(position(lp, dragon), Vec3::new(0.5, top, 0.5));
    });
}

/// `LivingEntity.baseTick` under water, `LivingEntity.stabAttack` and `Entity.ejectPassengers` all call `stopRiding`, which places the rider.
#[test]
#[ignore = "daily"]
fn water_a_stab_and_an_eject_set_the_rider_down_off_the_mount() {
    floor(|game, lp| {
        let beside = Vec3::new(-0.5, 64.0, 0.5);
        for how in ["water", "stab", "eject"] {
            let pig = summon(game, lp, "pig", "", AT);
            let zombie = summon(game, lp, "zombie", "IsBaby:0b", [2.5, 64.0, 2.5]);
            let (mob, id) = (pig.entity_id().unwrap(), zombie.entity_id().unwrap());
            mount(game, lp, zombie, pig);
            match how {
                "water" => {
                    let key = entity_key(lp, id).unwrap();
                    let m = lp.common.lv.bodies.mobs.get_mut(key).unwrap();
                    m.fluids.eye_in_water = true;
                    game.dismount_underwater_mob_riders(lp);
                }
                "stab" => {
                    let target = Who::Mob(id);
                    game.mount_event(lp, &MobEvent::StabDismount { target });
                }
                _ => {
                    let from = Vec3::new(0.5, 64.0, 0.5);
                    game.mount_event(lp, &MobEvent::EjectPassengers { mob, from });
                }
            }
            assert!(!rides(lp, zombie), "{how}");
            assert_eq!(position(lp, zombie), beside, "{how}");
            assert!(game.as_console(lp, |g, lp| g.run_command(lp, "kill @e[type=!player]")));
            game.tick_entities_walk(lp, true).unwrap();
        }
    });
}

/// `Entity.startRiding` fires `START_RIDING_TRIGGER` for each player of `getIndirectPassengersStream`, whoever mounts.
#[test]
#[ignore = "daily"]
fn every_player_aboard_hears_a_goat_mount_the_boat() {
    const GOAT: &str = "minecraft:husbandry/ride_a_boat_with_a_goat";
    with_guests(|game| {
        game.with_turn(|game, lp| {
            lay_floor(game, lp);
            game.build_registries();
            let boat = summon(game, lp, "oak_boat", "", AT);
            for conn in [12, 13] {
                let body = PlayerMotion::new(game.motion, Vec3::new(2.5, 64.0, 2.5));
                let hub = &mut game.server.lan.as_mut().unwrap().hub;
                hub.update_guest(conn, |g| g.dimension = lp.common.lv.dim().id().into())
                    .unwrap();
                give_admitted_guest_body(game, lp, conn, body, true);
                mount(game, lp, Target::Guest(conn), boat);
            }
            let aboard = |game: &ServerGame<'_>| {
                [12, 13].map(|conn| {
                    let host = game.server.lan.as_ref().unwrap();
                    let key = host.hub.guest(conn).unwrap().player;
                    let progress = &game.server.players.get(key).unwrap().common.adv_progress;
                    progress.has(GOAT, "ride_a_boat_with_a_goat")
                })
            };
            assert_eq!(aboard(game), [false; 2], "no goat yet");
            let tree = game.advancement_tree();
            assert!(tree.list.iter().any(|a| a.id == GOAT), "{GOAT} is loaded");
            let goat = summon(game, lp, "goat", "", [2.5, 64.0, 2.5]);
            mount(game, lp, goat, boat);
            assert_eq!(aboard(game), [true; 2]);
        });
    });
}

/// Puts the block `name` with `properties` over its default state at `p`.
fn put(game: &ServerGame<'_>, lp: &mut ServerTurn, p: [i32; 3], name: &str, props: &[[&str; 2]]) {
    let registry = &game.pack.assets.registry;
    let default = registry.default_state(name).unwrap();
    let mut state = registry.state(default).unwrap().clone();
    for [key, value] in props {
        state.properties.insert((*key).into(), (*value).into());
    }
    let state = registry.id(&state).unwrap();
    lp.common.lv.world.set(p[0], p[1], p[2], state).unwrap();
}

/// `LivingEntity.dismountTo` ends in `Entity.teleportPassengers`: what rides the rider goes along in the same tick.
#[test]
#[ignore = "daily"]
fn what_rides_a_rider_moves_as_it_gets_off() {
    floor(|game, lp| {
        for (kind, height) in [("armor_stand", 1.975_f32), ("zombie", 0.0)] {
            let cart = summon(game, lp, "minecart", "", AT);
            let rider = summon(game, lp, kind, "IsBaby:0b", [2.5, 64.0, 2.5]);
            let pig = summon(game, lp, "pig", "", [4.5, 64.0, 2.5]);
            let boat = summon(game, lp, "oak_boat", "", [4.5, 64.0, 4.5]);
            mount(game, lp, rider, cart);
            mount(game, lp, pig, rider);
            mount(game, lp, boat, pig);
            stop(game, lp, rider);
            assert_eq!(position(lp, rider), Vec3::new(0.5, 64.0, -0.5), "a {kind}");
            for above in [pig, boat] {
                let at = position(lp, above);
                assert_eq!([at.x, at.z], [0.5, -0.5], "{above:?} on a {kind}");
                assert!(rides(lp, above), "{above:?} stays on");
            }
            if height > 0.0 {
                let seat = 64.0 + f64::from(height);
                assert!((position(lp, pig).y - seat).abs() < 1.0e-6, "{seat}");
                let tag = game.entity_tag_in_level(lp, pig, true).unwrap();
                let saved = sunrise_sim::save::doubles(&position(lp, pig).components());
                assert_eq!(tag.get("Pos"), Some(&saved));
            }
        }
    });
}

/// `AbstractMinecart.getMotionDirection`: a quarter turn from the cart's facing, or its facing itself with `minecart_improvements`.
#[test]
#[ignore = "daily"]
fn a_cart_lets_its_rider_off_beside_its_motion_direction() {
    floor(|game, lp| {
        for (improved, beside) in [(false, [0.5, -0.5]), (true, [-0.5, 0.5])] {
            if improved {
                crate::game::lava_cauldron_contact_tests::with_new_minecarts(game);
            }
            for kind in ["armor_stand", "zombie"] {
                let cart = summon(game, lp, "minecart", "", AT);
                let rider = summon(game, lp, kind, "IsBaby:0b", [2.5, 64.0, 2.5]);
                mount(game, lp, rider, cart);
                stop(game, lp, rider);
                let at = position(lp, rider);
                assert_eq!([at.x, at.z], beside, "a {kind}, improvements {improved}");
            }
        }
    });
}

/// `DismountHelper.nonClimbableShape`: a ladder and an open trapdoor leave the block below as the floor.
#[test]
#[ignore = "daily"]
fn a_rider_gets_off_a_cart_into_a_ladder_or_an_open_trapdoor() {
    floor(|game, lp| {
        for (block, props) in [
            ("ladder", &[["facing", "south"]][..]),
            ("oak_trapdoor", &[["facing", "south"], ["open", "true"]][..]),
        ] {
            put(game, lp, [0, 64, -1], &format!("minecraft:{block}"), props);
            for kind in ["armor_stand", "zombie"] {
                let cart = summon(game, lp, "minecart", "", AT);
                let rider = summon(game, lp, kind, "IsBaby:0b", [2.5, 64.0, 2.5]);
                mount(game, lp, rider, cart);
                stop(game, lp, rider);
                let beside = Vec3::new(0.5, 64.0, -0.5);
                assert_eq!(position(lp, rider), beside, "a {kind} by the {block}");
            }
        }
    });
}

/// `AbstractMinecart.getDismountLocationForPassenger` for a player: the same search, with the pose that fits.
#[test]
#[ignore = "daily"]
fn a_player_leaves_a_cart_onto_a_slab_and_crawls_out_of_a_low_tunnel() {
    with_guests(|game| {
        game.with_turn(|game, lp| {
            lay_floor(game, lp);
            game.build_registries();
            let body = PlayerMotion::new(game.motion, Vec3::new(2.5, 64.0, 2.5));
            give_admitted_guest_body(game, lp, 12, body, true);
            let cart = summon(game, lp, "minecart", "", AT);
            let leave = |game: &mut ServerGame<'_>, lp: &mut ServerTurn| {
                mount(game, lp, Target::Guest(12), cart);
                let key = entity_key(lp, cart.entity_id().unwrap()).unwrap();
                game.as_player(lp, 12, |game, lp| game.dismount_cart(lp, key))
                    .unwrap();
                let guest = game.command_guest_read(lp, 12).unwrap();
                let motion = guest.body.body.motion().unwrap();
                (motion.position, motion.pose)
            };
            put(
                game,
                lp,
                [0, 64, -1],
                "minecraft:stone_slab",
                &[["type", "bottom"]],
            );
            let on_slab = Vec3::new(0.5, 64.5, -0.5);
            assert_eq!(leave(game, lp), (on_slab, Pose::Standing));
            put(game, lp, [0, 64, -1], "minecraft:air", &[]);
            for (x, z) in dismount_offsets(1) {
                put(game, lp, [x, 65, z], "minecraft:stone", &[]);
            }
            let in_tunnel = Vec3::new(0.5, 64.0, -0.5);
            assert_eq!(leave(game, lp), (in_tunnel, Pose::Swimming));
        });
    });
}

/// Seats what rides `vehicle`, as its passengers' `rideTick` does.
fn ride_tick(game: &mut ServerGame<'_>, lp: &mut ServerTurn, vehicle: Target) {
    let key = entity_key(lp, vehicle.entity_id().unwrap()).unwrap();
    game.server_position_riders(lp, ServerOccupant::Entity(key));
}

/// `Entity.startRiding` calls `stopRiding` first: the rider waits for its first `rideTick` where the old vehicle set it down.
#[test]
#[ignore = "daily"]
fn a_mob_that_switches_vehicles_waits_beside_the_old_one() {
    floor(|game, lp| {
        let pig = summon(game, lp, "pig", "", AT);
        let boat = summon(game, lp, "oak_boat", "", [4.5, 64.0, 4.5]);
        let zombie = summon(game, lp, "zombie", "IsBaby:0b", [2.5, 64.0, 2.5]);
        mount(game, lp, zombie, pig);
        ride_tick(game, lp, pig);
        assert_eq!([position(lp, zombie).x, position(lp, zombie).z], [0.5; 2]);
        mount(game, lp, zombie, boat);
        assert_eq!(position(lp, zombie), Vec3::new(-0.5, 64.0, 0.5));
        ride_tick(game, lp, boat);
        assert_eq!([position(lp, zombie).x, position(lp, zombie).z], [4.5; 2]);
    });
}

/// `ConversionType.SINGLE`: the new mob takes the old one's seat and place, and the first passenger waits where the old mob set it down.
#[test]
#[ignore = "daily"]
fn a_mob_that_converts_while_riding_waits_for_its_ride_tick() {
    floor(|game, lp| {
        game.level_data.health_rules.difficulty = sunrise_world::food::Difficulty::Hard;
        let pig = summon(game, lp, "pig", "", AT);
        let villager = summon(game, lp, "villager", "", [2.5, 64.0, 2.5]);
        let chicken = summon(game, lp, "chicken", "", [2.5, 64.0, 4.5]);
        let killer = summon(game, lp, "zombie", "IsBaby:0b", [6.5, 64.0, 6.5]);
        mount(game, lp, villager, pig);
        mount(game, lp, chicken, villager);
        ride_tick(game, lp, pig);
        ride_tick(game, lp, villager);
        let seat = position(lp, villager);
        let key = entity_key(lp, villager.entity_id().unwrap()).unwrap();
        let top = seat.y + f64::from(lp.common.lv.bodies.mobs.get(key).unwrap().height());
        game.with_mob_synced(lp, key, |w| w.set_health(0.0));
        let ids = [killer, villager].map(|t| t.entity_id().unwrap());
        game.zombie_killed(lp, ids[0], ids[1]);
        let riding = lp.common.lv.store.riding();
        let pig_key = entity_key(lp, pig.entity_id().unwrap()).unwrap();
        let converted = riding.passengers_of(ServerOccupant::Entity(pig_key))[0];
        let converted_key = converted.entity_key().unwrap();
        assert_ne!(converted_key, key, "the zombie villager took the seat");
        let base = lp.common.lv.store.base(converted_key).unwrap();
        assert_eq!(base.position(), seat);
        assert!(rides(lp, chicken), "the chicken rides the zombie villager");
        assert_eq!(position(lp, chicken), Vec3::new(seat.x, top, seat.z));
    });
}
