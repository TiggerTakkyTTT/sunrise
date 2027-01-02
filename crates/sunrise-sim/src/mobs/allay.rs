//! Allays (`Allay`): given an item, they fetch matching drops within 32
//! blocks and bring them to their player (or a liked note block), dance to
//! jukeboxes and duplicate when given an amethyst shard mid-dance.
use super::{
    Mob, MobEvent, MobSyncedRef, MobSyncedWork, MobWorld,
    anim::{Poses, State as AnimState},
    control::MoveKind,
    nav::NavKind,
};
use crate::health::DamageLevel;
use crate::items::ItemStack;
use crate::sculk::{self, Context, Info};
use crate::store::base::EntityBase;
use std::ops::ControlFlow;
use sunrise_core::geometry::trig::{DEG_TO_RAD, Mth};
use sunrise_core::geometry::{Aabb, Vec3};
use sunrise_core::random::RandomSource;
use sunrise_game_data::tags::TagGeneration;
use sunrise_protocol::entity_data::PositionSource;

#[cfg(test)]
#[path = "allay_liked_player_tests.rs"]
mod allay_liked_player_tests;
pub mod interaction;

// Allay state: `main_hand` the held filter; `State::inventory` the fetched stack,
// `tame` a liked player, the brain holds the wanted item entity,
// `State::noteblock` the liked note block with `noteblock_cooldown` its cooldown,
// `pickup_cooldown` the pickup cooldown, `flag` dancing with `ints[4]` the dance clock,
// `egg_time` the duplication cooldown. AnimState slots: holding (0),
// spinning (1).
/// `ITEM_PICKUP_COOLDOWN_TICKS`. `CountDownCooldownTicks` counts it down while it is above 0 and
/// erases it the tick after it reached 0 (`stop`), so a memory at 0 is still
/// there for a tick, and `Allay.isOnPickupCooldown` is the memory's presence.
pub fn pickup_cooldown(m: &Mob) -> Option<i32> {
    m.extra.allay.as_ref()?.pickup_cooldown
}
/// `Allay.canPickUpLoot`: a held item and no pickup-cooldown memory.
pub fn can_pick_up_loot(m: &Mob) -> bool {
    m.extra.main_hand_stack().is_some() && pickup_cooldown(m).is_none()
}
/// Set or erase `ITEM_PICKUP_COOLDOWN_TICKS` (see [`pickup_cooldown`]).
pub fn set_pickup_cooldown(m: &mut Mob, ticks: Option<i32>) {
    if let Some(state) = m.extra.allay.as_mut() {
        state.pickup_cooldown = ticks;
    }
}
pub const HOLD: usize = 0;
pub const SPIN: usize = 1;
/// `Allay.isLikedPlayer`: compare the supplied verified player UUID with
/// the live liked-player memory; identity is supplied by the Game context.
pub fn is_liked_player(m: &Mob, attacker: Option<super::Who>, uuid: [i32; 4]) -> bool {
    attacker == Some(super::Who::Player) && m.extra.tame && m.extra.owner == Some(uuid)
}
/// `Allay.VibrationUser.VIBRATION_EVENT_LISTENER_RANGE`.
const LISTENER_RADIUS: i64 = 16;

/// `AllayAi.TIME_TO_FORGET_NOTEBLOCK`.
const TIME_TO_FORGET_NOTEBLOCK: i32 = 600;
/// `Allay.MAX_NOTEBLOCK_DISTANCE`.
const MAX_NOTEBLOCK_DISTANCE: i32 = 1024;

/// `GlobalPos`: a block position in a dimension.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GlobalPos {
    pub dimension: &'static str,
    pub pos: [i32; 3],
}
impl GlobalPos {
    /// `GlobalPos.isCloseEnough`: the same dimension and at most
    /// `max_distance` blocks away on every axis (`Vec3i.distChessboard`).
    pub fn is_close_enough(&self, dimension: &str, pos: [i32; 3], max_distance: i32) -> bool {
        let chessboard = (0..3)
            .map(|i| self.pos[i].wrapping_sub(pos[i]).wrapping_abs())
            .max()
            .unwrap_or(0);
        self.dimension == dimension && chessboard <= max_distance
    }
}
/// The identifier of a dimension as a `'static` string, for loading saves.
pub fn dimension_id(id: &str) -> &'static str {
    sunrise_core::LevelKey::builtin_or_overworld(id).id()
}
/// `Level.dimension` of the level the mob ticks in.
pub fn dimension(w: &MobWorld) -> &'static str {
    w.level.id()
}

