//! `/effect` (EffectCommands) and `/enchant` (EnchantCommand).
use super::{Arg, Context, R, Target, err, texts};
use mod_api::EquipmentSlot;
use sunrise_game_data::text::{self, Style, Text};
use sunrise_gameplay_common::game::{
    native_entity_refs_common::NativeEntityRefsCommonGameExt1 as _,
    player_identity::PlayerIdentityGameExt1 as _,
};
use sunrise_items::equipment::MAINHAND;
use sunrise_level::{
    brewing::{self, namespaced},
    effects::EffectInstance,
};

/// `CommandResponseTracker` over targets: elements with a non-zero result.
#[derive(Default)]
pub(in crate::game) struct Tracker {
    pub(in crate::game) total: i32,
    pub(in crate::game) changed: Vec<Target>,
}
impl Tracker {
    pub(in crate::game) fn track(&mut self, t: Target, changed: bool) {
        self.track_count(t, i32::from(changed));
    }
    pub(in crate::game) fn track_count(&mut self, t: Target, count: i32) {
        if count > 0 {
            self.total += count;
            self.changed.push(t);
        }
    }
}
pub(in crate::game) fn effect_name(id: &str) -> Text {
    Text::translate(&brewing::description_id(id), &[])
}
fn resolve_effects(
    id: &str,
    tag_entries: impl FnOnce(&str) -> Vec<String>,
) -> R<Vec<&'static brewing::EffectDef>> {
    if let Some(tag) = id.strip_prefix('#') {
        let entries = tag_entries(tag);
        let mut out = Vec::with_capacity(entries.len());
        let mut seen = std::collections::HashSet::new(); // LOOKUP: deduplicate tag members
        for entry in entries {
            if let Some(def) = brewing::effect(&entry)
                && seen.insert(def.index)
            {
                out.push(def);
            }
        }
        if out.is_empty() {
            return Err(err("commands.effect.no_effects", &[]));
        }
        Ok(out)
    } else {
        brewing::effect(id).map(|def| vec![def]).ok_or_else(|| {
            err(
                "argument.resource.not_found",
                &[&id, &"minecraft:mob_effect"],
            )
        })
    }
}
fn clear_success_message(
    changed: &[Target],
    total: i32,
    specific: bool,
    target_name: impl FnOnce(Target) -> Text,
) -> Text {
    match (changed, specific) {
        ([one], false) => Text::translate(
            "commands.effect.clear.everything.success.single",
            &[target_name(*one)],
        ),
        (many, false) => Text::translate(
            "commands.effect.clear.everything.success.multiple",
            &[Text::literal(many.len().to_string())],
        ),
        ([one], true) => Text::translate(
            "commands.effect.clear.specific.success.single",
            &[Text::literal(total.to_string()), target_name(*one)],
        ),
        (many, true) => Text::translate(
            "commands.effect.clear.specific.success.multiple",
            &texts(&[
                Text::literal(total.to_string()),
                Text::literal(many.len().to_string()),
            ]),
        ),
    }
}
fn give_success_message(
    changed: &[Target],
    total: i32,
    target_name: impl FnOnce(Target) -> Text,
) -> Text {
    match changed {
        [one] => Text::translate(
            "commands.effect.give.success.single",
            &[Text::literal(total.to_string()), target_name(*one)],
        ),
        many => Text::translate(
            "commands.effect.give.success.multiple",
            &texts(&[
                Text::literal(total.to_string()),
                Text::literal(many.len().to_string()),
            ]),
        ),
    }
}
fn clear_failed_error(
    targets: &[Target],
    specific: bool,
    target_name: impl FnOnce(Target) -> Text,
) -> super::CommandError {
    if !specific {
        return err("commands.effect.clear.everything.failed", &[]);
    }
    match targets {
        [one] => err(
            "commands.effect.clear.specific.failed.single",
            &[&target_name(*one).plain()],
        ),
        many => err(
            "commands.effect.clear.specific.failed.multiple",
            &[&many.len()],
        ),
    }
}
fn give_failed_error(
    targets: &[Target],
    effect_count: usize,
    target_name: impl FnOnce(Target) -> Text,
) -> super::CommandError {
    match targets {
        [one] => err(
            "commands.effect.give.failed.single",
            &[&effect_count, &target_name(*one).plain()],
        ),
        many => err(
            "commands.effect.give.failed.multiple",
            &[&effect_count, &many.len()],
        ),
    }
}
impl crate::game::ServerGame<'_> {
    pub(in crate::game::server_side) fn effects_arg(
        &self,
        ctx: &Context,
    ) -> R<Vec<&'static brewing::EffectDef>> {
        let Some(Arg::Resource(id)) = ctx.get("effect") else {
            return Err(err("argument.resource.invalid_type", &[]));
        };
        resolve_effects(id, |tag| self.tag_entries("mob_effect", tag))
    }
    /// The executing entity for argument-less forms (the player).
    pub(in crate::game::server_side) fn living_targets(
        &mut self,
        lp: &mut crate::game::server_side::ServerTurn,
        ctx: &Context,
    ) -> R<Vec<Target>> {
        if ctx.get("targets").is_some() {
            self.entities(lp, ctx, "targets", false)
        } else {
            Ok(vec![self.implied_player(lp)])
        }
    }
    /// `EffectCommands.clearEffects` / `clearEffect`.
    pub(in crate::game::server_side) fn cmd_effect_clear(
        &mut self,
        lp: &mut crate::game::server_side::ServerTurn,
        ctx: &Context,
    ) -> R<i32> {
        let effects = if ctx.get("effect").is_some() {
            Some(self.effects_arg(ctx)?)
        } else {
            None
        };
        let targets = self.living_targets(lp, ctx)?;
        let mut tracker = Tracker::default();
        for &t in &targets {
            let removed = match (t, effects.as_deref()) {
                (Target::Player | Target::Guest(_), None) => self
                    .for_player(lp, t, |g, lp| g.remove_player_effects(lp, None))
                    .map_or(0, i32::from),
                (Target::Player | Target::Guest(_), Some(list)) => self
                    .for_player(lp, t, |g, lp| {
                        let mut count = 0;
                        for e in list {
                            if g.remove_player_effects(lp, Some(e.index)) {
                                count += 1;
                            }
                        }
                        count
                    })
                    .unwrap_or(0),
                (Target::Mob(id), None) => super::entity_key_of(&lp.common.lv.store, id)
                    .and_then(|key| {
                        self.with_mob_turn(lp, key, |t| {
                            i32::from(t.mob.retain_effects(t.synced, |_| false))
                        })
                    })
                    .unwrap_or(0),
                (Target::Mob(id), Some(list)) => super::entity_key_of(&lp.common.lv.store, id)
                    .and_then(|key| {
                        self.with_mob_turn(lp, key, |t| {
                            let mut count = 0;
                            for e in list {
                                if t.mob.retain_effects(t.synced, |x| x.id != namespaced(e.id)) {
                                    count += 1;
                                }
                            }
                            count
                        })
                    })
                    .unwrap_or(0),
                _ => 0,
            };
            tracker.track_count(t, removed);
        }
        if tracker.total == 0 {
            return Err(clear_failed_error(&targets, effects.is_some(), |t| {
                self.target_name(lp, t)
            }));
        }
        let message = clear_success_message(
            tracker.changed.as_slice(),
            tracker.total,
            effects.is_some(),
            |t| self.target_name(lp, t),
        );
        self.feedback(lp, message);
        Ok(tracker.total)
    }
    /// `EnchantCommand.enchant`: enchant each living target's main-hand stack.
    pub(in crate::game::server_side) fn cmd_enchant(
        &mut self,
        lp: &mut crate::game::server_side::ServerTurn,
        ctx: &Context,
    ) -> R<i32> {
        let Some(Arg::Resource(id)) = ctx.get("enchantment") else {
            return Ok(0);
        };
        let level = Self::int(ctx, "level").unwrap_or(1);
        let Some(def) = self.stations().enchantments.get(id) else {
            return Err(err(
                "argument.resource.not_found",
                &[id, &"minecraft:enchantment"],
            ));
        };
        let max = def.max_level as i32;
        let targets = self.entities(lp, ctx, "targets", false)?;
        if level > max {
            return Err(err("commands.enchant.failed.level", &[&level, &max]));
        }
        let level = level as u32; // The command's integer argument starts at zero.
        let single = targets.len() == 1;
        let mut tracker = Tracker::default();
        for t in targets {
            let changed = match t {
                Target::Player | Target::Guest(_) => self.for_player(lp, t, |g, lp| {
                    g.enchant_main_hand(lp, Target::Player, id, level, single)
                }),
                Target::Mob(_) | Target::Stand(_) | Target::Dragon(_) => {
                    self.in_target_level(lp, t, |g, lp| {
                        g.enchant_main_hand(lp, t, id, level, single)
                    })
                }
                _ if single => {
                    let name = self
                        .in_target_level(lp, t, |g, lp| g.target_name(lp, t))
                        .unwrap_or_else(|| self.target_name(lp, t));
                    return Err(err("commands.enchant.failed.entity", &[&name.plain()]));
                }
                _ => None,
            };
            tracker.track(t, changed.transpose()?.unwrap_or(false));
        }
        let (name, curse) = self.stations().enchantments.full_name(id, level);
        let style = Style {
            color: Some(if curse { text::RED } else { text::GRAY }),
            ..Style::default()
        };
        let full = Text::styled(name, style);
        let message = match tracker.changed.as_slice() {
            [] => return Err(err("commands.enchant.failed", &[])),
            [one] => {
                let target = if one.is_player() {
                    self.target_name(lp, *one)
                } else {
                    self.in_target_level(lp, *one, |g, lp| g.target_name(lp, *one))
                        .unwrap_or_else(|| self.target_name(lp, *one))
                };
                Text::translate("commands.enchant.success.single", &[full, target])
            }
            many => Text::translate(
                "commands.enchant.success.multiple",
                &texts(&[full, Text::literal(many.len().to_string())]),
            ),
        };
        self.feedback(lp, message);
        Ok(tracker.total)
    }

    /// Change components in the hand itself, without an equip event. The next
    /// inventory and equipment syncs publish the updated stack as usual.
    pub(in crate::game::server_side) fn enchant_main_hand(
        &mut self,
        lp: &mut crate::game::server_side::ServerTurn,
        t: Target,
        id: &str,
        level: u32,
        single: bool,
    ) -> R<bool> {
        let stack = match t {
            // Include enchantments kept in the mob's gear as well as in the stack.
            Target::Mob(id) => {
                super::body_by_id(&lp.common.lv.store, &lp.common.lv.bodies.mobs, id)
                    .and_then(|m| sunrise_sim::mobs::finalize::item_stack(m, MAINHAND))
            }
            _ => self
                .equipment_stack_for(lp, t, EquipmentSlot::MainHand)
                .map(|stack| stack.project().into_owned()),
        };
        let Some(mut stack) = stack.filter(|s| s.count != 0 && &*s.item != "minecraft:air") else {
            return if single {
                Err(err(
                    "commands.enchant.failed.itemless",
                    &[&self.target_name(lp, t).plain()],
                ))
            } else {
                Ok(false)
            };
        };
        let enchantments = &self.stations().enchantments;
        if !enchantments.can_enchant(self.items(), id, &stack.item)
            || !stack
                .crafting_enchantments()
                .iter()
                .all(|(other, _)| enchantments.compatible(other, id))
        {
            return if single {
                Err(err(
                    "commands.enchant.failed.incompatible",
                    &[&self.common.stack_hover_name(&stack)],
                ))
            } else {
                Ok(false)
            };
        }
        stack.enchant(id, level);
        match t {
            Target::Player => lp.common.pl.inventory[lp.common.pl.selected] = Some(stack),
            Target::Mob(id) => {
                let lv = &mut lp.common.lv;
                let Some(mob) = super::body_by_id_mut(&lv.store, &mut lv.bodies.mobs, id) else {
                    return Ok(false);
                };
                mob.set_equipment_stack(MAINHAND, Some(stack));
            }
            Target::Stand(id) => {
                let lv = &mut lp.common.lv;
                let Some(stand) = super::body_by_id_mut(&lv.store, &mut lv.bodies.armor_stands, id)
                else {
                    return Ok(false);
                };
                stand.equipment[MAINHAND] = Some(stack);
            }
            Target::Dragon(id) => {
                let lv = &mut lp.common.lv;
                let Some(dragon) = super::body_by_id_mut(&lv.store, &mut lv.bodies.dragons, id)
                else {
                    return Ok(false);
                };
                dragon.equipment[MAINHAND] = Some(stack);
            }
            _ => return Ok(false),
        }
        Ok(true)
    }

    /// `EffectCommands.giveEffect`.
    pub(in crate::game::server_side) fn cmd_effect_give(
        &mut self,
        lp: &mut crate::game::server_side::ServerTurn,
        ctx: &Context,
    ) -> R<i32> {
        let effects = self.effects_arg(ctx)?;
        let seconds = if ctx.has("infinite") {
            Some(-1)
        } else {
            Self::int(ctx, "seconds")
        };
        let amplifier = Self::int(ctx, "amplifier").unwrap_or(0);
        let particles = !matches!(ctx.get("hideParticles"), Some(Arg::Bool(true)));
        let source = self.source_entity(lp).and_then(|t| {
            let id = match t {
                Target::Player => self.own_entity_id(lp) as u32,
                other => self.network_entity_id(lp, other)? as u32,
            };
            self.entity(lp, id)
        });
        let targets = self.living_targets(lp, ctx)?;
        let mut tracker = Tracker::default();
        for &t in &targets {
            let added = match t {
                Target::Player | Target::Guest(_) => self
                    .for_player(lp, t, |g, lp| {
                        let mut count = 0;
                        for effect in &effects {
                            // computeDurationInTicks
                            let duration = match seconds {
                                Some(s) if effect.instant => s,
                                Some(-1) => -1,
                                Some(s) => s * 20,
                                None if effect.instant => 1,
                                None => 600,
                            };
                            // `new MobEffectInstance(effect, duration, amplifier, false, particles)`.
                            let instance = EffectInstance::new(effect.id, duration, amplifier)
                                .with_flags(false, particles);
                            if g.add_player_effect_from(lp, instance, source) {
                                count += 1;
                            }
                        }
                        count
                    })
                    .unwrap_or(0),
                Target::Mob(id) => {
                    let mut count = 0;
                    for effect in &effects {
                        // computeDurationInTicks
                        let duration = match seconds {
                            Some(s) if effect.instant => s,
                            Some(-1) => -1,
                            Some(s) => s * 20,
                            None if effect.instant => 1,
                            None => 600,
                        };
                        // `new MobEffectInstance(effect, duration, amplifier, false, particles)`.
                        let instance = EffectInstance::new(effect.id, duration, amplifier)
                            .with_flags(false, particles);
                        if self.add_mob_effect(lp, id, instance, source) {
                            count += 1;
                        }
                    }
                    count
                }
                _ => 0,
            };
            tracker.track_count(t, added);
        }
        if tracker.total == 0 {
            return Err(give_failed_error(&targets, effects.len(), |t| {
                self.target_name(lp, t)
            }));
        }
        let message = give_success_message(tracker.changed.as_slice(), tracker.total, |t| {
            self.target_name(lp, t)
        });
        self.feedback(lp, message);
        Ok(tracker.total)
    }
}

