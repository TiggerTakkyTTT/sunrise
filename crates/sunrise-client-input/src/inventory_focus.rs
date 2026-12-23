//! Minecraft 26.4 grouped inventory keyboard focus & container key interaction
//! (`Slot.Section`, `SlotGroup`, `AbstractContainerScreen.keyPressed` /
//! `keyReleased`).
//!
//! Pure, deterministic state machine shared by gameplay container screens
//! (`menu_focus`, `inventory_input`, `narrator`) and unit tests.

use crate::focus_nav::{self, FocusDir, Rect};

/// `AbstractContainerScreen.DOUBLE_KEY_PRESS_THRESHOLD_MS` (26.4).
pub const DOUBLE_KEY_PRESS_THRESHOLD_MS: u64 = 250;

/// `AbstractContainerScreen` tab-order group constants (26.4).
pub mod tab_group {
    pub const RECIPE_BOOK: i32 = 0;
    pub const EQUIPMENT: i32 = 1;
    pub const CONTAINER: i32 = 2;
    pub const BEFORE_INPUT: i32 = 3;
    pub const INPUT: i32 = 4;
    pub const SECOND_INPUT: i32 = 5;
    pub const FUEL: i32 = 6;
    pub const BETWEEN_INPUT_OUTPUT: i32 = 7;
    pub const RESULT: i32 = 8;
    pub const AFTER_RESULT: i32 = 9;
    pub const INVENTORY: i32 = 10;
    pub const HOTBAR: i32 = 11;
}

/// Vanilla 26.4 `Slot.Section` plus non-slot screen groups (recipe book,
/// trades, pattern/recipe selectors, beacon buttons).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SlotSection {
    RecipeBook,
    Equipment,
    Container,
    BeforeInput,
    Input,
    SecondInput,
    Fuel,
    BetweenInputOutput,
    Result,
    AfterResult,
    Inventory,
    Hotbar,
    DestroyItem,
}

impl SlotSection {
    /// `AbstractContainerScreen.getTabOrderGroup` (with `BrewingStandScreen`
    /// overriding `Fuel` to `BEFORE_INPUT = 3`).
    pub fn tab_order_group(self, brewing_stand: bool) -> i32 {
        match self {
            Self::RecipeBook => tab_group::RECIPE_BOOK,
            Self::Equipment => tab_group::EQUIPMENT,
            Self::Container => tab_group::CONTAINER,
            Self::BeforeInput => tab_group::BEFORE_INPUT,
            Self::Input => tab_group::INPUT,
            Self::SecondInput => tab_group::SECOND_INPUT,
            Self::Fuel if brewing_stand => tab_group::BEFORE_INPUT,
            Self::Fuel => tab_group::FUEL,
            Self::BetweenInputOutput => tab_group::BETWEEN_INPUT_OUTPUT,
            Self::Result => tab_group::RESULT,
            Self::AfterResult => tab_group::AFTER_RESULT,
            Self::Inventory => tab_group::INVENTORY,
            Self::Hotbar | Self::DestroyItem => tab_group::HOTBAR,
        }
    }

    /// Vanilla 26.4 `AbstractContainerScreen.getSlotGroupName` translation key.
    /// `Container` returns `None` because vanilla uses the open container's title.
    pub fn narration_group_key(self) -> Option<&'static str> {
        match self {
            Self::Equipment => Some("narration.slot_group.equipment"),
            Self::Input => Some("narration.slot_group.input"),
            Self::SecondInput => Some("narration.slot_group.second_input"),
            Self::Fuel => Some("narration.slot_group.fuel"),
            Self::Result => Some("narration.slot_group.result"),
            Self::Inventory => Some("narration.slot_group.inventory"),
            Self::Hotbar => Some("narration.slot_group.hotbar"),
            Self::DestroyItem => Some("inventory.binSlot"),
            Self::Container
            | Self::RecipeBook
            | Self::BeforeInput
            | Self::BetweenInputOutput
            | Self::AfterResult => None,
        }
    }
}