/// `AllayAi.allayConsidersItemEqual`: the same item (`ItemStack.isSameItem`)
/// and the same potion contents (`!hasNonMatchingPotion`); no
/// `potion_contents` on a stack is the empty contents, and two empty ones match.
// shortcut: only the potion id is compared, not custom effects or colour, which
// `StackData` does not keep; upgrade when it does.
pub fn considers_item_equal(held: &ItemStack, candidate: &ItemStack) -> bool {
    held.item == candidate.item && held.potion() == candidate.potion()
}

/// `GameEvent.JUKEBOX_PLAY.notificationRadius()`: the `JukeboxListener`'s radius.
const JUKEBOX_LISTENER_RADIUS: i64 = 10;

/// `EuclideanGameEventListenerRegistry.getPostableListenerPosition` for the
/// `JukeboxListener`: its source is the allay's eye (`EntityPositionSource`
/// with `getEyeHeight`), and the event is heard when the blocks of the eye and
/// of the event are at most 10 apart (`BlockPos.distSqr`).
pub fn hears_jukebox(m: &Mob, base: &EntityBase, pos: [f64; 3]) -> bool {
    let block = |p: [f64; 3]| p.map(|v| i64::from(v.floor() as i32));
    let (source, listener) = (
        block(pos),
        block([base.position().x, m.eye_y(base), base.position().z]),
    );
    let d = [0, 1, 2].map(|i| source[i] - listener[i]);
    d[0] * d[0] + d[1] * d[1] + d[2] * d[2] <= JUKEBOX_LISTENER_RADIUS * JUKEBOX_LISTENER_RADIUS
}

/// `Allay.setDancing`: only under `isEffectiveAi()` (so `NoAI` never changes
/// it), and a panicking allay does not start.
fn set_dancing(
    m: &mut Mob,
    base: &EntityBase,
    synced: MobSyncedRef<'_>,
    dancing: bool,
    tags: &TagGeneration,
) {
    if synced.no_ai() || dancing && super::goals::should_panic(m, base, tags) {
        return;
    }
    m.extra.flag = dancing;
}

/// `Allay.setJukeboxPlaying`, from the `JukeboxListener` (`jukebox_play` and
/// `jukebox_stop_play` at `jukebox`): a play starts a dance and keeps that
/// jukebox while the allay is not dancing yet; a stop ends it only from the
/// kept jukebox, or with none kept.
pub fn set_jukebox_playing(
    m: &mut Mob,
    base: &EntityBase,
    synced: MobSyncedRef<'_>,
    jukebox: [i32; 3],
    playing: bool,
    tags: &TagGeneration,
) {
    let Some(kept) = m.extra.allay.as_ref().map(|st| st.jukebox) else {
        return;
    };
    if playing {
        if !m.extra.flag {
            set_jukebox(m, Some(jukebox));
            set_dancing(m, base, synced, true, tags);
        }
    } else if kept.is_none() || kept == Some(jukebox) {
        set_jukebox(m, None);
        set_dancing(m, base, synced, false, tags);
    }
}

fn set_jukebox(m: &mut Mob, jukebox: Option<[i32; 3]>) {
    if let Some(st) = m.extra.allay.as_mut() {
        st.jukebox = jukebox;
    }
}

/// `Allay.aiStep`'s `isDancing() && shouldStopDancing() && tickCount % 20 == 0`:
/// the dance ends when no jukebox is kept, it is not within 10 blocks of the
/// allay (`closerToCenterThan` its centre) or is no jukebox any more.
fn stop_dancing_away(
    m: &mut Mob,
    base: &EntityBase,
    synced: MobSyncedRef<'_>,
    w: &MobWorld,
    tags: &TagGeneration,
) {
    if !m.extra.flag || !base.tick_count.is_multiple_of(20) {
        return;
    }
    let kept = m.extra.allay.as_ref().and_then(|st| st.jukebox);
    let stays = kept.is_some_and(|[x, y, z]| {
        let centre = Vec3::new(f64::from(x) + 0.5, f64::from(y) + 0.5, f64::from(z) + 0.5);
        centre.distance_squared(base.position()) < f64::from(JUKEBOX_LISTENER_RADIUS as i32).powi(2)
            && &*w.facts.get(w.world.block(x, y, z)).name == "minecraft:jukebox"
    });
    if !stays {
        set_dancing(m, base, synced, false, tags);
        set_jukebox(m, None);
    }
}

/// `Mob.getPickupReach` (1, 1, 1) around the box: `Mob.aiStep`'s looting loop
/// takes an equal drop from here with or without AI, so it is the only pickup a
/// `NoAI` allay has (`canPickUpLoot` and `wantsToPickUp` never ask for AI;
/// walking to a drop is the sensor's and throwing it is the brain's).
pub fn pickup_reach(bounds: Aabb) -> Aabb {
    bounds.inflate(Vec3::new(1.0, 1.0, 1.0))
}

