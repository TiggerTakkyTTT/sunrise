//! Minecraft 26.4 gameplay screen narration (`GroupNarration`, `SlotGroup`,
//! `SlotWidget`, `CrafterSlotWidget`, `MerchantScreen.TradeOfferButton`,
//! `RecipeBookPage`, `OverlayRecipeComponent`, `LoomScreen`, `StonecutterScreen`,
//! `EnchantmentScreen`).
//!
//! All user-facing strings are composed exclusively via Vanilla 26.4
//! translation keys (`Text::translate`).

use std::collections::BTreeSet;
use sunrise_client_input::inventory_focus::SlotSection;
use sunrise_game_data::text::Text;
use sunrise_narrator::Status;

/// `ScreenAxis` for 1D group navigation direction hints.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GroupAxis {
    Horizontal,
    Vertical,
}

/// Vanilla 26.4 `GroupNarration`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GroupNarration {
    Grid {
        columns: usize,
        usage_key: &'static str,
    },
    List {
        position_key: &'static str,
        usage_key: Option<&'static str>,
        axis: Option<GroupAxis>,
    },
}

impl GroupNarration {
    pub const fn grid(columns: usize, usage_key: &'static str) -> Self {
        Self::Grid { columns, usage_key }
    }

    pub const fn list(
        position_key: &'static str,
        usage_key: Option<&'static str>,
        axis: Option<GroupAxis>,
    ) -> Self {
        Self::List {
            position_key,
            usage_key,
            axis,
        }
    }

    /// `SlotGroup.getGroupNarration`: detects a full rectangular grid when
    /// `columns > 1 && rows > 1 && columns * rows == positions.len()`, else a
    /// list with horizontal/vertical/any axis hint.
    pub fn for_slot_positions(positions: &[(i32, i32)]) -> Self {
        let mut columns = BTreeSet::new();
        let mut rows = BTreeSet::new();
        for &(x, y) in positions {
            columns.insert(x);
            rows.insert(y);
        }
        if columns.len() > 1 && rows.len() > 1 && columns.len() * rows.len() == positions.len() {
            Self::grid(columns.len(), "narration.group_navigation.usage.slot")
        } else {
            let axis = if rows.len() == 1 {
                Some(GroupAxis::Horizontal)
            } else if columns.len() == 1 {
                Some(GroupAxis::Vertical)
            } else {
                None
            };
            Self::list(
                "narrator.position.slot",
                Some("narration.group_navigation.usage.slot"),
                axis,
            )
        }
    }

    /// `RecipeBookPage`: 5-column recipe grid.
    #[allow(dead_code)]
    pub const fn recipe_book_page() -> Self {
        Self::grid(5, "narration.group_navigation.usage.recipe")
    }

    /// `OverlayRecipeComponent`: 4 columns when `<= 16` alternatives, else 5.
    pub const fn alternative_recipes(count: usize) -> Self {
        let columns = if count <= 16 { 4 } else { 5 };
        Self::grid(columns, "narration.group_navigation.usage.recipe")
    }

    /// `MerchantScreen`: vertical list of trade offers.
    pub const fn trade_list() -> Self {
        Self::list(
            "narrator.position.list",
            Some("narration.group_navigation.usage.trade"),
            Some(GroupAxis::Vertical),
        )
    }

    /// `LoomScreen`: 4-column banner pattern grid.
    pub const fn loom_patterns() -> Self {
        Self::grid(4, "narration.group_navigation.usage.pattern")
    }

    /// `StonecutterScreen`: 4-column stonecutter recipe grid.
    pub const fn stonecutter_recipes() -> Self {
        Self::grid(4, "narration.group_navigation.usage.recipe")
    }

    /// `EnchantmentScreen`: vertical list of enchantment options.
    #[allow(dead_code)]
    pub const fn enchantment_options() -> Self {
        Self::list(
            "narrator.position.list",
            Some("narration.group_navigation.usage.enchantment"),
            Some(GroupAxis::Vertical),
        )
    }

