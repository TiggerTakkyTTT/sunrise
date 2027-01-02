//! Block callbacks shared by thrown projectiles and fishing bobbers.
use sunrise_command::args::GameMode;
use sunrise_core::{geometry::Vec3, position::BlockPos};
use sunrise_game_data::Result;
use sunrise_gameplay_common::game::creatures::{ModGameExt1 as _, ProjectileHitter};
use sunrise_sim::{entities::arrows::BlockReaction, mobs::Who, projectiles::Projectile};

#[cfg(test)]
#[path = "projectile_block_impacts_tests.rs"]
mod tests;

impl crate::game::ServerGame<'_> {
    /// The common block-state callbacks before projectile-specific breaking.
    pub(in crate::game) fn projectile_block_impact(
        &mut self,
        lp: &mut crate::game::server_side::ServerTurn,
        projectile: &ProjectileHitter,
        pos: [i32; 3],
        at: Vec3,
        face: [i32; 3],
    ) -> Result<()> {
        self.bell_projectile_hit(lp, projectile, pos, at, face);
        self.amethyst_projectile_hit(lp, pos);
        if self.with_level(lp, |blocks, level, ticks| {
            blocks.big_dripleaf_projectile_hit(level, ticks, BlockPos::new(pos[0], pos[1], pos[2]))
        }) {
            self.server_process_level_events(lp)?;
        }
        Ok(())
    }

    /// `onProjectileHit` of candles, candle cakes, campfires and TNT for a
    /// projectile other than an arrow, which reports its own reaction: one on
    /// fire (a fireball always is) lights the block or primes the TNT.
    pub(in crate::game) fn burning_projectile_hit(
        &mut self,
        lp: &mut crate::game::server_side::ServerTurn,
        p: &Projectile,
        pos: [i32; 3],
    ) {
        if p.arrow.is_some() || !p.burning() {
            return;
        }
        let block = BlockPos::new(pos[0], pos[1], pos[2]);
        let state = lp.common.lv.world.block(pos[0], pos[1], pos[2]);
        let by_player = p.owner == Some(Who::Player);
        let reaction = {
            let rain = self.arrow_rain(lp);
            let view = crate::game::server_side::ServerAtRef {
                g: &*self,
                lp: &*lp,
            };
            let scene = view.arrow_scene(&rain);
            scene.burning_reaction(state, || {
                if by_player {
                    self.may_interact_at(lp, block)
                } else {
                    scene.may_interact(p.owner, p.owner_ref)
                }
            })
        };
        match reaction {
            // TntBlock.prime asks an adventure player's item, and only an arrow has one.
            Some(BlockReaction::PrimeTnt)
                if by_player && lp.common.pl.mode == GameMode::Adventure => {}
            Some(BlockReaction::PrimeTnt) => {
                if self.tnt_prime_allowed(lp, block) {
                    self.spawn_primed_tnt(lp, block, false, p.owner, p.guest);
                    self.with_level(lp, |b, level, ticks| {
                        b.remove_block(level, ticks, block, false)
                    });
                    let _ = self.server_process_level_events(lp);
                }
            }
            Some(BlockReaction::Light(lit)) => {
                let _ = self.level_set(lp, pos, lit);
            }
            None => {}
        }
    }

    /// `TargetBlock.onProjectileHit`: a target block takes its power from
    /// where the projectile landed and resets after 20 ticks for an arrow, 8
    /// for any other projectile. A player's shot counts as a target hit.
    pub(in crate::game) fn target_block_hit(
        &mut self,
        lp: &mut crate::game::server_side::ServerTurn,
        p: &ProjectileHitter,
        pos: [i32; 3],
        at: Vec3,
        face: [i32; 3],
    ) {
        let block = BlockPos::new(pos[0], pos[1], pos[2]);
        let arrow = p.arrow;
        let location = [at.x, at.y, at.z];
        let hit = self.with_level(lp, |b, level, ticks| {
            b.target_projectile_hit(level, ticks, block, location, face, arrow)
        });
        if let Some(strength) = hit {
            let _ = self.server_process_level_events(lp);
            self.native_target_hit(lp, lp.common.lv.dim().id(), pos, strength);
            self.as_projectile_owner(lp, p, |g, lp| {
                g.award_custom_stat(lp, "target_hit", 1);
                let projectile = sunrise_sim::advancements::EntityView {
                    kind: p.kind.to_owned(),
                    position: [p.position.x, p.position.y, p.position.z],
                    ..Default::default()
                };
                g.trigger_target_hit(lp, &projectile, strength);
            });
        }
    }

    /// Runs `credit` as the player who owns `p`, whoever's turn this is, and
    /// not at all for another owner or a player who has left.
    pub(in crate::game) fn as_projectile_owner(
        &mut self,
        lp: &mut crate::game::server_side::ServerTurn,
        p: &ProjectileHitter,
        credit: impl FnOnce(&mut Self, &mut crate::game::server_side::ServerTurn),
    ) {
        if p.owner != Some(Who::Player) {
            return;
        }
        match p
            .guest
            .filter(|conn| self.server.players.actor_conn() != Some(*conn))
        {
            Some(conn) => {
                self.as_player(lp, conn, credit);
            }
            None => credit(self, lp),
        }
    }
}

use sunrise_gameplay_common::game::GameGameExt1 as _;
