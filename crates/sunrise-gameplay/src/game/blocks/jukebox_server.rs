//! Server-side jukebox simulation, record insertion/ejection, ticking, and tests.
use crate::game::ServerGame;
use sunrise_core::{position::BlockPos, random::RandomSource};
#[allow(unused_imports)]
use sunrise_gameplay_common::game::jukebox_common::{
    jukebox_playable, jukebox_signals, next_jukebox_playlist_slot, song_of_record,
};
use sunrise_world::level::flags as level_flags;
use {
    sunrise_items::items::ItemStack, sunrise_level::containers::BlockEntity,
    sunrise_level::containers::Jukebox, sunrise_level::particle_options::ParticleType,
    sunrise_sim::block_entity_item, sunrise_sim::mobs::Who,
};

impl ServerGame<'_> {
    /// The live tagged container directly above a jukebox, excluding joined chests.
    fn jukebox_playlist_container(
        &self,
        lp: &crate::game::server_side::ServerTurn,
        pos: [i32; 3],
    ) -> Option<(i32, i32, i32)> {
        let above = (pos[0], pos[1].checked_add(1)?, pos[2]);
        let state = lp.common.lv.world.block(above.0, above.1, above.2);
        let block = self.common.pack.assets.registry.state(state)?;
        let members = self
            .items()
            .block_tags
            .get("minecraft:jukebox_containers")?;
        if !members.contains(block.name.as_str())
            || block
                .properties
                .get("type")
                .is_some_and(|kind| kind == "left" || kind == "right")
        {
            return None;
        }
        lp.common
            .lv
            .world
            .block_entities
            .get(&above)
            .filter(|container| !container.slots().is_empty())
            .map(|_| above)
    }

    /// Keep the resident state and synced model in step with chest placement or joining.
    fn update_jukebox_playlist_mode(
        &mut self,
        lp: &mut crate::game::server_side::ServerTurn,
        pos: [i32; 3],
        playlist: bool,
    ) {
        let registry = self.common.pack.assets.registry;
        let state = lp.common.lv.world.block(pos[0], pos[1], pos[2]);
        let Some(block) = registry.state(state) else {
            return;
        };
        let Some(previous) = block.properties.get("playlist_mode") else {
            return;
        };
        let mode = if playlist { "true" } else { "false" };
        if previous == mode {
            return;
        }
        let mut updated = block.clone();
        updated
            .properties
            .insert("playlist_mode".into(), mode.into());
        let Some(next) = registry.id(&updated) else {
            return;
        };
        let at = BlockPos::new(pos[0], pos[1], pos[2]);
        self.with_level(lp, |b, level, ticks| {
            b.set_block(level, ticks, at, next, level_flags::UPDATE_CLIENTS)
        });
    }

    fn advance_jukebox_playlist(
        &mut self,
        lp: &mut crate::game::server_side::ServerTurn,
        pos: [i32; 3],
        above: (i32, i32, i32),
        replay: bool,
    ) {
        if self.block_loot_pending(lp, above) {
            // RandomizableContainerBlockEntity.getItem unpacks without a player.
            use sunrise_gameplay_common::game::container_loot_level::LootTarget;
            self.unpack_loot(lp, LootTarget::Block(above), None);
            if self.jukebox_playlist_container(lp, pos) != Some(above) {
                return;
            }
        }
        let key = (pos[0], pos[1], pos[2]);
        let Some(BlockEntity::Jukebox(jukebox)) = lp.common.lv.world.block_entities.get(&key)
        else {
            return;
        };
        let Some(container) = lp.common.lv.world.block_entities.get(&above) else {
            return;
        };
        let previous = jukebox.playlist_position;
        let next = next_jukebox_playlist_slot(container.slots(), previous, self.items());
        // Clone only the current record (if present). The next record moves
        // from the chest, and both storages change before their callbacks run.
        let old_record = jukebox.record().cloned();
        if previous != next.map(|slot| slot as i32)
            && let Some(BlockEntity::Jukebox(jukebox)) =
                lp.common.lv.world.block_entities.get_mut(&key)
        {
            jukebox.playlist_position = next.map(|slot| slot as i32);
        }
        if let Some(slot) = next {
            let Some(container) = lp.common.lv.world.block_entities.get_mut(&above) else {
                return;
            };
            let record = std::mem::replace(&mut container.slots_mut()[slot], old_record);
            self.jukebox_set_item(lp, pos, record);
            self.container_changed(lp, above);
        } else if replay {
            self.jukebox_set_item(lp, pos, old_record);
        } else if previous.is_some() {
            // An empty scan clears the saved cursor even if no record moved.
            lp.common
                .lv
                .world
                .modified
                .insert((pos[0] >> 4, pos[2] >> 4));
        }
    }

    #[inline(always)]
    pub(in crate::game) fn start_song_server(
        &mut self,
        lp: &mut crate::game::server_side::ServerTurn,
        pos: [i32; 3],
        song: &str,
    ) {
        self.common.notify_record_playing(&mut lp.common, pos, true);
        if self.server.audio_capture_active {
            self.server.lan_songs.push((pos, Some(song.to_owned())));
        }
    }

    /// Level event 1011: the song ends, here and for the guests.
    pub(in crate::game) fn stop_song(
        &mut self,
        lp: &mut crate::game::server_side::ServerTurn,
        pos: [i32; 3],
    ) {
        self.common
            .notify_record_playing(&mut lp.common, pos, false);
        if self.server.audio_capture_active {
            self.server.lan_songs.push((pos, None));
        }
    }

    pub fn set_has_record(
        &mut self,
        lp: &mut crate::game::server_side::ServerTurn,
        pos: [i32; 3],
        has: bool,
    ) -> bool {
        self.set_has_record_notify(lp, pos, has, true)
    }

    /// The state change alone (`level.setBlock` with flag 2); `notify` adds `block_change`.
    pub fn set_has_record_notify(
        &mut self,
        lp: &mut crate::game::server_side::ServerTurn,
        pos: [i32; 3],
        has: bool,
        notify: bool,
    ) -> bool {
        let state = lp.common.lv.world.block(pos[0], pos[1], pos[2]);
        let registry = self.common.pack.assets.registry;
        let Some(mut s) = registry.state(state).cloned() else {
            return false;
        };
        s.properties.insert(
            "has_record".into(),
            if has { "true" } else { "false" }.into(),
        );
        let Some(new) = registry.id(&s) else {
            return false;
        };
        let p = BlockPos::new(pos[0], pos[1], pos[2]);
        self.with_level(lp, |b, level, ticks| {
            b.set_block(level, ticks, p, new, level_flags::UPDATE_CLIENTS)
        });
        if notify {
            let state = lp.common.lv.world.block(pos[0], pos[1], pos[2]);
            self.post_block_game_event(lp, "minecraft:block_change", pos, None, Some(state));
        }
        true
    }

    /// `JukeboxBlockEntity.notifyItemChangedInJukebox`.
    pub(in crate::game) fn jukebox_record_changed(
        &mut self,
        lp: &mut crate::game::server_side::ServerTurn,
        pos: [i32; 3],
        has: bool,
    ) {
        let notify = !has || self.jukebox_playlist_container(lp, pos).is_none();
        self.set_has_record_notify(lp, pos, has, notify);
    }

    /// `JukeboxBlock.setPlacedBy`.
    pub(in crate::game) fn jukebox_placed(
        &mut self,
        lp: &mut crate::game::server_side::ServerTurn,
        pos: [i32; 3],
        stack: &ItemStack,
    ) {
        let playlist = self.jukebox_playlist_container(lp, pos).is_some();
        self.update_jukebox_playlist_mode(lp, pos, playlist);
        if block_entity_item::carries_record(stack) {
            self.set_has_record_notify(lp, pos, true, false);
        }
    }

    /// `onSongChanged`: neighbours (the signal) and comparators.
    pub(in crate::game) fn jukebox_changed(
        &mut self,
        lp: &mut crate::game::server_side::ServerTurn,
        pos: [i32; 3],
    ) {
        let p = BlockPos::new(pos[0], pos[1], pos[2]);
        let state = lp.common.lv.world.block(pos[0], pos[1], pos[2]);
        self.with_level(lp, |b, level, ticks| {
            let block = b.block(state);
            b.update_neighbors_at(level, ticks, p, block);
        });
        self.container_changed(lp, (pos[0], pos[1], pos[2]));
        lp.common
            .lv
            .world
            .modified
            .insert((pos[0] >> 4, pos[2] >> 4));
    }

    /// `JukeboxBlockEntity.setTheItem` from a container (hopper/dropper).
    pub(in crate::game) fn jukebox_inserted(
        &mut self,
        lp: &mut crate::game::server_side::ServerTurn,
        pos: [i32; 3],
    ) {
        let Some(song) = self
            .common
            .jukebox(&lp.common, pos)
            .filter(|j| !j.playing)
            .and_then(|j| j.record())
            .and_then(|record| song_of_record(record, self.items()))
        else {
            return;
        };
        if let Some(BlockEntity::Jukebox(j)) = lp
            .common
            .lv
            .world
            .block_entities
            .get_mut(&(pos[0], pos[1], pos[2]))
        {
            j.playing = true;
            j.song_clock_present = true;
            j.loaded_clock = false;
            j.ticks = 0;
        }
        self.jukebox_record_changed(lp, pos, true);
        self.start_song_server(lp, pos, &song);
        self.jukebox_changed(lp, pos);
    }

    /// `JukeboxBlockEntity.setTheItem(EMPTY)` from a container.
    pub(in crate::game) fn jukebox_taken(
        &mut self,
        lp: &mut crate::game::server_side::ServerTurn,
        pos: [i32; 3],
    ) {
        if self
            .common
            .jukebox(&lp.common, pos)
            .is_some_and(|j| j.record().is_some())
        {
            return;
        }
        self.jukebox_stopped(lp, pos);
    }

    /// Stop song and clear `has_record`.
    pub(in crate::game) fn jukebox_stopped(
        &mut self,
        lp: &mut crate::game::server_side::ServerTurn,
        pos: [i32; 3],
    ) {
        let mut was_playing = false;
        if let Some(BlockEntity::Jukebox(j)) = lp
            .common
            .lv
            .world
            .block_entities
            .get_mut(&(pos[0], pos[1], pos[2]))
        {
            was_playing = j.playing;
            j.playing = false;
            j.song_clock_present = false;
            j.loaded_clock = false;
            j.ticks = 0;
        }
        self.jukebox_record_changed(lp, pos, false);
        if was_playing {
            self.stop_song_heard(lp, pos);
        } else {
            self.stop_song(lp, pos);
        }
        self.jukebox_changed(lp, pos);
    }

    pub fn jukebox_set_item(
        &mut self,
        lp: &mut crate::game::server_side::ServerTurn,
        pos: [i32; 3],
        stack: Option<ItemStack>,
    ) {
        let song = stack
            .as_ref()
            .and_then(|s| song_of_record(s, self.items()))
            .filter(|id| self.items().songs.contains_key(id));
        let has_record = stack.is_some();
        let Some(BlockEntity::Jukebox(j)) = lp
            .common
            .lv
            .world
            .block_entities
            .get_mut(&(pos[0], pos[1], pos[2]))
        else {
            return;
        };
        let was_playing = j.playing;
        j.items[0] = stack;
        j.playing = song.is_some();
        j.song_clock_present = song.is_some();
        j.loaded_clock = false;
        j.ticks = 0;
        self.jukebox_record_changed(lp, pos, has_record);
        match song {
            Some(song) => self.start_song_server(lp, pos, &song),
            None if was_playing => self.stop_song_heard(lp, pos),
            None => {}
        }
        self.jukebox_changed(lp, pos);
    }

    /// The jukebox's item or empty-hand method, on the captured block state.
    pub fn use_jukebox(
        &mut self,
        lp: &mut crate::game::server_side::ServerTurn,
        pos: [i32; 3],
        state: sunrise_world::registry::BlockStateId,
        held: Option<&ItemStack>,
        branch: sunrise_world::level::UseBranch,
    ) -> Option<mod_api::InteractionResult> {
        use mod_api::InteractionResult as Answer;
        if &*self.common.res.facts().get(state).name != "minecraft:jukebox" {
            return None;
        }
        let has_record = |state| {
            self.common
                .pack
                .assets
                .registry
                .state(state)
                .and_then(|s| s.properties.get("has_record"))
                .is_some_and(|v| v == "true")
        };
        if matches!(branch, sunrise_world::level::UseBranch::WithoutItem) {
            if has_record(state) {
                self.eject_record(lp, pos);
                return Some(Answer::Success);
            }
            return Some(Answer::Pass);
        }
        if has_record(state) {
            return Some(Answer::TryWithEmptyHand);
        }
        let current = lp.common.lv.world.block(pos[0], pos[1], pos[2]);
        if &*self.common.res.facts().get(current).name != "minecraft:jukebox" || has_record(current)
        {
            return Some(Answer::TryWithEmptyHand);
        }
        let Some(stack) = held else {
            return Some(Answer::TryWithEmptyHand);
        };
        let Some(song) = jukebox_playable(stack, self.common.res.items()) else {
            return Some(Answer::TryWithEmptyHand);
        };
        let record = ItemStack {
            count: 1,
            ..stack.clone()
        };
        if !lp.common.pl.creative {
            self.consume_held(lp);
        }
        let playlist_position = self
            .common
            .jukebox(&lp.common, pos)
            .and_then(|j| j.playlist_position);
        lp.common.lv.world.block_entities.insert(
            (pos[0], pos[1], pos[2]),
            BlockEntity::Jukebox(Jukebox {
                items: [Some(record)],
                playlist_position,
                ticks: 0,
                playing: true,
                song_clock_present: true,
                loaded_clock: false,
            }),
        );
        self.jukebox_record_changed(lp, pos, true);
        if let Some(song) = song {
            self.start_song_server(lp, pos, &song);
        }
        self.jukebox_changed(lp, pos);
        self.post_block_game_event(
            lp,
            "minecraft:block_change",
            pos,
            Some(Who::Player),
            Some(state),
        );
        self.award_custom_stat(lp, "play_record", 1);
        Some(Answer::Success)
    }

    /// `JukeboxSongPlayer.stop` posting `jukebox_stop_play`.
    pub(in crate::game::server_side) fn stop_song_heard(
        &mut self,
        lp: &mut crate::game::server_side::ServerTurn,
        pos: [i32; 3],
    ) {
        self.stop_song(lp, pos);
        let state = lp.common.lv.world.block(pos[0], pos[1], pos[2]);
        self.post_block_game_event(lp, "minecraft:jukebox_stop_play", pos, None, Some(state));
    }

    /// `popOutTheItem`: pop disc above the jukebox and stop the song.
    pub(in crate::game::server_side) fn eject_record(
        &mut self,
        lp: &mut crate::game::server_side::ServerTurn,
        pos: [i32; 3],
    ) {
        let key = (pos[0], pos[1], pos[2]);
        let (record, was_playing) = match lp.common.lv.world.block_entities.get_mut(&key) {
            Some(BlockEntity::Jukebox(j)) => {
                if j.items[0].is_none() {
                    return;
                }
                let was_playing = j.playing;
                j.playing = false;
                j.song_clock_present = false;
                j.loaded_clock = false;
                j.ticks = 0;
                (j.items[0].take(), was_playing)
            }
            _ => return,
        };
        self.jukebox_record_changed(lp, pos, false);
        if was_playing {
            self.stop_song_heard(lp, pos);
        } else {
            self.stop_song(lp, pos);
        }
        if let Some(record) = record {
            let at = if self.jukebox_playlist_container(lp, pos).is_some() {
                [
                    f64::from(pos[0]) + 0.5,
                    f64::from(pos[1]) + f64::from(2.2_f32),
                    f64::from(pos[2]) + 0.5,
                ]
            } else {
                sunrise_world::level::removal::jukebox_pop_position(
                    lp.common.lv.world.random.get_mut(),
                    BlockPos::new(pos[0], pos[1], pos[2]),
                )
            };
            self.spawn_item_own(lp, record, at, 10);
        }
        self.jukebox_changed(lp, pos);
    }

    /// A broken jukebox stops its song (its disc drops with the contents).
    pub fn jukebox_removed(
        &mut self,
        lp: &mut crate::game::server_side::ServerTurn,
        pos: [i32; 3],
    ) {
        self.stop_song(lp, pos);
    }

    /// `JukeboxSongPlayer.tick` of the jukebox at `key`, while it plays.
    pub fn tick_jukebox(
        &mut self,
        lp: &mut crate::game::server_side::ServerTurn,
        key: (i32, i32, i32),
    ) {
        let pos = [key.0, key.1, key.2];
        let playlist = self.jukebox_playlist_container(lp, pos);
        self.update_jukebox_playlist_mode(lp, pos, playlist.is_some());
        let playing = match lp.common.lv.world.block_entities.get(&key) {
            Some(BlockEntity::Jukebox(j)) if j.playing => j.record().and_then(|r| {
                let song = song_of_record(r, self.items())?;
                Some((song, j.ticks, j.loaded_clock))
            }),
            _ => None,
        };
        let Some((song, ticks, loaded)) = playing else {
            if let Some(above) = playlist
                && let Some(jukebox) = self.common.jukebox(&lp.common, pos)
            {
                let replay = jukebox
                    .record()
                    .is_some_and(|r| jukebox_playable(r, self.items()).is_some());
                if jukebox.record().is_none() || replay {
                    self.advance_jukebox_playlist(lp, pos, above, replay);
                }
            }
            return;
        };
        let Some(s) = self.items().songs.get(&song).cloned() else {
            return;
        };
        if s.finished(ticks) {
            if let Some(BlockEntity::Jukebox(j)) = lp.common.lv.world.block_entities.get_mut(&key) {
                j.playing = false;
                j.song_clock_present = false;
                j.loaded_clock = false;
                j.ticks = 0;
            }
            if !loaded {
                self.stop_song_heard(lp, pos);
            }
            if !loaded {
                self.jukebox_changed(lp, pos);
                // Vanilla's song-player stop callback advances a looping
                // playlist synchronously when the song expires.
                if let Some(above) = self.jukebox_playlist_container(lp, pos)
                    && let Some(jukebox) = self.common.jukebox(&lp.common, pos)
                    && jukebox
                        .record()
                        .is_some_and(|record| jukebox_playable(record, self.items()).is_some())
                {
                    self.advance_jukebox_playlist(lp, pos, above, true);
                }
            }
            return;
        }
        if loaded
            && let Some(BlockEntity::Jukebox(j)) = lp.common.lv.world.block_entities.get_mut(&key)
        {
            j.loaded_clock = false;
        }
        if ticks % 20 == 0 {
            let state = lp.common.lv.world.block(pos[0], pos[1], pos[2]);
            self.post_block_game_event(lp, "minecraft:jukebox_play", pos, None, Some(state));
            let color = f64::from(
                lp.common
                    .lv
                    .world
                    .random
                    .get_mut()
                    .next_int_bound(4)
                    .unwrap_or(0) as f32
                    / 24.0,
            );
            let at = [
                f64::from(pos[0]) + 0.5,
                f64::from(pos[1]) + f64::from(if playlist.is_some() { 2.2_f32 } else { 1.2_f32 }),
                f64::from(pos[2]) + 0.5,
            ];
            self.server_particle_at(
                lp,
                sunrise_sim::lan::server_effects::ServerParticle::simple(ParticleType::Note),
                at,
                [color, 0.0, 0.0],
            );
        }
        if let Some(BlockEntity::Jukebox(j)) = lp.common.lv.world.block_entities.get_mut(&key) {
            j.ticks += 1;
        }
    }
}

