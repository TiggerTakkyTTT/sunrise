//! Armadillos (`Armadillo`, `ArmadilloAi`): a player who sprints or rides
//! nearby, an undead mob or the last attacker scares one into a ball (IDLE,
//! ROLLING, SCARED, UNROLLING); it peeks out now and then, and a ball takes
//! less damage. The brain's `ARMADILLO_SCARE_DETECTED` sensor, its
//! `DANGER_DETECTED_RECENTLY` memory and the `ArmadilloBallUp` behaviour are
//! shared with the armadillo’s schedule in `animal_brain`.
//! AnimState states: roll out, roll up, peek.
use super::{Damage, Mob, MobEvent, MobRides, MobSyncedRef, MobWorld, Who};
#[cfg(test)]
use super::{DamageKind, Species};
use crate::store::base::{BaseFlags, EntityBase};
use sunrise_core::{geometry::Vec3, random::RandomSource};
use sunrise_game_data::tags::{DamageTypeTag, EntityTypeTag, TagGeneration};

pub const IDLE: u8 = 0;
pub const ROLLING: u8 = 1;
pub const SCARED: u8 = 2;
pub const UNROLLING: u8 = 3;

const ROLL_OUT: usize = 0;
const ROLL_UP: usize = 1;
const PEEK: usize = 2;

/// `ArmadilloState.animationDuration`.
fn animation_duration(state: u8) -> i32 {
    match state {
        ROLLING => 10,
        SCARED => 50,
        UNROLLING => 30,
        _ => 0,
    }
}

/// `Armadillo.ARMADILLO_STATE` and the brain's memory and behaviour.
#[derive(Clone, Debug, Default)]
pub struct State {
    pub state: u8,
    /// `inStateTicks`.
    pub in_state_ticks: i32,
    /// Ticks to the sensor's next scan.
    sensor: i32,
    /// `ArmadilloBallUp`: its peek timer and whether it saw the danger around last tick.
    next_peek: i32,
    danger_was_around: bool,
    /// `peekReceivedClient`.
    peek_received: bool,
}

pub fn register(m: &mut Mob) {
    // LivingEntity builds the brain before the armadillo draws its scute timer.
    super::animal_brain::make(m);
    m.extra.egg_time = super::ai::next_scute_time(m);
}

/// `Armadillo.readAdditionalSaveData`, after `LivingEntity`'s, which reads the
/// brain: the saved state through `switchToState` (`onSyncedDataUpdated` then
/// restarts the time in that state), idle for a save that names none; then the
/// time to the next scute when saved. Absent, it stays the constructor's draw:
/// no second draw from the armadillo's random.
pub fn load(m: &mut Mob, state: Option<&str>, scute_time: Option<i32>) {
    set_state(m, state_by_name(state));
    if let Some(t) = scute_time {
        m.extra.egg_time = t;
    }
}

/// The scare sensor's first delay is drawn after the other brain sensors.
pub(super) fn delay_scare_sensor(m: &mut Mob) {
    m.extra.armadillo.sensor = m.random.next_int_bound(5).unwrap_or(0);
}

/// The scare sensor's wait goes with the brain a living armadillo keeps.
pub(super) fn keep_scare_sensor(m: &mut Mob, old: &Mob) {
    m.extra.armadillo.sensor = old.extra.armadillo.sensor;
}

