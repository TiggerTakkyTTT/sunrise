use super::*;
use sunrise_gameplay_common::game::minecarts::{CartRider, cart_seat};
use sunrise_sim::store::key::EntityKey;

pub(in crate::game) fn tick(
    lp: &mut crate::game::server_side::ServerTurn,
    game: &mut crate::game::ServerGame<'_>,
    key: EntityKey,
    index: &mut CartIndex,
) -> Option<(Vec3, Vec3)> {
    let from = lp.common.lv.store.base(key).map(|base| base.position())?;
    let resident = lp.common.lv.bodies.carts.get_mut(key)?;
    // The loot and the move logs go to the copy instead of being cloned; the store gives them back.
    let (loot, moves, walked) = (
        resident.loot.take(),
        std::mem::take(&mut resident.recorded_moves),
        std::mem::take(&mut resident.walked_moves),
    );
    let mut cart = resident.clone();
    (cart.loot, cart.recorded_moves, cart.walked_moves) = (loot, moves, walked);
    let alive = game.tick_cart(lp, key, &mut cart, [0.0; 2], index);
    game.hopper_cart_tick(lp, key, &mut cart, alive);
    if !alive || !lp.common.lv.bodies.carts.contains(key) {
        return None;
    }
    let to = lp.common.lv.store.base(key).map(|base| base.position())?;
    index.moved(key, cart.bounds_at(to));
    let stored = game.store_cart_back(&mut lp.common, key, cart);
    if stored {
        game.sync_cart_slots(lp, key);
    }
    stored.then_some((from, to))
}

pub(in crate::game) fn tick_riding(
    lp: &mut crate::game::server_side::ServerTurn,
    game: &mut crate::game::ServerGame<'_>,
    key: EntityKey,
    intent: [f64; 2],
) -> Option<(bool, Option<(Vec3, Vec3)>, Option<(Vec3, Vec3)>)> {
    let (id, from) = lp
        .common
        .lv
        .store
        .base(key)
        .map(|base| (base.id.get(), base.position()))?;
    let resident = lp.common.lv.bodies.carts.get_mut(key)?;
    // The move logs go to the copy instead of being cloned; the store gives them back.
    let (moves, walked) = (
        std::mem::take(&mut resident.recorded_moves),
        std::mem::take(&mut resident.walked_moves),
    );
    let mut cart = resident.clone();
    (cart.recorded_moves, cart.walked_moves) = (moves, walked);
    let alive = game.tick_cart(lp, key, &mut cart, intent, &mut CartIndex::default());
    // `MinecartHopper.tick`'s `tryConsumeItems` runs in the rider's turn too.
    game.hopper_cart_tick(lp, key, &mut cart, alive);
    let (at, yaw) = lp
        .common
        .lv
        .store
        .base(key)
        .map(|base| (base.position(), base.yaw))
        .unzip();
    let yaw = yaw.unwrap_or_default();
    let seat =
        u32::try_from(game.own_entity_id(lp)).map_or(0, |me| game.passenger_place(lp, id, me).0);
    let mut player_step = None;
    if alive
        && let Some(at) = at
        && game.server_acting_vehicle_id(lp) == Some(id)
        && let Some(player) = lp.common.pl.player.as_mut()
    {
        let player_from = player.position;
        game.common.previous_position = player.position;
        let rider = CartRider::player(seat, player.scale);
        player.position = cart_seat(&cart, at, yaw, rider);
        player.velocity = Vec3::ZERO;
        player.fall_distance = 0.0;
        player_step = Some((player_from, player.position));
    }
    let Some(to) = at.filter(|_| lp.common.lv.bodies.carts.contains(key)) else {
        if alive && game.server_acting_vehicle_id(lp) == Some(id) {
            let _ = game.stop_acting_riding(lp, true);
        }
        return None;
    };
    if !alive {
        return Some((false, None, player_step));
    }
    let stored = game.store_cart_back(&mut lp.common, key, cart);
    if stored {
        game.sync_cart_slots(lp, key);
    }
    Some((true, stored.then_some((from, to)), player_step))
}

pub(in crate::game) fn tell(
    lp: &mut crate::game::server_side::ServerTurn,
    game: &mut crate::game::ServerGame<'_>,
    id: u32,
    step: Option<(Vec3, Vec3)>,
) {
    if let Some((from, to)) = step {
        game.entity_section_step(lp, id, [from.x, from.y, from.z], [to.x, to.y, to.z]);
    }
}

pub(in crate::game) fn tell_player(
    lp: &mut crate::game::server_side::ServerTurn,
    game: &mut crate::game::ServerGame<'_>,
    step: Option<(Vec3, Vec3)>,
) {
    if let Some((from, to)) = step
        && let Ok(id) = u32::try_from(game.own_entity_id(lp))
    {
        game.entity_section_step(lp, id, [from.x, from.y, from.z], [to.x, to.y, to.z]);
    }
}

use sunrise_gameplay_common::game::entity_sections::EntitySectionsGameExt1 as _;

use sunrise_gameplay_common::game::player_identity::PlayerIdentityGameExt1 as _;