use sunrise_gameplay_common::game::tables::GameItems as _;

use sunrise_gameplay_common::game::GameGameExt1 as _;

use sunrise_gameplay_common::game::item_use_stacks::ItemUseStacksGameExt1 as _;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "daily"]
    fn compatible_chest_playlist_swaps_loops_and_ejects_without_disc_change_event() {
        use crate::game::dispense_fixture;
        use crate::game::server_side::native_entity_refs::tests::with_game;
        use sunrise_gameplay_common::game::test_fixtures::run_with_game_stack;

        run_with_game_stack(|| {
            mod_platform::testing::with_mods(std::sync::Arc::from([]), || {
                with_game(|game| {
                    game.with_turn(|game, lp| {
                    let at = (4, 64, 4);
                    let pos = [at.0, at.1, at.2];
                    let above = (4, 65, 4);
                    let registry = game.pack.assets.registry;
                    let jukebox = registry.default_state("minecraft:jukebox").unwrap();
                    let chest = registry.default_state("minecraft:chest").unwrap();
                    lp.common.lv.world.chunks.insert(
                        (0, 0),
                        std::sync::Arc::new(sunrise_level::chunk::Chunk::empty(0, 0)),
                    );
                    lp.common.lv.world.set(at.0, at.1, at.2, jukebox).unwrap();
                    lp.common.lv.world.set(above.0, above.1, above.2, chest).unwrap();
                    lp.common.lv.world.block_entities.insert(at, BlockEntity::Jukebox(Jukebox::default()));
                    let mut slots = vec![None; 27];
                    slots[0] = Some(ItemStack::new("minecraft:stone", 1));
                    slots[4] = Some(ItemStack::new("minecraft:music_disc_cat", 1));
                    slots[17] = Some(ItemStack::new("minecraft:music_disc_13", 1));
                    lp.common.lv.world.block_entities.insert(above, BlockEntity::Chest(slots));
                    // Match the normal server pass, which binds Vanilla's state tickers
                    // before checking resident block-entity ticker admission.
                    game.bind_server_ticking_states(lp);

                    let assert_track = |game: &ServerGame<'_>, lp: &crate::game::server_side::ServerTurn, id: &str, position, phase: &str| {
                        let record = game.common.jukebox(&lp.common, pos).unwrap();
                        assert_eq!(record.playlist_position, Some(position), "{phase}: playlist cursor");
                        assert_eq!(record.record().unwrap().item.as_ref(), id, "{phase}: current record");
                        assert!(record.playing, "{phase}: playback");
                    };
                    game.server.audio_capture_active = true;
                    dispense_fixture::start_recording();
                    assert_eq!(game.jukebox_playlist_container(lp, pos), Some(above));
                    assert!(lp
                        .common
                        .lv
                        .world
                        .block_entity_tickers()
                        .iter()
                        .any(|(ticker, _)| *ticker == at));
                    assert!(game.common.jukebox(&lp.common, pos).unwrap().record().is_none());
                    assert_eq!(
                        lp.common.lv.world.block_entities.get(&above).unwrap().slots()[4]
                            .as_ref().unwrap().item.as_ref(),
                        "minecraft:music_disc_cat"
                    );
                    // Use the normal block-entity pass here, not just the
                    // jukebox helper, so playlist activation also pins ticker
                    // admission for an unstarted resident record.
                    game.tick_block_entities(lp).unwrap();
                    assert_track(game, lp, "minecraft:music_disc_cat", 4, "initial selection");
                    let state = lp.common.lv.world.block(at.0, at.1, at.2);
                    assert_eq!(registry.state(state).unwrap().properties["playlist_mode"], "true");
                    // Editing the live chest affects the next choice, but must
                    // not interrupt the song that is already playing.
                    if let Some(BlockEntity::Chest(slots)) = lp.common.lv.world.block_entities.get_mut(&above) {
                        slots[17] = Some(ItemStack::new("minecraft:music_disc_blocks", 1));
                    }
                    let current = game.common.jukebox(&lp.common, pos).unwrap();
                    assert!(current.playing);
                    assert_eq!(current.record().unwrap().item.as_ref(), "minecraft:music_disc_cat");
                    let comparator = jukebox_signals(&lp.common.lv.world, game.items(), BlockPos::new(at.0, at.1, at.2)).unwrap();
                    assert_eq!(comparator, (15, game.items().songs["minecraft:cat"].comparator));

                    let finish = |game: &mut ServerGame<'_>, lp: &mut crate::game::server_side::ServerTurn| {
                        let Some(BlockEntity::Jukebox(j)) = lp.common.lv.world.block_entities.get_mut(&at) else {
                            panic!("missing jukebox");
                        };
                        j.ticks = i64::MAX / 2;
                        game.tick_jukebox(lp, at);
                    };
                    finish(game, lp);
                    assert_track(game, lp, "minecraft:music_disc_blocks", 17, "cat expiry immediate advance");
                    let chest_slots = lp.common.lv.world.block_entities.get(&above).unwrap().slots();
                    assert_eq!(chest_slots[17].as_ref().unwrap().item.as_ref(), "minecraft:music_disc_cat");
                    assert_eq!(chest_slots[0].as_ref().unwrap().item.as_ref(), "minecraft:stone");
                    finish(game, lp);
                    assert_track(game, lp, "minecraft:music_disc_cat", 17, "blocks expiry wrap");
                    assert_eq!(lp.common.lv.world.block_entities.get(&above).unwrap().slots()[17]
                        .as_ref().unwrap().item.as_ref(), "minecraft:music_disc_blocks");
                    if let Some(BlockEntity::Chest(slots)) = lp.common.lv.world.block_entities.get_mut(&above) {
                        slots[17] = None;
                    }
                    finish(game, lp);
                    let replayed = game.common.jukebox(&lp.common, pos).unwrap();
                    assert_eq!(replayed.playlist_position, None, "playlist replay after exhaustion: empty cursor");
                    assert_eq!(replayed.record().unwrap().item.as_ref(), "minecraft:music_disc_cat");
                    assert!(replayed.playing, "playlist replay after exhaustion");
                    if let Some(BlockEntity::Chest(slots)) = lp.common.lv.world.block_entities.get_mut(&above) {
                        slots[17] = Some(ItemStack::new("minecraft:music_disc_blocks", 1));
                    }
                    let events = dispense_fixture::stop_recording();
                    assert_eq!(events.iter().filter(|event| *event == "G 4,64,4 minecraft:jukebox_stop_play").count(), 3);
                    assert!(!events.iter().any(|event| event == "G 4,64,4 minecraft:block_change"), "{events:?}");
                    let playback: Vec<_> = game.server.lan_songs.iter().map(|(source, track)| (*source, track.as_deref())).collect();
                    assert_eq!(playback, [
                        (pos, Some("minecraft:cat")),
                        (pos, None),
                        (pos, Some("minecraft:blocks")),
                        (pos, None),
                        (pos, Some("minecraft:cat")),
                        (pos, None),
                        (pos, Some("minecraft:cat")),
                    ]);

                    dispense_fixture::start_recording();
                    game.eject_record(lp, pos);
                    let events = dispense_fixture::stop_recording();
                    assert!(events.iter().any(|event| event == "G 4,64,4 minecraft:block_change"), "{events:?}");
                    assert!(events.iter().any(|event| event == "G 4,64,4 minecraft:jukebox_stop_play"), "{events:?}");
                    assert_eq!(game.server.lan_songs.last(), Some(&(pos, None)));
                    assert!(game.common.jukebox(&lp.common, pos).unwrap().record().is_none());
                    let (item_key, _) = lp.common.lv.bodies.items.iter()
                        .find(|(_, body)| body.stack.item.as_ref() == "minecraft:music_disc_cat").unwrap();
                    assert_eq!(
                        lp.common.lv.store.base(item_key).unwrap().position().components(),
                        [4.5, 64.0 + f64::from(2.2_f32), 4.5],
                    );
                    let joined = game.common.with_props(chest, &[("type", "left")]).unwrap();
                    lp.common.lv.world.set(above.0, above.1, above.2, joined).unwrap();
                    game.tick_jukebox(lp, at);
                    assert!(game.common.jukebox(&lp.common, pos).unwrap().record().is_none());
                    assert_eq!(registry.state(lp.common.lv.world.block(at.0, at.1, at.2)).unwrap().properties["playlist_mode"], "false");
                    lp.common.lv.world.set(above.0, above.1, above.2, chest).unwrap();
                    game.tick_jukebox(lp, at);
                    assert_track(game, lp, "minecraft:music_disc_blocks", 17, "playlist resumes after joined chest");

                    finish(game, lp);
                    let stopped = game.common.jukebox(&lp.common, pos).unwrap();
                    assert!(stopped.playing, "single-track playlist replays on expiry");
                    assert_eq!(stopped.playlist_position, None);
                    assert_eq!(stopped.record().unwrap().item.as_ref(), "minecraft:music_disc_blocks");
                    finish(game, lp);
                    let jukebox = game.common.jukebox(&lp.common, pos).unwrap();
                    assert!(jukebox.playing);
                    assert_eq!(jukebox.ticks, 0);
                    assert_eq!(jukebox.playlist_position, None);
                    assert_eq!(jukebox.record().unwrap().item.as_ref(), "minecraft:music_disc_blocks");
                })
                });
            });
        });
    }

    #[test]
    #[ignore = "daily"]
    fn loaded_unstarted_record_advances_on_normal_block_entity_tick() {
        use crate::game::server_side::native_entity_refs::tests::with_game;
        use sunrise_gameplay_common::game::test_fixtures::run_with_game_stack;

        run_with_game_stack(|| {
            mod_platform::testing::with_mods(std::sync::Arc::from([]), || {
                with_game(|game| {
                    game.with_turn(|game, lp| {
                        let pos = [3, 201, 7];
                        let chest_pos = (3, 202, 7);
                        lp.common.lv.world.chunks.insert(
                            (0, 0),
                            std::sync::Arc::new(sunrise_level::chunk::Chunk::empty(0, 0)),
                        );
                        let jukebox = game
                            .pack
                            .assets
                            .registry
                            .default_state("minecraft:jukebox")
                            .unwrap();
                        let jukebox = game
                            .common
                            .with_props(jukebox, &[("has_record", "true")])
                            .unwrap();
                        let chest = game
                            .pack
                            .assets
                            .registry
                            .default_state("minecraft:chest")
                            .unwrap();
                        game.level_set(lp, pos, jukebox).unwrap();
                        game.level_set(lp, [chest_pos.0, chest_pos.1, chest_pos.2], chest)
                            .unwrap();
                        lp.common.lv.world.block_entities.insert(
                            (pos[0], pos[1], pos[2]),
                            BlockEntity::Jukebox(Jukebox::default()),
                        );
                        let mut slots = vec![None; 27];
                        slots[1] = Some(ItemStack::new("minecraft:music_disc_cat", 1));
                        lp.common.lv.world.block_entities.insert(
                            chest_pos,
                            BlockEntity::Chest(slots),
                        );
                        let raw = sunrise_core::nbt::parse_snbt(
                            r#"{id:"minecraft:jukebox",x:3,y:201,z:7,RecordItem:{id:"minecraft:music_disc_13",count:1}}"#,
                        )
                        .unwrap()
                        .0;
                        assert!(game.load_block_entity_tag(lp, pos, raw));
                        assert_eq!(game.jukebox_playlist_container(lp, pos), Some(chest_pos));
                        // The normal server pass binds Vanilla's per-state ticker table before
                        // promoting pending block-entity tickers.
                        game.bind_server_ticking_states(lp);
                        assert!(lp
                            .common
                            .lv
                            .world
                            .block_entity_tickers()
                            .iter()
                            .any(|(ticker, _)| *ticker == (pos[0], pos[1], pos[2])));

                        game.tick_block_entities(lp).unwrap();
                        let loaded = game.common.jukebox(&lp.common, pos).unwrap();
                        assert_eq!(loaded.record().unwrap().item.as_ref(), "minecraft:music_disc_cat");
                        assert_eq!(loaded.playlist_position, Some(1));
                        assert_eq!(
                            lp.common.lv.world.block_entities.get(&chest_pos).unwrap().slots()[1]
                                .as_ref().unwrap().item.as_ref(),
                            "minecraft:music_disc_13"
                        );
                    });
                });
            });
        });
    }
}
