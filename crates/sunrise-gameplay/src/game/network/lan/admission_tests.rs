use super::*;
use crate::game::{ServerGame, native_entity_refs::tests::with_game};
use std::{
    net::TcpStream,
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};
use sunrise_protocol::{
    PROTOCOL_VERSION,
    connection::Connection,
    crypto::offline_uuid,
    packets::{Empty, configuration as cfg, handshake, login, play},
    text::translatable,
};
use sunrise_sim::lan::{Lan, NetEvent};

const WAIT: Duration = Duration::from_secs(5);
const NAME: &str = "LoginFixture";
const DUPLICATE: &str = "multiplayer.disconnect.duplicate_login";
const SHUTDOWN: &str = "multiplayer.disconnect.server_shutdown";
const NOT_WHITELISTED: &str = "multiplayer.disconnect.not_whitelisted";

#[derive(Clone, Copy, Debug)]
enum Transport {
    Tcp,
    Pipe,
}

impl Transport {
    fn hello(self, game: &ServerGame<'_>) -> Connection {
        let lan = lan(game);
        let mut client = match self {
            Self::Tcp => {
                Connection::from_stream(TcpStream::connect(("127.0.0.1", lan.port)).unwrap())
                    .unwrap()
            }
            Self::Pipe => Connection::local(lan.connect_local().unwrap()),
        };
        client.reader.set_read_timeout(Some(WAIT)).unwrap();
        client
            .send(
                &handshake::Serverbound::Intention(handshake::Intention {
                    protocol: PROTOCOL_VERSION,
                    host: "localhost".into(),
                    port: lan.port,
                    intent: handshake::LOGIN,
                })
                .encode(),
            )
            .unwrap();
        client
            .send(
                &login::Serverbound::Hello(login::ServerHello {
                    name: NAME.into(),
                    uuid: offline_uuid(NAME),
                })
                .encode(),
            )
            .unwrap();
        client
    }

    fn setup(
        self,
        game: &mut ServerGame<'_>,
        lp: &mut crate::game::server_side::ServerTurn,
        allow: Arc<AtomicBool>,
    ) {
        let mut sync = SyncData::empty();
        sync.add_vanilla_dimension_types();
        let sync = Arc::new(sync);
        let net = NetConfig {
            listen: matches!(self, Self::Tcp),
            gate: Some(Arc::new(move |_, _, _, _| {
                (!allow.load(Ordering::Relaxed)).then(|| translatable(NOT_WHITELISTED, &[]))
            })),
            ..NetConfig::loopback(0, "Login fixture".into(), 3)
        };
        let lan = Lan::start_with(sync.clone(), net).unwrap();
        let encoder = ChunkEncoder::new(
            [] as [(Arc<str>, bool); 0],
            &sync.builtin,
            &[],
            &[],
            Default::default(),
        );
        let config = HubConfig {
            default_game_mode: 0,
            guest_commands: false,
            force_game_mode: false,
            hardcore: false,
            view_distance: 2,
            simulation_distance: 2,
            allow_flight: false,
            seed: 0,
            max_players: 3,
            integrated: true,
            levels: Default::default(),
            level_seeds: Default::default(),
        };
        game.install_test_hub(
            lp,
            Hub::new(lan, sync, encoder, config, game.loop_context.clone()),
        );
    }

    fn compression(self, client: &mut Connection) {
        if matches!(self, Self::Tcp) {
            let login::Clientbound::Compression(packet) = login_packet(client) else {
                panic!("expected login compression");
            };
            client.set_compression(packet.threshold);
        }
    }

    fn configure(self, game: &ServerGame<'_>) -> Connection {
        let mut client = self.hello(game);
        self.compression(&mut client);
        configure(&mut client);
        client
    }
}

fn lan<'a>(game: &'a ServerGame<'_>) -> &'a Lan {
    &game.server.lan.as_ref().unwrap().hub.lan
}

fn stage(game: &ServerGame<'_>, event: impl Fn(&NetEvent) -> bool) {
    lan(game).stage_test_event(event).unwrap();
}

fn turn(game: &mut ServerGame<'_>, lp: &mut crate::game::server_side::ServerTurn) {
    game.server.level_pass = Default::default();
    let _holding = sunrise_sim::lan::Holding::start();
    game.tick_lan_ingress(lp);
}