/// `Armadillo.isScared`.
pub fn scared(m: &Mob) -> bool {
    m.extra.armadillo.state != IDLE
}
/// `Armadillo.mobInteract` on a client: a rolled-up armadillo returns FAIL
/// before `Animal.mobInteract`, so its food does not consume the click. A
/// brush still goes on to `brushOffScute`.
pub fn client_rejects_food(m: &Mob, item: &str) -> bool {
    scared(m) && item != "minecraft:brush"
}
/// `ArmadilloState.shouldHideInShell`: the model shows its shell.
pub fn hiding_in_shell(m: &Mob) -> bool {
    let a = &m.extra.armadillo;
    match a.state {
        ROLLING => a.in_state_ticks > 5,
        SCARED => true,
        UNROLLING => a.in_state_ticks < 26,
        _ => false,
    }
}
/// `Armadillo.getState`, as it is synched.
pub fn state(m: &Mob) -> u8 {
    m.extra.armadillo.state
}
/// `Armadillo.switchToState` and `onSyncedDataUpdated(ARMADILLO_STATE)`.
pub fn set_state(m: &mut Mob, state: u8) {
    let armadillo = &mut m.extra.armadillo;
    if armadillo.state != state {
        armadillo.state = state;
        armadillo.in_state_ticks = 0;
    }
}
/// `ArmadilloState`'s name (`StringRepresentable`, which its `CODEC` writes):
/// what `Armadillo.addAdditionalSaveData` stores under `state`.
pub fn state_name(state: u8) -> &'static str {
    match state {
        ROLLING => "rolling",
        SCARED => "scared",
        UNROLLING => "unrolling",
        _ => "idle",
    }
}
/// `ArmadilloState.CODEC` read back: a name that is no state, and no name at
/// all, are `IDLE` (`read("state", CODEC).orElse(IDLE)`).
pub fn state_by_name(name: Option<&str>) -> u8 {
    match name {
        Some("rolling") => ROLLING,
        Some("scared") => SCARED,
        Some("unrolling") => UNROLLING,
        _ => IDLE,
    }
}
/// `Armadillo.canStayRolledUp`.
pub(super) fn can_stay_rolled_up(m: &Mob, base: &EntityBase, rides: &dyn MobRides) -> bool {
    let id = base.id.get();
    !m.ai.panicking
        && !base.flags.contains(BaseFlags::IN_WATER)
        && !base.flags.contains(BaseFlags::IN_LAVA)
        && m.extra.leash.is_none()
        && rides.vehicle(id).is_none()
        && rides.first_passenger(id).is_none()
}
/// `Entity.playSound(sound)`.
fn play(
    base: &EntityBase,
    synced: MobSyncedRef<'_>,
    events: &mut Vec<MobEvent>,
    sound: &'static str,
) {
    if !synced.silent() {
        let p = base.position();
        let at = [p.x, p.y, p.z];
        events.push(MobEvent::Sound(sound, at, 1.0, 1.0));
    }
}
/// `Entity.gameEvent(GameEvent.ENTITY_ACTION)` at the armadillo, silent or not.
fn entity_action(base: &EntityBase, events: &mut Vec<MobEvent>) {
    let p = base.position();
    events.push(MobEvent::GameEvent {
        event: "minecraft:entity_action",
        at: [p.x, p.y, p.z],
        source: base.id.get(),
        state: sunrise_world::registry::BlockStateId(0),
    });
}
/// `Armadillo.rollUp`.
pub(super) fn roll_up(
    m: &mut Mob,
    base: &mut EntityBase,
    synced: MobSyncedRef<'_>,
    events: &mut Vec<MobEvent>,
) {
    if !scared(m) {
        super::creaking::stop_in_place(m, base);
        m.extra.in_love = 0;
        entity_action(base, events);
        if !synced.silent() {
            m.voice(base, synced, "entity.armadillo.roll", events);
        }
        set_state(m, ROLLING);
    }
}
/// `Armadillo.rollOut`.
pub(super) fn roll_out(
    m: &mut Mob,
    base: &EntityBase,
    synced: MobSyncedRef<'_>,
    events: &mut Vec<MobEvent>,
) {
    if scared(m) {
        entity_action(base, events);
        if !synced.silent() {
            m.voice(base, synced, "entity.armadillo.unroll_finish", events);
        }
        set_state(m, IDLE);
    }
}

/// `Armadillo.hurtServer`: a ball takes half of the damage past the first
/// point (below it a negative amount, which `LivingEntity.hurtServer` makes 0).
pub fn reduce_damage(m: &Mob, amount: f32) -> f32 {
    if scared(m) {
        (amount - 1.0) / 2.0
    } else {
        amount
    }
}
/// `Armadillo.actuallyHurt`: a hit by a living thing curls it up (and keeps
/// the danger in mind for 80 ticks), a hit by fire and the like unrolls it.
pub fn after_hurt(
    m: &mut Mob,
    base: &mut EntityBase,
    synced: MobSyncedRef<'_>,
    rides: &dyn MobRides,
    source: &Damage,
    tags: &TagGeneration,
) {
    if synced.no_ai() || synced.health() <= 0.0 {
        return;
    }
    let mut events = Vec::new();
    if source.attacker.is_some() {
        super::animal_brain::mem(m)
            .danger_detected_recently
            .set_ttl(true, 80);
        if can_stay_rolled_up(m, base, rides) {
            roll_up(m, base, synced, &mut events);
        }
    } else if environmental(source, tags) {
        roll_out(m, base, synced, &mut events);
    }
    m.outbox.append(&mut events);
}
/// `DamageTypeTags.PANIC_ENVIRONMENTAL_CAUSES`.
pub fn environmental(source: &Damage, tags: &TagGeneration) -> bool {
    source.has(DamageTypeTag::PanicEnvironmentalCauses, tags)
}
/// The hurt sound: a ball's is muffled, and it has no ambient sound
/// (`getAmbientSound`, `getHurtSound`); empty is none.
pub fn sounds(m: &Mob) -> [&'static str; 3] {
    let [ambient, hurt, death] = m.kind.sounds;
    if scared(m) {
        ["", "entity.armadillo.hurt_reduced", death]
    } else {
        [ambient, hurt, death]
    }
}