/// One focusable element inside a grouped gameplay screen.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GroupTarget {
    /// Unique identifier within the screen (e.g. Sunrise slot index or widget index).
    pub id: usize,
    /// GUI-pixel rectangle `[x, y, w, h]`.
    pub rect: Rect,
    /// Tab-order group (`SlotGroup` / `ScrollableLayout` / widget group).
    pub tab_group: i32,
    /// Logical group identity (`SlotGroup.allowTabNavigationInside(false)`):
    /// targets sharing the same `group_id` collapse to a single Tab stop.
    pub group_id: u32,
    /// Whether this target is active/visible for navigation.
    pub active: bool,
}

/// Step focus with Tab / Shift+Tab across groups (`SlotGroup.allowTabNavigationInside(false)`).
///
/// Groups are ordered stably by `tab_group`. Tab enters the next group at its
/// first active target; Shift+Tab enters the previous group at its last active
/// target. Returns the index into `targets`.
pub fn grouped_tab_step(
    targets: &[GroupTarget],
    current: Option<usize>,
    forward: bool,
) -> Option<usize> {
    let mut order: Vec<usize> = (0..targets.len()).filter(|&i| targets[i].active).collect();
    if order.is_empty() {
        return None;
    }
    order.sort_by_key(|&i| targets[i].tab_group);

    let mut stops: Vec<Vec<usize>> = Vec::new();
    for i in order {
        let g = targets[i].group_id;
        let tg = targets[i].tab_group;
        match stops.last_mut() {
            Some(stop) if targets[stop[0]].group_id == g && targets[stop[0]].tab_group == tg => {
                stop.push(i);
            }
            _ => stops.push(vec![i]),
        }
    }
    let at = current.and_then(|cur| stops.iter().position(|stop| stop.contains(&cur)));
    let n = stops.len();
    let next = match at {
        Some(k) if forward => (k + 1) % n,
        Some(k) => (k + n - 1) % n,
        None if forward => 0,
        None => n - 1,
    };
    let stop = &stops[next];
    Some(if forward {
        stop[0]
    } else {
        stop[stop.len() - 1]
    })
}

/// Step focus with an arrow key inside the current group first, falling back
/// to spatial navigation across all active targets when reaching a group edge
/// (`AbstractContainerWidget.nextFocusPath` -> `Screen.nextFocusPath`).
pub fn grouped_arrow_step(
    targets: &[GroupTarget],
    current: Option<usize>,
    dir: FocusDir,
    gui: (f32, f32),
) -> Option<usize> {
    let active_indices: Vec<usize> = (0..targets.len()).filter(|&i| targets[i].active).collect();
    if active_indices.is_empty() {
        return None;
    }
    let Some(cur) = current.filter(|&i| i < targets.len() && targets[i].active) else {
        let edge = match dir {
            FocusDir::Up => [0.0, gui.1, gui.0, 1.0],
            FocusDir::Left => [gui.0, 0.0, 1.0, gui.1],
            FocusDir::Right => [-1.0, 0.0, 1.0, gui.1],
            FocusDir::Down => [0.0, -1.0, gui.0, 1.0],
        };
        let rects: Vec<Rect> = active_indices.iter().map(|&i| targets[i].rect).collect();
        return focus_nav::focus_step_rect(edge, dir, &rects).map(|idx| active_indices[idx]);
    };

    let cur_target = targets[cur];
    let in_group: Vec<usize> = active_indices
        .iter()
        .copied()
        .filter(|&i| {
            targets[i].group_id == cur_target.group_id
                && targets[i].tab_group == cur_target.tab_group
        })
        .collect();
    let group_rects: Vec<Rect> = in_group.iter().map(|&i| targets[i].rect).collect();
    if let Some(idx) = focus_nav::focus_step_rect(cur_target.rect, dir, &group_rects) {
        return Some(in_group[idx]);
    }

    let all_rects: Vec<Rect> = active_indices.iter().map(|&i| targets[i].rect).collect();
    focus_nav::focus_step_rect(cur_target.rect, dir, &all_rects).map(|idx| active_indices[idx])
}

