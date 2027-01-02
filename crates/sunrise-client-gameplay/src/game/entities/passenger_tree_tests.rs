//! `ClientLevel.tickPassenger` walks each passenger tree from its root: a vehicle that rides takes its seat before its own passengers take theirs.
use crate::game::client_side::native_client_session::tests::logged_client;
use crate::game::client_side::native_entity_refs::tests::with_client_game;
use crate::game::client_side::remote_client::tick::previous_tests::{add_entity, move_to};
use crate::game::{ClientGame, ClientTurn};
use sunrise_core::geometry::Vec3;
use sunrise_sim::motion::PlayerMotion;
use sunrise_sim::store::key::EntityKey;

const FIRST: i32 = 40;
const AWAY: Vec3 = Vec3::new(40.5, 64.0, 40.5);

fn scene(test: impl FnOnce(&mut ClientGame<'_>, &mut ClientTurn)) {
    mod_platform::testing::with_mods(Default::default(), || {
        with_client_game(|game| {
            game.with_here(|game, lp| {
                let _server = logged_client(game, lp);
                lp.common
                    .pl
                    .player
                    .set_live(PlayerMotion::new(game.common.motion, AWAY));
                test(game, lp);
            });
        });
    });
}

/// Where the client draws the entity with wire id `id`.
fn place(game: &ClientGame<'_>, id: i32) -> Vec3 {
    if let Some(display) = game.display(id) {
        let at = display.position();
        return Vec3::new(at.x, at.y, at.z);
    }
    let key = game.client.replicas.key_by_wire_i32(id).unwrap();
    game.client.replica_store.base(key).unwrap().position()
}

/// Spawns `kinds`, each on the one before it, and returns the root.
fn stack(game: &mut ClientGame<'_>, lp: &mut ClientTurn, kinds: &[&str]) -> EntityKey {
    let keys: Vec<EntityKey> = (FIRST..)
        .zip(kinds)
        .map(|(id, kind)| add_entity(game, lp, id, kind))
        .collect();
    for id in (FIRST..).take(kinds.len() - 1) {
        game.remote_set_passengers(lp, id, vec![id + 1]);
    }
    keys[0]
}

/// One pass seats every level of a tree on its root's new place, whatever types the levels are.
#[test]
#[ignore = "daily"]
fn a_passenger_tree_follows_its_moving_root_in_one_pass() {
    for kinds in [
        ["oak_boat", "minecart", "pig"].as_slice(),
        &["oak_boat", "minecart", "armor_stand", "pig"],
        &["pig", "minecart", "pig", "snowball"],
        &["oak_boat", "item", "zombie", "minecart", "pig"],
        &["minecart", "block_display", "pig", "item"],
        &["oak_boat", "minecart", "interaction", "pig"],
        &["pig", "pig", "pig", "pig", "pig", "pig"],
    ] {
        scene(|game, lp| {
            let kinds: Vec<String> = kinds.iter().map(|k| format!("minecraft:{k}")).collect();
            let kinds: Vec<&str> = kinds.iter().map(String::as_str).collect();
            let root = stack(game, lp, &kinds);
            for _ in 0..kinds.len() {
                game.client_position_riders(lp);
            }
            let ids = || (FIRST..).take(kinds.len());
            let before: Vec<Vec3> = ids().map(|id| place(game, id)).collect();
            move_to(game, root, Vec3::new(18.5, 70.0, 6.5));
            game.client_position_riders(lp);
            let once: Vec<Vec3> = ids().map(|id| place(game, id)).collect();
            for _ in 0..kinds.len() {
                game.client_position_riders(lp);
            }
            let settled: Vec<Vec3> = ids().map(|id| place(game, id)).collect();
            assert_eq!(once, settled, "{kinds:?}");
            for (level, (from, to)) in before.iter().zip(&once).enumerate() {
                assert!((to.x - from.x - 16.0).abs() < 1.0e-6, "{kinds:?} {level}");
                assert!((to.y - from.y - 6.0).abs() < 1.0e-6, "{kinds:?} {level}");
            }
        });
    }
}

/// A rider with no `VEHICLE` attachment of its own sits on its vehicle's passenger point.
#[test]
#[ignore = "daily"]
fn a_minecart_seats_every_rider_that_is_no_mob() {
    scene(|game, lp| {
        add_entity(game, lp, FIRST, "minecraft:minecart");
        let kinds = ["armor_stand", "minecart", "oak_boat", "item", "snowball"];
        let riders: Vec<i32> = (FIRST + 1..).take(kinds.len()).collect();
        for (&id, kind) in riders.iter().zip(kinds) {
            let key = add_entity(game, lp, id, &format!("minecraft:{kind}"));
            move_to(game, key, AWAY);
        }
        game.remote_set_passengers(lp, FIRST, riders.clone());
        game.client_position_riders(lp);
        let cart = place(game, FIRST);
        // `EntityTypes.MINECART`'s `passengerAttachments(0.1875F)`.
        let seat = Vec3::new(cart.x, cart.y + 0.1875, cart.z);
        for (&id, kind) in riders.iter().zip(kinds) {
            assert_eq!(place(game, id), seat, "{kind}");
        }
    });
}