    /// `GroupNarration.position(index, count)`.
    pub fn position(self, index: usize, count: usize) -> Option<Text> {
        if count <= 1 || index >= count {
            return None;
        }
        match self {
            Self::Grid { columns, .. } => {
                let cols = columns.max(1);
                let col = index % cols + 1;
                let total_cols = cols.min(count);
                let row = index / cols + 1;
                let total_rows = count.div_ceil(cols);
                Some(Text::translate(
                    "narrator.position.grid",
                    &[
                        Text::literal(col.to_string()),
                        Text::literal(total_cols.to_string()),
                        Text::literal(row.to_string()),
                        Text::literal(total_rows.to_string()),
                    ],
                ))
            }
            Self::List { position_key, .. } => Some(Text::translate(
                position_key,
                &[
                    Text::literal((index + 1).to_string()),
                    Text::literal(count.to_string()),
                ],
            )),
        }
    }

    /// `GroupNarration.usage(count)`.
    pub fn usage(self, count: usize) -> Option<Text> {
        if count <= 1 {
            return None;
        }
        match self {
            Self::Grid { usage_key, .. } => Some(usage_with_direction(usage_key, None)),
            Self::List {
                usage_key: Some(usage_key),
                axis,
                ..
            } => Some(usage_with_direction(usage_key, axis)),
            Self::List {
                usage_key: None, ..
            } => None,
        }
    }
}

fn usage_with_direction(usage_key: &str, axis: Option<GroupAxis>) -> Text {
    let direction_key = match axis {
        None => "narration.group_navigation.usage.direction.any",
        Some(GroupAxis::Horizontal) => "narration.group_navigation.usage.direction.horizontal",
        Some(GroupAxis::Vertical) => "narration.group_navigation.usage.direction.vertical",
    };
    Text::translate(usage_key, &[Text::translate(direction_key, &[])])
}

/// `SlotWidget.getItemNarration`: count 1 reads the hover name directly,
/// higher counts use `narration.count_and_item`.
pub fn item_narration(count: u32, hover_name: Text) -> Text {
    if count <= 1 {
        hover_name
    } else {
        Text::translate(
            "narration.count_and_item",
            &[Text::literal(count.to_string()), hover_name],
        )
    }
}

/// `SlotWidget.createNarrationContents` / `CrafterSlotWidget.createNarrationContents`.
pub fn slot_contents(item: Option<(u32, Text)>, crafter_disabled: bool) -> Text {
    if crafter_disabled {
        Text::translate("narration.crafter_slot.disabled", &[])
    } else if let Some((count, name)) = item {
        item_narration(count, name)
    } else {
        Text::translate("narration.slot.empty", &[])
    }
}

/// `SlotWidget.createNarrationTitle`.
pub fn slot_title(
    contents: Text,
    slot_name: Option<Text>,
    group_name: Option<Text>,
    location: Option<Text>,
) -> Text {
    let name = slot_name.or(group_name);
    match (name, location) {
        (None, _) => Text::translate("narration.slot.title", &[contents]),
        (Some(name), Some(location)) => Text::translate(
            "narration.slot.title.named.located",
            &[contents, name, location],
        ),
        (Some(name), None) => Text::translate("narration.slot.title.named", &[contents, name]),
    }
}

/// Translation key for vanilla special slot names (`ArmorSlot`, `InventoryMenu`,
/// `AbstractFurnaceMenu`, `BrewingStandMenu`, `HorseInventoryMenu`).
#[allow(dead_code)]
pub fn special_slot_name(slot_key: &str) -> Text {
    Text::translate(slot_key, &[])
}

/// Group title `Text` for a `SlotSection` (falling back to `container_title`
/// when `section == SlotSection::Container`).
pub fn section_group_name(section: SlotSection, container_title: Option<Text>) -> Option<Text> {
    if section == SlotSection::Container {
        return container_title;
    }
    section
        .narration_group_key()
        .map(|key| Text::translate(key, &[]))
}

