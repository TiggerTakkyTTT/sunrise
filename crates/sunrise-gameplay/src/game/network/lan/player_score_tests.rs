//! `PlayerRef::increase_score` (`Player.increaseScore`) and the synced data that carries it.
use mod_api::{PlayerRecord, PlayerRef, WorldEpoch};
use sunrise_gameplay_common::game::native_server::NativeServerGameExt1 as _;
use sunrise_protocol::entity_data::{Value, serializer};
use sunrise_protocol::packets::play::Clientbound;

use super::living_flags_tests::{ARCHER, tick, with_tracked_archer};
use crate::game::ServerGame;
use crate::game::native_guest_turn_tests::{with_guest_body, with_guests_at};
use crate::game::server_side::{ServerAt, ServerTurn};
use crate::prepared_test_root::prepared_root;

/// The fixture's guests; each is its own connection, entity id and UUID.
const PLAYER: u32 = 12;
const OTHER: u32 = 13;

fn player(game: &ServerGame<'_>, lp: &ServerTurn, conn: u32) -> PlayerRef {
    game.player(lp, u128::from(conn)).unwrap()
}

fn increase(game: &mut ServerGame<'_>, lp: &mut ServerTurn, player: PlayerRef, by: i32) -> bool {
    player.increase_score(&mut ServerAt { g: game, lp }, by)
}

/// The score of the resting or suspended guest `conn`.
fn score<'a>(game: &'a mut ServerGame<'_>, conn: u32) -> &'a mut i32 {
    let host = game.server.lan.as_ref().unwrap();
    let record = game.server.players.by_conn_mut(host, conn).unwrap();
    &mut record.common.player_score
}

/// A score, the points added, and what `iadd` makes of them.
const SUMS: [(i32, i32, i32); 7] = [
    (0, 0, 0),
    (0, 5, 5),
    (5, -7, -2),
    (-2, 0, -2),
    (-2, 2, 0),
    (i32::MAX, 1, i32::MIN),
    (i32::MIN, -1, i32::MAX),
];

#[test]
#[ignore = "daily"]
fn the_score_takes_signed_points_and_wraps_wherever_the_player_is() {
    with_guests_at(prepared_root(&[]), |game| {
        game.with_turn(|game, lp| {
            let player = player(game, lp, PLAYER);
            for (before, points, after) in SUMS {
                let case = format!("{before} + {points}");
                *score(game, PLAYER) = before;
                assert!(increase(game, lp, player, points), "{case}");
                assert_eq!(*score(game, PLAYER), after, "at rest: {case}");

                game.as_player(lp, PLAYER, |game, lp| {
                    lp.common.pl.player_score = before;
                    assert!(increase(game, lp, player, points), "{case}");
                    assert_eq!(lp.common.pl.player_score, after, "acting: {case}");

                    lp.common.pl.player_score = before;
                    game.as_player(lp, OTHER, |game, lp| {
                        assert!(increase(game, lp, player, points), "{case}");
                        assert_eq!(lp.common.pl.player_score, 0, "the other's: {case}");
                    })
                    .unwrap();
                    assert_eq!(lp.common.pl.player_score, after, "suspended: {case}");
                    let xp = &lp.common.pl.experience;
                    assert_eq!((xp.level, xp.progress, xp.total), (0, 0.0, 0), "{case}");
                })
                .unwrap();
            }
            assert_eq!(*score(game, OTHER), 0);
        });
    });
}

/// A dead player's score changes; a handle that names nobody writes nothing.
#[test]
#[ignore = "daily"]
fn a_dead_players_score_changes_and_a_stale_handles_does_not() {
    with_guests_at(prepared_root(&[]), |game| {
        game.with_turn(|game, lp| {
            let player = player(game, lp, PLAYER);
            with_guest_body(game, PLAYER, |parts| parts.death.dead = true);
            assert!(increase(game, lp, player, 3));
            assert_eq!(*score(game, PLAYER), 3);

            let stale = mod_api::__private::game::player_ref(
                WorldEpoch::new(u64::MAX),
                PlayerRecord::new(7).unwrap(),
                player.uuid(),
            );
            assert!(!increase(game, lp, stale, 3));
            assert_eq!(*score(game, PLAYER), 3);
        });
    });
}

/// Each score (`DATA_SCORE_ID`, slot 18) `packets` give the archer, in order.
fn scores(packets: &[Clientbound]) -> Vec<i32> {
    let data = packets.iter().filter_map(|packet| match packet {
        Clientbound::SetEntityData(data) if data.id == ARCHER as i32 => Some(&data.values),
        _ => None,
    });
    data.flatten()
        .filter_map(|(slot, kind, value)| match value {
            Value::Int(score) if *slot == 18 => {
                assert_eq!(*kind, serializer::INT);
                Some(*score)
            }
            _ => None,
        })
        .collect()
}

#[test]
#[ignore = "daily"]
fn the_player_and_a_watcher_are_told_the_new_score_once() {
    with_tracked_archer(0, |game, lp, archer, watcher| {
        let player = player(game, lp, ARCHER);
        for (points, told) in [(5, vec![5]), (0, vec![]), (-7, vec![-2])] {
            assert!(increase(game, lp, player, points));
            let (own, seen) = tick(game, lp, archer, watcher);
            assert_eq!(scores(&own), told, "the player, after {points}");
            assert_eq!(scores(&seen), told, "the watcher, after {points}");
            let (own, seen) = tick(game, lp, archer, watcher);
            assert_eq!((scores(&own), scores(&seen)), (vec![], vec![]));
        }
    });
}
