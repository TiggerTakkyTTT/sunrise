use super::*;

impl crate::game::ServerGame<'_> {
    /// ServerPlayerGameMode.tick's delayed destroy: the block breaks once its progress since
    /// the digging started is complete, unless something else removed it first.
    /// Returns whether `hasDelayedDestroy` was active on this tick (matching vanilla's
    /// `if (hasDelayedDestroy) ... else if (isDestroyingBlock) ...` mutual exclusion).
    pub(in crate::game) fn guest_delayed_destroy(
        &mut self,
        lp: &mut crate::game::server_side::ServerTurn,
        conn: u32,
    ) -> bool {
        let Some(host) = self.server.lan.as_ref() else {
            return false;
        };
        let Some((pos, start)) = self
            .server
            .players
            .by_conn(host, conn)
            .and_then(|p| p.server.delayed)
        else {
            return false;
        };
        let ticks = host.hub.ticks;
        let state = lp.common.lv.world.block(pos[0], pos[1], pos[2]);
        let progress = if self.common.res.facts().is_air(state) {
            None
        } else {
            self.as_player(lp, conn, |g, lp| g.destroy_progress(lp, pos))
                .map(|p| p * (ticks.saturating_sub(start) + 1) as f32)
        };
        if let Some(p) = progress {
            let stage = (p * 10.0) as i32;
            let changed = self
                .server
                .lan
                .as_mut()
                .and_then(|host| self.server.players.by_conn_mut(host, conn))
                .is_some_and(|play| {
                    if stage != play.server.last_progress && stage >= 0 {
                        play.server.last_progress = stage;
                        true
                    } else {
                        false
                    }
                });
            if changed {
                if mod_api::__private::listened(mod_api::HookId::BlockBreakProgressUpdate)
                    && let Some(guest) = self
                        .server
                        .lan
                        .as_ref()
                        .and_then(|host| host.hub.guest(conn))
                {
                    let (uuid, name) = (guest.uuid, guest.name.clone());
                    self.native_block_break_progress_update(lp, uuid, &name, pos, stage);
                }
                self.guest_crack_progress(lp, conn, pos, stage);
            }
        }
        let done = match progress {
            None => false,
            Some(p) if p >= 1.0 => true,
            Some(_) => return true,
        };
        if let Some(play) = self
            .server
            .lan
            .as_ref()
            .and_then(|host| self.server.players.by_conn_mut(host, conn))
        {
            play.server.delayed = None;
        }
        if done {
            self.guest_destroy(lp, conn, pos);
        }
        true
    }
    /// ServerPlayerGameMode.destroyBlock for a guest, its crack cleared for the others
    /// (`destroyBlockProgress(id, pos, -1)`).
    pub(in crate::game::server_side) fn guest_destroy(
        &mut self,
        lp: &mut crate::game::server_side::ServerTurn,
        conn: u32,
        pos: [i32; 3],
    ) {
        if let Some(gi) = self.guest_index(conn) {
            let _ = self.guest_destroy_at(lp, gi, conn, pos);
        }
    }
    /// `guest_destroy` for the guest at `gi`.
    pub(in crate::game) fn guest_destroy_at(
        &mut self,
        lp: &mut crate::game::server_side::ServerTurn,
        gi: usize,
        conn: u32,
        pos: [i32; 3],
    ) -> Result<(), TurnRefused> {
        self.as_player_at(lp, gi, conn, |g, lp| {
            let _ = g.break_block(lp, pos);
        })?;
        self.guest_crack_gone(lp, conn, pos);
        Ok(())
    }
    /// ServerPlayerGameMode.incrementDestroyProgress, including the first hit.
    pub fn guest_dig_feedback(&mut self, lp: &mut crate::game::server_side::ServerTurn, conn: u32) {
        let Some(host) = self.server.lan.as_mut() else {
            return;
        };
        let Some(play) = self.server.players.by_conn_mut(host, conn) else {
            return;
        };
        let Some((pos, _)) = play.server.digging else {
            return;
        };
        if play.server.last_progress >= 0
            && self
                .common
                .res
                .facts()
                .is_air(lp.common.lv.world.block(pos[0], pos[1], pos[2]))
        {
            play.server.last_progress = -1;
            self.guest_crack_gone(lp, conn, pos);
            return;
        }
        let Some(mining) = play.common.mining.as_ref() else {
            return;
        };
        let progress =
            (mining.per_tick * (host.hub.ticks - play.server.dig_start + 1) as f32 * 10.0) as i32;
        if progress != play.server.last_progress && progress >= 0 {
            play.server.last_progress = progress;
            if mod_api::__private::listened(mod_api::HookId::BlockBreakProgressUpdate) {
                let Some(guest) = host.hub.guest(conn) else {
                    return;
                };
                let (uuid, name) = (guest.uuid, guest.name.clone());
                self.native_block_break_progress_update(lp, uuid, &name, pos, progress);
            }
            self.guest_crack_progress(lp, conn, pos, progress);
        }
    }
    /// ServerPlayerGameMode.handleBlockBreakAction, STOP_DESTROY_BLOCK: the client finished
    /// digging `pos` (and predicted the break). The server breaks it if its own count of the
    /// digging since the START that named `pos` is at least 70 % done; otherwise it keeps digging
    /// alone and breaks it when done (`guest_delayed_destroy`), so the client's broken block is
    /// never left standing on the server.
    pub(in crate::game::server_side) fn guest_stop_digging(
        &mut self,
        lp: &mut crate::game::server_side::ServerTurn,
        conn: u32,
        pos: [i32; 3],
    ) {
        let Some(host) = self.server.lan.as_ref() else {
            return;
        };
        let ticks = host.hub.ticks;
        let air = self
            .common
            .res
            .facts()
            .is_air(lp.common.lv.world.block(pos[0], pos[1], pos[2]));
        let per_tick = if !air
            && self
                .server
                .players
                .by_conn(host, conn)
                .is_some_and(|p| p.dig_start_for(pos).is_some())
        {
            self.as_player(lp, conn, |g, lp| g.destroy_progress(lp, pos))
                .unwrap_or(0.0)
        } else {
            0.0
        };
        let Some(host) = self.server.lan.as_mut() else {
            return;
        };
        let decision = {
            let Some(play) = self.server.players.by_conn(host, conn) else {
                return;
            };
            stop_dig(play, pos, air, ticks, per_tick)
        };
        match decision {
            StopDig::Other => {}
            // Already broken (the guest's own tick dug it out): only the crack goes.
            StopDig::Gone => {
                if let Some(play) = self.server.players.by_conn_mut(host, conn) {
                    play.dig_ended();
                }
                self.guest_crack_gone(lp, conn, pos);
            }
            StopDig::Break => {
                if let Some(play) = self.server.players.by_conn_mut(host, conn) {
                    play.dig_ended();
                }
                self.guest_destroy(lp, conn, pos);
            }
            StopDig::Delay(start) => {
                if let Some(play) = self.server.players.by_conn_mut(host, conn)
                    && play.server.delayed.is_none()
                {
                    play.dig_ended();
                    play.server.delayed = Some((pos, start));
                }
            }
        }
    }
}