/// `Armadillo.isScaredBy` for the nearby living entities: within 7 blocks
/// sideways and 2 up and down, an undead mob, the last attacker, or a
/// player who sprints or rides.
fn scared_by_someone(m: &Mob, base: &EntityBase, w: &MobWorld) -> bool {
    let Some(nearby) = super::animal_brain::mem_ref(m).and_then(|mm| mm.mobs.get()) else {
        return false;
    };
    let area = m.bounds(base).inflate(Vec3::new(7.0, 2.0, 7.0));
    let attacker =
        m.ai.last_hurt_by
            .filter(|_| base.tick_count as i32 - m.ai.last_hurt_by_time <= 100);
    if nearby.contains(&Who::Player)
        && let Some(p) = w.selected_player()
        && p.alive
        && !p.spectator
        && p.bounds.intersects(area)
        && (attacker == Some(Who::Player) || p.sprinting || p.riding)
    {
        return true;
    }
    nearby.iter().any(|&who| {
        let Who::Mob(id) = who else { return false };
        w.seen(id).is_some_and(|s| {
            s.bounds.intersects(area)
                && (w.entity_type_has(EntityTypeTag::Undead, s.kind.type_key)
                    || attacker == Some(who))
        })
    })
}

/// Tick the expiring danger memory and the last sensor in `Armadillo.BRAIN_PROVIDER`.
pub(super) fn sense_danger(m: &mut Mob, base: &EntityBase, w: &MobWorld) {
    let state = &mut m.extra.armadillo;
    state.sensor -= 1;
    if state.sensor <= 0 {
        state.sensor = 5;
        if !can_stay_rolled_up(m, base, w.rides) {
            super::animal_brain::mem(m).danger_detected_recently.clear();
        } else if scared_by_someone(m, base, w) {
            super::animal_brain::mem(m)
                .danger_detected_recently
                .set_ttl(true, 80);
        }
    }
}

pub(super) fn remembers_danger(m: &Mob) -> bool {
    super::animal_brain::mem_ref(m).is_some_and(|mm| mm.danger_detected_recently.present())
}

pub(super) fn danger_ttl(m: &Mob) -> i64 {
    super::animal_brain::mem_ref(m)
        .filter(|mm| mm.danger_detected_recently.present())
        .map_or(0, |mm| mm.danger_detected_recently.ttl())
}

pub(super) fn can_start_ball_up(base: &EntityBase) -> bool {
    base.flags.contains(BaseFlags::ON_GROUND) && !liquid(base)
}

fn liquid(base: &EntityBase) -> bool {
    base.flags.contains(BaseFlags::IN_WATER) || base.flags.contains(BaseFlags::IN_LAVA)
}
/// `ArmadilloBallUp.tickOrStop`.
pub(super) fn ball_up_tick(
    m: &mut Mob,
    base: &EntityBase,
    synced: MobSyncedRef<'_>,
    events: &mut Vec<MobEvent>,
) {
    let a = &mut m.extra.armadillo;
    if a.next_peek > 0 {
        a.next_peek -= 1;
    }
    if a.state == ROLLING && a.in_state_ticks > animation_duration(ROLLING) {
        set_state(m, SCARED);
        if base.flags.contains(BaseFlags::ON_GROUND) {
            play(base, synced, events, "entity.armadillo.land");
        }
        return;
    }
    let danger = danger_ttl(m);
    let around = danger > 75;
    if around != m.extra.armadillo.danger_was_around {
        m.extra.armadillo.next_peek = next_peek_timer(m);
    }
    m.extra.armadillo.danger_was_around = around;
    let state = m.extra.armadillo.state;
    if state == SCARED {
        if m.extra.armadillo.next_peek == 0 && base.flags.contains(BaseFlags::ON_GROUND) && around {
            peek(m, base, events);
            m.extra.armadillo.next_peek = next_peek_timer(m);
        }
        if danger < i64::from(animation_duration(UNROLLING)) {
            play(base, synced, events, "entity.armadillo.unroll_start");
            set_state(m, UNROLLING);
        }
    } else if state == UNROLLING && danger > i64::from(animation_duration(UNROLLING)) {
        set_state(m, SCARED);
    }
}
/// `ArmadilloBallUp.pickNextPeekTimer`.
fn next_peek_timer(m: &mut Mob) -> i32 {
    animation_duration(SCARED) + m.random.next_int_between_inclusive(100, 400).unwrap_or(100)
}
/// `level.broadcastEntityEvent(body, 64)`; the sound is the client's
/// `playLocalSound`, which the server plays for everyone here.
fn peek(m: &mut Mob, base: &EntityBase, events: &mut Vec<MobEvent>) {
    entity_event(m, 64);
    let p = base.position();
    let at = [p.x, p.y, p.z];
    events.push(MobEvent::EntityEvent {
        mob: base.id.get(),
        event: 64,
        at,
    });
}
/// `Armadillo.handleEntityEvent`: 64 is a peek.
pub fn entity_event(m: &mut Mob, event: u8) {
    if event == 64 {
        m.extra.armadillo.peek_received = true;
    }
}