/// An allay's vibration listener (`Allay.vibrationData`) and the brain
/// memories for liked note blocks, item pickup and the liked player.
#[derive(Clone, Debug, Default)]
pub struct State {
    /// Allay's separate one-slot SimpleContainer.
    pub inventory: Option<ItemStack>,
    /// The full Codec.INT value, including zero while the memory is present.
    pub pickup_cooldown: Option<i32>,
    pub vibration: sculk::Data,
    pub noteblock: Option<GlobalPos>,
    /// `LIKED_NOTEBLOCK_COOLDOWN_TICKS`, present through the tick that reaches zero.
    pub noteblock_cooldown: Option<i32>,
    /// The `LIKED_PLAYER` memory's time to live (`MemorySlot.timeToLive`);
    /// None for a memory that never expires. The memory itself is
    /// `Extra::tame` and `Extra::owner`.
    pub liked_player_ttl: Option<i64>,
    /// `Allay.jukeboxPos`: the jukebox the dance started from. Not saved.
    pub jukebox: Option<[i32; 3]>,
}

/// The pocket is independent of the main-hand filter.
pub fn inventory(m: &Mob) -> Option<&ItemStack> {
    m.extra.allay.as_ref()?.inventory.as_ref()
}

impl State {
    /// SimpleContainer.canAddItem: merge only identical item components.
    pub fn room(&self, stack: &ItemStack, max: u32) -> u32 {
        let max = max.min(sunrise_world::item_defaults::stack_ceiling(&stack.item) as u32);
        match &self.inventory {
            None => max,
            Some(held) if held.same_item_same_components(stack) => max.saturating_sub(held.count),
            Some(_) => 0,
        }
    }

    /// SimpleContainer.addItem for the Allay's single slot; returns the count accepted.
    pub fn add(&mut self, mut stack: ItemStack, max: u32) -> u32 {
        let count = stack.count.min(self.room(&stack, max));
        if count > 0 {
            if let Some(held) = &mut self.inventory {
                held.count += count;
            } else {
                stack.count = count;
                self.inventory = Some(stack);
            }
        }
        count
    }

    pub fn take(&mut self, count: u32) -> Option<ItemStack> {
        let held = self.inventory.as_mut()?;
        let mut taken = held.clone();
        taken.count = count.min(held.count);
        held.count -= taken.count;
        if held.count == 0 {
            self.inventory = None;
        }
        Some(taken)
    }
}

