//! Mod goals on mobs (arismoko/horizon#1077): the parts a mod attaches to an
//! entity type register their goals at every `Mob` construction, right after
//! the species' own, and the engine wraps each in a [`ModGoal`] that gives the
//! mod its own mob, the tick's read view, its random and its writes.
//!
//! The read view answers through the generated `Backend` impl at the bottom:
//! the ticking mob itself, the player the tick sees and the tick's snapshot of
//! the other entities; entity data the snapshot does not carry is refused its
//! typed refusal, and every other backend read forwards to the real backend of
//! the game host behind the tick. The engine's own goals are
//! untouched, and a mob whose type no mod attached a part to pays nothing.
use super::{
    Mob, MobWorld,
    goals::{Cx, Goal as EngineGoal, GoalSelector},
};
use mod_api::WorldEpoch;

/// The native side a mod goal runs against (the `mob_hooks` pattern): the
/// game's facts for the tick's read view, and the one call that runs a goal
/// with its live context, which only the game side can build. Handed to
/// the mob tick once beside `mob_world_base`, `None` in `MobWorld::goal_host`
/// wherever no mod attached an entity part — so no other side runs one.
pub trait GoalHost {
    /// The handles' epoch: a handle of an earlier world refuses.
    fn epoch(&self) -> Option<WorldEpoch>;
    /// Whether a merchant lent to this tick remains available to server hooks.
    fn merchant_is_live(&self, mob: &Mob) -> bool;
    /// Read the current offers, including a guest's more recent trade session.
    fn merchant_offers_lent(&self, mob: &Mob) -> Option<Vec<mod_api::MerchantOffer>>;
    /// Resolve the player currently trading with the lent merchant.
    fn merchant_trading_player_lent(&self, mob: &Mob) -> Option<mod_api::PlayerRef>;
    /// Current XP and level, including an open guest's trading session.
    fn merchant_trade_state_lent(&self, mob: &Mob) -> (i32, i32);
    /// Lend a vehicle's player seats in source order. True if the visitor stopped the visit.
    fn visit_player_passenger_seats(
        &self,
        vehicle: u32,
        visit: &mut dyn FnMut(i64, u32) -> bool,
    ) -> bool;
    /// The next rider of an object that was not lent to the mob tick, including retained riders.
    fn next_passenger_seat(&self, vehicle: u32, after: Option<u32>) -> Option<u32>;
    /// The actual parent of an object that was not lent, even if it has no handle.
    fn passenger_vehicle(&self, rider: u32) -> Option<u32>;
    /// Whether this player steers the lent mob.
    fn mob_player_controls(&self, mob: &Mob, player: u32) -> bool;
    /// Dismount location using a mob lent out of the game list.
    fn mob_dismount_location(
        &self,
        vehicle: Option<&Mob>,
        vehicle_id: u32,
        rider: Option<&Mob>,
        passenger: mod_api::EntityRef,
    ) -> Option<[f64; 3]>;
    /// The game's complete portal eligibility, including player passengers.
    fn mob_can_use_portal(&self, mob: &Mob) -> bool;
    /// Compute climbing from the game's collision and climbing registry.
    fn mob_is_climbing(&self, mob: &Mob) -> bool;
    /// The raw `setLastHurtMob` record (target id, holder tick) of a living holder that
    /// resolves in the ordinary game view during the tick: a player, or an armor stand or the
    /// dragon of this level. Its target is resolved in the tick's view, where a lent mob is visible.
    fn living_last_hurt_record(&self, living: mod_api::LivingRef) -> Option<(u32, i32)>;
    /// Player credit for a mob, distinguishing absent credit from an unresolved player.
    fn mob_player_credit(&self, mob: &Mob) -> Option<Option<u32>>;
    /// The mob `attacker` that hurt a lent mob, when it is not in this level
    /// under that id: in another loaded level, or under the id a dimension
    /// change gave it.
    fn mob_attacker_elsewhere(&self, attacker: u32) -> Option<mod_api::EntityRef>;
    /// Whether `entity` is a mob resident in another loaded level, whose
    /// identity reads the game answers (a credited mob that changed dimension).
    fn mob_in_other_level(&self, entity: mod_api::EntityRef) -> bool;
    /// Read a lent mob's current target with the game's target validation.
    fn mob_target(
        &self,
        mob: &Mob,
        actor: &Mob,
        world: &MobWorld<'_>,
    ) -> Option<mod_api::LivingRef>;
    /// Saved tags borrowed from the host for a mob currently lent to the tick.
    fn mob_tags(&self, mob: &Mob) -> Option<mod_api::EntityTags<'_>>;
    /// Display name of a mob currently lent to the tick.
    fn mob_name(&self, mob: &Mob, actor: &Mob, world: &MobWorld<'_>) -> String;
    /// Whether a mob currently lent to the tick has joined its level.
    fn mob_added_to_level(&self, mob: &Mob) -> bool;
    /// Portal cooldown of a mob currently lent to the tick.
    fn mob_portal_cooldown(&self, mob: &Mob) -> i32;
    /// Whether a mob currently lent to the tick refuses a damage type.
    fn mob_invulnerable_to_damage(&self, mob: &Mob, damage_type: &str) -> bool;
    /// A lent mob's supporting block, or the block just below its feet.
    fn mob_on_block(&self, mob: &Mob) -> [i32; 3];
    /// Whether two validated entities may damage each other through teams.
    fn entities_team_damage_allowed(
        &self,
        entity: mod_api::EntityRef,
        entity_mob: Option<&Mob>,
        source: mod_api::EntityRef,
        source_mob: Option<&Mob>,
        actor: &Mob,
        world: &MobWorld<'_>,
    ) -> Option<bool>;
    /// Run `goal`'s `op` on the mob in hand with the tick's `MobWorld`, naming
    /// `mod_id`'s `part` in a panic. None where this side runs no mod goals.
    fn run_goal(
        &self,
        goal: &mut Box<dyn mod_api::Goal>,
        m: &mut Mob,
        w: &MobWorld<'_>,
        op: GoalOp,
        mod_id: &'static str,
        part: &'static str,
    ) -> Option<bool>;
    /// Run `behavior`'s `op` on the mob in hand with the tick's `MobWorld`,
    /// naming `mod_id`'s `part` in a panic, over the same mob-tick view a
    /// goal gets (#824). None where this side runs no mod behaviors.
    fn run_behavior(
        &self,
        behavior: &mut Box<dyn mod_api::Behavior>,
        m: &mut Mob,
        w: &MobWorld<'_>,
        op: BehaviorOp,
        mod_id: &'static str,
        part: &'static str,
    ) -> Option<bool>;
}

/// One mod goal call the engine's selectors make.
#[derive(Clone, Copy, Debug)]
pub enum GoalOp {
    /// `Goal::can_use`.
    CanUse,
    /// `Goal::can_continue`.
    CanContinue,
    /// `Goal::start`.
    Start,
    /// `Goal::stop`.
    Stop,
    /// `Goal::tick`.
    Tick,
}

/// One mod behavior call the ported brains make (#824), as [`GoalOp`] names
/// a goal's.
#[derive(Clone, Copy, Debug)]
pub enum BehaviorOp {
    /// `Behavior::check_extra_start_conditions`.
    CheckExtraStartConditions,
    /// `Behavior::start`.
    Start,
    /// `Behavior::can_still_use`.
    CanStillUse,
    /// `Behavior::tick`.
    Tick,
    /// `Behavior::stop`.
    Stop,
}

enum StagedGoal {
    Mod(ModGoal),
    Vanilla(Box<dyn EngineGoal>),
}

/// Staged `register_goals` additions collected at the owning `Game` boundary and
/// applied to the mob's original two selectors inside the listener's transaction.
pub struct StagedGoals {
    mob_entity: u32,
    mob_id: String,
    goals: Vec<(i32, StagedGoal)>,
    targets: Vec<(i32, ModGoal)>,
}

impl StagedGoals {
    /// Start an empty staged goal buffer for mob `mob_entity` of entity type `mob_id`.
    pub fn new(mob_entity: u32, mob_id: String) -> Self {
        Self {
            mob_entity,
            mob_id,
            goals: Vec::new(),
            targets: Vec::new(),
        }
    }