/// High-level container click type matching `ContainerInput`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ContainerClickKind {
    Pickup,
    QuickMove,
    Swap,
    Clone,
    Throw,
    QuickCraft,
    PickupAll,
}

/// Modifiers read by `AbstractContainerScreen` on key press / release.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ContainerModifiers {
    pub shift: bool,
    pub ctrl: bool,
    pub alt: bool,
}

impl ContainerModifiers {
    /// `AbstractContainerScreen.getContainerClickButton(KeyEvent)`.
    pub fn click_button(self) -> i32 {
        i32::from(self.ctrl)
    }
}

/// Slot interaction context provided by the open screen when a key event runs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ContainerSlotContext {
    pub focused_slot: Option<usize>,
    pub hovered_slot: Option<usize>,
    pub hovered_has_item: bool,
    pub carried_count: usize,
    pub infinite_materials: bool,
    pub can_drag_to_focused: bool,
    pub can_take_for_pick_all: bool,
}

/// Action emitted by [`ContainerKeyState`] for the container screen to execute.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SlotKeyAction {
    None,
    SlotClick {
        slot: usize,
        button: i32,
        kind: ContainerClickKind,
    },
    QuickCraftAdd {
        slot: usize,
        craft_type: i32,
    },
    QuickCraftCommit {
        craft_type: i32,
        slots: Vec<usize>,
    },
    PickupAll {
        slot: usize,
    },
    QuickMoveAll {
        slot: usize,
    },
}

/// Keyboard slot-ownership, press/release, double-press, and quick-craft drag
/// state machine matching Vanilla 26.4 `AbstractContainerScreen`.
#[derive(Clone, Debug, Default)]
pub struct ContainerKeyState {
    last_key_press_ms: Option<u64>,
    last_key_pressed_slot: Option<usize>,
    last_key_code: Option<u32>,
    double_key_press: bool,
    quick_crafting: bool,
    quick_crafting_type: i32,
    quick_crafting_button: i32,
    quick_craft_slots: Vec<usize>,
    skip_next_release: bool,
}

impl ContainerKeyState {
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    pub fn is_quick_crafting(&self) -> bool {
        self.quick_crafting
    }

    pub fn quick_crafting_type(&self) -> i32 {
        self.quick_crafting_type
    }

    pub fn quick_craft_slots(&self) -> &[usize] {
        &self.quick_craft_slots
    }

    /// `AbstractContainerScreen.getSlotWidgetToMove`: hovered slot takes
    /// precedence over keyboard-focused slot for hotbar swaps.
    pub fn slot_to_move(ctx: ContainerSlotContext) -> Option<usize> {
        ctx.hovered_slot.or(ctx.focused_slot)
    }

    /// Slot targeted by pick-item / drop keys in `AbstractContainerScreen.keyPressed`:
    /// hovered slot only overrides focused slot when the hovered slot has an item.
    pub fn slot_for_pick_or_drop(ctx: ContainerSlotContext) -> Option<usize> {
        if ctx.hovered_slot.is_some() && ctx.hovered_has_item {
            ctx.hovered_slot
        } else {
            ctx.focused_slot.or(ctx.hovered_slot)
        }
    }

    /// Handle a hotbar key (`0..9` or `40` for offhand) while a container is open.
    pub fn on_hotbar_key(&self, ctx: ContainerSlotContext, hotbar_button: i32) -> SlotKeyAction {
        if ctx.carried_count > 0 {
            return SlotKeyAction::None;
        }
        let Some(slot) = Self::slot_to_move(ctx) else {
            return SlotKeyAction::None;
        };
        SlotKeyAction::SlotClick {
            slot,
            button: hotbar_button,
            kind: ContainerClickKind::Swap,
        }
    }

    /// Handle `key.pickItem` (creative clone) while a container is open.
    pub fn on_pick_key(&self, ctx: ContainerSlotContext) -> SlotKeyAction {
        if !ctx.infinite_materials {
            return SlotKeyAction::None;
        }
        let Some(slot) = Self::slot_for_pick_or_drop(ctx) else {
            return SlotKeyAction::None;
        };
        SlotKeyAction::SlotClick {
            slot,
            button: 0,
            kind: ContainerClickKind::Clone,
        }
    }

