//! A player's hits on a mod's own mob: each names the mob by its own id, to `critical_hit` and to
//! the enchantments that look its type up in a tag.
use crate::game::server_side::creatures_server::peaceful_fixture;
use std::sync::{Arc, Mutex};
use sunrise_core::geometry::{Aabb, Vec3};
use sunrise_gameplay_common::game::execution_role::ExecutionRole;
use sunrise_items::items::ItemStack;
use sunrise_sim::{
    mobs::{Mob, mob_synced_ref},
    motion::PlayerMotion,
    store::{
        base::{DEFAULT_MAX_AIR, EntityBase},
        cold::ColdBase,
    },
};

struct Crits(Arc<Mutex<Vec<String>>>);
#[mod_api::__subscriptions]
impl mod_api::Hooks for Crits {
    fn critical_hit(&self, _: mod_api::HostSide<'_>, event: &mut mod_api::CriticalHitEvent<'_>) {
        self.0.lock().unwrap().push(event.target_kind.to_owned());
    }
}

/// The health a fresh `kind` loses to one hit with a sword of Smite II.
fn lost(
    game: &mut crate::game::ServerGame<'_>,
    lp: &mut crate::game::server_side::ServerTurn,
    (kind, id): (&str, u32),
    hit: &str,
) -> f32 {
    let mob = Mob::new(game.res.mob_types().get(kind).unwrap().clone(), 0.0);
    let base = EntityBase::new(
        mod_api::EntityId::new(id).unwrap(),
        mob.kind.type_key,
        [0, 0, 0, id as i32],
        Vec3::new(4.5, 64.0, 5.5),
        DEFAULT_MAX_AIR,
    );
    let key = game.admit_new_mob(lp, base, ColdBase::new(), mob);
    let health = |lp: &crate::game::server_side::ServerTurn| {
        mob_synced_ref(&lp.common.lv.store, key).unwrap().health()
    };
    let before = health(lp);
    lp.pl.attack_ticks = 100;
    match hit {
        "attack" => game.attack_mob(lp, key),
        "sweep" => {
            let area = Aabb::new(Vec3::new(4.0, 64.0, 5.0), Vec3::new(5.0, 66.0, 6.0));
            game.sweep_damage(lp, area, super::mace::Spared::Nothing, 1.0);
        }
        "stab" => assert!(game.stab_mob(lp, key, 1.0, true, false, false)),
        _ => unreachable!(),
    }
    let lost = before - health(lp);
    game.run_command(lp, "kill @e[type=!player]");
    lost
}

#[test]
#[ignore = "daily"]
fn a_mods_own_mob_is_hit_under_its_own_id() {
    const MOD_ZOMBIE: &str = "peaceful_test:zombie";
    let heard = Arc::new(Mutex::new(Vec::new()));
    let mods: mod_api::Mods = vec![mod_api::ModEntry::new(
        "crits",
        Box::new(Crits(heard.clone())),
    )]
    .into();
    peaceful_fixture::with_types(ExecutionRole::IntegratedServer, |game| {
        mod_platform::testing::with_mods(mods, || {
            game.with_turn(|game, lp| {
                game.set_difficulty_forced(lp, 2);
                game.set_allow_commands(true);
                let mut player = PlayerMotion::new(game.motion, Vec3::new(4.5, 64.0, 4.5));
                player.entity_id = 7;
                game.hold_console_body(lp, Box::new(player));
                let mut sword = ItemStack::new("minecraft:iron_sword", 1);
                sword.data_mut().enchantments = vec![("minecraft:smite".into(), 2)];
                lp.common.pl.inventory[lp.common.pl.selected] = Some(sword);
                for (row, hit) in ["attack", "sweep", "stab"].into_iter().enumerate() {
                    let id = 40 + 2 * row as u32;
                    // Both are in `#minecraft:sensitive_to_smite`, so Smite hurts them alike.
                    let vanilla = lost(game, lp, ("minecraft:zombie", id), hit);
                    assert!(vanilla > 0.0, "{hit}");
                    let own = lost(game, lp, (MOD_ZOMBIE, id + 1), hit);
                    assert_eq!(own, vanilla, "{hit}");
                }
            });
        });
    });
    assert_eq!(*heard.lock().unwrap(), ["minecraft:zombie", MOD_ZOMBIE]);
}
