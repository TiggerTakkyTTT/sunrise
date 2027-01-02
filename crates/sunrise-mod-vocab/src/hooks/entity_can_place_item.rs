//! The `entity_can_place_item` hook: declarations the mod API generator reads (see `hooks/mod.rs`).

pub trait Hooks {
    /// Whether `slot` of container entity `entity` (a minecart with slots, a chest boat) admits
    /// the offered `stack`: a `Container`'s `canPlaceItem`, and a `WorldlyContainer`'s face rule
    /// through `face`. `Some(false)` refuses the slot; `Some(true)` and `None` keep vanilla's
    /// answer, which is yes. Slot and stack limits still apply.
    ///
    /// Asked slot by slot where the game itself moves items in: a hopper, dropper or crafter
    /// pushing through `face`, and with no `face` a hopper minecart pulling from the container
    /// above it or picking up a dropped item. Inserts through `ENTITY_AUTOMATION` ask with the
    /// side of the lookup. A plain write of a slot asks nothing in vanilla, so `/item`,
    /// `ENTITY_ITEMS` and `ItemPlace` writes do not either. Menus use `menu_slot_rules` instead.
    ///
    /// This is a read-only query. A pending loot table is unpacked first, as reading a slot does
    /// in vanilla. `items` lends the entity's current slots: read them there and not through `host`,
    /// which sees no slots while the entity's items are being moved. A stack the API cannot
    /// represent is refused; an entity type without this rule is not affected by that.
    ///
    /// A hopper minecart asks from inside its own tick, after it moved (`MinecartHopper.tick`
    /// pulls after `super.tick`, and the experimental minecart movement also after each track
    /// step, `makeStepAlongTrack`): `host` reads the position and motion it has by then. What
    /// `MinecartRef` reads of the cart itself, such as `hopper_enabled`, is still from before
    /// that tick.
    #[hook(
        target = "sunrise_gameplay::game::native_hooks::entity_items::ServerGame<'_>::native_entity_can_place_item",
        receiver = "read",
        dispatch = "api_carrier",
        side = "server",
        host = "read",
        contract = "replace",
        out = "allowed",
        scope = "entity",
        key = "entity",
        neoforge = "none (vanilla Container.canPlaceItem and WorldlyContainer.canPlaceItemThroughFace)"
    )]
    fn entity_can_place_item(
        entity: EntityRef,
        slot: usize,
        stack: ItemStackView<'_>,
        face: Option<Direction>,
        items: InventoryView<'_>,
        allowed: &mut Option<bool>,
    );
}
