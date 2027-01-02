//! `PortalProcessor` and an entity's portal cooldown
//! (`Entity.setAsInsidePortal` / `handlePortal`).
use crate::fast_hash::FxHashMap;
use sunrise_core::position::BlockPos;

/// `Entity.getDimensionChangingDelay`: the portal cooldown of an entity that
/// went through a portal.
pub const ENTITY_DELAY: i32 = 300;

/// `Player.getDimensionChangingDelay`.
pub const PLAYER_DELAY: i32 = 10;

/// The kind of portal block a [`Process`] belongs to (`PortalProcessor.isSamePortal`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PortalBlock {
    /// A Nether or End portal, which leads to another level.
    Dimension,
    /// An End gateway, which leads elsewhere in its own level.
    Gateway,
}

/// `PortalProcessor`.
#[derive(Clone, Copy, Debug)]
pub struct Process {
    pub portal: PortalBlock,
    pub entry: BlockPos,
    pub time: i32,
    pub inside: bool,
}
impl Process {
    /// `processPortalTeleportation`: whether the entity goes through now.
    pub fn process(&mut self, allowed: bool, transition_time: i32) -> bool {
        if !self.inside {
            // decayTick
            self.time = (self.time - 4).max(0);
            return false;
        }
        self.inside = false;
        if !allowed {
            return false;
        }
        let time = self.time;
        self.time += 1;
        time >= transition_time
    }
}

/// An entity's `portalCooldown` and `portalProcess`.
#[derive(Clone, Copy, Debug, Default)]
pub struct PortalState {
    pub cooldown: i32,
    pub process: Option<Process>,
}

/// The `PortalCooldown` an entity saves: the countdown the portal state ticks
/// down, `Entity.processPortalCooldown` doing it every tick. An entity the
/// portal state does not know is not on a cooldown, and saves 0.
pub fn portal_cooldown(entities: &FxHashMap<u32, PortalState>, id: u32) -> i32 {
    entities.get(&id).map_or(0, |state| state.cooldown)
}