use sunrise_gameplay_common::game::held_items::HeldItemsGameExt1 as _;

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use sunrise_protocol::packets::play::{self, Serverbound as S};

    fn set_guest_body(game: &mut crate::game::ServerGame<'_>, at: [f64; 3], on_ground: bool) {
        let key = game.server.lan.as_ref().unwrap().hub.guests[0].player;
        let mut body = game.server.players.get_mut(key).unwrap().body_parts();
        body.body.set_position(at);
        if let Some(motion) = body.body.motion_mut() {
            motion.ground.on_ground = on_ground;
        }
    }

    /// #8204 (MC-311994, MC-312450): an early STOP (including a last-moment jump that drops
    /// `destroy_progress` below 0.7) enters delayed destroy without rolling back the block,
    /// advances crack progress on each tick, completes on the exact tick `progress >= 1.0`,
    /// and ignores stale STOPs for non-matching targets.
    #[test]
    #[ignore = "daily"]
    fn delayed_destroy_advances_progress_completes_on_landing_and_preserves_target_switch() {
        let mut resources = None;
        let mut fixture = crate::game::game_tests::tests::server_game(&mut resources);
        let game = fixture.game_mut();
        game.with_turn(|game, lp| {
            let _rx = crate::game::lan::world_spawn_sync_tests::host_for(game, lp);
            game.server.lan.as_mut().unwrap().hub.guests.update(0, |g| {
                g.dimension = "minecraft:overworld".into();
            });
            set_guest_body(game, [0.5, 64.0, 0.5], true);

            let dirt = game
                .pack
                .assets
                .registry
                .default_state("minecraft:dirt")
                .unwrap();
            let air = game
                .pack
                .assets
                .registry
                .default_state("minecraft:air")
                .unwrap();
            lp.common
                .lv
                .world
                .chunks
                .insert((0, 0), Arc::new(sunrise_level::chunk::Chunk::empty(0, 0)));
            let pos = [2, 64, 0];
            let other = [2, 65, 0];
            lp.common
                .lv
                .world
                .set(pos[0], pos[1], pos[2], dirt)
                .unwrap();
            lp.common
                .lv
                .world
                .set(other[0], other[1], other[2], dirt)
                .unwrap();

            // Dirt by hand: hardness 0.5 -> per_tick = 1 / (0.5 * 30) = 1/15 on ground, 1/75 airborne.
            // Start at tick 100.
            game.server.lan.as_mut().unwrap().hub.ticks = 100;
            game.lan_guest_packet(
                lp,
                1,
                S::PlayerAction(play::PlayerAction {
                    action: 0,
                    pos,
                    direction: 1,
                    sequence: 1,
                }),
            );
            // A stale STOP for a different block must NOT cancel the active dig on `pos`.
            game.lan_guest_packet(
                lp,
                1,
                S::PlayerAction(play::PlayerAction {
                    action: 3,
                    pos: other,
                    direction: 1,
                    sequence: 2,
                }),
            );
            {
                let host = game.server.lan.as_ref().unwrap();
                let play = game.server.players.by_conn(host, 1).unwrap();
                assert_eq!(
                    play.server.digging.map(|(p, _)| p),
                    Some(pos),
                    "STOP for another target must leave active dig intact"
                );
            }

            // Simulate a last-moment jump at tick 113 (14 ticks elapsed: 14/15 >= 0.7 on ground,
            // but airborne is 14/75 < 0.7 -> enters delayed destroy instead of breaking).
            set_guest_body(game, [0.5, 64.5, 0.5], false);
            game.server.lan.as_mut().unwrap().hub.ticks = 113;
            game.lan_guest_packet(
                lp,
                1,
                S::PlayerAction(play::PlayerAction {
                    action: 3,
                    pos,
                    direction: 1,
                    sequence: 3,
                }),
            );
            {
                let host = game.server.lan.as_ref().unwrap();
                let play = game.server.players.by_conn(host, 1).unwrap();
                assert_eq!(play.server.delayed, Some((pos, 100)));
                assert!(play.server.digging.is_none());
            }
            assert_eq!(lp.common.lv.world.block(pos[0], pos[1], pos[2]), dirt);

            // While airborne on tick 114 (15/75 = 0.2), delayed destroy advances crack stage (2)
            // and returns true (active).
            game.server.lan.as_mut().unwrap().hub.ticks = 114;
            assert!(game.guest_delayed_destroy(lp, 1));
            assert_eq!(lp.common.lv.world.block(pos[0], pos[1], pos[2]), dirt);
            {
                let host = game.server.lan.as_ref().unwrap();
                let play = game.server.players.by_conn(host, 1).unwrap();
                assert_eq!(play.server.last_progress, 2);
                assert_eq!(play.server.delayed, Some((pos, 100)));
            }

            // Player lands on tick 115 (16/15 >= 1.0): delayed destroy completes and breaks `pos`.
            set_guest_body(game, [0.5, 64.0, 0.5], true);
            game.server.lan.as_mut().unwrap().hub.ticks = 115;
            assert!(game.guest_delayed_destroy(lp, 1));
            assert_eq!(lp.common.lv.world.block(pos[0], pos[1], pos[2]), air);
            {
                let host = game.server.lan.as_ref().unwrap();
                let play = game.server.players.by_conn(host, 1).unwrap();
                assert!(play.server.delayed.is_none());
            }
        });
    }
}
