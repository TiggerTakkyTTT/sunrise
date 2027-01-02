//! `AbstractMinecart`'s rider seat and the side it sets a rider down on:
//! `getPassengerAttachmentPoint` and `getDismountLocationForPassenger`.
use crate::game::minecarts::HEIGHT;
use sunrise_sim::{minecart_types::MinecartType, mobs::Species};

/// The `passengerAttachments(0.1875F)` each of vanilla's minecart types is built with.
pub const PASSENGER_Y: f64 = 0.1875;

/// `AbstractMinecart.getPassengerAttachmentPoint`, before the cart's yaw turns it: a
/// villager and a wandering trader get `LOWERED_PASSENGER_ATTACHMENT`, the cart's own
/// place. Any other `rider` (`None` when it is no mob) gets the point its cart's type has for
/// passenger `seat`, the last for one past them: vanilla's 0.1875, or the points mod type
/// `custom` declares. `EntityAttachment.PASSENGER` falls back to the top of the box.
pub fn cart_attachment(
    custom: Option<&MinecartType>,
    rider: Option<Species>,
    seat: usize,
) -> [f64; 3] {
    if let Some(Species::Villager | Species::WanderingTrader) = rider {
        return [0.0; 3];
    }
    let Some(custom) = custom else {
        return [0.0, PASSENGER_Y, 0.0];
    };
    let points = &custom.passenger_attachments;
    points
        .get(seat)
        .or(points.last())
        .map_or([0.0, HEIGHT, 0.0], |point| point.map(f64::from))
}

/// `AbstractMinecart.getMotionDirection` as a `from2DDataValue` value (south,
/// west, north, east): `OldMinecartBehavior` turns the cart's facing clockwise,
/// and the opposite facing's clockwise when the cart is flipped; the
/// experiment keeps the facing itself (`MinecartBehavior`).
pub fn cart_motion_face(yaw: f32, flipped: bool, improvements: bool) -> i32 {
    let facing = (f64::from(yaw) / 90.0 + 0.5).floor() as i32;
    if improvements {
        facing
    } else {
        facing + if flipped { 3 } else { 1 }
    }
}

/// `DismountHelper.offsetsForDirection` for a `from2DDataValue` face: right,
/// left, back right, back left, forward right, forward left, back, forward.
pub fn dismount_offsets(face: i32) -> [(i32, i32); 8] {
    let (fx, fz) = [(0, 1), (-1, 0), (0, -1), (1, 0)][(face & 3) as usize];
    // `right` is `Direction.getClockWise`.
    let (rx, rz) = (-fz, fx);
    [
        (rx, rz),
        (-rx, -rz),
        (rx - fx, rz - fz),
        (-rx - fx, -rz - fz),
        (fx + rx, fz + rz),
        (fx - rx, fz - rz),
        (-fx, -fz),
        (fx, fz),
    ]
}
