//! The place of an item's use in a guest's tick, as `LivingEntity.tick` and `Player.tick` order
//! it: the effects tick, the use finishes, the touched blocks hurt, the turtle helmet refreshes.

use crate::game::native_guest_turn_tests::with_resident_guests;
use sunrise_gameplay_common::game::held_items::HeldItemsGameExt1 as _;
use sunrise_items::items::ItemStack;
use sunrise_level::effects::EffectInstance;
use sunrise_sim::lan::guest::GuestMove;

const GUEST: u32 = 12;
/// How long food, milk and potions take.
const USE_TICKS: usize = 32;

type Game<'a> = crate::game::ServerGame<'a>;
type Turn = crate::game::server_side::ServerTurn;

/// What a guest's tick left.
#[derive(Debug, PartialEq)]
struct State {
    using: bool,
    health: f32,
    absorption: f32,
    position: [f64; 3],
    /// Each effect with its ticks left, by id.
    effects: Vec<(&'static str, i32)>,
}

fn state(game: &mut Game<'_>, lp: &mut Turn) -> State {
    game.as_player(lp, GUEST, |_, lp| {
        let pl = &lp.common.pl;
        let list = &pl.potion_effects.list;
        let mut effects: Vec<_> = list.iter().map(|e| (e.id, e.duration)).collect();
        effects.sort_unstable();
        let player = pl.player.as_ref().unwrap();
        let health = &player.health;
        let pos = player.position;
        State {
            using: pl.using.is_some(),
            health: health.health(),
            absorption: health.absorption(),
            position: [pos.x, pos.y, pos.z],
            effects,
        }
    })
    .unwrap()
}

/// Starts `stack`'s use and ticks the guest until one tick of it is left, runs `before_last`,
/// then gives what the finishing tick and the one after it left.
fn finish_use(
    stack: ItemStack,
    before_last: impl FnOnce(&mut Game<'_>, &mut Turn),
    check: impl FnOnce([State; 2]),
) {
    with_resident_guests(|game| {
        game.with_turn(|game, lp| {
            let hub = &mut game.server.lan.as_mut().unwrap().hub;
            // Nothing hurts a player whose client is still loading.
            hub.update_guest(GUEST, |guest| {
                guest.loaded = true;
                guest.load_timeout = 0;
            })
            .unwrap();
            game.as_player(lp, GUEST, |game, lp| {
                lp.common.pl.creative = false;
                lp.common.pl.selected = 0;
                lp.common.pl.inventory[0] = Some(stack);
                game.server_set_acting_use(lp, true);
                assert!(game.start_using_item(lp));
            })
            .unwrap();
            for tick in 1..USE_TICKS {
                game.tick_guest_connections(lp, false).unwrap();
                assert!(state(game, lp).using, "tick {tick}");
            }
            before_last(game, lp);
            check([(); 2].map(|()| {
                game.tick_guest_connections(lp, false).unwrap();
                state(game, lp)
            }));
        });
    });
}

fn half_heart(game: &mut Game<'_>, lp: &mut Turn) {
    game.as_player(lp, GUEST, |_, lp| {
        let player = lp.common.pl.player.as_mut().unwrap();
        player.set_health(1.0, false).unwrap();
    })
    .unwrap();
}

/// `LivingEntity.baseTick` ticks the effects before `updatingUsingItem` adds the new ones.
#[test]
#[ignore = "daily"]
fn a_finished_use_gives_its_effects_their_whole_duration() {
    let apple = ItemStack::new("minecraft:golden_apple", 1);
    let potion = ItemStack::new("minecraft:potion", 1).with_potion("minecraft:swiftness");
    for (stack, expected) in [
        (apple, vec![("absorption", 2400), ("regeneration", 100)]),
        (potion, vec![("speed", 3600)]),
    ] {
        finish_use(
            stack,
            |_, _| {},
            |[finished, next]| {
                assert!(!finished.using);
                assert_eq!(finished.effects, expected);
                let ticked: Vec<_> = expected.iter().map(|&(id, left)| (id, left - 1)).collect();
                assert_eq!(next.effects, ticked);
            },
        );
    }
}

/// An effect's hurt comes before the use: a guest it kills no longer finishes the apple.
#[test]
#[ignore = "daily"]
fn an_effect_that_kills_comes_before_the_apple_it_would_have_absorbed() {
    finish_use(
        ItemStack::new("minecraft:golden_apple", 1),
        |game, lp| {
            half_heart(game, lp);
            game.as_player(lp, GUEST, |game, lp| {
                assert!(game.add_player_effect(lp, EffectInstance::new("wither", 40, 0)));
            })
            .unwrap();
        },
        |[finished, _]| {
            assert!(!finished.using);
            assert_eq!((finished.health, finished.absorption), (0.0, 0.0));
        },
    );
}

/// `LivingEntity.aiStep` runs `applyEffectsFromBlocks` after `updatingUsingItem`: the apple's
/// absorption takes the hurt of the block a half-heart guest stands in.
#[test]
#[ignore = "daily"]
fn a_golden_apple_absorbs_the_contact_hurt_of_the_tick_it_is_finished_on() {
    for (block, hurt) in [("minecraft:cactus", 1.0), ("minecraft:lava", 4.0)] {
        finish_use(
            ItemStack::new("minecraft:golden_apple", 1),
            |game, lp| {
                half_heart(game, lp);
                let at = game
                    .as_player(lp, GUEST, |_, lp| {
                        lp.common.pl.player.as_ref().unwrap().position
                    })
                    .unwrap();
                let [x, y, z] = [at.x, at.y, at.z].map(|v| v.floor() as i32);
                let state = game.pack.assets.registry.default_state(block).unwrap();
                lp.common.lv.world.set(x, y, z, state).unwrap();
            },
            |[finished, _]| {
                assert!(!finished.using, "{block}");
                assert_eq!(
                    (finished.health, finished.absorption),
                    (1.0, 4.0 - hurt),
                    "{block}"
                );
            },
        );
    }
}

/// `Player.tick` runs `turtleHelmetTick` after `LivingEntity.tick`: milk takes the old Water
/// Breathing and the helmet gives a fresh one on the same tick.
#[test]
#[ignore = "daily"]
fn a_turtle_helmet_refreshes_after_the_milk_is_finished() {
    finish_use(
        ItemStack::new("minecraft:milk_bucket", 1),
        |game, lp| {
            game.as_player(lp, GUEST, |game, lp| {
                lp.common.pl.armor[0] = Some(ItemStack::new("minecraft:turtle_helmet", 1));
                assert!(game.add_player_effect(lp, EffectInstance::new("speed", 600, 0)));
            })
            .unwrap();
        },
        |ticks| {
            for state in ticks {
                assert!(!state.using);
                assert_eq!(state.effects, [("water_breathing", 200)]);
            }
        },
    );
}

/// `Entity.teleportSetPosition` clears `movementThisTick`: moves before a chorus fruit teleport
/// must not be walked by `applyEffectsFromBlocks` in `aiStep`.
#[test]
#[ignore = "daily"]
fn a_chorus_fruit_teleport_drops_the_moves_before_it() {
    let before = std::cell::Cell::new(None);
    finish_use(
        ItemStack::new("minecraft:chorus_fruit", 1),
        |game, lp| {
            let at = game
                .as_player(lp, GUEST, |_, lp| {
                    lp.common.pl.player.as_ref().unwrap().position
                })
                .unwrap();
            before.set(Some([at.x, at.y, at.z]));
            let [x, y, z] = [at.x, at.y, at.z].map(|v| v.floor() as i32);
            let stone = game
                .pack
                .assets
                .registry
                .default_state("minecraft:stone")
                .unwrap();
            for dx in -8..=8 {
                for dz in -8..=8 {
                    let _ = lp.common.lv.world.set(x + dx, y - 1, z + dz, stone);
                }
            }
            let cactus = game
                .pack
                .assets
                .registry
                .default_state("minecraft:cactus")
                .unwrap();
            lp.common.lv.world.set(x + 1, y, z, cactus).unwrap();
            let hub = &mut game.server.lan.as_mut().unwrap().hub;
            hub.update_guest(GUEST, |guest| {
                guest.moves.push(GuestMove {
                    position: [at.x, at.y, at.z],
                    delta: [-1.5, 0.0, 0.0],
                    on_ground: true,
                    sneaking: false,
                });
            })
            .unwrap();
        },
        |[finished, _]| {
            assert!(!finished.using);
            assert_ne!(finished.position, before.get().unwrap());
            assert_eq!(finished.health, 20.0);
        },
    );
}

/// `LivingEntity.tick` still runs `updatingUsingItem` and `tickEffects` while dead until
/// `death_time == 20` removal: with `keep_inventory true` the held apple finishes and effects tick down.
#[test]
#[ignore = "daily"]
fn a_dead_guest_with_keep_inventory_finishes_its_apple_and_ticks_effects_until_removal() {
    with_resident_guests(|game| {
        game.with_turn(|game, lp| {
            let hub = &mut game.server.lan.as_mut().unwrap().hub;
            hub.update_guest(GUEST, |guest| {
                guest.loaded = true;
                guest.load_timeout = 0;
            })
            .unwrap();
            assert!(game.common.ui.rules.set_string("keep_inventory", "true"));
            game.as_player(lp, GUEST, |game, lp| {
                lp.common.pl.creative = false;
                lp.common.pl.selected = 0;
                lp.common.pl.inventory[0] = Some(ItemStack::new("minecraft:golden_apple", 1));
                game.server_set_acting_use(lp, true);
                assert!(game.start_using_item(lp));
            })
            .unwrap();
            for tick in 1..USE_TICKS {
                game.tick_guest_connections(lp, false).unwrap();
                assert!(state(game, lp).using, "tick {tick}");
            }
            half_heart(game, lp);
            game.as_player(lp, GUEST, |game, lp| {
                assert!(game.add_player_effect(lp, EffectInstance::new("wither", 40, 0)));
            })
            .unwrap();
            // Tick 0 (kill + finish): Wither kills in baseTick, apple still finishes in updatingUsingItem.
            game.tick_guest_connections(lp, false).unwrap();
            let t0 = state(game, lp);
            assert!(!t0.using);
            assert_eq!((t0.health, t0.absorption), (0.0, 4.0));
            assert_eq!(
                t0.effects,
                [("absorption", 2400), ("regeneration", 100), ("wither", 39)]
            );
            // Tick 1 (death_time == 1): active effects tick down while dead, health stays 0.
            game.tick_guest_connections(lp, false).unwrap();
            let t1 = state(game, lp);
            assert_eq!((t1.health, t1.absorption), (0.0, 4.0));
            assert_eq!(
                t1.effects,
                [("absorption", 2399), ("regeneration", 99), ("wither", 38)]
            );
            // Ticks 2..=19 (death_time == 19): effects keep ticking down.
            for _ in 0..18 {
                game.tick_guest_connections(lp, false).unwrap();
            }
            let t19 = state(game, lp);
            assert_eq!(
                t19.effects,
                [("absorption", 2381), ("regeneration", 81), ("wither", 20)]
            );
            // Tick 20 (death_time == 20): triggerOnDeathMobEffects clears active effects; absorption stays.
            game.tick_guest_connections(lp, false).unwrap();
            let t20 = state(game, lp);
            assert_eq!((t20.health, t20.absorption), (0.0, 4.0));
            assert!(t20.effects.is_empty());
        });
    });
}

/// With `keep_inventory true`, a guest killed mid-use keeps ticking `updatingUsingItem` while dead.
#[test]
#[ignore = "daily"]
fn a_dead_guest_with_keep_inventory_keeps_ticking_an_in_progress_use() {
    with_resident_guests(|game| {
        game.with_turn(|game, lp| {
            let hub = &mut game.server.lan.as_mut().unwrap().hub;
            hub.update_guest(GUEST, |guest| {
                guest.loaded = true;
                guest.load_timeout = 0;
            })
            .unwrap();
            assert!(game.common.ui.rules.set_string("keep_inventory", "true"));
            game.as_player(lp, GUEST, |game, lp| {
                lp.common.pl.creative = false;
                lp.common.pl.selected = 0;
                lp.common.pl.inventory[0] = Some(ItemStack::new("minecraft:golden_apple", 1));
                game.server_set_acting_use(lp, true);
                assert!(game.start_using_item(lp));
            })
            .unwrap();
            for tick in 1..=15 {
                game.tick_guest_connections(lp, false).unwrap();
                assert!(state(game, lp).using, "tick {tick}");
            }
            half_heart(game, lp);
            game.as_player(lp, GUEST, |game, lp| {
                assert!(game.add_player_effect(lp, EffectInstance::new("wither", 40, 0)));
            })
            .unwrap();
            // Tick 16 kills the guest; ticks 17..=31 continue counting down while dead.
            for tick in 16..USE_TICKS {
                game.tick_guest_connections(lp, false).unwrap();
                let s = state(game, lp);
                assert_eq!(s.health, 0.0, "tick {tick}");
                assert!(s.using, "tick {tick}");
            }
            // Tick 32 finishes the apple while dead (death_time == 16).
            game.tick_guest_connections(lp, false).unwrap();
            let finish = state(game, lp);
            assert!(!finish.using);
            assert_eq!((finish.health, finish.absorption), (0.0, 4.0));
            assert_eq!(
                finish.effects,
                [("absorption", 2400), ("regeneration", 100), ("wither", 23)]
            );
            // Tick 33 ticks the newly granted effects down by 1.
            game.tick_guest_connections(lp, false).unwrap();
            let after = state(game, lp);
            assert_eq!(
                after.effects,
                [("absorption", 2399), ("regeneration", 99), ("wither", 22)]
            );
        });
    });
}

/// Respawning before `death_time == 20` still runs `LivingEntity.remove(KILLED)` on the old body,
/// triggering `oozing` on-death slimes at respawn and leaving the new body with no effects.
#[test]
#[ignore = "daily"]
fn a_dead_guest_respawning_before_tick_20_triggers_on_death_mob_effects() {
    with_resident_guests(|game| {
        game.with_turn(|game, lp| {
            let hub = &mut game.server.lan.as_mut().unwrap().hub;
            hub.update_guest(GUEST, |guest| {
                guest.loaded = true;
                guest.load_timeout = 0;
            })
            .unwrap();
            half_heart(game, lp);
            game.as_player(lp, GUEST, |game, lp| {
                assert!(game.add_player_effect(lp, EffectInstance::new("wither", 40, 0)));
                assert!(game.add_player_effect(lp, EffectInstance::new("oozing", 200, 0)));
            })
            .unwrap();
            let slimes = |lp: &crate::game::server_side::ServerTurn| {
                lp.common
                    .lv
                    .bodies
                    .mobs
                    .iter()
                    .filter(|(_, m)| m.species() == sunrise_sim::mobs::Species::Slime)
                    .count()
            };
            // Tick 1 kills the guest; ticks 2..=10 keep oozing ticking without spawning slimes yet.
            for _ in 0..10 {
                game.tick_guest_connections(lp, false).unwrap();
            }
            assert_eq!(state(game, lp).health, 0.0);
            assert_eq!(slimes(lp), 0);
            // Respawn at death_time == 10 triggers on-death mob effects and clears effects on the new body.
            game.commit_player_respawn(lp, GUEST);
            assert!(slimes(lp) > 0, "oozing must spawn slimes on early respawn");
            assert!(state(game, lp).effects.is_empty());
        });
    });
}

/// With `keep_inventory true`, a use finishing after `death_time == 20` adds effects to the dead
/// body, but respawning runs `remove(KILLED)` and leaves the new body with no effects.
#[test]
#[ignore = "daily"]
fn a_dead_guest_with_keep_inventory_finishing_use_after_tick_20_respawns_without_effects() {
    with_resident_guests(|game| {
        game.with_turn(|game, lp| {
            let hub = &mut game.server.lan.as_mut().unwrap().hub;
            hub.update_guest(GUEST, |guest| {
                guest.loaded = true;
                guest.load_timeout = 0;
            })
            .unwrap();
            assert!(game.common.ui.rules.set_string("keep_inventory", "true"));
            game.as_player(lp, GUEST, |game, lp| {
                lp.common.pl.creative = false;
                lp.common.pl.selected = 0;
                lp.common.pl.inventory[0] = Some(ItemStack::new("minecraft:golden_apple", 1));
                game.server_set_acting_use(lp, true);
                assert!(game.start_using_item(lp));
            })
            .unwrap();
            for _ in 0..6 {
                game.tick_guest_connections(lp, false).unwrap();
            }
            half_heart(game, lp);
            game.as_player(lp, GUEST, |game, lp| {
                assert!(game.add_player_effect(lp, EffectInstance::new("wither", 40, 0)));
            })
            .unwrap();
            // Tick 7 kills the guest; 25 ticks later (death_time == 25) the apple finishes.
            for _ in 0..26 {
                game.tick_guest_connections(lp, false).unwrap();
            }
            let finished = state(game, lp);
            assert!(!finished.using);
            assert_eq!(finished.health, 0.0);
            assert_eq!(
                finished.effects,
                [("absorption", 2400), ("regeneration", 100)]
            );
            game.commit_player_respawn(lp, GUEST);
            assert!(state(game, lp).effects.is_empty());
        });
    });
}