pub fn register(m: &mut Mob) {
    m.extra.allay = Some(Box::default());
    super::animal_brain::make(m);
    m.ai.mov.kind = MoveKind::Flying {
        max_turn: 20.0,
        hovers: true,
    };
    m.ai.nav.kind = NavKind::Flying;
    // FlyingPathNavigation.setRequiredPathLength(48).
    m.set_required_path_length(48.0);
}
/// `Entity.blockPosition`.
fn block_pos(base: &EntityBase) -> [i32; 3] {
    let p = base.position();
    [p.x.floor() as i32, p.y.floor() as i32, p.z.floor() as i32]
}
/// `Allay.VibrationUser.canReceiveVibration`: not without AI; with no liked
/// note block any note will do, with one only that block's, while the allay
/// is within 1024 blocks of it in its dimension (`liked_noteblock_position`).
pub fn can_receive_vibration(
    m: &Mob,
    base: &EntityBase,
    synced: MobSyncedRef<'_>,
    dimension: &str,
    pos: [i32; 3],
) -> bool {
    if synced.no_ai() {
        return false;
    }
    let Some(liked_noteblock_position) = m.extra.allay.as_ref().and_then(|st| st.noteblock) else {
        return true;
    };
    liked_noteblock_position.is_close_enough(dimension, block_pos(base), MAX_NOTEBLOCK_DISTANCE)
        && liked_noteblock_position.pos == pos
}
/// `AllayAi.hearNoteblock`: an allay without a liked note block likes the
/// one it heard (`liked_noteblock_position`) and waits 600 ticks
/// (`liked_noteblock_cooldown_ticks`); one it already likes starts the wait over.
pub fn hear_noteblock(m: &mut Mob, dimension: &'static str, pos: [i32; 3]) {
    let heard = GlobalPos { dimension, pos };
    let Some(st) = m.extra.allay.as_mut() else {
        return;
    };
    let cooldown = Some(TIME_TO_FORGET_NOTEBLOCK);
    let liked_noteblock_position = st.noteblock;
    match liked_noteblock_position {
        None => {
            st.noteblock = Some(heard);
            st.noteblock_cooldown = cooldown;
        }
        Some(liked) if liked == heard => st.noteblock_cooldown = cooldown,
        Some(_) => {}
    }
}
/// `Allay.VibrationUser.onReceiveVibration`: a note block's note is heard.
fn receive_vibration(m: &mut Mob, dimension: &'static str, info: Info) {
    if info.event == "minecraft:note_block_play" {
        hear_noteblock(m, dimension, info.pos.map(|v| v.floor() as i32));
    }
}
/// `AllayAi.getItemDepositPosition` for the liked note block: the centre of
/// the block above it while the allay is within 1024 blocks of it, it is
/// still a note block and the cooldown runs (`shouldDepositItemsAtLikedNoteblock`),
/// else the memory (`liked_noteblock_position`) is erased and the liked player
/// is the target.
fn noteblock_deposit(
    m: &mut Mob,
    base: &EntityBase,
    dimension: &str,
    is_note_block: impl Fn([i32; 3]) -> bool,
) -> Option<[f64; 3]> {
    let state = m.extra.allay.as_ref()?;
    let liked = state.noteblock?;
    if liked.is_close_enough(dimension, block_pos(base), MAX_NOTEBLOCK_DISTANCE)
        && is_note_block(liked.pos)
        && state.noteblock_cooldown.is_some()
    {
        // `BlockPosTracker(pos.above())`: `Vec3.atCenterOf`.
        return Some([
            f64::from(liked.pos[0]) + 0.5,
            f64::from(liked.pos[1]) + 1.5,
            f64::from(liked.pos[2]) + 0.5,
        ]);
    }
    m.extra.allay.as_mut()?.noteblock = None;
    None
}
/// `AllayAi.getLikedPlayer`: a non-spectator in the same level within 64 blocks.
fn liked_player(m: &Mob, base: &EntityBase, w: &MobWorld<'_>) -> Option<super::PlayerLocation> {
    if !m.extra.tame {
        return None;
    }
    // An older save may use the selected player in place of a stored UUID.
    let uuid = match m.extra.owner {
        None | Some([0, 0, 0, 1]) => w.selected_player()?.uuid,
        Some(uuid) => uuid,
    };
    let player = w
        .player_location_by_uuid(uuid)
        .filter(|player| !player.spectator)?;
    (player.position.distance_squared(base.position()) < 64.0 * 64.0).then_some(player)
}

/// `AllayAi.throwItem` and the cooldown set by `GoAndGiveItemsToTarget.tick`.
pub(super) fn deliver(
    m: &mut Mob,
    base: &EntityBase,
    w: &MobWorld<'_>,
    level: &mut DamageLevel<'_>,
    events: &mut Vec<MobEvent>,
    target: Vec3,
) {
    if target.distance(m.eye_pos(base)) >= 3.0 {
        return;
    }
    let Some(stack) = m.extra.allay.as_mut().and_then(|state| state.take(1)) else {
        return;
    };
    let recipient = liked_player(m, base, w);
    let delivered = recipient.map(|player| MobEvent::AllayDropItemOnBlock {
        player: player.uuid,
        pos: [
            target.x.floor() as i32,
            (target.y - 1.0).floor() as i32,
            target.z.floor() as i32,
        ],
        stack: stack.clone(),
    });
    events.push(MobEvent::AllayThrowItem {
        mob: base.id.get(),
        stack,
        target: [target.x, target.y + 1.0, target.z],
    });
    events.extend(delivered);
    if w.game_time % 7 == 0
        && let Ok(random) = level.random()
        && random.next_double() < 0.9
    {
        const PITCHES: [f32; 16] = [
            0.5625, 0.625, 0.75, 0.9375, 1.0, 1.0, 1.125, 1.25, 1.5, 1.875, 2.0, 2.25, 2.5, 3.0,
            3.75, 4.0,
        ];
        let pitch = PITCHES[random.next_int_bound(16).unwrap_or(4) as usize];
        events.push(MobEvent::bound_sound(
            base,
            "minecraft:entity.allay.item_thrown",
            mod_api::SoundSource::Neutral,
            1.0,
            pitch,
        ));
    }
    set_pickup_cooldown(m, Some(60));
}

/// `AllayAi.getItemDepositPosition`: a block above the liked note block, or
/// a tracker for the liked player while that player is within range.
pub(super) fn deposit_target(
    m: &mut Mob,
    base: &EntityBase,
    w: &MobWorld<'_>,
) -> Option<super::animal_brain::Tracker> {
    use super::animal_brain::Tracker;
    if let Some(p) = noteblock_deposit(m, base, dimension(w), |p| {
        w.block_name(p[0], p[1], p[2]) == "minecraft:note_block"
    }) {
        return Some(Tracker::Block([
            p[0].floor() as i32,
            p[1].floor() as i32,
            p[2].floor() as i32,
        ]));
    }
    liked_player(m, base, w).map(|player| Tracker::PlayerByUuid(player.uuid))
}