    /// Whether any accepted staged vanilla goal is `Float` (which enables `nav.can_float`).
    pub fn enables_float(&self) -> bool {
        self.goals
            .iter()
            .any(|(_, goal)| matches!(goal, StagedGoal::Vanilla(g) if g.name() == "Float"))
    }

    /// Apply every accepted staged goal to the mob's goal and target selectors.
    pub fn apply_to(self, goals: &mut GoalSelector, targets: &mut GoalSelector) {
        for (priority, goal) in self.goals {
            match goal {
                StagedGoal::Mod(goal) => goals.add_boxed(priority, Box::new(goal)),
                StagedGoal::Vanilla(goal) => goals.add_boxed(priority, goal),
            }
        }
        for (priority, goal) in self.targets {
            targets.add_boxed(priority, Box::new(goal));
        }
    }

    /// Discard all staged goals behind each registering mod's panic fence.
    pub fn discard(self) {
        for (_, goal) in self.goals {
            if let StagedGoal::Mod(goal) = goal {
                mod_api::runtime::discard_registration(
                    (mod_api::HookId::RegisterGoals, "register_goals"),
                    Some(goal.mod_id),
                    goal,
                );
            }
        }
        for (_, goal) in self.targets {
            mod_api::runtime::discard_registration(
                (mod_api::HookId::RegisterGoals, "register_goals"),
                Some(goal.mod_id),
                goal,
            );
        }
    }
}

fn build_vanilla_goal(goal: mod_api::VanillaGoal) -> Option<Box<dyn EngineGoal>> {
    use super::goals::{Float, LookAtPlayer, Panic, RandomLookAround, Stroll};
    match goal {
        mod_api::VanillaGoal::Float => Some(Box::new(Float)),
        mod_api::VanillaGoal::RandomLookAround => Some(Box::new(RandomLookAround::default())),
        mod_api::VanillaGoal::LookAtPlayer { distance, chance } => {
            if !distance.is_finite()
                || distance < 0.0
                || !chance.is_finite()
                || !(0.0..=1.0).contains(&chance)
            {
                return None;
            }
            let mut g = LookAtPlayer::new(distance);
            g.probability = chance;
            Some(Box::new(g))
        }
        mod_api::VanillaGoal::Panic { speed } => {
            if !speed.is_finite() || speed < 0.0 {
                return None;
            }
            Some(Box::new(Panic::new(speed)))
        }
        mod_api::VanillaGoal::WaterAvoidingRandomStroll { speed, chance } => {
            if !speed.is_finite()
                || speed < 0.0
                || !chance.is_finite()
                || !(0.0..=1.0).contains(&chance)
            {
                return None;
            }
            let mut g = Stroll::avoiding_water(speed);
            g.water_avoiding = Some(chance);
            Some(Box::new(g))
        }
        _ => None,
    }
}

impl mod_api::GoalRegistrarBackend for StagedGoals {
    fn add_goal(
        &mut self,
        mod_id: &'static str,
        part: &'static str,
        priority: i32,
        goal: Box<dyn mod_api::Goal>,
    ) {
        let goal = ModGoal::new(self.mob_entity, mod_id, part, goal);
        self.goals.push((priority, StagedGoal::Mod(goal)));
    }

