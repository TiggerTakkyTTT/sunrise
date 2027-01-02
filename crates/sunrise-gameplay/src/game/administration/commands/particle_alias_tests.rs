use crate::game::native_guest_turn_tests::{add_fixture_guest_listening, open_fixture_hub};
use sunrise_core::prepared_test_support::SERVER_INPUTS;
use sunrise_core::registry_aliases::{AliasRegistry, scope};
use sunrise_gameplay_common::game::chat_common::ChatCommonGameExt1 as _;
use sunrise_gameplay_common::game::execution_role::ExecutionRole;
use sunrise_protocol::packets::play::Clientbound;
use sunrise_sim::lan::Out;

#[test]
#[ignore = "daily"]
fn an_item_particle_shows_the_item_an_alias_names() {
    let root = crate::prepared_test_root::prepared_root(&[SERVER_INPUTS]);
    let role = ExecutionRole::IntegratedServer;
    crate::game::native_entity_refs::tests::with_game_role(root, role, |game| {
        let guest = game.with_turn(|game, lp| {
            game.set_allow_commands(true);
            game.build_registries();
            open_fixture_hub(game, lp);
            add_fixture_guest_listening(game, 12)
        });
        let _aliases = scope(&[(AliasRegistry::Item, "demo:old_ruby", "minecraft:diamond")]);
        let mut shown = |item: &str| {
            let command = format!("particle item{{item:{item}}} 3 64 5 0 0 0 0 1");
            game.with_turn(|game, lp| assert!(game.run_command(lp, &command), "{command}"));
            let bodies = guest.try_iter().flat_map(|out| match out {
                Out::Packet(body) => vec![body],
                Out::Packets(bodies) => bodies,
                Out::Disconnect(_) => Vec::new(),
            });
            let particles: Vec<_> = bodies
                .filter(|body| {
                    let mut reader = sunrise_protocol::buf::Reader::new(body);
                    let id = reader.varint().unwrap();
                    let packet = Clientbound::decode(id, reader.rest());
                    matches!(packet, Ok(Clientbound::LevelParticles(_)))
                })
                .collect();
            assert_eq!(particles.len(), 1, "{command}");
            particles
        };
        let diamond = shown("\"minecraft:diamond\"");
        assert_ne!(diamond, shown("\"minecraft:stone\""));
        assert_eq!(diamond, shown("\"demo:old_ruby\""));
        assert_eq!(diamond, shown("{id:\"demo:old_ruby\"}"));
    });
}
