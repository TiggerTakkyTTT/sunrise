//! `AbstractMountInventoryMenu.stillValid` asks
//! `player.isWithinEntityInteractionRange(mount, 4.0)`, the player's eyes to
//! the mount's box against the entity interaction range plus 4: a donkey's
//! menu stays open at 6.5 blocks and closes past 7, not at the 4.5 a
//! centre-to-centre check gives. A server checks its guest by
//! `Game::lan_mount_valid`.
use mod_api::EntityId;
use std::sync::{Arc, atomic::AtomicI32, mpsc};
use sunrise_core::geometry::Vec3;
use sunrise_protocol::packets::configuration::ClientInformation;
use sunrise_sim::store::base::{DEFAULT_MAX_AIR, EntityBase};
use sunrise_sim::store::cold::ColdBase;
use sunrise_sim::store::key::EntityKey;
use sunrise_sim::{
    lan::{Joined, PlayerSender, guest::Guest},
    mobs::{Mob, MobSyncedWork},
};

const DONKEY: u32 = 7;

/// A tamed, chested donkey at `(8.5, 64, 8.5)` and a guest whose eyes are
/// `gap` blocks east of its box (the box's east face is at 8.5 + its half
/// width, and the eyes sit inside its height).
fn guest_beside_a_donkey<'a>(
    resources: &'a mut Option<std::sync::Arc<sunrise_gameplay_common::game::Resources>>,
    gap: f64,
) -> (
    sunrise_gameplay::game::game_tests::tests::TestServerGame<'a>,
    Guest,
) {
    let mut fixture = sunrise_gameplay::game::game_tests::tests::server_game(resources);
    let guest = fixture.game_mut().with_turn(|game, lp| {
        let kind = game
            .res
            .mob_types()
            .get("minecraft:donkey")
            .expect("a donkey type")
            .clone();
        let mut mob = Mob::new(kind, 0.0);
        mob.extra.tame = true;
        let mut synced = MobSyncedWork::for_mob(&mob, Some(game.res.variants()));
        synced.species_mut().unwrap().set_chested(true);
        let base = EntityBase::new(
            EntityId::new(DONKEY).unwrap(),
            mob.kind.type_key,
            [0, 0, 0, DONKEY as i32],
            Vec3::new(8.5, 64.0, 8.5),
            DEFAULT_MAX_AIR,
        );
        game.admit_new_mob_with_synced(lp, base, ColdBase::new(), mob, &synced);
        let (tx, _rx) = mpsc::channel();
        let key = sunrise_sim::lan::PlayerSlab::allocate(
            &mut game.server.players,
            sunrise_sim::lan::ActorIdentity {
                conn: 2,
                uuid: 2,
                entity_id: 2,
                fake: false,
                name: "ReachGuest".into(),
            },
        )
        .unwrap();
        let mut guest = Guest::new(
            key,
            Joined {
                conn: 2,
                uuid: 2,
                name: "ReachGuest".into(),
                properties: Vec::new(),
                info: ClientInformation::new(2),
                brand: "test".into(),
                sender: PlayerSender::new(tx, Arc::default()),
                latency: Arc::new(AtomicI32::new(0)),
                address: "127.0.0.1:25565".parse().unwrap(),
                expected: false,
            },
            2,
            [8.5, 64.0, 8.5],
            2,
        );
        guest.dimension = "minecraft:overworld".into();
        guest.placed = true;
        guest.loaded = true;
        let at = [box_face(&*game, lp) + gap, 64.0, 8.5];
        game.server
            .players
            .get_mut(key)
            .unwrap()
            .body_parts()
            .seed(at);
        guest
    });
    (fixture, guest)
}

/// Puts the guest's eyes `gap` blocks east of the donkey's box.
fn move_guest(
    game: &mut sunrise_gameplay::game::ServerGame<'_>,
    lp: &sunrise_gameplay::game::server_side::ServerTurn,
    guest: &Guest,
    gap: f64,
) {
    let at = [box_face(&*game, lp) + gap, 64.0, 8.5];
    game.server
        .players
        .get_mut(guest.player)
        .unwrap()
        .body_parts()
        .body
        .set_position(at);
}

/// The east face of the donkey's box at `(8.5, 64, 8.5)`.
fn box_face(
    _game: &sunrise_gameplay::game::ServerGame<'_>,
    lp: &sunrise_gameplay::game::server_side::ServerTurn,
) -> f64 {
    let key = entity_key(lp, DONKEY).unwrap();
    8.5 + f64::from(lp.common.lv.bodies.mobs.get(key).unwrap().width()) / 2.0
}

fn entity_key(lp: &sunrise_gameplay::game::server_side::ServerTurn, id: u32) -> Option<EntityKey> {
    lp.common.lv.store.by_id(EntityId::new(id)?)?.entity_key()
}

/// A server checks its guest's mount menu against the guest's own entity
/// interaction range (`Player.isWithinEntityInteractionRange(mount, 4.0)`):
/// 3 + 4 blocks in survival, 5 + 4 in creative.
#[test]
#[ignore = "daily"]
fn a_guests_mount_menu_holds_to_its_own_entity_interaction_range_plus_four() {
    let mut resources = None;
    let (mut fixture, guest) = guest_beside_a_donkey(&mut resources, 5.0);
    let game = fixture.game_mut();
    game.with_turn(|game, lp| {
        assert!(
            game.lan_mount_valid(lp, &guest, DONKEY, 5),
            "the menu closed 5 blocks from the donkey's box"
        );
        move_guest(game, lp, &guest, 6.5);
        assert!(
            game.lan_mount_valid(lp, &guest, DONKEY, 5),
            "the menu closed 6.5 blocks from the donkey's box"
        );
        move_guest(game, lp, &guest, 7.5);
        assert!(
            !game.lan_mount_valid(lp, &guest, DONKEY, 5),
            "the menu stayed open 7.5 blocks from the donkey's box"
        );
        // Creative's entity interaction range is 5, so the menu holds to 9.
        game.server
            .players
            .get_mut(guest.player)
            .unwrap()
            .mode_parts()
            .set_mode(sunrise_core::game_mode::GameMode::Creative);
        move_guest(game, lp, &guest, 8.0);
        assert!(
            game.lan_mount_valid(lp, &guest, DONKEY, 5),
            "a creative guest's menu closed 8 blocks from the donkey's box"
        );
        move_guest(game, lp, &guest, 9.5);
        assert!(
            !game.lan_mount_valid(lp, &guest, DONKEY, 5),
            "a creative guest's menu stayed open 9.5 blocks from the donkey's box"
        );
        move_guest(game, lp, &guest, 1.0);
        assert!(
            !game.lan_mount_valid(lp, &guest, DONKEY, 0),
            "a menu opened before the donkey had its chest stayed open"
        );
    });
}