/// `Allay.wantsToPickUp`: the held stack matches and the one-slot inventory
/// has room. The pickup cooldown and delay belong to the pickup itself.
pub fn wants_item(m: &Mob, stack: &ItemStack) -> bool {
    m.extra
        .main_hand_stack()
        .is_some_and(|held| considers_item_equal(held, stack))
        && m.extra
            .allay
            .as_ref()
            .is_some_and(|st| st.room(stack, m.kind.inventory_stack_limit(stack)) > 0)
}

/// The entity remembered by the last item scan.
pub fn wanted_item(m: &Mob) -> Option<mod_api::EntityId> {
    Some(
        super::animal_brain::mem_ref(m)?
            .nearest_wanted_item
            .get()?
            .id(),
    )
}

/// The wanted item's current or final position until the next item scan.
pub fn wanted_position(m: &Mob, w: &MobWorld<'_>) -> Option<[f64; 3]> {
    super::animal_brain::Tracker::Item {
        drop: super::animal_brain::mem_ref(m)?
            .nearest_wanted_item
            .value()?,
        eye: false,
    }
    .position(w)
}

/// `VibrationSystem.Listener.handleGameEvent` for an allay: a free listener
/// within 16 blocks of its eyes schedules the note block notes it can hear
/// (`GameEventTags.ALLAY_CAN_LISTEN`). `occluded` is
/// `VibrationSystem.Listener.isOccluded`.
pub fn listen(
    m: &mut Mob,
    base: &EntityBase,
    synced: MobSyncedRef<'_>,
    now: i64,
    event: &'static str,
    pos: [f64; 3],
    ctx: &Context,
    tags: &sculk::EventTags,
    dimension: &str,
    occluded: impl Fn([f64; 3], [f64; 3]) -> bool,
) {
    let eye = [base.position().x, m.eye_y(base), base.position().z];
    let Some(st) = m.extra.allay.as_ref() else {
        return;
    };
    if st.vibration.current.is_some() {
        return;
    }
    let block = |p: [f64; 3]| p.map(|v| i64::from(v.floor() as i32));
    let (source, listener) = (block(pos), block(eye));
    let d = [0, 1, 2].map(|i| source[i] - listener[i]);
    if d[0] * d[0] + d[1] * d[1] + d[2] * d[2] > LISTENER_RADIUS * LISTENER_RADIUS {
        return;
    }
    if !sculk::valid_vibration(tags, sculk::allay_can_listen(tags, event), event, ctx)
        || !can_receive_vibration(m, base, synced, dimension, block(pos).map(|v| v as i32))
        || occluded(pos, eye)
    {
        return;
    }
    let d = [pos[0] - eye[0], pos[1] - eye[1], pos[2] - eye[2]];
    let distance = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt() as f32;
    if let Some(st) = m.extra.allay.as_mut() {
        st.vibration.schedule(
            Info {
                event,
                distance,
                pos,
                source: ctx.source,
                owner: ctx.owner,
                source_uuid: ctx.source_uuid,
                owner_uuid: ctx.owner_uuid,
            },
            now,
        );
    }
}
/// `VibrationSystem.Ticker.tick` for an allay, run after the living tick as
/// the server branch of its `tick` override does: it chooses a vibration, lets
/// it travel to the eyes at a block a tick (the particle starts there) and
/// hands it over on arrival.
pub fn tick(
    m: &mut Mob,
    base: &EntityBase,
    synced: MobSyncedRef<'_>,
    w: &MobWorld,
    tags: &TagGeneration,
    events: &mut Vec<MobEvent>,
) {
    let tick = m
        .extra
        .allay
        .as_mut()
        .map(|st| {
            st.vibration
                .tick(w.game_time, true, false, |d| d.floor() as i32)
        })
        .unwrap_or_default();
    if let Some((info, travel)) = tick.started {
        events.push(MobEvent::Vibration {
            from: info.pos,
            to: [base.position().x, m.eye_y(base), base.position().z],
            ticks: travel,
            // `Allay.VibrationUser`: `new EntityPositionSource(allay,
            // allay.getEyeHeight())`.
            source: PositionSource::Entity {
                id: base.id.get() as i32,
                y_offset: (m.eye_y(base) - base.position().y) as f32,
            },
        });
    }
    if let Some(info) = tick.received {
        receive_vibration(m, dimension(w), info);
    }
    // Allay.tick, after the vibration ticker.
    if super::goals::should_panic(m, base, tags) {
        set_dancing(m, base, synced, false, tags);
    }
}
/// `Allay.travel`: `travelFlying(input, getSpeed())` — the airborne speed is
/// the one the move control set this tick, and no gravity applies, so an
/// allay never falls under its own travel.
pub(super) fn travel(
    m: &mut Mob,
    base: &mut EntityBase,
    synced: &mut MobSyncedWork,
    w: &MobWorld,
    level: &mut DamageLevel<'_>,
    input: Vec3,
    events: &mut Vec<MobEvent>,
    pause: bool,
) -> ControlFlow<super::living::TravelPause> {
    let speed = m.ai.speed;
    m.travel_flying_speeds(
        base, synced, w, level, input, events, 0.02, 0.02, speed, pause,
    )
}
/// Passive work continues during `Allay.aiStep` when the brain is paused.
pub fn ai_step(
    m: &mut Mob,
    base: &EntityBase,
    synced: &mut MobSyncedWork,
    w: &MobWorld,
    tags: &TagGeneration,
) {
    passive_heal(m, base, synced, w.loop_context, w.side);
    stop_dancing_away(m, base, synced.read(), w, tags);
    update_duplication_cooldown(m);
    animate(m);
}
pub(super) fn start_brain_tick(m: &mut Mob) {
    tick_liked_player(m);
}