/// Input parameters for `SlotWidget.createNarrationUsage` / `CrafterSlotWidget` /
/// `CreativeModeInventoryScreen` destroy slot.
#[derive(Clone, Debug, Default)]
pub struct SlotUsageInput {
    pub focused: bool,
    pub spectator: bool,
    pub destroy_slot: bool,
    pub crafter_slot: bool,
    pub crafter_disabled: bool,
    pub slot_item: Option<(u32, Text)>,
    pub slot_is_bundle: bool,
    pub carried: Option<(u32, Text)>,
    pub carried_is_bundle: bool,
    pub may_pickup: bool,
    pub may_place: bool,
}

/// `SlotWidget.createNarrationUsage` (26.4).
pub fn slot_usage(input: &SlotUsageInput) -> Option<Text> {
    if input.spectator {
        return None;
    }
    let mode = if input.focused { "focused" } else { "hovered" };

    if input.destroy_slot {
        let (count, name) = input.carried.clone()?;
        return Some(Text::translate(
            &format!("narration.slot.usage.{mode}.destroy"),
            &[item_narration(count, name)],
        ));
    }

    if input.crafter_slot && input.carried.is_none() && input.slot_item.is_none() {
        let action = if input.crafter_disabled {
            "enable"
        } else {
            "disable"
        };
        return Some(Text::translate(
            &format!("narration.crafter_slot.usage.{mode}.{action}"),
            &[],
        ));
    }

    if input.carried_is_bundle
        && let (Some((_, carried_name)), Some((slot_count, slot_name))) =
            (input.carried.clone(), input.slot_item.clone())
    {
        return Some(Text::translate(
            &format!("narration.slot.usage.{mode}.store"),
            &[item_narration(slot_count, slot_name), carried_name],
        ));
    }

    if input.slot_is_bundle
        && let (Some((carried_count, carried_name)), Some((_, slot_name))) =
            (input.carried.clone(), input.slot_item.clone())
    {
        return Some(Text::translate(
            &format!("narration.slot.usage.{mode}.store"),
            &[item_narration(carried_count, carried_name), slot_name],
        ));
    }

    if input.carried.is_none() && input.slot_item.is_some() && input.may_pickup {
        return Some(Text::translate(
            &format!("narration.slot.usage.{mode}.pick_up"),
            &[],
        ));
    }

    if let Some((carried_count, carried_name)) = input.carried.clone()
        && input.may_place
    {
        return Some(Text::translate(
            &format!("narration.slot.usage.{mode}.place"),
            &[item_narration(carried_count, carried_name)],
        ));
    }

    None
}

/// Structured narration output emitted for a focused or hovered gameplay element.
#[derive(Clone, Debug, PartialEq)]
pub struct GameplayNarration {
    pub title: Text,
    pub position: Option<Text>,
    pub usage: Vec<Text>,
    pub tooltip: Vec<Text>,
}

impl GameplayNarration {
    /// Flatten into the spoken plain string in vanilla narration order:
    /// title -> position (if separate) -> tooltip -> usage.
    pub fn plain_sentence(&self) -> String {
        let mut parts = Vec::new();
        let title = self.title.plain();
        if !title.is_empty() {
            parts.push(title);
        }
        if let Some(pos) = &self.position {
            let p = pos.plain();
            if !p.is_empty() {
                parts.push(p);
            }
        }
        for line in &self.tooltip {
            let s = line.plain();
            if !s.is_empty() {
                parts.push(s);
            }
        }
        for line in &self.usage {
            let s = line.plain();
            if !s.is_empty() {
                parts.push(s);
            }
        }
        parts.join(". ")
    }
}

/// Compose complete 26.4 `SlotGroup` + `SlotWidget` narration.
pub fn compose_slot_group_narration(
    group_narration: GroupNarration,
    index: usize,
    count: usize,
    slot_name: Option<Text>,
    group_name: Option<Text>,
    usage_input: &SlotUsageInput,
    tooltip: Vec<Text>,
) -> GameplayNarration {
    let location = group_narration.position(index, count);
    let contents = slot_contents(usage_input.slot_item.clone(), usage_input.crafter_disabled);
    let title = slot_title(contents, slot_name, group_name, location);
    let mut usage = Vec::new();
    if let Some(action_usage) = slot_usage(usage_input) {
        usage.push(action_usage);
    }
    if usage_input.focused
        && let Some(group_usage) = group_narration.usage(count)
    {
        usage.push(group_usage);
    }
    GameplayNarration {
        title,
        position: None,
        usage,
        tooltip,
    }
}

