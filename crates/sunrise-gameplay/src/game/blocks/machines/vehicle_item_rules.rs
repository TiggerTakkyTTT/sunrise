//! What a container entity lets the game move in and out of its slots
//! (`HopperBlockEntity.canPlaceItemInContainer` and `canTakeItemFromContainer`), as the entity
//! parts of its type answer. Vanilla's container entities refuse nothing. Every ask only reads:
//! the entity's items are lent out of it while they move, so the parts get them with the call.
use super::View;
use crate::game::ServerGame;
use crate::game::commands::entity_key_of;
use crate::game::native_item_places::vehicle_slots;
use crate::game::server_side::ServerTurn;
use mod_api::{AttachmentHolder, EntityRef, HookId, InventoryView, ItemStackView, TakingContainer};
use sunrise_core::geometry::Direction;
use sunrise_gameplay_common::game::api_values::{project_stack, stack_read_metadata};
use sunrise_gameplay_common::game::minecarts::CART_KEY_Y;
use sunrise_gameplay_common::game::native_block_entity_read::NativeBlockEntityReadGameExt1 as _;
use sunrise_gameplay_common::game::native_entity_refs_common::store_kind_id;
use sunrise_items::items::ItemStack;

/// The entity whose lent slots `view` shows, if it shows one's.
pub(super) fn lent_entity(view: &View) -> Option<u32> {
    let (x, y, z) = view.first.0;
    (x == i32::MAX - 15 && y == CART_KEY_Y).then_some(z as u32)
}

/// A container entity whose type has a part that answers the rule being asked.
#[derive(Clone, Copy)]
struct Ruled {
    entity: u32,
    kind: &'static str,
}

impl Ruled {
    fn new(lp: &ServerTurn, entity: u32, hook: HookId, name: &'static str) -> Option<Self> {
        if !mod_api::__private::has_scoped_hook(hook) {
            return None;
        }
        let store = &lp.common.lv.store;
        let kind = store_kind_id(store.base(entity_key_of(store, entity)?)?.kind)?;
        mod_api::__private::entity_part_hooked(hook, name, kind).then_some(Self { entity, kind })
    }
    fn place(lp: &ServerTurn, entity: u32) -> Option<Self> {
        Self::new(
            lp,
            entity,
            HookId::EntityCanPlaceItem,
            "entity_can_place_item",
        )
    }
    fn take(lp: &ServerTurn, entity: u32) -> Option<Self> {
        Self::new(
            lp,
            entity,
            HookId::EntityCanTakeItem,
            "entity_can_take_item",
        )
    }
}

/// Lends `len` slots, read by `stack_at`, to `read`.
fn lend_slots<'s, R>(
    len: usize,
    stack_at: impl Fn(usize) -> Option<&'s ItemStack>,
    read: impl FnOnce(InventoryView<'_>) -> R,
) -> R {
    read(InventoryView::new(
        0..len as u32,
        &|slot| stack_read_metadata(stack_at(slot as usize)?).ok(),
        &|slot, metadata| project_stack(stack_at(slot as usize)?, metadata).ok(),
    ))
}