    /// Handle `key.drop` (`Q`) while a container is open.
    pub fn on_drop_key(
        &self,
        ctx: ContainerSlotContext,
        mods: ContainerModifiers,
    ) -> SlotKeyAction {
        let Some(slot) = Self::slot_for_pick_or_drop(ctx) else {
            return SlotKeyAction::None;
        };
        SlotKeyAction::SlotClick {
            slot,
            button: mods.click_button(),
            kind: ContainerClickKind::Throw,
        }
    }

    /// Handle a selection key (`Enter`, `Space`, `NumpadEnter`) press in
    /// `AbstractContainerScreen.keyPressed`.
    pub fn on_selection_press(
        &mut self,
        ctx: ContainerSlotContext,
        key_code: u32,
        repeat: bool,
        now_ms: u64,
        mods: ContainerModifiers,
    ) -> SlotKeyAction {
        let selection_pressed = !repeat;
        if selection_pressed {
            self.skip_next_release = false;
        }
        let focused = ctx.focused_slot;
        if !repeat {
            self.double_key_press = self.last_key_pressed_slot == focused
                && self
                    .last_key_press_ms
                    .is_some_and(|t| now_ms.saturating_sub(t) < DOUBLE_KEY_PRESS_THRESHOLD_MS)
                && self.last_key_code == Some(key_code);
            self.last_key_press_ms = Some(now_ms);
            self.last_key_pressed_slot = focused;
            self.last_key_code = Some(key_code);
        }
        let Some(slot) = focused else {
            return SlotKeyAction::None;
        };

        if selection_pressed && !self.quick_crafting {
            let cloning = mods.alt && ctx.infinite_materials;
            let button = mods.click_button();
            if ctx.carried_count == 0 {
                let kind = if cloning {
                    ContainerClickKind::Clone
                } else if mods.shift {
                    ContainerClickKind::QuickMove
                } else {
                    ContainerClickKind::Pickup
                };
                self.skip_next_release = true;
                return SlotKeyAction::SlotClick { slot, button, kind };
            }
            self.quick_crafting = true;
            self.quick_crafting_button = button;
            self.quick_craft_slots.clear();
            self.quick_crafting_type = if mods.ctrl {
                1
            } else if cloning {
                2
            } else {
                0
            };
        }

        if self.should_add_slot_to_quick_craft(ctx) && !self.quick_craft_slots.contains(&slot) {
            self.quick_craft_slots.push(slot);
            return SlotKeyAction::QuickCraftAdd {
                slot,
                craft_type: self.quick_crafting_type,
            };
        }
        SlotKeyAction::None
    }

    /// Called when keyboard focus moves to another slot while holding a
    /// selection key during a quick-craft drag.
    pub fn on_focus_slot_changed(&mut self, ctx: ContainerSlotContext) -> SlotKeyAction {
        let Some(slot) = ctx.focused_slot else {
            return SlotKeyAction::None;
        };
        if self.should_add_slot_to_quick_craft(ctx) && !self.quick_craft_slots.contains(&slot) {
            self.quick_craft_slots.push(slot);
            return SlotKeyAction::QuickCraftAdd {
                slot,
                craft_type: self.quick_crafting_type,
            };
        }
        SlotKeyAction::None
    }