/// `MemorySlot.tick` for `LIKED_PLAYER` in the Allay's brain tick
/// (`customServerAiStep`, which `NoAI` skips): a memory with a time to live
/// counts down, and is cleared on the tick after it reaches 0.
fn tick_liked_player(m: &mut Mob) {
    if !m.extra.tame {
        return;
    }
    let Some(st) = m.extra.allay.as_mut() else {
        return;
    };
    match st.liked_player_ttl {
        Some(ttl) if ttl <= 0 => {
            st.liked_player_ttl = None;
            m.extra.tame = false;
            m.extra.owner = None;
        }
        Some(ttl) => st.liked_player_ttl = Some(ttl - 1),
        None => {}
    }
}
/// `Brain.setMemory(LIKED_PLAYER, uuid)`: the memory never expires.
pub fn like_player(m: &mut Mob, uuid: [i32; 4]) {
    m.extra.tame = true;
    m.extra.owner = Some(uuid);
    if let Some(st) = m.extra.allay.as_mut() {
        st.liked_player_ttl = None;
    }
}
/// `Brain.eraseMemory(LIKED_PLAYER)`.
pub fn forget_liked_player(m: &mut Mob) {
    m.extra.tame = false;
    m.extra.owner = None;
    if let Some(st) = m.extra.allay.as_mut() {
        st.liked_player_ttl = None;
    }
}
/// `Allay.aiStep`: server-side healing runs independently of the AI gate.
pub fn passive_heal(
    m: &mut Mob,
    base: &EntityBase,
    synced: &mut MobSyncedWork,
    context: &sunrise_world::native_load_context::LoopContext,
    side: &dyn crate::motion::SideLevel,
) {
    if synced.alive() && base.tick_count.is_multiple_of(10) {
        m.heal(base, synced, context, &|| side.hit_reads(), 1.0);
    }
}
/// `Allay.updateDuplicationCooldown`: the server decrements positive counters,
/// independently of the AI goal gate.
pub fn update_duplication_cooldown(m: &mut Mob) {
    if m.extra.egg_time > 0 {
        m.extra.egg_time -= 1;
    }
}
/// `Allay.tick`'s client half: the hold and spin clocks (the server's and a
/// client's).
pub fn animate(m: &mut Mob) {
    let holding = m.extra.main_hand_id().is_some();
    let v = &mut m.anim.v;
    v[HOLD] = (v[HOLD] + if holding { 1.0 } else { -1.0 }).clamp(0.0, 5.0);
    if m.extra.flag {
        m.extra.ints[4] += 1;
        let spinning = (m.extra.ints[4] as f32 % 55.0) < 15.0;
        v[SPIN] = (v[SPIN] + if spinning { 1.0 } else { -1.0 }).clamp(0.0, 15.0);
    } else {
        m.extra.ints[4] = 0;
        v[SPIN] = 0.0;
        m.anim.vo[SPIN] = 0.0;
    }
}
/// `AllayModel.setupAnim`.
pub fn anim(m: &Mob, s: &AnimState, p: &mut Poses) {
    use std::f32::consts::PI;
    let (speed, pos) = (s.speed, s.pos);
    let flap_speed = s.age * 20.0 * DEG_TO_RAD + pos;
    let flap = flap_speed.mcos() * PI * 0.15 + speed;
    let idle_bob = s.age * 9.0 * DEG_TO_RAD;
    let flying = (speed / 0.3).min(1.0);
    let idle = 1.0 - flying;
    let hold = m.anim.lerp(HOLD, s.partial) / 5.0;
    if m.extra.flag {
        let dance = s.age * 8.0 * DEG_TO_RAD + speed;
        let freq = dance.mcos() * (16f32 * DEG_TO_RAD);
        let spin = m.anim.lerp(SPIN, s.partial) / 15.0;
        let spinning = (m.extra.ints[4] as f32 % 55.0) < 15.0;
        if spinning {
            p.yrot("root", PI * 4.0 * spin);
        }
        p.zrot("root", freq * (1.0 - spin));
        p.yrot("head", dance.mcos() * (30f32 * DEG_TO_RAD) * (1.0 - spin));
        p.zrot("head", dance.mcos() * (14f32 * DEG_TO_RAD) * (1.0 - spin));
    } else {
        p.xrot("head", s.x_rot * DEG_TO_RAD);
        p.yrot("head", s.y_rot * DEG_TO_RAD);
    }
    p.xrot("right_wing", 0.436_332_32 * (1.0 - flying));
    p.yrot("right_wing", -PI / 4.0 + flap);
    p.xrot("left_wing", 0.436_332_32 * (1.0 - flying));
    p.yrot("left_wing", PI / 4.0 - flap);
    p.xrot("body", flying * PI / 4.0);
    let arm_x = hold * (-PI / 3.0 + (-1.134_464 + PI / 3.0) * flying);
    // `(float) Math.cos`: the exact function, not `Mth.cos`.
    p.get("root")[1] += (sunrise_core::jmath::cos(f64::from(idle_bob)) as f32) * 0.25 * idle;
    p.xrot("right_arm", arm_x);
    p.xrot("left_arm", arm_x);
    let arm_bob = idle * (1.0 - hold);
    let amount = 0.436_332_32 - (idle_bob + PI * 1.5).mcos() * PI * 0.075 * arm_bob;
    p.zrot("left_arm", -amount);
    p.zrot("right_arm", amount);
    p.yrot("right_arm", 0.279_252_68 * hold);
    p.yrot("left_arm", -0.279_252_68 * hold);
}
#[cfg(test)]
mod allay_parity_tests {
    use super::*;

