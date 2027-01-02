use super::*;

/// Server-side native hook points for the item rules of container entities.
impl crate::game::ServerGame<'_> {
    /// Whether the entity's parts admit an item the game moves in. Server-side.
    pub(in crate::game) fn native_entity_can_place_item(
        &self,
        lp: &crate::game::server_side::ServerTurn,
        call: mod_api::__private::EntityCanPlaceItemCall<'_>,
        entity_kind: &str,
    ) {
        self.fire_entity_can_place_item(lp, call, entity_kind);
    }

    /// Whether the entity's parts let out an item the game moves. Server-side.
    pub(in crate::game) fn native_entity_can_take_item(
        &self,
        lp: &crate::game::server_side::ServerTurn,
        call: mod_api::__private::EntityCanTakeItemCall<'_>,
        entity_kind: &str,
    ) {
        self.fire_entity_can_take_item(lp, call, entity_kind);
    }
}