    fn add_vanilla_goal(
        &mut self,
        _mod_id: &'static str,
        _part: &'static str,
        priority: i32,
        goal: mod_api::VanillaGoal,
    ) {
        if let Some(boxed) = build_vanilla_goal(goal) {
            self.goals.push((priority, StagedGoal::Vanilla(boxed)));
        }
    }

    fn add_target_goal(
        &mut self,
        mod_id: &'static str,
        part: &'static str,
        priority: i32,
        goal: Box<dyn mod_api::Goal>,
    ) {
        let goal = ModGoal::new(self.mob_entity, mod_id, part, goal);
        self.targets.push((priority, goal));
    }

    fn mob_id(&self) -> &str {
        &self.mob_id
    }

    fn checkpoint(&self) -> (usize, usize) {
        (self.goals.len(), self.targets.len())
    }

    fn rollback(&mut self, (goals_len, targets_len): (usize, usize)) {
        let discarded_goals = self.goals.split_off(goals_len);
        let discarded_targets = self.targets.split_off(targets_len);
        for (_, goal) in discarded_goals {
            if let StagedGoal::Mod(goal) = goal {
                mod_api::runtime::discard_registration(
                    (mod_api::HookId::RegisterGoals, "register_goals"),
                    Some(goal.mod_id),
                    goal,
                );
            }
        }
        for (_, goal) in discarded_targets {
            mod_api::runtime::discard_registration(
                (mod_api::HookId::RegisterGoals, "register_goals"),
                Some(goal.mod_id),
                goal,
            );
        }
    }
}

/// One mod goal, wrapped for the engine's selectors: the mob it runs on, the
/// mod and part a panic in it names, and the goal itself. A clone of the mob
/// (a corpse kept for its death events) keeps the wrapper's shape with the
/// goal left out — a mod goal's state is its own and no copy of it exists, and
/// a corpse runs no goals.
pub struct ModGoal {
    mob: u32,
    mod_id: &'static str,
    part: &'static str,
    goal: Option<Box<dyn mod_api::Goal>>,
}

impl ModGoal {
    fn new(
        mob: u32,
        mod_id: &'static str,
        part: &'static str,
        goal: Box<dyn mod_api::Goal>,
    ) -> Self {
        Self {
            mob,
            mod_id,
            part,
            goal: Some(goal),
        }
    }