    fn potion(id: &str) -> ItemStack {
        ItemStack::new("minecraft:potion", 1).with_potion(id)
    }

    #[test]
    fn pocket_merges_and_splits_full_stacks_without_changing_the_filter() {
        let mut m = Mob::new(super::super::sensor_scan_tests::kind(), 0.0);
        register(&mut m);
        let filter = potion("minecraft:healing");
        m.extra.set_main_hand_stack(Some(filter.clone()));
        let pocket = potion("minecraft:swiftness");
        let st = m.extra.allay.as_mut().unwrap();
        assert_eq!(st.add(pocket.clone(), 16), 1);
        assert_eq!(st.add(filter.clone(), 16), 0);
        assert_eq!(
            st.add(
                ItemStack {
                    count: 20,
                    ..pocket.clone()
                },
                16
            ),
            15
        );
        let taken = st.take(1).unwrap();
        assert!(taken.same_item_same_components(&pocket));
        assert_eq!(taken.count, 1);
        assert_eq!(st.inventory.as_ref().unwrap().count, 15);
        assert_eq!(st.take(u32::MAX).unwrap().count, 15);
        assert!(st.inventory.is_none());
        assert!(
            m.extra
                .main_hand_stack()
                .unwrap()
                .same_item_same_components(&filter)
        );
        assert_eq!(m.extra.main_hand_stack().unwrap().count, 1);
    }

    #[test]
    fn a_held_potion_matches_only_its_own_contents() {
        assert!(!considers_item_equal(
            &potion("minecraft:swiftness"),
            &potion("minecraft:healing")
        ));
        assert!(considers_item_equal(
            &potion("minecraft:swiftness"),
            &potion("minecraft:swiftness")
        ));
    }

    #[test]
    fn stacks_without_potion_contents_match_by_item() {
        let stone = ItemStack::new("minecraft:stone", 1);
        assert!(considers_item_equal(&stone, &stone));
        assert!(!considers_item_equal(
            &stone,
            &ItemStack::new("minecraft:dirt", 1)
        ));
        // An empty potion component on both sides matches; one is not enough.
        assert!(considers_item_equal(
            &ItemStack::new("minecraft:potion", 1),
            &ItemStack::new("minecraft:potion", 1)
        ));
        assert!(!considers_item_equal(
            &ItemStack::new("minecraft:potion", 1),
            &potion("minecraft:swiftness")
        ));
    }