/// `MerchantScreen.TradeOfferButton.countAndItem`: joins all item tooltip
/// lines (name + enchantments + details) with spaces inside `narration.count_and_item`.
pub fn trade_item_narration(count: u32, tooltip_lines: &[Text]) -> Text {
    let mut joined = Text::literal("");
    for (i, line) in tooltip_lines.iter().enumerate() {
        if i > 0 {
            joined = joined.append(Text::literal(" "));
        }
        joined = joined.append(line.clone());
    }
    Text::translate(
        "narration.count_and_item",
        &[Text::literal(count.to_string()), joined],
    )
}

/// `MerchantScreen.TradeOfferButton.createNarrationMessage` + `ScrollableLayout`
/// position/usage narration.
pub fn compose_trade_row_narration(
    index: usize,
    count: usize,
    focused: bool,
    cost_a: (u32, &[Text]),
    cost_b: Option<(u32, &[Text])>,
    result: (u32, &[Text]),
    out_of_stock: bool,
) -> GameplayNarration {
    let a = trade_item_narration(cost_a.0, cost_a.1);
    let res = trade_item_narration(result.0, result.1);
    let offer = match cost_b {
        None => Text::translate("narration.trade_offer.one_cost", &[a, res]),
        Some((b_count, b_lines)) => {
            let b = trade_item_narration(b_count, b_lines);
            Text::translate("narration.trade_offer.two_costs", &[a, b, res])
        }
    };
    let title = if out_of_stock {
        Text::translate("narration.trade_offer.out_of_stock", &[offer])
    } else {
        offer
    };
    let group = GroupNarration::trade_list();
    let position = group.position(index, count);
    let usage = if focused {
        group.usage(count).into_iter().collect()
    } else {
        Vec::new()
    };
    GameplayNarration {
        title,
        position,
        usage,
        tooltip: Vec::new(),
    }
}

/// Compose grouped choice narration for recipes, alternative recipe popups,
/// loom patterns, stonecutter recipes, and enchantment options.
pub fn compose_choice_narration(
    group: GroupNarration,
    index: usize,
    count: usize,
    focused: bool,
    title: Text,
    tooltip: Vec<Text>,
) -> GameplayNarration {
    let position = group.position(index, count);
    let usage = if focused {
        group.usage(count).into_iter().collect()
    } else {
        Vec::new()
    };
    GameplayNarration {
        title,
        position,
        usage,
        tooltip,
    }
}