/// `Armadillo.tick`: the animation states on a client, the ball's head held
/// to its body, and `inStateTicks`. Server and client both run it.
pub fn tick(m: &mut Mob, base: &EntityBase) {
    animate(m, base);
    if scared(m) {
        m.clamp_head_to_body(0.0);
    }
    m.extra.armadillo.in_state_ticks += 1;
}
/// `Armadillo.setupAnimationStates`.
fn animate(m: &mut Mob, base: &EntityBase) {
    let age = base.tick_count as f32;
    let a = &mut m.extra.armadillo;
    let s = &mut m.anim.states;
    match a.state {
        ROLLING => {
            s[ROLL_OUT].stop();
            s[ROLL_UP].start_if_stopped(age);
            s[PEEK].stop();
        }
        SCARED => {
            s[ROLL_OUT].stop();
            s[ROLL_UP].stop();
            if a.peek_received {
                s[PEEK].stop();
                a.peek_received = false;
            }
            if a.in_state_ticks == 0 {
                s[PEEK].start(age);
                s[PEEK].fast_forward(animation_duration(SCARED));
            } else {
                s[PEEK].start_if_stopped(age);
            }
        }
        UNROLLING => {
            s[ROLL_OUT].start_if_stopped(age);
            s[ROLL_UP].stop();
            s[PEEK].stop();
        }
        _ => {
            s[ROLL_OUT].stop();
            s[ROLL_UP].stop();
            s[PEEK].stop();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mobs::TestMob;
    use crate::mobs::sensor_scan_tests::kind;
    use std::sync::Arc;

    /// An armadillo on the ground.
    fn armadillo() -> TestMob {
        let mut kind = kind();
        let k = Arc::make_mut(&mut kind);
        k.id = "minecraft:armadillo".into();
        k.species = Species::Armadillo;
        let mut m = TestMob::new(1, kind, Vec3::ZERO, 0.0);
        m.base.flags.insert(BaseFlags::ON_GROUND);
        m
    }

    /// Spider eyes are armadillo food. Rolled up, the click fails; a brush
    /// does not. Idle, food is left to `Animal.mobInteract`.
    #[test]
    fn a_rolled_up_armadillo_refuses_food() {
        let mut m = armadillo();
        set_state(&mut m, SCARED);
        assert!(client_rejects_food(&m, "minecraft:spider_eye"));
        assert!(!client_rejects_food(&m, "minecraft:brush"));
        set_state(&mut m, IDLE);
        assert!(!client_rejects_food(&m, "minecraft:spider_eye"));
    }

    #[test]
    fn a_hit_rolls_it_up_into_a_ball() {
        // Armadillo.actuallyHurt: a hit by a living thing curls it up and
        // keeps the danger in mind for 80 ticks, so the model shows the
        // shell instead of the armadillo (#2759).
        let mut m = armadillo();
        let tags = sunrise_entity_data::damage::test_generation(&[]);
        after_hurt(
            &mut m.mob,
            &mut m.base,
            m.synced.read(),
            &crate::mobs::EmptyRides,
            &Damage::player([0.0, 0.0, 0.0]),
            &tags,
        );
        assert_eq!(state(&m), ROLLING);
        // Armadillo.rollUp: the roll sound.
        assert!(
            m.outbox
                .iter()
                .any(|e| matches!(e, MobEvent::Sound(s, ..) if *s == "entity.armadillo.roll")),
            "the roll plays its sound"
        );
        // ArmadilloState.shouldHideInShell: the shell shows after five ticks.
        for _ in 0..6 {
            tick(&mut m.mob, &m.base);
        }
        assert!(hiding_in_shell(&m), "the model shows the shell");
    }

    /// Armadillo.rollUp and rollOut post `GameEvent.ENTITY_ACTION` (#8714),
    /// silent or not, for the sculk sensors and wardens nearby.
    #[test]
    fn rolling_up_and_out_posts_entity_action() {
        let action = |events: &[MobEvent]| {
            events.iter().any(|e| {
                matches!(e, MobEvent::GameEvent { event, source: 1, .. }
                    if *event == "minecraft:entity_action")
            })
        };
        let mut m = armadillo();
        m.synced.set_silent(true);
        let mut events = Vec::new();
        roll_up(&mut m.mob, &mut m.base, m.synced.read(), &mut events);
        assert_eq!(state(&m), ROLLING);
        assert!(action(&events), "rolling up posts entity_action");
        let mut events = Vec::new();
        roll_out(&mut m.mob, &m.base, m.synced.read(), &mut events);
        assert_eq!(state(&m), IDLE);
        assert!(action(&events), "rolling out posts entity_action");
        // Neither posts anything when it doesn't change state.
        let mut events = Vec::new();
        roll_out(&mut m.mob, &m.base, m.synced.read(), &mut events);
        assert!(!action(&events));
    }

    /// Runs these brain ticks against the same set of visible actors.
    fn run_brain(
        t: &mut TestMob,
        w: &MobWorld,
        ticks: u32,
        mut observe: impl FnMut(&TestMob),
    ) -> Vec<MobEvent> {
        let mut events = Vec::new();
        let mut test_level = crate::health::TestLevel::new(0);
        for _ in 0..ticks {
            t.base.tick_count += 1;
            let w = MobWorld {
                game_time: w.game_time + i64::from(t.base.tick_count),
                ..w.clone()
            };
            super::super::animal_brain::tick(
                &mut t.mob,
                &mut t.base,
                &mut t.synced,
                &w,
                &mut test_level.level(),
                &mut events,
            );
            observe(t);
        }
        events
    }

    fn follows_adult(t: &mut TestMob, w: &MobWorld, adult: u32) -> bool {
        use super::super::animal_brain::{Tracker, mem_ref};
        let mut followed = false;
        run_brain(t, w, 100, |mob| {
            followed |= mem_ref(mob)
                .and_then(|mm| mm.walk_target.value())
                .is_some_and(|walk| matches!(walk.target, Tracker::Entity { who: Who::Mob(id), .. } if id == adult));
        });
        followed
    }

    fn with_adult_in_sight(adult: &TestMob, f: impl FnOnce(&MobWorld<'_>)) {
        crate::mobs::world::with_prepared_built_test_world(
            &[adult.seen(
                &crate::mobs::EmptyRides,
                None,
                &crate::items::Items::empty(),
            )],
            |world, registry| {
                let stone = registry.default_state("minecraft:stone").unwrap();
                for cx in -1..=1 {
                    for cz in -1..=1 {
                        world
                            .chunks
                            .insert((cx, cz), Arc::new(crate::chunk::Chunk::empty(cx, cz)));
                    }
                }
                for x in -4..=21 {
                    for z in -4..=4 {
                        world.set(x, 63, z, stone).unwrap();
                    }
                }
            },
            |w, _| f(w),
        );
    }

    /// Real armadillos from the vanilla data, with their brains, at these
    /// spots; `None` without the data.
    fn real<const N: usize>(at: [[f64; 3]; N]) -> Option<[TestMob; N]> {
        let mut out = None;
        crate::mobs::world::with_prepared_test_world(&[], |_, types| {
            let kind = Arc::new(types.types["minecraft:armadillo"].clone());
            let mut id = 0;
            out = Some(at.map(|[x, y, z]| {
                id += 1;
                let mut m = TestMob::new(id, kind.clone(), Vec3::new(x, y, z), 0.0);
                m.base.flags.insert(BaseFlags::ON_GROUND);
                m
            }));
        });
        out
    }

    #[test]
    #[ignore = "daily"]
    fn two_armadillos_in_love_make_a_baby() {
        // ArmadilloAi.initIdleActivity: AnimalMakeLove(ARMADILLO, 1.0), so two
        // armadillos fed spider eyes breed (#3512).
        let Some([mut a, mut b, mut c]) =
            real([[0.5, 64.0, 0.5], [2.5, 64.0, 0.5], [0.5, 64.0, 1.5]])
        else {
            return;
        };
        for m in [&mut a, &mut b, &mut c] {
            m.extra.in_love = 600;
        }
        let partner = [b.seen(
            &crate::mobs::EmptyRides,
            None,
            &crate::items::Items::empty(),
        )];
        crate::mobs::world::with_prepared_test_world(&partner, |w, _| {
            let events = run_brain(&mut a, w, 140, |_| {});
            assert!(
                events.iter().any(|e| matches!(
                    e,
                    MobEvent::Breed {
                        parent: 1,
                        partner: 2,
                        ..
                    }
                )),
                "the pair breeds"
            );
            assert_eq!(a.extra.in_love, 0);
            assert_eq!(a.extra.age, 6000, "the parent rests");

            // ArmadilloAi.updateActivity: with danger in mind and no panic,
            // PANIC replaces IDLE and its behaviours do not run, nor do a
            // ball's.
            c.extra.in_love = 0;
            super::super::animal_brain::mem(&mut c)
                .danger_detected_recently
                .set_ttl(true, 300);
            run_brain(&mut c, w, 1, |_| {});
            c.extra.in_love = 600;
            let events = run_brain(&mut c, w, 140, |_| {});
            assert!(!events.iter().any(|e| matches!(e, MobEvent::Breed { .. })));
        });
    }

    #[test]
    #[ignore = "daily"]
    fn an_armadillo_refuses_a_panicking_partner() {
        use super::super::animal_brain::{init, mem, mem_ref};
        let Some([mut a, mut b]) = real([[0.5, 64.0, 0.5], [2.5, 64.0, 0.5]]) else {
            return;
        };
        a.extra.in_love = 600;
        b.extra.in_love = 600;
        a.random.set_seed(235);
        init(&mut a, 235);
        let partner = Some(Who::Mob(b.base.id.get()));
        b.ai.panicking = true;
        with_adult_in_sight(&b, |w| {
            run_brain(&mut a, w, 2, |mob| {
                assert_eq!(mem_ref(mob).unwrap().breed_target.value(), None);
            });
        });
        b.ai.panicking = false;
        with_adult_in_sight(&b, |w| {
            run_brain(&mut a, w, 1, |_| {});
            assert_eq!(mem(&mut a).breed_target.value(), partner);
        });
        b.ai.panicking = true;
        with_adult_in_sight(&b, |w| {
            run_brain(&mut a, w, 1, |_| {});
            assert_eq!(mem(&mut a).breed_target.value(), None);
        });
    }

    #[test]
    #[ignore = "daily"]
    fn a_burning_armadillo_panics_towards_water() {
        use super::super::animal_brain::{Tracker, mem};
        let Some([mut a]) = real([[0.5, 64.0, 0.5]]) else {
            return;
        };
        a.base.fire_ticks = 80;
        mem(&mut a).is_panicking.set(true);
        crate::mobs::world::with_prepared_built_test_world(
            &[],
            |world, registry| {
                world
                    .chunks
                    .insert((0, 0), Arc::new(crate::chunk::Chunk::empty(0, 0)));
                let water = registry.default_state("minecraft:water").unwrap();
                world.set(3, 64, 0, water).unwrap();
            },
            |w, _| {
                run_brain(&mut a, w, 1, |_| {});
                assert_eq!(
                    mem(&mut a).walk_target.value().map(|walk| walk.target),
                    Some(Tracker::Block([3, 64, 0])),
                );
            },
        );
    }

    #[test]
    #[ignore = "daily"]
    fn a_baby_armadillo_follows_an_adult() {
        // BabyFollowAdult(5..16, 1.25) in the idle activity.
        let Some([mut baby, adult]) = real([[0.5, 64.0, 0.5], [8.5, 64.0, 0.5]]) else {
            return;
        };
        baby.extra.age = -24000;
        // This seed schedules the living and adult sensors on the first tick,
        // before the idle gate can choose a stroll.
        baby.random.set_seed(235);
        super::super::animal_brain::init(&mut baby, 235);
        with_adult_in_sight(&adult, |w| {
            assert!(follows_adult(&mut baby, w, adult.base.id.get()));
            super::super::animal_brain::mem(&mut baby)
                .danger_detected_recently
                .set_ttl(true, 300);
            roll_up(
                &mut baby.mob,
                &mut baby.base,
                baby.synced.read(),
                &mut Vec::new(),
            );
            // Switch activities, then discard any target chosen on the final idle tick.
            run_brain(&mut baby, w, 1, |_| {});
            super::super::animal_brain::mem(&mut baby)
                .walk_target
                .clear();
            assert!(
                !follows_adult(&mut baby, w, adult.base.id.get()),
                "not as a ball"
            );
        });
    }

    #[test]
    #[ignore = "daily"]
    fn a_baby_follows_only_adults_its_sensor_box_meets() {
        // NearestLivingEntitySensor.doTick: the entities whose boxes meet the baby's box inflated
        // by FOLLOW_RANGE (16). Both adults are within BabyFollowAdult's 17 blocks. The baby's box
        // (0.35 to 0.7 wide, by its age scale) inflated reaches x = 16.675 to 16.85: the adult at
        // x = 17.0 (0.7 wide, its box from 16.65) is found, the one at x = 17.2 (from 16.85) is
        // not, though a scan of every mob returns it.
        for (x, follows) in [(17.0, true), (17.2, false)] {
            let Some([mut baby, adult]) = real([[0.5, 64.0, 0.5], [x, 64.0, 0.5]]) else {
                return;
            };
            baby.extra.age = -24000;
            with_adult_in_sight(&adult, |w| {
                run_brain(&mut baby, w, 40, |_| {});
                assert_eq!(
                    super::super::animal_brain::mem_ref(&baby)
                        .and_then(|mm| mm.mobs.get())
                        .is_some_and(|nearby| nearby.contains(&Who::Mob(adult.base.id.get()))),
                    follows,
                    "x = {x}"
                );
            });
        }
    }

    #[test]
    #[ignore = "daily"]
    fn a_baby_stays_when_the_adult_is_within_five_blocks() {
        // BabyFollowAdult: `!closerThan(adult, 5)`.
        let Some([mut baby, adult]) = real([[0.5, 64.0, 0.5], [4.5, 64.0, 0.5]]) else {
            return;
        };
        baby.extra.age = -24000;
        with_adult_in_sight(&adult, |w| {
            assert!(!follows_adult(&mut baby, w, adult.base.id.get()));
        });
    }

    #[test]
    #[ignore = "daily"]
    fn a_tempted_baby_comes_closer_than_an_adult() {
        // ArmadilloAi.initIdleActivity: FollowTemptation is close enough at
        // 1 block for a baby and 2 for an adult.
        let Some([mut baby, mut adult]) = real([[0.5, 64.0, 0.5], [4.5, 64.0, 0.5]]) else {
            return;
        };
        baby.extra.age = -24000;
        assert_eq!(
            super::super::animal_brain::follow_temptation_close(&mut baby),
            1.0
        );
        assert_eq!(
            super::super::animal_brain::follow_temptation_close(&mut adult),
            2.0
        );
    }

    #[test]
    fn campfire_damage_is_fire_and_has_no_knockback_but_does_not_cause_panic() {
        // `campfire` is in #is_fire and #no_knockback, but in neither
        // #panic_causes nor #panic_environmental_causes (#4037).
        let source = Damage::of(DamageKind::Campfire);
        let tags = sunrise_entity_data::damage::test_generation(&[]);
        assert!(source.has(DamageTypeTag::IsFire, &tags));
        assert!(source.has(DamageTypeTag::NoKnockback, &tags));
        assert!(!source.has(DamageTypeTag::PanicCauses, &tags));
        assert!(!environmental(&source, &tags));
    }
    /// `Armadillo.addAdditionalSaveData` writes `state` (the `ArmadilloState`
    /// name, always) and `readAdditionalSaveData` switches to it, `idle` when
    /// the save names none. Sunrise models the state and wrote only
    /// `scute_time`, so a rolled-up armadillo unloaded with its chunk came back
    /// idle: hits it took for half the damage past the first point cost it the
    /// whole amount, and its shell went away.
    #[test]
    fn a_rolled_up_armadillo_keeps_its_state_through_the_chunk_save() {
        use crate::entity_nbt::{mob_from_nbt, mob_to_nbt};
        use sunrise_core::nbt::Tag;
        fn armadillo_tag(state: Option<&str>) -> Tag {
            let mut fields = vec![
                ("id", Tag::String("minecraft:armadillo".into())),
                (
                    "Pos",
                    Tag::List(vec![
                        Tag::Double(0.5_f64.to_bits()),
                        Tag::Double(64.0_f64.to_bits()),
                        Tag::Double(0.5_f64.to_bits()),
                    ]),
                ),
            ];
            if let Some(state) = state {
                fields.push(("state", Tag::String(state.into())));
            }
            Tag::compound(fields)
        }
        let types = [("minecraft:armadillo".into(), armadillo().kind.clone())].into();
        // A ball takes half of the damage past the first point, and hides in
        // its shell once the roll is five ticks in.
        let (ball_base, mut ball, ball_synced) =
            mob_from_nbt(&armadillo_tag(Some("rolling")), &types, 1, None).unwrap();
        assert_eq!(state(&ball), ROLLING, "the loaded state");
        assert_eq!(reduce_damage(&ball, 10.0), 4.5, "a rolling armadillo");
        ball.extra.armadillo.in_state_ticks = 6;
        assert!(hiding_in_shell(&ball), "six ticks into the roll");
        // The save names the state the armadillo is in now, not the one its
        // compound came in with (`store`, not `storeNullable`).
        let saved = mob_to_nbt(
            &ball,
            &ball_base,
            ball_synced.read(),
            Some(&armadillo_tag(Some("idle"))),
            None,
            |_| None,
            &Default::default(),
        );
        assert_eq!(saved.get("state"), Some(&Tag::String("rolling".into())));
        let (_, back, _) = mob_from_nbt(&saved, &types, 2, None).unwrap();
        assert_eq!(state(&back), ROLLING, "the reloaded state");
        assert_eq!(reduce_damage(&back, 10.0), 4.5);
        // `switchToState` restarts the time in the state
        // (`onSyncedDataUpdated`), so the shell goes in again six ticks later.
        assert_eq!(back.extra.armadillo.in_state_ticks, 0);
        assert!(!hiding_in_shell(&back), "a reload restarts the roll");
        super::super::animal_brain::mem(&mut ball)
            .danger_detected_recently
            .set_ttl(true, 52);
        super::super::animal_brain::mem(&mut ball)
            .gaze_cooldown_ticks
            .set(203);
        let saved = mob_to_nbt(
            &ball,
            &ball_base,
            ball_synced.read(),
            Some(&saved),
            None,
            |_| None,
            &Default::default(),
        );
        let (_, mut reloaded, _) = mob_from_nbt(&saved, &types, 2, None).unwrap();
        let memories = super::super::animal_brain::mem(&mut reloaded);
        let danger = &memories.danger_detected_recently;
        assert_eq!(danger.value(), Some(true));
        assert_eq!(danger.ttl(), 52);
        assert_eq!(memories.gaze_cooldown_ticks.value(), Some(203));
        // No state, or a name that is no state: `orElse(IDLE)`, full damage.
        for absent in [None, Some("sneaking")] {
            let (_, idle, _) = mob_from_nbt(&armadillo_tag(absent), &types, 3, None).unwrap();
            assert_eq!(state(&idle), IDLE, "{absent:?}");
            assert_eq!(reduce_damage(&idle, 10.0), 10.0, "{absent:?}");
        }
    }
}

#[cfg(test)]
mod panic_environmental_tests {
    use super::*;

    /// `#panic_environmental_causes` from the vanilla data: every type in it
    /// panics the armadillo (`Armadillo.actuallyHurt` rolls out).
    #[test]
    fn the_environmental_causes_are_vanillas_tag() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../.local/sunrise-client")
            .join(sunrise_core::VANILLA_VERSION)
            .join("data/minecraft/tags/damage_type/panic_environmental_causes.json");
        let Ok(text) = std::fs::read_to_string(path) else {
            return;
        };
        let json: serde_json::Value = serde_json::from_str(&text).unwrap();
        let mut ids: Vec<&str> = json["values"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap())
            .collect();
        ids.sort_unstable();
        let kinds = [
            ("minecraft:cactus", DamageKind::Cactus),
            ("minecraft:freeze", DamageKind::Freeze),
            ("minecraft:hot_floor", DamageKind::HotFloor),
            ("minecraft:in_fire", DamageKind::InFire),
            ("minecraft:lava", DamageKind::Lava),
            ("minecraft:lightning_bolt", DamageKind::LightningBolt),
            ("minecraft:on_fire", DamageKind::OnFire),
            ("minecraft:sulfur_cube_hot", DamageKind::SulfurCubeHot),
        ];
        assert_eq!(ids, kinds.map(|(id, _)| id).to_vec());
        let tags = sunrise_entity_data::damage::test_generation(&[]);
        for (id, kind) in kinds {
            assert!(environmental(&Damage::of(kind), &tags), "{id}");
        }
        assert!(!environmental(&Damage::of(DamageKind::Drown), &tags));
    }
}

#[cfg(test)]
mod armadillo_scute_time_tests {
    use crate::entity_nbt::mob_from_nbt_with_random;
    use crate::mobs::{Mob, MobType};
    use std::{collections::HashMap, sync::Arc};
    use sunrise_core::nbt::Tag;
    use sunrise_core::random::{LegacyRandom, RandomSource};

    /// #15784: `Armadillo`'s constructor draws `scuteTime` from its own random, and
    /// `readAdditionalSaveData` replaces it only with a saved `scute_time`. A load without the
    /// key keeps the constructor's draw (never 0, #12559) and draws nothing more.
    #[test]
    #[ignore = "daily"]
    fn an_armadillo_loaded_without_scute_time_keeps_the_constructors_draw() {
        let ran = crate::mobs::world::with_test_world(&[], |_, all| {
            check(Arc::new(all.types["minecraft:armadillo"].clone()));
        });
        if !ran {
            eprintln!("Prepared mob data unavailable; the armadillo load did not run");
        }
    }

    fn check(armadillo: Arc<MobType>) {
        let types: HashMap<String, Arc<MobType>> =
            [("minecraft:armadillo".to_string(), armadillo.clone())].into();
        let random = || LegacyRandom::new(15_784);
        let built = Mob::with_random(armadillo, 0.0, random());
        assert!(
            (6000..12000).contains(&built.extra.egg_time),
            "the constructor's pickNextScuteDropTime: {}",
            built.extra.egg_time
        );
        for (saved, expected) in [(None, built.extra.egg_time), (Some(4321), 4321)] {
            let mut tag = Tag::compound([
                ("id", Tag::String("minecraft:armadillo".into())),
                (
                    "Pos",
                    Tag::List([0.5f64, 64.0, 0.5].map(|v| Tag::Double(v.to_bits())).into()),
                ),
            ]);
            if let (Some(t), Tag::Compound(map)) = (saved, &mut tag) {
                map.insert("scute_time".into(), Tag::Int(t));
            }
            let (_, mut loaded, _) =
                mob_from_nbt_with_random(&tag, &types, 1, None, &Default::default(), random())
                    .unwrap();
            assert_eq!(loaded.extra.egg_time, expected, "saved {saved:?}");
            // The random is where the constructor left it: the load drew nothing more.
            let mut after = built.random.clone();
            assert_eq!(
                loaded.random.next_int(),
                after.next_int(),
                "saved {saved:?}"
            );
        }
    }
}
