//! `MinecartTNT`'s click and fuse: vanilla has no `interact` override, so
//! flint and steel leaves the cart alone (`Entity.interact` passes), and
//! `primeFuse` plays `entity.tnt.primed` on the blocks source only when the
//! cart is not silent.
use sunrise_gameplay::game::game_tests::tests::server_game;
use sunrise_gameplay_common::game::minecarts::Minecart;
use sunrise_sim::store::key::EntityKey;

/// A server's game on the prepared resources, or None when they are absent
/// (CI has none: the tests then skip quietly).
pub(crate) fn server(
    resources: &mut Option<std::sync::Arc<sunrise_gameplay_common::game::Resources>>,
) -> Option<sunrise_gameplay::game::game_tests::tests::TestServerGame<'_>> {
    std::env::var_os("SUNRISE_TEST_RESOURCES")?;
    Some(server_game(resources))
}

pub(crate) fn entity_key(
    lp: &sunrise_gameplay::game::server_side::ServerTurn,
    id: u32,
) -> Option<EntityKey> {
    lp.common
        .lv
        .store
        .by_id(mod_api::EntityId::new(id)?)?
        .entity_key()
}

pub(crate) fn cart(lp: &sunrise_gameplay::game::server_side::ServerTurn, id: u32) -> &Minecart {
    let key = entity_key(lp, id).unwrap();
    lp.common.lv.bodies.carts.get(key).unwrap()
}

#[allow(unused_imports)]
pub(crate) use sunrise_gameplay::game::server_side::minecarts_server::minecart_tnt_tests::tnt_cart;

#[test]
fn a_silent_tnt_cart_primes_without_its_sound() {
    let mut resources = None;
    let Some(mut fixture) = server(&mut resources) else {
        return;
    };
    let game = fixture.game_mut();
    // Silent: the fuse is lit, the entity event goes out, no sound is played.
    game.with_turn(|game, lp| {
        tnt_cart(game, lp, 42, true);
        game.start_audio_capture();
        let key = entity_key(lp, 42).unwrap();
        let mut silent = cart(lp, 42).clone();
        game.activate_cart(lp, key, &mut silent, true);
        assert_eq!(silent.fuse, 80, "a silent cart still primes");
        assert!(
            lp.lv
                .lan_queues
                .entity_events
                .iter()
                .any(|(id, event)| *id == 42 && *event == 70),
            "a silent cart still broadcasts EntityEvent.TNT_PRIME: {:?}",
            lp.lv.lan_queues.entity_events
        );
        let sounds = std::mem::take(&mut game.server.pending_sounds);
        game.stop_audio_capture();
        assert!(sounds.is_empty(), "a silent cart hissed: {sounds:?}");

        // Not silent: exactly one `entity.tnt.primed` at the cart, on the blocks
        // source (`SoundSource.BLOCKS` ordinal 4), volume and pitch 1.
        tnt_cart(game, lp, 43, false);
        game.start_audio_capture();
        let key = entity_key(lp, 43).unwrap();
        let mut normal = cart(lp, 43).clone();
        game.activate_cart(lp, key, &mut normal, true);
        assert_eq!(normal.fuse, 80);
        let sounds = std::mem::take(&mut game.server.pending_sounds);
        game.stop_audio_capture();
        assert_eq!(sounds.len(), 1, "{sounds:?}");
        let sound = &sounds[0];
        assert_eq!(sound.event, "minecraft:entity.tnt.primed");
        assert_eq!(sound.position, [0.5, 64.0, 0.5]);
        assert_eq!(sound.volume, 1.0);
        assert_eq!(sound.pitch, 1.0);
        assert_eq!(sound.source, 4, "SoundSource.BLOCKS");
    });
}

#[test]
#[ignore = "daily"]
fn tnt_cart_survives_a_two_block_fall_and_explodes_at_three_blocks() {
    let mut resources = None;
    let Some(mut fixture) = server(&mut resources) else {
        return;
    };
    let game = fixture.game_mut();
    game.with_turn(|game, lp| {
        let stone = game
            .pack
            .assets
            .registry
            .default_state("minecraft:stone")
            .unwrap();
        lp.common.lv.world.chunks.insert(
            (0, 0),
            std::sync::Arc::new(sunrise_level::chunk::Chunk::empty(0, 0)),
        );
        lp.common.lv.world.set(0, 63, 0, stone).unwrap();
        assert!(game.ui.rules.set_string("tnt_explodes", "true"));

        // 2-block fall (< 3.0): TNT cart lands without exploding and survives.
        tnt_cart(game, lp, 51, false);
        let key_short = entity_key(lp, 51).unwrap();
        let mut short_fall = cart(lp, 51).clone();
        short_fall.fall_distance = 2.0;
        let survived = game.move_cart(
            lp,
            key_short,
            &mut short_fall,
            sunrise_core::geometry::Vec3::new(0.0, -0.1, 0.0),
            false,
        );
        assert!(survived, "a 2-block fall must not explode a TNT minecart");
        assert!(lp.common.lv.bodies.carts.contains(key_short));

        // 3-block fall (>= 3.0): TNT cart explodes on landing and is removed.
        tnt_cart(game, lp, 52, false);
        let key_threshold = entity_key(lp, 52).unwrap();
        let mut threshold_fall = cart(lp, 52).clone();
        threshold_fall.fall_distance = 3.0;
        let survived = game.move_cart(
            lp,
            key_threshold,
            &mut threshold_fall,
            sunrise_core::geometry::Vec3::new(0.0, -0.1, 0.0),
            false,
        );
        assert!(!survived, "a 3-block fall must explode a TNT minecart");
        assert!(!lp.common.lv.bodies.carts.contains(key_threshold));

        // Separately triggered explosion via explode_cart still destroys a TNT cart.
        tnt_cart(game, lp, 53, false);
        let key_triggered = entity_key(lp, 53).unwrap();
        let mut triggered = cart(lp, 53).clone();
        assert!(game.explode_cart(lp, key_triggered, &mut triggered, 0.0));
        assert!(!lp.common.lv.bodies.carts.contains(key_triggered));
    });
}
