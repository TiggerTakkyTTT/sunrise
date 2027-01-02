//! `AbstractMinecart`'s rider seat and dismount side: a villager or wandering
//! trader sits at the cart's own y, and the old behavior sets a rider down
//! beside its motion direction, not beside its facing.
use super::*;

/// `AbstractMinecart.getPassengerAttachmentPoint` lowers a villager's and a
/// wandering trader's seat to the cart's own y; any other rider keeps the
/// cart's 0.1875 attachment.
#[test]
fn a_villager_sits_on_the_cart_itself() {
    let at = Vec3::new(1.0, 10.0, 2.0);
    let cart = Minecart::new(CartKind::Rideable, at);
    let seat_of = |species, vehicle_attachment| {
        let rider = CartRider {
            species: Some(species),
            seat: 0,
            vehicle_attachment,
        };
        cart_seat(&cart, at, 0.0, rider)
    };
    let attachment = |species| cart_attachment(None, Some(species), 0);
    for species in [Species::Villager, Species::WanderingTrader] {
        assert_eq!(attachment(species), [0.0; 3], "{species:?}");
        // Neither has a `ridingOffset` of its own.
        let seat = seat_of(species, 0.0);
        assert!(
            (seat.y - 10.0).abs() < 1e-12,
            "{species:?} sits at {seat:?}"
        );
    }
    // A cow keeps the cart's 0.1875, less a `ridingOffset` if it had one.
    let cow = seat_of(Species::Cow, 0.0);
    assert!((cow.y - 10.1875).abs() < 1e-12, "a cow sits at {cow:?}");
    let lower = seat_of(Species::Cow, 0.7);
    assert!((lower.y - (10.1875 - 0.7)).abs() < 1e-12, "{lower:?}");
    // A zombie villager is no `Villager`.
    assert_eq!(attachment(Species::ZombieVillager), [0.0, PASSENGER_Y, 0.0]);
}

/// `EntityType.Builder.passengerAttachments`: a mod's cart has the points it sets, by place, the
/// last for every rider past them, and the top of its box when it sets none.
#[test]
fn a_mod_cart_has_its_own_attachments_or_its_box_top() {
    let declared = |keys: &str| {
        let json = format!(
            r#"{{"template":"minecraft:hopper_minecart","item":"minecraft:barrel"{keys}}}"#
        );
        let declared: sunrise_mod_package::content::EntityType =
            serde_json::from_str(&json).unwrap();
        MinecartType::from_content(&declared).unwrap()
    };
    let plain = declared("");
    assert_eq!(cart_attachment(Some(&plain), None, 0), [0.0, HEIGHT, 0.0]);
    let two = declared(r#","passenger_attachments":[0.5,[0.25,1.0,-0.5]]"#);
    assert_eq!(cart_attachment(Some(&two), None, 0), [0.0, 0.5, 0.0]);
    for seat in [1, 7] {
        assert_eq!(cart_attachment(Some(&two), None, seat), [0.25, 1.0, -0.5]);
    }
    let villager = cart_attachment(Some(&two), Some(Species::Villager), 0);
    assert_eq!(villager, [0.0; 3]);
}

/// `AbstractMinecart.getDismountLocationForPassenger` starts the search from
/// `getMotionDirection`, and `DismountHelper.offsetsForDirection` tries the
/// right of that direction first.
#[test]
fn an_eastbound_cart_sets_its_rider_down_on_its_south_side() {
    // `OldMinecartBehavior.tick`'s yaw of a cart moving east, flipped or not;
    // its `getMotionDirection` turns that facing clockwise, to east.
    for (yaw, flipped) in [(180.0, false), (0.0, true)] {
        let face = cart_motion_face(yaw, flipped, false);
        assert_eq!(
            dismount_offsets(face)[0],
            (0, 1),
            "yaw {yaw}, flipped {flipped}"
        );
    }
    // `MinecartBehavior.getMotionDirection` under the experiment is the
    // facing itself, so the first candidate stays east of a north-facing cart.
    let face = cart_motion_face(180.0, false, true);
    assert_eq!(dismount_offsets(face)[0], (1, 0));
}