fn login_packet(client: &mut Connection) -> login::Clientbound {
    let (id, body) = client.recv().unwrap();
    login::Clientbound::decode(id, &body).unwrap()
}

fn configure(client: &mut Connection) {
    assert!(matches!(
        login_packet(client),
        login::Clientbound::LoginFinished(_)
    ));
    client
        .send(&login::Serverbound::LoginAcknowledged(Empty).encode())
        .unwrap();
    loop {
        let (id, body) = client.recv().unwrap();
        match cfg::Clientbound::decode(id, &body).unwrap() {
            cfg::Clientbound::SelectKnownPacks(packs) => {
                client
                    .send(&cfg::Serverbound::SelectKnownPacks(packs).encode())
                    .unwrap();
            }
            cfg::Clientbound::FinishConfiguration(_) => break,
            cfg::Clientbound::Disconnect(packet) => {
                panic!("configuration refused: {:?}", packet.reason)
            }
            _ => {}
        }
    }
}

fn finish(game: &ServerGame<'_>, client: &mut Connection) {
    client
        .send(&cfg::Serverbound::FinishConfiguration(Empty).encode())
        .unwrap();
    stage(game, |event| matches!(event, NetEvent::Joined(..)));
}

fn play_login(client: &mut Connection, selected: i32) {
    assert_eq!(
        client.recv().unwrap().0,
        sunrise_protocol::ids::play::clientbound::LOGIN
    );
    loop {
        let (id, body) = client.recv().unwrap();
        if id == sunrise_protocol::ids::play::clientbound::SET_HELD_SLOT {
            let play::Clientbound::SetHeldSlot(packet) =
                play::Clientbound::decode(id, &body).unwrap()
            else {
                unreachable!();
            };
            assert_eq!(packet.slot, selected);
            return;
        }
        assert_ne!(id, sunrise_protocol::ids::play::clientbound::DISCONNECT);
    }
}

fn play_disconnect(client: &mut Connection, reason: &str) {
    loop {
        let (id, body) = client.recv().unwrap();
        if id == sunrise_protocol::ids::play::clientbound::DISCONNECT {
            let play::Clientbound::Disconnect(packet) =
                play::Clientbound::decode(id, &body).unwrap()
            else {
                unreachable!();
            };
            assert_eq!(packet.reason, translatable(reason, &[]));
            return;
        }
        assert_ne!(id, sunrise_protocol::ids::play::clientbound::LOGIN);
    }
}

fn no_login_finished(client: &mut Connection) {
    client
        .reader
        .set_read_timeout(Some(Duration::from_millis(100)))
        .unwrap();
    assert!(client.recv().unwrap_err().is_timed_out());
    client.reader.set_read_timeout(Some(WAIT)).unwrap();
}

fn place(
    game: &mut ServerGame<'_>,
    lp: &mut crate::game::server_side::ServerTurn,
    transport: Transport,
) -> (Connection, u32) {
    let mut client = transport.configure(game);
    finish(game, &mut client);
    turn(game, lp);
    play_login(&mut client, 0);
    let hub = &mut game.server.lan.as_mut().unwrap().hub;
    let guest = hub.guests.iter().find(|g| g.placed).unwrap();
    let (conn, key) = (guest.conn, guest.player);
    *game.server.players.get_mut(key).unwrap().parts().selected = 5;
    (client, conn)
}