impl ServerGame<'_> {
    /// Whether the container `view` shows admits `stack` into `slot` through `face`, as far as an
    /// entity's parts have a say: always for a block's container.
    pub(super) fn view_admits(
        &self,
        lp: &ServerTurn,
        view: &View,
        slot: usize,
        stack: &ItemStack,
        face: Option<Direction>,
    ) -> bool {
        let Some(ruled) = lent_entity(view).and_then(|entity| Ruled::place(lp, entity)) else {
            return true;
        };
        let Ok(metadata) = stack_read_metadata(stack) else {
            return false;
        };
        let project = |metadata| project_stack(stack, metadata).ok();
        let stack = ItemStackView::resident(metadata, &project);
        self.ask_can_place(lp, ruled, slot, stack, face)
    }

    /// Whether the container `view` shows lets the stack in `slot` out through `face` into the
    /// container `into` shows, as far as an entity's parts have a say: always for a block's
    /// container.
    pub(super) fn view_yields(
        &self,
        lp: &ServerTurn,
        view: &View,
        slot: usize,
        face: Direction,
        into: &View,
    ) -> bool {
        let Some(ruled) = lent_entity(view).and_then(|entity| Ruled::take(lp, entity)) else {
            return true;
        };
        let Some(holder) = self.view_holder(lp, into) else {
            return true;
        };
        let containers = self.containers(lp);
        lend_slots(
            into.len(),
            |slot| containers.get(into, slot),
            |items| {
                let into = TakingContainer::new(holder, items);
                self.ask_can_take(lp, ruled, slot, face, Some(into))
            },
        )
    }

    /// The entity or block entity whose slots `view` shows.
    fn view_holder(&self, lp: &ServerTurn, view: &View) -> Option<AttachmentHolder> {
        if let Some(entity) = lent_entity(view) {
            return self
                .server_mint_entity(lp, entity)
                .map(AttachmentHolder::Entity);
        }
        let epoch = self.common.native_lifecycle.epoch()?;
        let level = self.server_active_level_ref(lp, epoch)?;
        self.block_entity(lp, level, view.first.0.into())
            .map(AttachmentHolder::BlockEntity)
    }

    /// `EntityPart::entity_can_place_item` of container entity `entity`: yes unless a part refuses.
    pub(in crate::game) fn entity_can_place_item(
        &mut self,
        lp: &mut ServerTurn,
        entity: u32,
        slot: usize,
        stack: ItemStackView<'_>,
        face: Option<Direction>,
    ) -> bool {
        let Some(ruled) = Ruled::place(lp, entity) else {
            return true;
        };
        self.unpack_vehicle_loot(lp, entity);
        self.ask_can_place(lp, ruled, slot, stack, face)
    }

    /// `EntityPart::entity_can_take_item` of container entity `entity` for the stack in `slot`,
    /// taken by no known container: yes unless a part refuses, and for an empty slot.
    pub(in crate::game) fn entity_can_take_item(
        &mut self,
        lp: &mut ServerTurn,
        entity: u32,
        slot: usize,
        face: Direction,
    ) -> bool {
        let Some(ruled) = Ruled::take(lp, entity) else {
            return true;
        };
        self.unpack_vehicle_loot(lp, entity);
        self.ask_can_take(lp, ruled, slot, face, None)
    }

    fn ask_can_place(
        &self,
        lp: &ServerTurn,
        ruled: Ruled,
        slot: usize,
        stack: ItemStackView<'_>,
        face: Option<Direction>,
    ) -> bool {
        self.ask_item_rule(lp, ruled, |entity, items, allowed| {
            let call = mod_api::__private::EntityCanPlaceItemCall {
                entity,
                slot,
                stack,
                face,
                items,
                allowed,
            };
            self.native_entity_can_place_item(lp, call, ruled.kind);
        })
    }

    fn ask_can_take(
        &self,
        lp: &ServerTurn,
        ruled: Ruled,
        slot: usize,
        face: Direction,
        into: Option<TakingContainer<'_>>,
    ) -> bool {
        let held = vehicle_slots(lp, ruled.entity)
            .and_then(|slots| slots.get(slot))
            .and_then(Option::as_ref);
        let Some(held) = held else {
            return true;
        };
        let Ok(metadata) = stack_read_metadata(held) else {
            return false;
        };
        let project = |metadata| project_stack(held, metadata).ok();
        self.ask_item_rule(lp, ruled, |entity, items, allowed| {
            let call = mod_api::__private::EntityCanTakeItemCall {
                entity,
                into,
                slot,
                stack: ItemStackView::resident(metadata, &project),
                face,
                items,
                allowed,
            };
            self.native_entity_can_take_item(lp, call, ruled.kind);
        })
    }

    /// Lends `ruled`'s slots to `ask`: the answer, yes for none.
    fn ask_item_rule(
        &self,
        lp: &ServerTurn,
        ruled: Ruled,
        ask: impl FnOnce(EntityRef, InventoryView<'_>, &mut Option<bool>),
    ) -> bool {
        let (Some(slots), Some(entity)) = (
            vehicle_slots(lp, ruled.entity),
            self.server_mint_entity(lp, ruled.entity),
        ) else {
            return true;
        };
        let mut allowed = None;
        lend_slots(
            slots.len(),
            |slot| slots.get(slot)?.as_ref(),
            |items| ask(entity, items, &mut allowed),
        );
        allowed.unwrap_or(true)
    }
}
