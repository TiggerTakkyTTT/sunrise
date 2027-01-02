//! The End gateways a walk meets (`EndGatewayBlock.entityInside`), and where a
//! traveller lands (`TheEndGatewayBlockEntity.getPortalPosition`).
use sunrise_core::{
    geometry::{SweepCursor, Vec3},
    position::BlockPos,
};

/// One gateway block an entity's walk went into.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GatewayContact {
    /// The gateway block.
    pub gateway: BlockPos,
    /// Where the block event of its cooldown runs. The walk hands `entityInside`
    /// its own `MutableBlockPos`, which the block event keeps, and moves on:
    /// by the next tick it holds the last block of that box.
    pub event: BlockPos,
}

/// The End gateway blocks an entity's box swept through, in the walk's order
/// (`Entity.checkInsideBlocks`, which calls `EndGatewayBlock.entityInside`).
pub fn swept_gateways(
    from: Vec3,
    to: Vec3,
    width: f32,
    height: f32,
    mut is_gateway: impl FnMut(BlockPos) -> bool,
) -> Vec<GatewayContact> {
    let half = f64::from(width) / 2.0;
    let epsilon = f64::from(1.0e-5_f32);
    let bounds = sunrise_core::geometry::Aabb::new(
        Vec3::new(to.x - half, to.y, to.z - half),
        Vec3::new(to.x + half, to.y + f64::from(height), to.z + half),
    )
    .deflate(Vec3::new(epsilon, epsilon, epsilon));
    let mut found: Vec<GatewayContact> = Vec::new();
    let Ok(mut cells) = SweepCursor::new(from, to, bounds, Some(1_000_000)) else {
        return found;
    };
    while let Some(Ok((gateway, _))) = cells.next() {
        if is_gateway(gateway) {
            found.push(GatewayContact {
                gateway,
                event: cells.box_end(),
            });
        }
    }
    found
}

/// The bottom centre of a block (`Vec3.atBottomCenterOf`): where a traveller
/// lands at a gateway's exit.
pub fn bottom_center(p: [i32; 3]) -> Vec3 {
    Vec3::new(
        f64::from(p[0]) + 0.5,
        f64::from(p[1]),
        f64::from(p[2]) + 0.5,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The gateway of the issue: a block at [702, 100, 0] in the End.
    const GATEWAY: [i32; 3] = [702, 100, 0];

    fn at(x: f64, y: f64, z: f64) -> Vec3 {
        Vec3::new(x, y, z)
    }

    fn is_gateway(p: BlockPos) -> bool {
        [p.x, p.y, p.z] == GATEWAY
    }

    fn swept_gateway(
        from: Vec3,
        to: Vec3,
        width: f32,
        height: f32,
        is_gateway: fn(BlockPos) -> bool,
    ) -> Option<BlockPos> {
        let found = swept_gateways(from, to, width, height, is_gateway);
        found.first().map(|contact| contact.gateway)
    }

    /// `BlockPos.betweenClosed` ends at the box's highest corner and
    /// `betweenCornersInDirection` at the one the entity moves to. The event of
    /// a gateway runs there, in the gateway itself only when it is that block.
    #[test]
    fn a_gateways_event_runs_at_the_last_block_of_the_walk() {
        let event = |from, to, width, height| {
            let found = swept_gateways(from, to, width, height, is_gateway);
            assert_eq!(found.len(), 1);
            let event = found[0].event;
            [event.x, event.y, event.z]
        };
        let still = at(702.5, 100.2, 0.5);
        assert_eq!(event(still, still, 0.25, 0.25), GATEWAY);
        // Primed TNT, and a boat.
        assert_eq!(event(still, still, 0.98, 0.98), [702, 101, 0]);
        assert_eq!(event(still, still, 1.375, 0.5625), [703, 100, 1]);
        // A boat that ends its move here from the east, and from above.
        assert_eq!(
            event(at(702.6, 100.2, 0.5), still, 1.375, 0.5625),
            [701, 100, 1]
        );
        assert_eq!(event(at(702.5, 100.3, 0.5), still, 0.98, 0.98), GATEWAY);
    }

    #[test]
    fn a_walk_meets_every_gateway_in_its_box() {
        let boat = at(703.0, 100.2, 0.5);
        let found = swept_gateways(boat, boat, 1.375, 0.5625, |p| p.y == 100 && p.z == 0);
        let met: Vec<_> = found.iter().map(|c| (c.gateway.x, c.event.x)).collect();
        assert_eq!(met, [(702, 703), (703, 703)]);
    }

    #[test]
    fn an_item_and_a_mob_in_a_gateway_are_found_in_it() {
        // A dropped item, 0.25 wide, standing in the gateway block.
        let item = at(702.5, 100.5, 0.5);
        assert_eq!(
            swept_gateway(item, item, 0.25, 0.25, is_gateway),
            Some(BlockPos::new(702, 100, 0))
        );
        // A cow, 0.9 wide and 1.4 tall, in the same block.
        let cow = at(702.5, 100.0, 0.5);
        assert_eq!(
            swept_gateway(cow, cow, 0.9, 1.4, is_gateway),
            Some(BlockPos::new(702, 100, 0))
        );
    }

    #[test]
    fn an_entity_out_of_the_gateway_is_not_in_it() {
        // Two blocks above the gateway: nothing to travel through.
        let above = at(702.5, 102.5, 0.5);
        assert_eq!(swept_gateway(above, above, 0.25, 0.25, is_gateway), None);
        // Beside the gateway, outside its block.
        let beside = at(704.5, 100.5, 0.5);
        assert_eq!(swept_gateway(beside, beside, 0.9, 1.4, is_gateway), None);
    }

    #[test]
    fn an_entity_falling_through_the_gateway_goes_through_it() {
        // A cow falling past the gateway block passes through it
        // (Entity.checkInsideBlocks visits the blocks along the way).
        let from = at(702.5, 103.0, 0.5);
        let to = at(702.5, 99.0, 0.5);
        assert_eq!(
            swept_gateway(from, to, 0.9, 1.4, is_gateway),
            Some(BlockPos::new(702, 100, 0))
        );
    }
    #[test]
    fn a_traveller_lands_at_the_bottom_centre_of_the_exit() {
        // TheEndGatewayBlockEntity.getPortalPosition: the exit's bottom
        // centre, the same spot the player arrives at.
        assert_eq!(bottom_center([8, 100, 0]), Vec3::new(8.5, 100.0, 0.5));
    }
}
