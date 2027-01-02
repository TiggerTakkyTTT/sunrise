//! `EndGatewayBlock.entityInside` and `Entity.handlePortal` over whole level
//! ticks: every entity that may use a portal leaves through an End gateway, in
//! the End and in any other level where the gateway has an exit.

use std::sync::{
    Arc, Mutex,
    atomic::{AtomicU32, Ordering},
};
use sunrise_core::geometry::Vec3;
use sunrise_gameplay::game::ServerGame;
use sunrise_gameplay::game::native_entity_refs::tests::with_game;
use sunrise_gameplay::game::server_side::{ServerTurn, actors::ActorRef};
use sunrise_gameplay_common::game::Dim;
use sunrise_gameplay_common::game::chat_common::ChatCommonGameExt1 as _;
use sunrise_level::chunk::Chunk;
use sunrise_sim::mobs::path::{Path, PathNode, PathType};
use sunrise_sim::store::base::{BaseFlags, EntityBase};
use sunrise_sim::store::occupant::ServerOccupant;

/// Every kind here has its own gateway: one stays shut for 40 ticks after each entity.
const TRAVELLERS: [(&str, &str); 23] = [
    (
        "item",
        r#"Item:{id:"minecraft:coal",count:9},PickupDelay:0s"#,
    ),
    ("experience_orb", "Value:5s"),
    ("pig", "NoAI:1b"),
    ("oak_boat", ""),
    ("minecart", ""),
    ("arrow", ""),
    ("spectral_arrow", ""),
    ("trident", ""),
    ("ender_pearl", ""),
    ("snowball", ""),
    ("egg", ""),
    ("experience_bottle", ""),
    ("splash_potion", ""),
    ("lingering_potion", ""),
    ("fireball", ""),
    ("small_fireball", ""),
    ("dragon_fireball", ""),
    ("wither_skull", ""),
    ("wind_charge", ""),
    ("breeze_wind_charge", ""),
    ("shulker_bullet", ""),
    ("tnt", "fuse:80s"),
    ("falling_block", r#"BlockState:"minecraft:sand",Time:1"#),
];

fn in_level(dim: Dim, test: impl FnOnce(&mut ServerGame<'_>, &mut ServerTurn)) {
    with_game(|game| {
        game.with_turn(|game, lp| {
            game.build_registries();
            game.set_allow_commands(true);
            if dim != Dim::Overworld {
                game.adopt_level_dim(lp, dim).unwrap();
            }
            for z in [0, -1] {
                lp.common
                    .lv
                    .world
                    .chunks
                    .insert((0, z), Arc::new(Chunk::empty(0, z)));
                lp.common.load_ticking_neighbourhood(0, z);
                lp.lv.streaming.forced.insert((0, z));
            }
            test(game, lp);
        });
    });
}

fn run(game: &mut ServerGame<'_>, lp: &mut ServerTurn, command: &str) {
    assert!(game.run_command(lp, command), "{command}");
}

/// A gateway at 4 `y` 0 that leads exactly to 4 `exit` -10.
fn gateway(game: &mut ServerGame<'_>, lp: &mut ServerTurn, y: i32, exit: i32) {
    run(
        game,
        lp,
        &format!(
            "setblock 4 {y} 0 minecraft:end_gateway{{Age:300L,ExactTeleport:1b,exit_portal:[I;4,{exit},-10]}}"
        ),
    );
}

/// Summons a weightless `kind` at 4.5 `y` 0.5 under the UUID [`entity`] finds.
fn summon(
    game: &mut ServerGame<'_>,
    lp: &mut ServerTurn,
    uuid: i32,
    kind: &str,
    y: f64,
    fields: &str,
) {
    let comma = if fields.is_empty() { "" } else { "," };
    run(
        game,
        lp,
        &format!(
            "summon minecraft:{kind} 4.5 {y} 0.5 {{UUID:[I;0,0,0,{uuid}],NoGravity:1b{comma}{fields}}}"
        ),
    );
}

fn entity(lp: &ServerTurn, uuid: i32) -> &EntityBase {
    let store = &lp.common.lv.store;
    let uuid = sunrise_sim::lan::playerdata::ints_uuid([0, 0, 0, uuid]);
    let key = store
        .by_uuid(uuid)
        .and_then(|occupant| occupant.entity_key());
    store.base(key.expect("the entity is live")).unwrap()
}

fn tick(game: &mut ServerGame<'_>, lp: &mut ServerTurn, ticks: usize) {
    for _ in 0..ticks {
        game.tick_world(lp, true).unwrap();
    }
}

fn every_kind_leaves_through_a_gateway(dim: Dim) {
    in_level(dim, |game, lp| {
        let ys = || (0..TRAVELLERS.len() as i32).map(|i| (i + 1, 100 + 6 * i));
        for ((uuid, y), (kind, fields)) in ys().zip(TRAVELLERS) {
            gateway(game, lp, y, y - 50);
            summon(game, lp, uuid, kind, f64::from(y) + 0.2, fields);
        }
        tick(game, lp, 2);
        let stuck: Vec<_> = ys()
            .zip(TRAVELLERS)
            .filter_map(|((uuid, y), (kind, _))| {
                let at = entity(lp, uuid).position();
                (at != Vec3::new(4.5, f64::from(y - 50), -9.5)).then_some((kind, y, at))
            })
            .collect();
        assert!(stuck.is_empty(), "not at the exit: {stuck:#?}");
    });
}

#[test]
#[ignore = "daily"]
fn every_kind_leaves_through_a_gateway_in_the_end() {
    every_kind_leaves_through_a_gateway(Dim::End);
}

#[test]
#[ignore = "daily"]
fn every_kind_leaves_through_a_gateway_in_the_overworld() {
    every_kind_leaves_through_a_gateway(Dim::Overworld);
}

/// `LlamaSpit.tick` never applies block effects, so a spit neither leaves through a gateway nor
/// shuts it: the snowball that comes after it still goes through.
#[test]
#[ignore = "daily"]
fn llama_spit_passes_a_gateway_and_leaves_it_open() {
    in_level(Dim::End, |game, lp| {
        gateway(game, lp, 200, 150);
        // It reaches into the air above: a spit with no air around it is gone.
        summon(game, lp, 1, "llama_spit", 200.9, "");
        tick(game, lp, 3);
        assert_eq!(entity(lp, 1).position(), Vec3::new(4.5, 200.9, 0.5));
        assert!(lp.lv.portal_states.entities.is_empty());
        summon(game, lp, 2, "snowball", 200.9, "");
        tick(game, lp, 2);
        assert_eq!(entity(lp, 2).position(), Vec3::new(4.5, 150.0, -9.5));
        assert_eq!(entity(lp, 1).position(), Vec3::new(4.5, 200.9, 0.5));
    });
}

/// A projectile that meets a Nether portal crosses to the other level, but for a pearl.
#[test]
#[ignore = "daily"]
fn projectiles_cross_a_nether_portal_unless_they_miss_block_effects() {
    in_level(Dim::Overworld, |game, lp| {
        let kinds = ["snowball", "wind_charge", "llama_spit", "ender_pearl"];
        for (uuid, kind) in (1..).zip(kinds) {
            summon(game, lp, uuid, kind, 200.9, "");
        }
        tick(game, lp, 1);
        run(game, lp, "setblock 4 200 0 minecraft:nether_portal[axis=x]");
        game.find_entity_portals(lp);
        let crossing = |uuid| {
            let root = ActorRef::Entity(entity(lp, uuid).id);
            let pending = &game.server.portals.pending;
            pending.iter().any(|crossing| crossing.root == root)
        };
        assert_eq!([1, 2, 3, 4].map(crossing), [true, true, false, false]);
    });
}

/// `Entity.teleport` leaves the navigation alone; the teleport command is what stops it.
#[test]
#[ignore = "daily"]
fn a_mob_that_walks_into_a_gateway_keeps_its_path() {
    in_level(Dim::End, |game, lp| {
        run(game, lp, "fill 4 199 -3 4 199 3 minecraft:end_stone");
        gateway(game, lp, 200, 150);
        run(
            game,
            lp,
            "summon minecraft:pig 4.5 200 2.5 {UUID:[I;0,0,0,1]}",
        );
        let key = entity(lp, 1).key();
        let node = |z| PathNode {
            x: 4,
            y: 200,
            z,
            kind: PathType::Walkable,
        };
        let ai = &mut lp.common.lv.bodies.mobs.get_mut(key).unwrap().ai;
        // No goal of its own starts or stops a path meanwhile.
        ai.goals = Default::default();
        ai.nav.speed_modifier = 1.0;
        ai.nav.path = Some(Path {
            nodes: [2, 1, 0, -1, -2].map(node).to_vec(),
            next: 0,
            target: [4, 200, -2],
            dist_to_target: 0.0,
            reached: true,
        });
        for _ in 0..100 {
            tick(game, lp, 1);
            if entity(lp, 1).position().z < -5.0 {
                break;
            }
        }
        let at = entity(lp, 1).position();
        assert!(at.y <= 150.0 && at.z < -5.0, "the pig is at {at:?}");
        let nav = &lp.common.lv.bodies.mobs.get(key).unwrap().ai.nav;
        let path = nav.path.as_ref().expect("the pig still has its path");
        assert!(!path.is_done());
        assert_eq!(path.target, [4, 200, -2]);
    });
}

/// `portalCooldown` and `portalProcess` are fields of the entity: they go when it dies or unloads.
#[test]
#[ignore = "daily"]
fn a_dead_or_unloaded_entity_leaves_no_portal_state() {
    in_level(Dim::End, |game, lp| {
        let coal = r#"Item:{id:"minecraft:coal",count:9},PortalCooldown:100"#;
        let kinds = [
            ("item", coal),
            ("pig", "NoAI:1b,PortalCooldown:100"),
            ("oak_boat", "PortalCooldown:100"),
            ("snowball", "PortalCooldown:100"),
        ];
        // Of each kind one dies, one unloads with chunk 0 0, and one stays in chunk 0 -1.
        for (i, (kind, fields)) in (0..).zip(kinds) {
            let y = 200 + 10 * i;
            for (uuid, tag, z) in [(1, "dies", 0.5), (2, "unloads", 8.5), (3, "stays", -8.5)] {
                let uuid = 10 * i + uuid;
                run(
                    game,
                    lp,
                    &format!(
                        "summon minecraft:{kind} 4.5 {y} {z} {{UUID:[I;0,0,0,{uuid}],NoGravity:1b,Tags:[{tag}],{fields}}}"
                    ),
                );
            }
        }
        tick(game, lp, 1);
        let tracked = |lp: &ServerTurn| {
            let mut ids: Vec<u32> = lp.lv.portal_states.entities.keys().copied().collect();
            ids.sort_unstable();
            ids
        };
        let mut all: Vec<u32> = (0..4)
            .flat_map(|i| [1, 2, 3].map(|uuid| 10 * i + uuid))
            .map(|uuid| entity(lp, uuid).id.get())
            .collect();
        let mut staying = [3, 13, 23, 33].map(|uuid| entity(lp, uuid).id.get());
        all.sort_unstable();
        staying.sort_unstable();
        assert_eq!(tracked(lp), all);
        run(game, lp, "kill @e[tag=dies]");
        game.remove_unloading_entities(lp, &std::collections::HashSet::from([(0, 0)]));
        tick(game, lp, 1);
        assert_eq!(tracked(lp), staying);
        assert!(
            staying
                .iter()
                .all(|id| lp.lv.portal_states.entities[id].cooldown == 98)
        );
    });
}

#[test]
#[ignore = "daily"]
fn an_item_in_a_gateway_reaches_the_exit_two_ticks_later() {
    in_level(Dim::End, |game, lp| {
        gateway(game, lp, 200, 150);
        let coal = r#"Item:{id:"minecraft:coal",count:9},PickupDelay:0s"#;
        summon(game, lp, 1, "item", 200.2, coal);
        tick(game, lp, 1);
        assert_eq!(entity(lp, 1).position(), Vec3::new(4.5, 200.2, 0.5));
        tick(game, lp, 1);
        assert_eq!(entity(lp, 1).position(), Vec3::new(4.5, 150.0, -9.5));
        let id = entity(lp, 1).id.get();
        assert_eq!(lp.lv.portal_states.entities[&id].cooldown, 300);
    });
}

#[test]
#[ignore = "daily"]
fn a_traveller_keeps_its_motion_and_rotation_and_a_pearl_loses_both() {
    in_level(Dim::End, |game, lp| {
        for (uuid, y, kind) in [(1, 200, "pig"), (2, 220, "ender_pearl")] {
            gateway(game, lp, y, y - 50);
            let moving = "Motion:[0.05d,0.0d,0.0d],Rotation:[30f,10f]";
            summon(game, lp, uuid, kind, f64::from(y) + 0.2, moving);
        }
        tick(game, lp, 2);
        let (pig, pearl) = (entity(lp, 1), entity(lp, 2));
        assert!(pig.position().x > 4.5 && pig.position().z == -9.5);
        assert!(pig.velocity.x > 0.0);
        assert!(!pig.flags.contains(BaseFlags::ON_GROUND));
        assert_eq!(pearl.position(), Vec3::new(4.5, 170.0, -9.5));
        assert_eq!(pearl.velocity, Vec3::ZERO);
    });
}

#[test]
#[ignore = "daily"]
fn a_vehicle_takes_its_passenger_through_a_gateway() {
    in_level(Dim::End, |game, lp| {
        gateway(game, lp, 200, 150);
        let pig = r#"Passengers:[{id:"minecraft:pig",UUID:[I;0,0,0,2],NoAI:1b}]"#;
        summon(game, lp, 1, "minecart", 200.2, pig);
        tick(game, lp, 3);
        let (cart, pig) = (entity(lp, 1), entity(lp, 2));
        assert_eq!(cart.position(), Vec3::new(4.5, 150.0, -9.5));
        assert!((pig.position().y - 150.0).abs() < 1.0 && pig.position().z == -9.5);
        assert_eq!(
            lp.common
                .lv
                .store
                .riding()
                .vehicle_of(ServerOccupant::Entity(pig.key())),
            Some(ServerOccupant::Entity(cart.key()))
        );
    });
}

#[test]
#[ignore = "daily"]
fn entities_that_may_not_use_a_portal_stay_in_a_gateway() {
    in_level(Dim::End, |game, lp| {
        for y in [100, 120, 140, 160] {
            gateway(game, lp, y, y - 50);
        }
        summon(game, lp, 1, "wither", 100.2, "NoAI:1b");
        let coal = r#"Item:{id:"minecraft:coal",count:9},PortalCooldown:100"#;
        summon(game, lp, 2, "item", 120.2, coal);
        // The cart stops under the gateway; only its rider reaches into it.
        let pig = r#"Passengers:[{id:"minecraft:pig",UUID:[I;0,0,0,4],NoAI:1b}]"#;
        summon(game, lp, 3, "minecart", 139.2, pig);
        // A weightless stand is `noPhysics`, so no block affects it.
        summon(game, lp, 5, "armor_stand", 160.2, "");
        tick(game, lp, 5);
        for (uuid, y) in [(1, 100.2), (2, 120.2), (3, 139.2), (5, 160.2)] {
            assert_eq!(entity(lp, uuid).position(), Vec3::new(4.5, y, 0.5));
        }
        let pig = entity(lp, 4).position();
        assert!(pig.y < 140.0 && pig.y + 0.9 > 140.0 && pig.z == 0.5);
        // `setAsInsidePortal` restarts a cooldown that has not run out.
        let id = entity(lp, 2).id.get();
        assert!(lp.lv.portal_states.entities[&id].cooldown > 290);
    });
}

#[test]
#[ignore = "daily"]
fn an_entity_that_arrives_in_another_gateway_waits_out_its_cooldown_there() {
    in_level(Dim::End, |game, lp| {
        for (uuid, y, kind, fields) in [
            (1, 200, "item", r#"Item:{id:"minecraft:coal",count:9}"#),
            (2, 210, "ender_pearl", ""),
        ] {
            gateway(game, lp, y, y - 50);
            run(
                game,
                lp,
                &format!(
                    "setblock 4 {} -10 minecraft:end_gateway{{Age:300L,ExactTeleport:1b,exit_portal:[I;4,{},8]}}",
                    y - 50,
                    y - 100
                ),
            );
            summon(game, lp, uuid, kind, f64::from(y) + 0.2, fields);
        }
        tick(game, lp, 10);
        assert_eq!(entity(lp, 1).position(), Vec3::new(4.5, 150.0, -9.5));
        assert_eq!(entity(lp, 2).position(), Vec3::new(4.5, 160.0, -9.5));
        // The second gateway opens again after 40 ticks: the pearl's 2 ticks are over, the item's 300 are not.
        tick(game, lp, 50);
        assert_eq!(entity(lp, 1).position(), Vec3::new(4.5, 150.0, -9.5));
        assert_eq!(entity(lp, 2).position(), Vec3::new(4.5, 110.0, 8.5));
    });
}

#[test]
#[ignore = "daily"]
fn a_gateway_outside_the_end_without_an_exit_leads_nowhere() {
    in_level(Dim::Overworld, |game, lp| {
        run(game, lp, "setblock 4 200 0 minecraft:end_gateway{Age:300L}");
        summon(game, lp, 1, "ender_pearl", 200.2, "");
        tick(game, lp, 5);
        assert_eq!(entity(lp, 1).position(), Vec3::new(4.5, 200.2, 0.5));
    });
}

/// Pearls 1, 2 and 3 at rest at 4.5 `ys` 0.5. They joined in this order, but stand in the store
/// last to first: it moved its last row into the gap of each of the two older pearls that died.
fn pearls_out_of_store_order(game: &mut ServerGame<'_>, lp: &mut ServerTurn, ys: [f64; 3]) {
    for uuid in [8, 9] {
        summon(game, lp, uuid, "ender_pearl", 300.0, "Tags:[older]");
    }
    for (uuid, y) in (1..).zip(ys) {
        summon(game, lp, uuid, "ender_pearl", y, "Motion:[0d,0d,0d]");
    }
    run(game, lp, "kill @e[tag=older]");
    tick(game, lp, 1);
    let ids = [3, 2, 1].map(|uuid| entity(lp, uuid).id);
    let stored = lp.common.lv.store.iter_live_bases();
    assert!(stored.map(|(_, base)| base.id).eq(ids));
}

/// `EndGatewayBlock.entityInside` shuts the gateway behind the first entity the level ticks, so
/// the others follow in the order they joined.
#[test]
#[ignore = "daily"]
fn entities_in_one_gateway_leave_in_the_order_they_joined_the_level() {
    in_level(Dim::End, |game, lp| {
        pearls_out_of_store_order(game, lp, [200.2; 3]);
        gateway(game, lp, 200, 150);
        let mut left = Vec::new();
        for _ in 0..100 {
            tick(game, lp, 1);
            for uuid in 1..=3 {
                if entity(lp, uuid).position().z < 0.0 && !left.contains(&uuid) {
                    left.push(uuid);
                }
            }
        }
        assert_eq!(left, [1, 2, 3]);
    });
}

/// A projectile goes through a portal in its own tick: the order is the level's across portals too.
#[test]
#[ignore = "daily"]
fn projectiles_travel_in_the_order_they_joined_the_level() {
    in_level(Dim::End, |game, lp| {
        pearls_out_of_store_order(game, lp, [200.2, 220.2, 240.2]);
        for y in [200, 220, 240] {
            // The exit's chunk is not loaded, so the travellers wait for it in the order they left.
            run(
                game,
                lp,
                &format!(
                    "setblock 4 {y} 0 minecraft:end_gateway{{Age:300L,ExactTeleport:1b,exit_portal:[I;4000,100,4000]}}"
                ),
            );
        }
        tick(game, lp, 1);
        let waiting = &lp.lv.portal_states.gateway_arrivals;
        let travellers: Vec<_> = waiting.iter().map(|arrival| arrival.traveller).collect();
        assert_eq!(travellers, [1, 2, 3].map(|uuid| entity(lp, uuid).id.get()));
    });
}

/// A gateway at `x` `y` 0 that leads exactly to `x` `exit` -10.
fn gateway_at(game: &mut ServerGame<'_>, lp: &mut ServerTurn, x: i32, y: i32, exit: i32) {
    run(
        game,
        lp,
        &format!(
            "setblock {x} {y} 0 minecraft:end_gateway{{Age:300L,ExactTeleport:1b,exit_portal:[I;{x},{exit},-10]}}"
        ),
    );
}

const FALLING_SAND: &str = r#"BlockState:"minecraft:sand",Time:1"#;

/// A falling block meets the gateway in its own tick, as every other entity does: one that joined
/// before it has already shut the gateway.
#[test]
#[ignore = "daily"]
fn a_falling_block_finds_the_gateway_shut_by_an_entity_that_joined_before_it() {
    in_level(Dim::End, |game, lp| {
        let earlier = [
            (
                "item",
                r#"Item:{id:"minecraft:coal",count:9},PickupDelay:0s"#,
            ),
            ("pig", "NoAI:1b"),
            ("ender_pearl", ""),
            ("oak_boat", ""),
        ];
        let rows = || {
            (0..)
                .zip(earlier)
                .map(|(i, (kind, fields))| (2 * i + 1, 100 + 10 * i, kind, fields))
        };
        for (uuid, y, kind, fields) in rows() {
            gateway(game, lp, y, y - 50);
            summon(game, lp, uuid, kind, f64::from(y) + 0.2, fields);
            summon(
                game,
                lp,
                uuid + 1,
                "falling_block",
                f64::from(y) + 0.2,
                FALLING_SAND,
            );
        }
        tick(game, lp, 2);
        for (uuid, y, kind, _) in rows() {
            assert_eq!(entity(lp, uuid).position().z, -9.5, "the {kind}");
            let sand = entity(lp, uuid + 1).position();
            assert_eq!(
                sand,
                Vec3::new(4.5, f64::from(y) + 0.2, 0.5),
                "beside the {kind}"
            );
        }
    });
}

/// `Entity.checkInsideBlocks` asks every gateway a move meets: one that cools down takes nobody,
/// and an open one after it still does.
#[test]
#[ignore = "daily"]
fn an_open_gateway_takes_an_entity_that_also_touches_a_cooling_one() {
    in_level(Dim::End, |game, lp| {
        for (uuid, y, kind, fields) in [
            (1, 200, "oak_boat", ""),
            (2, 240, "falling_block", FALLING_SAND),
        ] {
            gateway_at(game, lp, 4, y, y - 50);
            gateway_at(game, lp, 5, y, y - 70);
            summon(game, lp, uuid + 10, "snowball", f64::from(y) + 0.2, "");
            tick(game, lp, 2);
            assert_eq!(entity(lp, uuid + 10).position().z, -9.5);
            run(
                game,
                lp,
                &format!(
                    "summon minecraft:{kind} 5.0 {y}.2 0.5 {{UUID:[I;0,0,0,{uuid}],NoGravity:1b{}{fields}}}",
                    if fields.is_empty() { "" } else { "," }
                ),
            );
            tick(game, lp, 2);
            let at = entity(lp, uuid).position();
            assert_eq!(at, Vec3::new(5.5, f64::from(y - 70), -9.5), "{kind}");
        }
    });
}

fn block(game: &ServerGame<'_>, lp: &ServerTurn, [x, y, z]: [i32; 3]) -> String {
    let state = lp.common.lv.world.block(x, y, z);
    game.res.facts().get(state).name.to_string()
}

/// `FallingBlockEntity.tick` lands with the position `handlePortal` left it at: a block that hit
/// the ground is placed at the exit.
#[test]
#[ignore = "daily"]
fn a_falling_block_lands_at_the_exit_in_the_tick_it_arrives() {
    in_level(Dim::End, |game, lp| {
        gateway(game, lp, 240, 180);
        run(game, lp, "setblock 4 239 0 minecraft:end_stone");
        run(game, lp, "setblock 4 179 -10 minecraft:end_stone");
        let down = format!("Motion:[0.0d,-0.5d,0.0d],{FALLING_SAND}");
        summon(game, lp, 1, "falling_block", 240.2, &down);

        tick(game, lp, 1);
        assert_eq!(block(game, lp, [4, 180, -10]), "minecraft:sand");
        assert_eq!(block(game, lp, [4, 240, 0]), "minecraft:end_gateway");
        assert!(lp.common.lv.bodies.falling.iter().next().is_none());
    });
}

/// The exit's chunk loads at once in Java, so a block that waits for it here must not go on
/// falling, or land, on this side.
#[test]
#[ignore = "daily"]
fn a_falling_block_holds_still_while_its_exit_loads() {
    in_level(Dim::End, |game, lp| {
        run(
            game,
            lp,
            "setblock 4 200 0 minecraft:end_gateway{Age:300L,ExactTeleport:1b,exit_portal:[I;4000,100,4000]}",
        );
        let down = format!("Motion:[0.0d,-0.5d,0.0d],{FALLING_SAND}");
        summon(game, lp, 1, "falling_block", 200.7, &down);
        tick(game, lp, 5);
        let sand = entity(lp, 1);
        assert_eq!(sand.position(), Vec3::new(4.5, 200.2, 0.5));
        assert_eq!(sand.velocity, Vec3::new(0.0, -0.5, 0.0));
    });
}

/// Logs the entities whose travel it is asked for, and refuses the one `refused` names.
struct Refuses {
    refused: Arc<AtomicU32>,
    asked: Arc<Mutex<Vec<u32>>>,
}

#[mod_api::__subscriptions]
impl mod_api::Hooks for Refuses {
    fn entity_travel_to_dimension(
        &self,
        _: &mut dyn mod_api::ServerHost,
        e: &mut mod_api::EntityTravelToDimensionEvent,
    ) -> mod_api::Flow {
        let id = e.entity.id().get();
        self.asked.lock().unwrap().push(id);
        if id == self.refused.load(Ordering::Relaxed) {
            mod_api::Flow::Cancel
        } else {
            mod_api::Flow::Continue
        }
    }
}

/// `Entity.teleportSameDimension` teleports each passenger, which asks for it: a refused one stays
/// behind with its own passengers, and the vehicle goes on.
#[test]
#[ignore = "daily"]
fn a_refused_passenger_stays_at_the_gateway_with_its_own_passengers() {
    for (refused, asked_for) in [(2, vec![1, 2]), (3, vec![1, 2, 3])] {
        let id = Arc::new(AtomicU32::new(0));
        let asked: Arc<Mutex<Vec<u32>>> = Arc::default();
        let gate = Refuses {
            refused: Arc::clone(&id),
            asked: Arc::clone(&asked),
        };
        let mods = vec![mod_api::ModEntry::new("refuses", Box::new(gate))].into();
        mod_platform::testing::with_mods(mods, || {
            in_level(Dim::End, |game, lp| {
                game.options.dedicated = Some(Vec::new());
                gateway(game, lp, 200, 150);
                let riders = r#"Passengers:[{id:"minecraft:pig",UUID:[I;0,0,0,2],NoAI:1b,Passengers:[{id:"minecraft:chicken",UUID:[I;0,0,0,3],NoAI:1b}]}]"#;
                summon(game, lp, 1, "minecart", 200.2, riders);
                id.store(entity(lp, refused).id.get(), Ordering::Relaxed);
                tick(game, lp, 2);
                let ids: Vec<_> = asked_for
                    .iter()
                    .map(|&uuid| entity(lp, uuid).id.get())
                    .collect();
                assert_eq!(*asked.lock().unwrap(), ids, "{refused} refused");
                let vehicle = |uuid| {
                    let at = ServerOccupant::Entity(entity(lp, uuid).key());
                    lp.common.lv.store.riding().vehicle_of(at)
                };
                let on = |uuid| Some(ServerOccupant::Entity(entity(lp, uuid).key()));
                assert_eq!(entity(lp, 1).position().z, -9.5);
                if refused == 2 {
                    assert_eq!((vehicle(2), vehicle(3)), (None, on(2)));
                    assert!(entity(lp, 2).position().z > 0.0);
                } else {
                    assert_eq!((vehicle(2), vehicle(3)), (on(1), None));
                    assert!(entity(lp, 2).position().z < 0.0);
                }
                assert!(entity(lp, 3).position().z > 0.0);
            });
        });
    }
}