#[test]
#[ignore = "daily"]
fn duplicate_login_waits_for_gameplay_leave_on_tcp_and_pipe() {
    with_game(|game| {
        game.with_turn(|game, lp| {
        for transport in [Transport::Tcp, Transport::Pipe] {
            for (physical_close, fail_save, cancel_waiter, paused) in [
                (false, false, false, false),
                (true, false, false, false),
                (false, true, true, true),
            ] {
                let world = tempfile::tempdir().unwrap();
                game.server.session.install_fixture_root(world.path());
                let file = playerdata::path(world.path(), offline_uuid(NAME));
                transport.setup(game, lp, Arc::new(AtomicBool::new(true)));
                let (old, old_conn) = place(game, lp, transport);
                if fail_save {
                    std::fs::create_dir_all(&file).unwrap();
                }
                let duplicate = |event: &NetEvent| matches!(event, NetEvent::Duplicate(conns) if conns == &[old_conn]);
                if cancel_waiter {
                    let mut cancelled = transport.hello(game);
                    transport.compression(&mut cancelled);
                    stage(game, duplicate);
                    drop(cancelled);
                }
                let mut replacement = transport.hello(game);
                transport.compression(&mut replacement);
                stage(game, duplicate);
                let old = if physical_close {
                    drop(old);
                    stage(
                        game,
                        |event| matches!(event, NetEvent::Left(conn, _) if *conn == old_conn),
                    );
                    None
                } else {
                    Some(old)
                };
                assert_eq!(lan(game).shared.online(), 1);
                assert!(!file.is_file());
                no_login_finished(&mut replacement);
                if paused {
                    game.server.level_pass = Default::default();
                    let _holding = sunrise_sim::lan::Holding::start();
                    game.tick_lan_ingress(lp);
                    game.tick_lan(lp, true);
                } else {
                    turn(game, lp);
                }
                assert_eq!(lan(game).shared.online(), 0);
                assert_eq!(file.is_file(), !fail_save);
                if let Some(mut old) = old {
                    play_disconnect(&mut old, DUPLICATE);
                }
                configure(&mut replacement);
                finish(game, &mut replacement);
                turn(game, lp);
                play_login(&mut replacement, if fail_save { 0 } else { 5 });
                assert_eq!(lan(game).shared.online(), 1);
            }
        }
        });
    });
}

#[test]
#[ignore = "daily"]
fn configuration_finish_rechecks_admission_on_tcp_and_pipe() {
    with_game(|game| {
        game.with_turn(|game, lp| {
            for transport in [Transport::Tcp, Transport::Pipe] {
                let world = tempfile::tempdir().unwrap();
                game.server.session.install_fixture_root(world.path());
                for reverse in [false, true] {
                    transport.setup(game, lp, Arc::new(AtomicBool::new(true)));
                    let mut first = transport.configure(game);
                    let mut second = transport.configure(game);
                    assert_eq!(lan(game).shared.online(), 0);
                    let (winner, loser) = if reverse {
                        (&mut second, &mut first)
                    } else {
                        (&mut first, &mut second)
                    };
                    finish(game, winner);
                    finish(game, loser);
                    turn(game, lp);
                    play_login(winner, 0);
                    play_disconnect(loser, DUPLICATE);
                    assert_eq!(lan(game).shared.online(), 1);
                }

                let allow = Arc::new(AtomicBool::new(true));
                transport.setup(game, lp, allow.clone());
                let mut refused = transport.configure(game);
                allow.store(false, Ordering::Relaxed);
                finish(game, &mut refused);
                turn(game, lp);
                play_disconnect(&mut refused, NOT_WHITELISTED);
                assert_eq!(lan(game).shared.online(), 0);

                for acknowledge_before_stop in [false, true] {
                    transport.setup(game, lp, Arc::new(AtomicBool::new(true)));
                    let mut stopping = transport.configure(game);
                    if acknowledge_before_stop {
                        finish(game, &mut stopping);
                    }
                    game.stop_network_transport();
                    if !acknowledge_before_stop {
                        stopping
                            .send(&cfg::Serverbound::FinishConfiguration(Empty).encode())
                            .unwrap();
                    }
                    play_disconnect(&mut stopping, SHUTDOWN);
                    assert_eq!(lan(game).shared.online(), 0);
                }

                transport.setup(game, lp, Arc::new(AtomicBool::new(true)));
                let (_old, conn) = place(game, lp, transport);
                let mut waiter = transport.hello(game);
                transport.compression(&mut waiter);
                stage(
                    game,
                    |event| matches!(event, NetEvent::Duplicate(conns) if conns == &[conn]),
                );
                no_login_finished(&mut waiter);
                game.stop_network_transport();
                let login::Clientbound::Disconnect(reason) = login_packet(&mut waiter) else {
                    panic!("stopping server finished a waiting login");
                };
                assert!(reason.reason_json.contains(SHUTDOWN));
                assert_eq!(lan(game).shared.online(), 1);
            }
        });
    });
}