/// Whether the current narrator status allows gameplay screen UI narration
/// (`Status::All` or `Status::System`, never `Status::Off` or `Status::Chat`).
pub fn narrates_screen_ui(status: Status) -> bool {
    matches!(status, Status::All | Status::System)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn group_narration_detects_grid_vs_horizontal_and_vertical_lists() {
        // 3x2 grid (6 slots)
        let grid_pos = [(0, 0), (18, 0), (36, 0), (0, 18), (18, 18), (36, 18)];
        let g = GroupNarration::for_slot_positions(&grid_pos);
        assert_eq!(
            g,
            GroupNarration::Grid {
                columns: 3,
                usage_key: "narration.group_navigation.usage.slot",
            }
        );
        assert_eq!(
            g.position(4, 6),
            Some(Text::translate(
                "narrator.position.grid",
                &[
                    Text::literal("2"),
                    Text::literal("3"),
                    Text::literal("2"),
                    Text::literal("2"),
                ]
            ))
        );
        assert_eq!(
            g.usage(6),
            Some(Text::translate(
                "narration.group_navigation.usage.slot",
                &[Text::translate(
                    "narration.group_navigation.usage.direction.any",
                    &[]
                )]
            ))
        );

        // Single horizontal row (hotbar)
        let hotbar: Vec<(i32, i32)> = (0..9).map(|c| (8 + c * 18, 142)).collect();
        let h = GroupNarration::for_slot_positions(&hotbar);
        assert_eq!(
            h,
            GroupNarration::List {
                position_key: "narrator.position.slot",
                usage_key: Some("narration.group_navigation.usage.slot"),
                axis: Some(GroupAxis::Horizontal),
            }
        );
        assert_eq!(
            h.position(0, 9),
            Some(Text::translate(
                "narrator.position.slot",
                &[Text::literal("1"), Text::literal("9")]
            ))
        );
        assert_eq!(
            h.usage(9),
            Some(Text::translate(
                "narration.group_navigation.usage.slot",
                &[Text::translate(
                    "narration.group_navigation.usage.direction.horizontal",
                    &[]
                )]
            ))
        );

        // Single vertical column (armor)
        let armor: Vec<(i32, i32)> = (0..4).map(|r| (8, 8 + r * 18)).collect();
        let v = GroupNarration::for_slot_positions(&armor);
        assert_eq!(
            v,
            GroupNarration::List {
                position_key: "narrator.position.slot",
                usage_key: Some("narration.group_navigation.usage.slot"),
                axis: Some(GroupAxis::Vertical),
            }
        );
        assert_eq!(
            v.usage(4),
            Some(Text::translate(
                "narration.group_navigation.usage.slot",
                &[Text::translate(
                    "narration.group_navigation.usage.direction.vertical",
                    &[]
                )]
            ))
        );
    }

    #[test]
    fn slot_narration_covers_empty_occupied_bundles_crafter_and_destroy_slots() {
        let hotbar = GroupNarration::list(
            "narrator.position.slot",
            Some("narration.group_navigation.usage.slot"),
            Some(GroupAxis::Horizontal),
        );

        // Occupied focused slot with empty hand -> pick_up + group navigation usage.
        let occupied = compose_slot_group_narration(
            hotbar,
            0,
            9,
            None,
            section_group_name(SlotSection::Hotbar, None),
            &SlotUsageInput {
                focused: true,
                slot_item: Some((16, Text::translate("item.minecraft.apple", &[]))),
                may_pickup: true,
                ..Default::default()
            },
            vec![],
        );
        assert_eq!(
            occupied.title,
            Text::translate(
                "narration.slot.title.named.located",
                &[
                    Text::translate(
                        "narration.count_and_item",
                        &[
                            Text::literal("16"),
                            Text::translate("item.minecraft.apple", &[]),
                        ]
                    ),
                    Text::translate("narration.slot_group.hotbar", &[]),
                    Text::translate(
                        "narrator.position.slot",
                        &[Text::literal("1"), Text::literal("9")]
                    ),
                ]
            )
        );
        assert_eq!(
            occupied.usage,
            vec![
                Text::translate("narration.slot.usage.focused.pick_up", &[]),
                Text::translate(
                    "narration.group_navigation.usage.slot",
                    &[Text::translate(
                        "narration.group_navigation.usage.direction.horizontal",
                        &[]
                    )]
                ),
            ]
        );

        // Empty hovered slot while carrying 1 item -> hovered.place, no group navigation usage.
        let empty_hovered = compose_slot_group_narration(
            hotbar,
            1,
            9,
            None,
            section_group_name(SlotSection::Hotbar, None),
            &SlotUsageInput {
                focused: false,
                carried: Some((1, Text::translate("item.minecraft.diamond", &[]))),
                may_place: true,
                ..Default::default()
            },
            vec![],
        );
        assert_eq!(
            empty_hovered.usage,
            vec![Text::translate(
                "narration.slot.usage.hovered.place",
                &[Text::translate("item.minecraft.diamond", &[])]
            )]
        );

        // Bundle storage usage.
        let bundle = slot_usage(&SlotUsageInput {
            focused: true,
            slot_item: Some((1, Text::translate("item.minecraft.bundle", &[]))),
            slot_is_bundle: true,
            carried: Some((4, Text::translate("item.minecraft.stick", &[]))),
            may_place: true,
            ..Default::default()
        });
        assert_eq!(
            bundle,
            Some(Text::translate(
                "narration.slot.usage.focused.store",
                &[
                    Text::translate(
                        "narration.count_and_item",
                        &[
                            Text::literal("4"),
                            Text::translate("item.minecraft.stick", &[]),
                        ]
                    ),
                    Text::translate("item.minecraft.bundle", &[]),
                ]
            ))
        );

        // Creative destroy slot.
        let destroy = slot_usage(&SlotUsageInput {
            focused: true,
            destroy_slot: true,
            carried: Some((3, Text::translate("block.minecraft.dirt", &[]))),
            ..Default::default()
        });
        assert_eq!(
            destroy,
            Some(Text::translate(
                "narration.slot.usage.focused.destroy",
                &[Text::translate(
                    "narration.count_and_item",
                    &[
                        Text::literal("3"),
                        Text::translate("block.minecraft.dirt", &[]),
                    ]
                )]
            ))
        );

        // Crafter disabled slot.
        assert_eq!(
            slot_contents(None, true),
            Text::translate("narration.crafter_slot.disabled", &[])
        );
        assert_eq!(
            slot_usage(&SlotUsageInput {
                focused: true,
                crafter_slot: true,
                crafter_disabled: true,
                ..Default::default()
            }),
            Some(Text::translate(
                "narration.crafter_slot.usage.focused.enable",
                &[]
            ))
        );

        // Spectator receives no action usage.
        assert_eq!(
            slot_usage(&SlotUsageInput {
                focused: true,
                spectator: true,
                slot_item: Some((1, Text::translate("item.minecraft.apple", &[]))),
                may_pickup: true,
                ..Default::default()
            }),
            None
        );
    }

    #[test]
    fn trade_row_narration_includes_enchanted_tooltips_and_out_of_stock() {
        let cost_a = [Text::translate("item.minecraft.emerald", &[])];
        let cost_b = [Text::translate("item.minecraft.book", &[])];
        let enchanted_result = [
            Text::translate("item.minecraft.enchanted_book", &[]),
            Text::translate("enchantment.minecraft.mending", &[]),
        ];

        let trade = compose_trade_row_narration(
            0,
            3,
            true,
            (12, &cost_a),
            Some((1, &cost_b)),
            (1, &enchanted_result),
            true,
        );
        assert_eq!(
            trade.title,
            Text::translate(
                "narration.trade_offer.out_of_stock",
                &[Text::translate(
                    "narration.trade_offer.two_costs",
                    &[
                        trade_item_narration(12, &cost_a),
                        trade_item_narration(1, &cost_b),
                        trade_item_narration(1, &enchanted_result),
                    ]
                )]
            )
        );
        assert_eq!(
            trade.position,
            Some(Text::translate(
                "narrator.position.list",
                &[Text::literal("1"), Text::literal("3")]
            ))
        );
        assert_eq!(
            trade.usage,
            vec![Text::translate(
                "narration.group_navigation.usage.trade",
                &[Text::translate(
                    "narration.group_navigation.usage.direction.vertical",
                    &[]
                )]
            )]
        );
    }

    #[test]
    fn alternative_recipe_and_pattern_choice_narration_match_26_4_grids() {
        // <= 16 alternatives -> 4 columns; > 16 -> 5 columns.
        let small = compose_choice_narration(
            GroupNarration::alternative_recipes(8),
            5,
            8,
            true,
            Text::translate("block.minecraft.oak_planks", &[]),
            vec![],
        );
        assert_eq!(
            small.position,
            Some(Text::translate(
                "narrator.position.grid",
                &[
                    Text::literal("2"),
                    Text::literal("4"),
                    Text::literal("2"),
                    Text::literal("2"),
                ]
            ))
        );
        assert_eq!(
            GroupNarration::alternative_recipes(20),
            GroupNarration::grid(5, "narration.group_navigation.usage.recipe")
        );
        assert_eq!(
            GroupNarration::loom_patterns(),
            GroupNarration::grid(4, "narration.group_navigation.usage.pattern")
        );
        assert_eq!(
            GroupNarration::stonecutter_recipes(),
            GroupNarration::grid(4, "narration.group_navigation.usage.recipe")
        );
        assert!(narrates_screen_ui(Status::All));
        assert!(narrates_screen_ui(Status::System));
        assert!(!narrates_screen_ui(Status::Chat));
        assert!(!narrates_screen_ui(Status::Off));
    }
}