use sunrise_gameplay_common::game::tables::GameItems as _;

use sunrise_gameplay_common::game::commands_common::CommandsCommonGameExt2 as _;

#[cfg(test)]
mod tests {
    use super::{
        clear_failed_error, clear_success_message, give_failed_error, give_success_message,
        resolve_effects,
    };
    use crate::game::server_side::commands::Target;
    use sunrise_game_data::text::Text;

    fn name(t: Target) -> Text {
        match t {
            Target::Player => Text::literal("Alex"),
            Target::Mob(id) => Text::literal(format!("Zombie {id}")),
            other => Text::literal(format!("Entity {other:?}")),
        }
    }

    #[test]
    fn effect_failure_errors_match_vanilla_26_4_keys_and_args() {
        let single_living = [Target::Player];
        let single_non_living = [Target::Other(9)];
        let multiple_mixed = [Target::Player, Target::Other(9)];

        let give_single = give_failed_error(&single_living, 1, name);
        assert_eq!(give_single.key, "commands.effect.give.failed.single");
        assert_eq!(
            give_single.message.component()["with"],
            serde_json::json!([1, {"text": "Alex"}])
        );

        let give_non_living = give_failed_error(&single_non_living, 1, name);
        assert_eq!(give_non_living.key, "commands.effect.give.failed.single");
        assert_eq!(
            give_non_living.message.component()["with"],
            serde_json::json!([1, {"text": "Entity Other(9)"}])
        );

        let give_multiple = give_failed_error(&multiple_mixed, 1, name);
        assert_eq!(give_multiple.key, "commands.effect.give.failed.multiple");
        assert_eq!(
            give_multiple.message.component()["with"],
            serde_json::json!([1, 2])
        );

        let clear_all_single = clear_failed_error(&single_living, false, name);
        assert_eq!(
            clear_all_single.key,
            "commands.effect.clear.everything.failed"
        );
        assert!(clear_all_single.message.component().get("with").is_none());

        let clear_all_multiple = clear_failed_error(&multiple_mixed, false, name);
        assert_eq!(
            clear_all_multiple.key,
            "commands.effect.clear.everything.failed"
        );
        assert!(clear_all_multiple.message.component().get("with").is_none());

        let clear_specific_single = clear_failed_error(&single_living, true, name);
        assert_eq!(
            clear_specific_single.key,
            "commands.effect.clear.specific.failed.single"
        );
        assert_eq!(
            clear_specific_single.message.component()["with"],
            serde_json::json!([{"text": "Alex"}])
        );

        let clear_specific_non_living = clear_failed_error(&single_non_living, true, name);
        assert_eq!(
            clear_specific_non_living.key,
            "commands.effect.clear.specific.failed.single"
        );
        assert_eq!(
            clear_specific_non_living.message.component()["with"],
            serde_json::json!([{"text": "Entity Other(9)"}])
        );

        let clear_specific_multiple = clear_failed_error(&multiple_mixed, true, name);
        assert_eq!(
            clear_specific_multiple.key,
            "commands.effect.clear.specific.failed.multiple"
        );
        assert_eq!(
            clear_specific_multiple.message.component()["with"],
            serde_json::json!([2])
        );
    }