    #[test]
    fn a_no_ai_allay_does_not_dance_to_a_playing_jukebox() {
        let tags = sunrise_entity_data::damage::test_generation(&[]);
        let mut mob = test_allay();
        mob.synced.set_no_ai(true);
        set_jukebox_playing(
            &mut mob.mob,
            &mob.base,
            mob.synced.read(),
            [0, 64, 0],
            true,
            &tags,
        );
        assert!(!mob.extra.flag, "NoAI");
        mob.synced.set_no_ai(false);
        set_jukebox_playing(
            &mut mob.mob,
            &mob.base,
            mob.synced.read(),
            [0, 64, 0],
            true,
            &tags,
        );
        assert!(mob.extra.flag, "AI");
        // A burning allay panics: it does not start dancing.
        let mut burning = test_allay();
        burning.base.fire_ticks = 20;
        set_jukebox_playing(
            &mut burning.mob,
            &burning.base,
            burning.synced.read(),
            [0, 64, 0],
            true,
            &tags,
        );
        assert!(!burning.extra.flag);
    }

    fn test_allay() -> crate::mobs::TestMob {
        let mut kind = crate::mobs::sensor_scan_tests::kind();
        let kind_mut = std::sync::Arc::make_mut(&mut kind);
        kind_mut.species = crate::mobs::Species::Allay;
        kind_mut.id = "minecraft:allay".into();
        crate::mobs::TestMob::new(37, kind, Vec3::new(0.5, 64.0, 0.5), 0.0)
    }

    // Added after the baseline: the kept jukebox and the listener's reach.
    #[test]
    fn only_the_kept_jukebox_stops_the_dance() {
        let tags = sunrise_entity_data::damage::test_generation(&[]);
        let mut mob = test_allay();
        set_jukebox_playing(
            &mut mob.mob,
            &mob.base,
            mob.synced.read(),
            [3, 64, 0],
            true,
            &tags,
        );
        // Another jukebox plays: the first one stays the dance's.
        set_jukebox_playing(
            &mut mob.mob,
            &mob.base,
            mob.synced.read(),
            [-4, 64, 0],
            true,
            &tags,
        );
        assert_eq!(mob.extra.allay.as_ref().unwrap().jukebox, Some([3, 64, 0]));
        set_jukebox_playing(
            &mut mob.mob,
            &mob.base,
            mob.synced.read(),
            [-4, 64, 0],
            false,
            &tags,
        );
        assert!(mob.extra.flag, "a stop elsewhere does not end it");
        set_jukebox_playing(
            &mut mob.mob,
            &mob.base,
            mob.synced.read(),
            [3, 64, 0],
            false,
            &tags,
        );
        assert!(!mob.extra.flag);
        assert_eq!(mob.extra.allay.as_ref().unwrap().jukebox, None);
        // With none kept, any stop ends a dance.
        mob.extra.flag = true;
        set_jukebox_playing(
            &mut mob.mob,
            &mob.base,
            mob.synced.read(),
            [9, 64, 9],
            false,
            &tags,
        );
        assert!(!mob.extra.flag);
    }

    #[test]
    fn the_jukebox_listener_hears_ten_blocks_from_the_eye_block() {
        let mob = test_allay();
        let eye = mob.eye_y(&mob.base).floor();
        // Block distance squared from the eye's block: 100 is heard, 101 not.
        assert!(hears_jukebox(&mob, &mob.base, [10.5, eye, 0.5]));
        assert!(!hears_jukebox(&mob, &mob.base, [10.5, eye + 1.0, 0.5]));
        assert!(hears_jukebox(&mob, &mob.base, [6.5, eye + 8.0, 0.5]));
    }

    #[test]
    fn a_no_ai_allay_takes_only_a_drop_already_in_pickup_reach() {
        // An allay at 0.5, 64, 0.5: 0.6 wide and tall.
        let bounds = Aabb::new(Vec3::new(0.2, 64.0, 0.2), Vec3::new(0.8, 64.6, 0.8));
        let reach = pickup_reach(bounds);
        // `Mob.aiStep`'s looting loop takes a drop at its feet, and one just
        // past the box, with no AI.
        assert!(reach.contains(Vec3::new(0.5, 64.0, 0.5)));
        assert!(reach.contains(Vec3::new(0.5, 64.0, 1.7)));
        // Past the one-block grow it would have to walk (`GoToWantedItem` is
        // the brain's), and 32 blocks is the sensor's reach, not this one.
        assert!(!reach.contains(Vec3::new(0.5, 64.0, 1.9)));
        assert!(!reach.contains(Vec3::new(0.5, 64.0, 20.0)));
        assert!(!reach.contains(Vec3::new(0.5, 66.0, 0.5)));
    }
}