    /// Handle a selection key release in `AbstractContainerScreen.keyReleased`.
    pub fn on_selection_release(
        &mut self,
        ctx: ContainerSlotContext,
        mods: ContainerModifiers,
    ) -> SlotKeyAction {
        let button = mods.click_button();
        if let Some(slot) = ctx.focused_slot
            && self.double_key_press
            && button == 0
            && ctx.can_take_for_pick_all
        {
            self.double_key_press = false;
            self.quick_crafting = false;
            self.quick_craft_slots.clear();
            return if mods.shift {
                SlotKeyAction::QuickMoveAll { slot }
            } else {
                SlotKeyAction::PickupAll { slot }
            };
        }

        if self.skip_next_release {
            self.skip_next_release = false;
            return SlotKeyAction::None;
        }

        if self.quick_crafting && !self.quick_craft_slots.is_empty() {
            let slots = std::mem::take(&mut self.quick_craft_slots);
            let craft_type = self.quick_crafting_type;
            self.quick_crafting = false;
            return SlotKeyAction::QuickCraftCommit { craft_type, slots };
        }

        self.quick_crafting = false;
        self.quick_craft_slots.clear();
        if let Some(slot) = ctx.focused_slot
            && ctx.carried_count > 0
        {
            return SlotKeyAction::SlotClick {
                slot,
                button,
                kind: if mods.shift {
                    ContainerClickKind::QuickMove
                } else {
                    ContainerClickKind::Pickup
                },
            };
        }
        SlotKeyAction::None
    }