    #[test]
    fn resolve_effects_handles_single_tag_dedup_empty_and_unknown() {
        let single = resolve_effects("minecraft:speed", |_| vec![]).unwrap();
        assert_eq!(single.len(), 1);
        assert_eq!(single[0].id, "speed");

        let unknown = resolve_effects("minecraft:not_an_effect", |_| vec![]).unwrap_err();
        assert_eq!(unknown.key, "argument.resource.not_found");

        let empty = resolve_effects("#minecraft:empty", |_| vec![]).unwrap_err();
        assert_eq!(empty.key, "commands.effect.no_effects");

        let tag = resolve_effects("#minecraft:beneficial", |t| {
            assert_eq!(t, "minecraft:beneficial");
            vec![
                "minecraft:speed".into(),
                "minecraft:speed".into(),
                "minecraft:haste".into(),
            ]
        })
        .unwrap();
        assert_eq!(
            tag.iter().map(|e| e.id).collect::<Vec<_>>(),
            vec!["speed", "haste"]
        );
    }

    #[test]
    fn effect_success_messages_match_vanilla_26_4_keys_and_counts() {
        let one = [Target::Player];
        let two = [Target::Player, Target::Mob(7)];

        let give_one = give_success_message(&one, 2, name);
        assert_eq!(
            give_one.component()["translate"],
            "commands.effect.give.success.single"
        );
        assert_eq!(
            give_one.component()["with"],
            serde_json::json!([2, {"text": "Alex"}])
        );

        let give_two = give_success_message(&two, 4, name);
        assert_eq!(
            give_two.component()["translate"],
            "commands.effect.give.success.multiple"
        );
        assert_eq!(give_two.component()["with"], serde_json::json!([4, 2]));

        let clear_one = clear_success_message(&one, 3, true, name);
        assert_eq!(
            clear_one.component()["translate"],
            "commands.effect.clear.specific.success.single"
        );
        assert_eq!(
            clear_one.component()["with"],
            serde_json::json!([3, {"text": "Alex"}])
        );

        let clear_two = clear_success_message(&two, 5, true, name);
        assert_eq!(
            clear_two.component()["translate"],
            "commands.effect.clear.specific.success.multiple"
        );
        assert_eq!(clear_two.component()["with"], serde_json::json!([5, 2]));
    }
}
