// Included in animal_brain.rs for access to the common behavior scheduler.

#[derive(Clone, Copy, Debug)]
enum AllayAction {
    Fetch,
    Deliver,
    StayClose,
    LikedNoteblockCooldown,
    PickupCooldown,
}

#[derive(Clone, Debug)]
struct AllayBehavior {
    action: AllayAction,
    timing: Timed,
}

impl AllayBehavior {
    fn try_start(&mut self, m: &mut Mob, cx: &mut Bx) -> bool {
        match self.action {
            AllayAction::Fetch => {
                if !allay::can_pick_up_loot(m) {
                    return false;
                }
                let Some(drop) = mem(m).nearest_wanted_item.value() else {
                    return false;
                };
                let target = Tracker::Item {
                    drop: drop.clone(),
                    eye: false,
                };
                let Some(at) = target.position(cx.w) else {
                    return false;
                };
                let at = Vec3::new(at[0], at[1], at[2]);
                let block = block_of(at);
                if cx.base.position().distance_squared(at) >= 32.0 * 32.0
                    || cx.w.border.is_some_and(|border| {
                        !border.is_within_bounds(f64::from(block[0]), f64::from(block[2]), 0.0)
                    })
                {
                    return false;
                }
                let mm = mem(m);
                mm.look_target.set(Tracker::Item { drop, eye: true });
                mm.walk_target.set(WalkTarget {
                    target,
                    speed: 1.75,
                    close: 0,
                });
                self.timing.running = true;
                true
            }
            AllayAction::Deliver => {
                if allay::inventory(m).is_none() {
                    return false;
                }
                let Some(target) = allay::deposit_target(m, cx.base, cx.w) else {
                    return false;
                };
                if !cx.begin(&mut self.timing) {
                    return false;
                }
                set_allay_target(m, target, 3);
                true
            }
            AllayAction::StayClose => {
                let Some(target) = allay::deposit_target(m, cx.base, cx.w) else {
                    return false;
                };
                if mem(m).nearest_wanted_item.present()
                    || target.position(cx.w).is_none_or(|at| {
                        cx.base
                            .position()
                            .distance_squared(Vec3::new(at[0], at[1], at[2]))
                            < 16.0 * 16.0
                    })
                {
                    return false;
                }
                set_allay_target(m, target, 4);
                self.timing.running = true;
                true
            }
            AllayAction::LikedNoteblockCooldown | AllayAction::PickupCooldown => {
                self.cooldown(m).is_some_and(|ticks| ticks.is_some()) && cx.begin(&mut self.timing)
            }
        }
    }

    fn tick_or_stop(&mut self, m: &mut Mob, cx: &mut Bx) {
        match self.action {
            AllayAction::Fetch | AllayAction::StayClose => self.timing.running = false,
            AllayAction::Deliver => {
                if self.timing.timed_out(cx.now) || allay::inventory(m).is_none() {
                    self.timing.running = false;
                    return;
                }
                let Some(target) = allay::deposit_target(m, cx.base, cx.w)
                    .and_then(|target| target.position(cx.w))
                else {
                    self.timing.running = false;
                    return;
                };
                allay::deliver(
                    m,
                    cx.base,
                    cx.w,
                    cx.level,
                    cx.events,
                    Vec3::new(target[0], target[1], target[2]),
                );
            }
            AllayAction::LikedNoteblockCooldown | AllayAction::PickupCooldown => {
                if let Some(ticks) = self.cooldown(m) {
                    let remaining = ticks.filter(|ticks| *ticks > 0);
                    *ticks = remaining.map(|ticks| ticks - 1);
                    self.timing.running = remaining.is_some();
                } else {
                    self.timing.running = false;
                }
            }
        }
    }

    fn cooldown<'a>(&self, m: &'a mut Mob) -> Option<&'a mut Option<i32>> {
        let state = m.extra.allay.as_mut()?;
        match self.action {
            AllayAction::LikedNoteblockCooldown => Some(&mut state.noteblock_cooldown),
            AllayAction::PickupCooldown => Some(&mut state.pickup_cooldown),
            _ => None,
        }
    }
}

fn set_allay_target(m: &mut Mob, target: Tracker, close: i32) {
    let mm = mem(m);
    mm.look_target.set(target.clone());
    mm.walk_target.set(WalkTarget {
        target,
        speed: 2.25,
        close,
    });
}

/// Core and idle activities from `AllayAi`, interleaved by priority.
fn allay_package(gate_seed: i64) -> Vec<Entry> {
    use AllayAction::*;
    let entry = |prio, act, b| Entry { prio, act, b };
    let behavior = |action, duration| {
        B::Allay(AllayBehavior {
            action,
            timing: Timed::new(duration, duration),
        })
    };
    vec![
        entry(0, Act::Core, B::Swim(Timed::new(60, 60))),
        entry(0, Act::Idle, behavior(Fetch, 0)),
        entry(
            1,
            Act::Core,
            B::AnimalPanic {
                t: Timed::new(100, 120),
                fly: false,
                speed: 2.5,
            },
        ),
        entry(1, Act::Idle, behavior(Deliver, 20)),
        entry(2, Act::Core, B::LookAtTargetSink(Timed::new(45, 90))),
        entry(2, Act::Idle, behavior(StayClose, 0)),
        entry(3, Act::Core, move_to_target_sink(150, 250)),
        entry(
            3,
            Act::Idle,
            look_at_entity_sometimes(LookFilter::AnyLiving, (30, 60)),
        ),
        entry(4, Act::Core, behavior(LikedNoteblockCooldown, 60)),
        entry(
            4,
            Act::Idle,
            B::Gate(Box::new(Gate::run_one(
                gate_seed,
                vec![
                    (
                        B::Stroll {
                            running: false,
                            fly: true,
                            speed: 1.0,
                            range: (10, 7),
                        },
                        2,
                    ),
                    (
                        B::WalkToLookTarget {
                            running: false,
                            speed: 1.0,
                            close: 3,
                        },
                        2,
                    ),
                    (B::DoNothing(Timed::new(30, 60)), 1),
                ],
            ))),
        ),
        entry(5, Act::Core, behavior(PickupCooldown, 60)),
    ]
}