fn hello_named(game: &ServerGame<'_>, name: &str) -> Connection {
    let lan = lan(game);
    let mut client = Connection::local(lan.connect_local().unwrap());
    client.reader.set_read_timeout(Some(WAIT)).unwrap();
    client
        .send(
            &handshake::Serverbound::Intention(handshake::Intention {
                protocol: PROTOCOL_VERSION,
                host: "localhost".into(),
                port: lan.port,
                intent: handshake::LOGIN,
            })
            .encode(),
        )
        .unwrap();
    client
        .send(
            &login::Serverbound::Hello(login::ServerHello {
                name: name.into(),
                uuid: offline_uuid(name),
            })
            .encode(),
        )
        .unwrap();
    client
}

fn setup_pipe_with_code_of_conduct(
    game: &mut ServerGame<'_>,
    lp: &mut crate::game::server_side::ServerTurn,
    code_of_conducts: Vec<(String, String)>,
) {
    let mut sync = SyncData::empty();
    sync.add_vanilla_dimension_types();
    let sync = Arc::new(sync);
    let net = NetConfig {
        listen: false,
        code_of_conducts,
        ..NetConfig::loopback(0, "Pipe fixture".into(), 4)
    };
    let lan = Lan::start_with(sync.clone(), net).unwrap();
    let encoder = ChunkEncoder::new(
        [] as [(Arc<str>, bool); 0],
        &sync.builtin,
        &[],
        &[],
        Default::default(),
    );
    let config = HubConfig {
        default_game_mode: 0,
        guest_commands: false,
        force_game_mode: false,
        hardcore: false,
        view_distance: 2,
        simulation_distance: 2,
        allow_flight: false,
        seed: 0,
        max_players: 4,
        integrated: true,
        levels: Default::default(),
        level_seeds: Default::default(),
    };
    game.install_test_hub(
        lp,
        Hub::new(lan, sync, encoder, config, game.loop_context.clone()),
    );
}

fn join_pipe_named(
    game: &mut ServerGame<'_>,
    lp: &mut crate::game::server_side::ServerTurn,
    name: &str,
) -> Connection {
    let mut client = hello_named(game, name);
    configure(&mut client);
    finish(game, &mut client);
    turn(game, lp);
    play_login(&mut client, 0);
    client
}

fn recv_until_code_of_conduct(client: &mut Connection) -> String {
    assert!(matches!(
        login_packet(client),
        login::Clientbound::LoginFinished(_)
    ));
    client
        .send(&login::Serverbound::LoginAcknowledged(Empty).encode())
        .unwrap();
    loop {
        let (id, body) = client.recv().unwrap();
        match cfg::Clientbound::decode(id, &body).unwrap() {
            cfg::Clientbound::SelectKnownPacks(packs) => {
                client
                    .send(&cfg::Serverbound::SelectKnownPacks(packs).encode())
                    .unwrap();
            }
            cfg::Clientbound::CodeOfConduct(packet) => return packet.text,
            cfg::Clientbound::Disconnect(packet) => {
                panic!(
                    "configuration refused before code of conduct: {:?}",
                    packet.reason
                )
            }
            _ => {}
        }
    }
}

fn recv_until_finish_configuration(client: &mut Connection) {
    loop {
        let (id, body) = client.recv().unwrap();
        match cfg::Clientbound::decode(id, &body).unwrap() {
            cfg::Clientbound::FinishConfiguration(_) => return,
            cfg::Clientbound::Disconnect(packet) => {
                panic!(
                    "configuration refused after code of conduct: {:?}",
                    packet.reason
                )
            }
            _ => {}
        }
    }
}