    /// Run `op` on the goal through the tick's goal host, which builds the
    /// context and names the mod in a panic. None — the caller's idle answer —
    /// where the goal is gone (a clone) or the side ticking is not the
    /// native-authoritative one (`goal_host`, as `mob_hooks` asks nothing
    /// there).
    fn run(&mut self, m: &mut Mob, cx: &mut Cx, op: GoalOp) -> Option<bool> {
        let goal = self.goal.as_mut()?;
        cx.w.goal_host?
            .run_goal(goal, m, cx.w, op, self.mod_id, self.part)
    }
}

impl std::fmt::Debug for ModGoal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ModGoal")
            .field("mob", &self.mob)
            .field("goal", &self.goal.as_ref().map(|goal| goal.name()))
            .finish()
    }
}

impl EngineGoal for ModGoal {
    fn flags(&self) -> u8 {
        self.goal.as_ref().map_or(0, |goal| goal.flags().bits())
    }

    fn can_use(&mut self, m: &mut Mob, cx: &mut Cx) -> bool {
        self.run(m, cx, GoalOp::CanUse).unwrap_or(false)
    }

    fn can_continue(&mut self, m: &mut Mob, cx: &mut Cx) -> bool {
        self.run(m, cx, GoalOp::CanContinue).unwrap_or(false)
    }

    fn start(&mut self, m: &mut Mob, cx: &mut Cx) {
        let _ = self.run(m, cx, GoalOp::Start);
    }

    fn stop(&mut self, m: &mut Mob, cx: &mut Cx) {
        let _ = self.run(m, cx, GoalOp::Stop);
    }

    fn tick(&mut self, m: &mut Mob, cx: &mut Cx) {
        let _ = self.run(m, cx, GoalOp::Tick);
    }

    fn every_tick(&self) -> bool {
        self.goal
            .as_ref()
            .is_some_and(|goal| goal.requires_update_every_tick())
    }

    fn interruptable(&self) -> bool {
        self.goal
            .as_ref()
            .is_some_and(|goal| goal.is_interruptable())
    }

    fn box_clone(&self) -> Box<dyn EngineGoal> {
        Box::new(ModGoal {
            mob: self.mob,
            mod_id: self.mod_id,
            part: self.part,
            goal: None,
        })
    }

    fn name(&self) -> &'static str {
        self.goal.as_ref().map_or("ModGoal", |goal| goal.name())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mod_api::{GoalRegistrar, GoalRegistrarBackend as _, VanillaGoal};

    #[test]
    fn staged_vanilla_goals_validate_rollback_and_apply_to_selector() {
        let mut staged = StagedGoals::new(7, "mymod:robit".into());
        {
            let mut registrar = GoalRegistrar::new(&mut staged);
            registrar.vanilla_goal(0, VanillaGoal::Float);
            registrar.vanilla_goal(1, VanillaGoal::Panic { speed: 1.25 });
            registrar.vanilla_goal(
                2,
                VanillaGoal::WaterAvoidingRandomStroll {
                    speed: 1.0,
                    chance: 0.001,
                },
            );
            registrar.vanilla_goal(
                3,
                VanillaGoal::LookAtPlayer {
                    distance: 8.0,
                    chance: 0.02,
                },
            );
            registrar.vanilla_goal(4, VanillaGoal::RandomLookAround);
            // Invalid parameters are ignored without panicking.
            registrar.vanilla_goal(5, VanillaGoal::Panic { speed: f64::NAN });
            registrar.vanilla_goal(5, VanillaGoal::Panic { speed: -1.0 });
            registrar.vanilla_goal(
                5,
                VanillaGoal::LookAtPlayer {
                    distance: -2.0,
                    chance: 0.5,
                },
            );
            registrar.vanilla_goal(
                5,
                VanillaGoal::LookAtPlayer {
                    distance: 8.0,
                    chance: 1.5,
                },
            );
            registrar.vanilla_goal(
                5,
                VanillaGoal::WaterAvoidingRandomStroll {
                    speed: 1.0,
                    chance: -0.1,
                },
            );
        }
        let mark = staged.checkpoint();
        staged.add_vanilla_goal("test", "part", 6, VanillaGoal::Float);
        assert_eq!(staged.goals.len(), 6);
        staged.rollback(mark);
        assert_eq!(staged.goals.len(), 5);

        let mut goals = GoalSelector::default();
        let mut targets = GoalSelector::default();
        staged.apply_to(&mut goals, &mut targets);
        let entries: Vec<(i32, &str)> = goals.entries().map(|(p, name, _)| (p, name)).collect();
        assert_eq!(entries.len(), 5);
        assert_eq!(
            entries.iter().map(|(p, _)| *p).collect::<Vec<_>>(),
            [0, 1, 2, 3, 4]
        );
        assert_eq!(targets.entries().count(), 0);
    }
}