    fn should_add_slot_to_quick_craft(&self, ctx: ContainerSlotContext) -> bool {
        self.quick_crafting
            && ctx.carried_count > 0
            && (ctx.carried_count > self.quick_craft_slots.len() || self.quick_crafting_type == 2)
            && ctx.can_drag_to_focused
            && !self.double_key_press
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn slot_target(id: usize, x: f32, y: f32, section: SlotSection, group_id: u32) -> GroupTarget {
        GroupTarget {
            id,
            rect: [x, y, 16.0, 16.0],
            tab_group: section.tab_order_group(false),
            group_id,
            active: true,
        }
    }

    #[test]
    fn tab_walks_slot_groups_in_26_4_order_and_brewing_overrides_fuel() {
        assert_eq!(SlotSection::RecipeBook.tab_order_group(false), 0);
        assert_eq!(SlotSection::Equipment.tab_order_group(false), 1);
        assert_eq!(SlotSection::Container.tab_order_group(false), 2);
        assert_eq!(SlotSection::BeforeInput.tab_order_group(false), 3);
        assert_eq!(SlotSection::Input.tab_order_group(false), 4);
        assert_eq!(SlotSection::SecondInput.tab_order_group(false), 5);
        assert_eq!(SlotSection::Fuel.tab_order_group(false), 6);
        assert_eq!(SlotSection::Fuel.tab_order_group(true), 3);
        assert_eq!(SlotSection::BetweenInputOutput.tab_order_group(false), 7);
        assert_eq!(SlotSection::Result.tab_order_group(false), 8);
        assert_eq!(SlotSection::AfterResult.tab_order_group(false), 9);
        assert_eq!(SlotSection::Inventory.tab_order_group(false), 10);
        assert_eq!(SlotSection::Hotbar.tab_order_group(false), 11);
        assert_eq!(SlotSection::DestroyItem.tab_order_group(false), 11);
    }

    #[test]
    fn tab_steps_between_groups_and_arrows_move_within_and_across_groups() {
        // Crafting screen: 2x2 input group, result group, 2-slot inventory, 2-slot hotbar.
        let targets = vec![
            slot_target(100, 30.0, 17.0, SlotSection::Input, 1),
            slot_target(101, 48.0, 17.0, SlotSection::Input, 1),
            slot_target(102, 30.0, 35.0, SlotSection::Input, 1),
            slot_target(103, 48.0, 35.0, SlotSection::Input, 1),
            slot_target(200, 124.0, 35.0, SlotSection::Result, 2),
            slot_target(9, 8.0, 84.0, SlotSection::Inventory, 3),
            slot_target(10, 26.0, 84.0, SlotSection::Inventory, 3),
            slot_target(0, 8.0, 142.0, SlotSection::Hotbar, 4),
            slot_target(1, 26.0, 142.0, SlotSection::Hotbar, 4),
        ];

        // Tab enters first group at first slot, then jumps to Result, Inventory, Hotbar, wrap.
        assert_eq!(grouped_tab_step(&targets, None, true), Some(0));
        assert_eq!(grouped_tab_step(&targets, Some(0), true), Some(4));
        assert_eq!(grouped_tab_step(&targets, Some(3), true), Some(4));
        assert_eq!(grouped_tab_step(&targets, Some(4), true), Some(5));
        assert_eq!(grouped_tab_step(&targets, Some(5), true), Some(7));
        assert_eq!(grouped_tab_step(&targets, Some(7), true), Some(0));

        // Shift+Tab enters each group at its last slot.
        assert_eq!(grouped_tab_step(&targets, None, false), Some(8));
        assert_eq!(grouped_tab_step(&targets, Some(7), false), Some(6));
        assert_eq!(grouped_tab_step(&targets, Some(5), false), Some(4));
        assert_eq!(grouped_tab_step(&targets, Some(4), false), Some(3));

        // Arrows move inside Input group, then cross to Result at the right edge.
        let gui = (427.0, 240.0);
        assert_eq!(
            grouped_arrow_step(&targets, Some(0), FocusDir::Right, gui),
            Some(1)
        );
        assert_eq!(
            grouped_arrow_step(&targets, Some(0), FocusDir::Down, gui),
            Some(2)
        );
        assert_eq!(
            grouped_arrow_step(&targets, Some(3), FocusDir::Right, gui),
            Some(4)
        );
        // Down from Inventory crosses to Hotbar.
        assert_eq!(
            grouped_arrow_step(&targets, Some(5), FocusDir::Down, gui),
            Some(7)
        );
    }

    #[test]
    fn selection_press_release_modifiers_and_repeat_match_26_4() {
        let mut state = ContainerKeyState::default();
        let base = ContainerSlotContext {
            focused_slot: Some(9),
            hovered_slot: None,
            hovered_has_item: false,
            carried_count: 0,
            infinite_materials: false,
            can_drag_to_focused: true,
            can_take_for_pick_all: true,
        };

        // Empty hand + Enter -> Pickup on press, skip release.
        assert_eq!(
            state.on_selection_press(base, 13, false, 100, ContainerModifiers::default()),
            SlotKeyAction::SlotClick {
                slot: 9,
                button: 0,
                kind: ContainerClickKind::Pickup,
            }
        );
        // Repeat does not re-trigger pickup.
        assert_eq!(
            state.on_selection_press(base, 13, true, 120, ContainerModifiers::default()),
            SlotKeyAction::None
        );
        // Release is skipped.
        assert_eq!(
            state.on_selection_release(base, ContainerModifiers::default()),
            SlotKeyAction::None
        );

        // Shift+Enter -> QuickMove.
        assert_eq!(
            state.on_selection_press(
                base,
                13,
                false,
                500,
                ContainerModifiers {
                    shift: true,
                    ..Default::default()
                },
            ),
            SlotKeyAction::SlotClick {
                slot: 9,
                button: 0,
                kind: ContainerClickKind::QuickMove,
            }
        );
        assert_eq!(
            state.on_selection_release(base, ContainerModifiers::default()),
            SlotKeyAction::None
        );

        // Ctrl+Enter -> right-click (button 1) pickup half.
        assert_eq!(
            state.on_selection_press(
                base,
                13,
                false,
                900,
                ContainerModifiers {
                    ctrl: true,
                    ..Default::default()
                },
            ),
            SlotKeyAction::SlotClick {
                slot: 9,
                button: 1,
                kind: ContainerClickKind::Pickup,
            }
        );

        // Alt+Enter in creative -> Clone.
        let creative = ContainerSlotContext {
            infinite_materials: true,
            ..base
        };
        assert_eq!(
            state.on_selection_press(
                creative,
                13,
                false,
                1300,
                ContainerModifiers {
                    alt: true,
                    ..Default::default()
                },
            ),
            SlotKeyAction::SlotClick {
                slot: 9,
                button: 0,
                kind: ContainerClickKind::Clone,
            }
        );
    }

    #[test]
    fn double_press_triggers_pickup_all_and_shift_quick_move_all() {
        let mut state = ContainerKeyState::default();
        let empty_hand = ContainerSlotContext {
            focused_slot: Some(9),
            carried_count: 0,
            can_drag_to_focused: true,
            can_take_for_pick_all: true,
            ..Default::default()
        };
        let carrying = ContainerSlotContext {
            carried_count: 4,
            ..empty_hand
        };

        // First Enter picks up stack.
        let _ =
            state.on_selection_press(empty_hand, 13, false, 1000, ContainerModifiers::default());
        let _ = state.on_selection_release(carrying, ContainerModifiers::default());

        // Second Enter within 250ms on same slot -> PickupAll on release.
        let _ = state.on_selection_press(carrying, 13, false, 1150, ContainerModifiers::default());
        assert_eq!(
            state.on_selection_release(carrying, ContainerModifiers::default()),
            SlotKeyAction::PickupAll { slot: 9 }
        );

        // Shift + double Enter within 250ms -> QuickMoveAll on release.
        let shift = ContainerModifiers {
            shift: true,
            ..Default::default()
        };
        let _ = state.on_selection_press(empty_hand, 13, false, 2000, shift);
        let _ = state.on_selection_release(empty_hand, shift);
        let _ = state.on_selection_press(empty_hand, 13, false, 2100, shift);
        assert_eq!(
            state.on_selection_release(empty_hand, shift),
            SlotKeyAction::QuickMoveAll { slot: 9 }
        );
    }

    #[test]
    fn holding_select_and_arrowing_distributes_quick_craft_drag() {
        let mut state = ContainerKeyState::default();
        let mut ctx = ContainerSlotContext {
            focused_slot: Some(100),
            carried_count: 3,
            can_drag_to_focused: true,
            can_take_for_pick_all: true,
            ..Default::default()
        };

        // Press Enter while carrying 3 items: starts quick-craft type 0 and adds slot 100.
        assert_eq!(
            state.on_selection_press(ctx, 13, false, 100, ContainerModifiers::default()),
            SlotKeyAction::QuickCraftAdd {
                slot: 100,
                craft_type: 0,
            }
        );
        // Move focus to slot 101 and 102 while holding Enter.
        ctx.focused_slot = Some(101);
        assert_eq!(
            state.on_focus_slot_changed(ctx),
            SlotKeyAction::QuickCraftAdd {
                slot: 101,
                craft_type: 0,
            }
        );
        ctx.focused_slot = Some(102);
        assert_eq!(
            state.on_focus_slot_changed(ctx),
            SlotKeyAction::QuickCraftAdd {
                slot: 102,
                craft_type: 0,
            }
        );
        // Fourth slot exceeds carried_count (3) -> ignored.
        ctx.focused_slot = Some(103);
        assert_eq!(state.on_focus_slot_changed(ctx), SlotKeyAction::None);

        // Release commits all 3 slots.
        assert_eq!(
            state.on_selection_release(ctx, ContainerModifiers::default()),
            SlotKeyAction::QuickCraftCommit {
                craft_type: 0,
                slots: vec![100, 101, 102],
            }
        );
        assert!(!state.is_quick_crafting());
    }

    #[test]
    fn hotbar_swap_pick_and_drop_respect_hover_and_focus_precedence() {
        let state = ContainerKeyState::default();
        let ctx = ContainerSlotContext {
            focused_slot: Some(9),
            hovered_slot: Some(12),
            hovered_has_item: false,
            carried_count: 0,
            infinite_materials: true,
            ..Default::default()
        };
        // Hotbar swap prefers hovered slot (12) over focused slot (9).
        assert_eq!(
            state.on_hotbar_key(ctx, 0),
            SlotKeyAction::SlotClick {
                slot: 12,
                button: 0,
                kind: ContainerClickKind::Swap,
            }
        );
        // Drop/pick uses focused slot (9) when hovered slot is empty.
        assert_eq!(
            state.on_drop_key(
                ctx,
                ContainerModifiers {
                    ctrl: true,
                    ..Default::default()
                }
            ),
            SlotKeyAction::SlotClick {
                slot: 9,
                button: 1,
                kind: ContainerClickKind::Throw,
            }
        );
        // When hovered slot has an item, drop/pick targets hovered slot (12).
        let hovered_filled = ContainerSlotContext {
            hovered_has_item: true,
            ..ctx
        };
        assert_eq!(
            state.on_pick_key(hovered_filled),
            SlotKeyAction::SlotClick {
                slot: 12,
                button: 0,
                kind: ContainerClickKind::Clone,
            }
        );
    }

    #[test]
    fn single_slot_alt_enter_while_carrying_commits_clone_drag_in_creative_only() {
        let mut state = ContainerKeyState::default();
        let alt = ContainerModifiers {
            alt: true,
            ..Default::default()
        };

        // Creative: Alt+Enter while carrying starts craft_type 2 and commits 1-slot clone drag.
        let creative_ctx = ContainerSlotContext {
            focused_slot: Some(9),
            carried_count: 1,
            infinite_materials: true,
            can_drag_to_focused: true,
            can_take_for_pick_all: true,
            ..Default::default()
        };
        assert_eq!(
            state.on_selection_press(creative_ctx, 257, false, 100, alt),
            SlotKeyAction::QuickCraftAdd {
                slot: 9,
                craft_type: 2,
            }
        );
        assert_eq!(state.quick_crafting_type(), 2);
        assert_eq!(
            state.on_selection_release(creative_ctx, alt),
            SlotKeyAction::QuickCraftCommit {
                craft_type: 2,
                slots: vec![9],
            }
        );

        // Survival: Alt+Enter while carrying uses normal split drag (craft_type 0).
        let survival_ctx = ContainerSlotContext {
            infinite_materials: false,
            ..creative_ctx
        };
        assert_eq!(
            state.on_selection_press(survival_ctx, 257, false, 600, alt),
            SlotKeyAction::QuickCraftAdd {
                slot: 9,
                craft_type: 0,
            }
        );
        assert_eq!(state.quick_crafting_type(), 0);
        assert_eq!(
            state.on_selection_release(survival_ctx, alt),
            SlotKeyAction::QuickCraftCommit {
                craft_type: 0,
                slots: vec![9],
            }
        );
    }

    #[test]
    fn creative_clone_drag_adds_multiple_slots_even_with_single_carried_item() {
        let mut state = ContainerKeyState::default();
        let alt = ContainerModifiers {
            alt: true,
            ..Default::default()
        };
        let mut ctx = ContainerSlotContext {
            focused_slot: Some(9),
            carried_count: 1,
            infinite_materials: true,
            can_drag_to_focused: true,
            ..Default::default()
        };
        assert_eq!(
            state.on_selection_press(ctx, 257, false, 100, alt),
            SlotKeyAction::QuickCraftAdd {
                slot: 9,
                craft_type: 2,
            }
        );
        ctx.focused_slot = Some(10);
        assert_eq!(
            state.on_focus_slot_changed(ctx),
            SlotKeyAction::QuickCraftAdd {
                slot: 10,
                craft_type: 2,
            }
        );
        assert_eq!(
            state.on_selection_release(ctx, alt),
            SlotKeyAction::QuickCraftCommit {
                craft_type: 2,
                slots: vec![9, 10],
            }
        );
    }

    #[test]
    fn first_press_with_non_draggable_slot_falls_back_to_plain_click_on_release() {
        let mut state = ContainerKeyState::default();
        let ctrl = ContainerModifiers {
            ctrl: true,
            ..Default::default()
        };
        let ctx = ContainerSlotContext {
            focused_slot: Some(200),
            carried_count: 4,
            can_drag_to_focused: false,
            ..Default::default()
        };
        assert_eq!(
            state.on_selection_press(ctx, 257, false, 100, ctrl),
            SlotKeyAction::None
        );
        assert_eq!(state.quick_crafting_type(), 1);
        assert!(state.quick_craft_slots().is_empty());
        assert_eq!(
            state.on_selection_release(ctx, ctrl),
            SlotKeyAction::SlotClick {
                slot: 200,
                button: 1,
                kind: ContainerClickKind::Pickup,
            }
        );
    }
}