#[test]
#[ignore = "daily"]
fn failed_packet_handling_disconnects_offending_client_and_keeps_other_sessions_isolated() {
    with_game(|game| {
        game.with_turn(|game, lp| {
            let world = tempfile::tempdir().unwrap();
            game.server.session.install_fixture_root(world.path());
            setup_pipe_with_code_of_conduct(game, lp, Vec::new());

            let mut bad_action = join_pipe_named(game, lp, "BadAction");
            let mut good = join_pipe_named(game, lp, "GoodClient");
            assert_eq!(lan(game).shared.online(), 2);

            // Mark clients loaded so PlayerAction is not ignored by `hasClientLoaded`.
            for client in [&mut bad_action, &mut good] {
                client
                    .send(&play::Serverbound::PlayerLoaded(Empty).encode())
                    .unwrap();
                stage(game, |event| matches!(event, NetEvent::Packet(..)));
                turn(game, lp);
            }

            // Negative sequence in PlayerAction fails ackBlockChangesUpTo -> disconnect.packetError.
            bad_action
                .send(
                    &play::Serverbound::PlayerAction(play::PlayerAction {
                        action: 0,
                        pos: [0, 64, 0],
                        direction: 1,
                        sequence: -1,
                    })
                    .encode(),
                )
                .unwrap();
            stage(game, |event| matches!(event, NetEvent::Packet(..)));
            turn(game, lp);
            play_disconnect(&mut bad_action, "disconnect.packetError");

            // A second client sending UseItem with a negative sequence is disconnected on the
            // transport layer (`conn.rs`) with `disconnect.packetError`.
            let mut bad_use = join_pipe_named(game, lp, "BadUse");
            bad_use
                .send(
                    &play::Serverbound::UseItem(play::UseItem {
                        hand: 0,
                        sequence: -1,
                        yaw: 0.0,
                        pitch: 0.0,
                    })
                    .encode(),
                )
                .unwrap();
            play_disconnect(&mut bad_use, "disconnect.packetError");

            // GoodClient remains connected and its subsequent valid packet succeeds.
            good.send(
                &play::Serverbound::PlayerAction(play::PlayerAction {
                    action: 0,
                    pos: [0, 64, 0],
                    direction: 1,
                    sequence: 7,
                })
                .encode(),
            )
            .unwrap();
            stage(game, |event| matches!(event, NetEvent::Packet(..)));
            turn(game, lp);

            let good_guest = game
                .server
                .lan
                .as_ref()
                .unwrap()
                .hub
                .guests
                .iter()
                .find(|g| g.name == "GoodClient")
                .expect("GoodClient must remain connected");
            assert!(!good_guest.disconnect_pending);
        });
    });
}

#[test]
#[ignore = "daily"]
fn code_of_conduct_concurrent_accept_reject_and_reconnect_do_not_crash_server() {
    with_game(|game| {
        game.with_turn(|game, lp| {
            let world = tempfile::tempdir().unwrap();
            game.server.session.install_fixture_root(world.path());
            setup_pipe_with_code_of_conduct(
                game,
                lp,
                vec![("en_us".into(), "Be kind.".into())],
            );

            // Three concurrent clients enter configuration and receive the code of conduct.
            let mut alice = hello_named(game, "Alice");
            let mut bob = hello_named(game, "Bob");
            let mut charlie = hello_named(game, "Charlie");

            assert_eq!(recv_until_code_of_conduct(&mut alice), "Be kind.");
            assert_eq!(recv_until_code_of_conduct(&mut bob), "Be kind.");
            assert_eq!(recv_until_code_of_conduct(&mut charlie), "Be kind.");

            // Bob rejects by disconnecting; Charlie violates protocol with premature FinishConfiguration.
            drop(bob);
            charlie
                .send(&cfg::Serverbound::FinishConfiguration(Empty).encode())
                .unwrap();
            assert!(
                charlie.recv().is_err(),
                "premature FinishConfiguration before code-of-conduct acceptance should close connection"
            );

            // Alice accepts and joins cleanly.
            alice
                .send(&cfg::Serverbound::AcceptCodeOfConduct(Empty).encode())
                .unwrap();
            recv_until_finish_configuration(&mut alice);
            finish(game, &mut alice);
            turn(game, lp);
            play_login(&mut alice, 0);

            // Bob reconnects, accepts the code of conduct, and joins alongside Alice.
            let mut bob_retry = hello_named(game, "Bob");
            assert_eq!(recv_until_code_of_conduct(&mut bob_retry), "Be kind.");
            bob_retry
                .send(&cfg::Serverbound::AcceptCodeOfConduct(Empty).encode())
                .unwrap();
            recv_until_finish_configuration(&mut bob_retry);
            finish(game, &mut bob_retry);
            turn(game, lp);
            play_login(&mut bob_retry, 0);

            assert_eq!(lan(game).shared.online(), 2);
            assert!(
                !playerdata::path(world.path(), offline_uuid("Charlie")).exists(),
                "rejected client must not write player data"
            );
        });
    });
}