/// `Entity.saveWithoutId` writes the live `PortalCooldown`: the countdown
/// `Entity.processPortalCooldown` ticks down, not the value the entity was
/// loaded with. The write goes over the loaded one, as every other live field
/// does.
pub fn put_portal_cooldown(tag: &mut sunrise_core::nbt::Tag, cooldown: i32) {
    if let sunrise_core::nbt::Tag::Compound(fields) = tag {
        fields.insert(
            "PortalCooldown".into(),
            sunrise_core::nbt::Tag::Int(cooldown),
        );
    }
}
impl PortalState {
    /// `Entity.setAsInsidePortal` for a `portal` block at `pos`.
    pub fn set_inside(&mut self, portal: PortalBlock, pos: BlockPos, delay: i32) {
        if self.cooldown > 0 {
            self.cooldown = delay;
            return;
        }
        match &mut self.process {
            Some(p) if p.portal == portal => {
                if !p.inside {
                    p.entry = pos;
                    p.inside = true;
                }
            }
            _ => {
                self.process = Some(Process {
                    portal,
                    entry: pos,
                    time: 0,
                    inside: true,
                })
            }
        }
    }
    /// `Entity.handlePortal`: the entry block when the entity goes through
    /// (its cooldown then set to `delay`).
    pub fn handle(&mut self, allowed: bool, transition_time: i32, delay: i32) -> Option<BlockPos> {
        // processPortalCooldown
        if self.cooldown > 0 {
            self.cooldown -= 1;
        }
        let process = self.process.as_mut()?;
        if process.process(allowed, transition_time) {
            self.cooldown = delay;
            return Some(process.entry);
        }
        // hasExpired
        if process.time <= 0 {
            self.process = None;
        }
        None
    }
    /// A tick of a player standing in the Nether portal at `inside`, if any:
    /// `Entity.handlePortal` in `baseTick`, then `setAsInsidePortal` from
    /// `LivingEntity.aiStep`'s block effects. A portal found this tick is
    /// processed from the next one, and an entity still on its cooldown
    /// inside a portal ends the tick on the full `delay`.
    pub fn tick_inside(
        &mut self,
        inside: Option<BlockPos>,
        allowed: bool,
        transition_time: i32,
        delay: i32,
    ) -> Option<BlockPos> {
        let entry = self.handle(allowed, transition_time, delay);
        if let Some(pos) = inside {
            self.set_inside(PortalBlock::Dimension, pos, delay);
        }
        entry
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_entity_on_a_cooldown_saves_the_countdown_it_is_on() {
        let mut entities = FxHashMap::default();
        entities.insert(
            7,
            PortalState {
                cooldown: 17,
                process: None,
            },
        );
        assert_eq!(portal_cooldown(&entities, 7), 17);
    }

    #[test]
    fn an_entity_the_portal_state_does_not_know_saves_no_cooldown() {
        let mut entities = FxHashMap::default();
        entities.insert(
            7,
            PortalState {
                cooldown: 17,
                process: None,
            },
        );
        assert_eq!(portal_cooldown(&entities, 8), 0);
        assert_eq!(portal_cooldown(&FxHashMap::default(), 7), 0);
    }

    #[test]
    fn the_countdown_saved_is_the_one_the_portal_state_ticks_down() {
        let mut entities = FxHashMap::default();
        entities.insert(
            7,
            PortalState {
                cooldown: 3,
                process: None,
            },
        );
        // `Entity.processPortalCooldown` ticks it down every tick.
        for _ in 0..3 {
            let state = entities.get_mut(&7).expect("the entity is tracked");
            state.handle(false, 0, ENTITY_DELAY);
        }
        assert_eq!(portal_cooldown(&entities, 7), 0);
    }

    #[test]
    fn the_saved_portal_cooldown_is_the_live_one_not_the_loaded_one() {
        // An entity loaded with a cooldown of 17 ticks, its countdown now at 3.
        let mut tag =
            sunrise_core::nbt::Tag::compound([("PortalCooldown", sunrise_core::nbt::Tag::Int(17))]);
        put_portal_cooldown(&mut tag, 3);
        assert_eq!(
            tag.get("PortalCooldown"),
            Some(&sunrise_core::nbt::Tag::Int(3))
        );
    }

    #[test]
    fn a_saved_portal_cooldown_is_written_even_when_the_entity_had_none() {
        let mut tag = sunrise_core::nbt::Tag::compound([(
            "id",
            sunrise_core::nbt::Tag::String("minecraft:pig".into()),
        )]);
        put_portal_cooldown(&mut tag, 0);
        assert_eq!(
            tag.get("PortalCooldown"),
            Some(&sunrise_core::nbt::Tag::Int(0))
        );
    }

    #[test]
    fn a_player_standing_in_a_portal_keeps_its_full_cooldown_and_waits_from_the_next_tick() {
        let portal = BlockPos::new(0, 64, 0);
        // Just arrived through a portal: Player.getDimensionChangingDelay is 10.
        let mut arrived = PortalState {
            cooldown: 10,
            process: None,
        };
        for _ in 0..80 {
            assert_eq!(arrived.tick_inside(Some(portal), true, 80, 10), None);
            assert_eq!(arrived.cooldown, 10);
        }
        // Off cooldown, the portal found on tick 0 is first processed on
        // tick 1, so a transition time of 80 sends the player on tick 81.
        let mut waiting = PortalState::default();
        let trip = (0..100).find(|_| waiting.tick_inside(Some(portal), true, 80, 10).is_some());
        assert_eq!(trip, Some(81));
    }

    #[test]
    fn a_gateway_starts_a_process_of_its_own_and_goes_through_on_the_next_tick() {
        let (nether, gateway) = (BlockPos::new(0, 64, 0), BlockPos::new(4, 200, 0));
        let mut state = PortalState::default();
        state.set_inside(PortalBlock::Dimension, nether, ENTITY_DELAY);
        // `setAsInsidePortal`: another portal replaces the process, the same one keeps its entry.
        state.set_inside(PortalBlock::Gateway, gateway, ENTITY_DELAY);
        state.set_inside(PortalBlock::Gateway, nether, ENTITY_DELAY);
        let process = state.process.unwrap();
        assert_eq!(
            (process.portal, process.entry),
            (PortalBlock::Gateway, gateway)
        );
        assert_eq!(state.handle(true, 0, ENTITY_DELAY), Some(gateway));
        assert_eq!(state.cooldown, ENTITY_DELAY);
        // One that may not use portals stays where it is.
        let mut refused = PortalState::default();
        refused.set_inside(PortalBlock::Gateway, gateway, ENTITY_DELAY);
        assert_eq!(refused.handle(false, 0, ENTITY_DELAY), None);
        assert_eq!(refused.cooldown, 0);
    }

    #[test]
    fn a_portal_cooldown_restarts_on_contact_and_runs_out_away_from_it() {
        let gateway = BlockPos::new(702, 100, 0);
        for delay in [2, 10, 300] {
            let mut state = PortalState::default();
            state.set_inside(PortalBlock::Gateway, gateway, delay);
            assert_eq!(state.handle(true, 0, delay), Some(gateway));
            state.set_inside(PortalBlock::Gateway, gateway, delay);
            for left in (0..delay).rev() {
                assert_eq!(state.handle(true, 0, delay), None);
                assert_eq!(state.cooldown, left);
            }
            state.set_inside(PortalBlock::Gateway, gateway, delay);
            assert_eq!(state.handle(true, 0, delay), Some(gateway));
        }
    }

    #[test]
    fn a_saved_portal_cooldown_leaves_a_tag_that_is_not_a_compound_alone() {
        let mut tag = sunrise_core::nbt::Tag::Int(3);
        put_portal_cooldown(&mut tag, 5);
        assert_eq!(tag, sunrise_core::nbt::Tag::Int(3));
    }
}
