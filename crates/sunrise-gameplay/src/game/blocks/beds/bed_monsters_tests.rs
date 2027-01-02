//! Which monsters keep a player from sleeping, and from how far.
use crate::game::ServerGame;
use crate::game::native_entity_refs::tests::{fixture_resident_column, with_game_at};
use crate::game::native_guest_turn_tests::with_resident_guests;
use crate::game::server_side::ServerTurn;
use sunrise_core::geometry::Vec3;
use sunrise_game_data::gamerules::Value;
use sunrise_gameplay_common::game::Dim;
use sunrise_gameplay_common::game::chat_common::ChatCommonGameExt1 as _;
use sunrise_gameplay_common::game::commands_common::Target;
use sunrise_sim::mobs::Who;

const HEAD: [i32; 3] = [8, 100, 8];

fn with_level(test: impl FnOnce(&mut ServerGame<'_>, &mut ServerTurn)) {
    mod_platform::__private::initialize().expect("test registration requires the mod API runtime");
    let root = crate::prepared_test_root::prepared_root(&[
        sunrise_core::prepared_test_support::SERVER_INPUTS,
    ]);
    with_game_at(root, |game| {
        game.with_turn(|game, lp| {
            game.native_level_opened(lp, Dim::Overworld);
            game.build_registries();
            fixture_resident_column(&mut lp.common.lv.world, (0, 0));
            game.common.ui.difficulty = 2;
            test(game, lp);
        })
    });
}

/// Whether a new `kind` at `at` keeps the player up; it is gone again afterwards.
fn keeps_up(
    game: &mut ServerGame<'_>,
    lp: &mut ServerTurn,
    kind: &str,
    at: [f64; 3],
    nbt: &str,
    change: impl FnOnce(&mut sunrise_sim::mobs::Mob),
) -> bool {
    let Ok(Some(Target::Mob(id))) = game.summon_with_nbt(lp, kind, at, nbt) else {
        panic!("{kind} was not summoned");
    };
    let store = &lp.common.lv.store;
    let key = (store.by_id(mod_api::EntityId::new(id).unwrap()))
        .and_then(|occupant| occupant.entity_key())
        .unwrap();
    change(lp.common.lv.bodies.mobs.get_mut(key).unwrap());
    let near = game.monster_near_bed(lp, HEAD);
    game.remove_mob_row(lp, key, sunrise_sim::store::base::RemovalReason::Discarded);
    near
}

/// The box is 8 blocks to each side of the bed's head, and the monster's own box has to touch it.
#[test]
#[ignore = "daily"]
fn a_monsters_own_box_has_to_reach_the_one_round_the_bed() {
    with_level(|game, lp| {
        for (kind, half) in [("minecraft:zombie", 0.3), ("minecraft:ravager", 0.975)] {
            for (by, near) in [(-0.05, true), (0.05, false)] {
                let at = [8.5, 100.0, 8.5 - 8.0 - half - by];
                assert_eq!(
                    keeps_up(game, lp, kind, at, "{NoAI:1b}", |_| ()),
                    near,
                    "{kind} {by}"
                );
            }
        }
        assert!(!keeps_up(
            game,
            lp,
            "minecraft:cow",
            [8.5, 100.0, 8.5],
            "{NoAI:1b}",
            |_| ()
        ));
    });
}

/// Entities are looked up by the section of their feet, at most 4 blocks under the box.
#[test]
#[ignore = "daily"]
fn a_giants_head_alone_does_not_keep_the_player_up() {
    with_level(|game, lp| {
        let tall = "{NoAI:1b,attributes:[{id:\"minecraft:scale\",base:2.0}]}";
        for (y, near) in [(79.5, false), (80.5, true)] {
            assert_eq!(
                keeps_up(game, lp, "minecraft:giant", [8.5, y, 8.5], tall, |_| ()),
                near,
                "{y}"
            );
        }
    });
}

/// Calm it lets the player sleep, angry at them it does not, and in peaceful no anger counts.
#[test]
#[ignore = "daily"]
fn a_zombified_piglin_has_to_be_angry_at_the_player() {
    with_level(|game, lp| {
        let (kind, at, nbt) = ("minecraft:zombified_piglin", [8.5, 100.0, 5.5], "{NoAI:1b}");
        assert!(!keeps_up(game, lp, kind, at, nbt, |_| ()));
        assert!(!keeps_up(game, lp, kind, at, nbt, |m| m.extra.angry_at =
            Some(Who::Mob(9))));
        assert!(keeps_up(game, lp, kind, at, nbt, |m| m.extra.angry_at =
            Some(Who::Player)));
        game.common.ui.difficulty = 0;
        assert!(!keeps_up(game, lp, kind, at, nbt, |m| m.extra.angry_at =
            Some(Who::Player)));
    });
}

/// A piglin after one player lets another sleep. Once it has lost them it counts for neither:
/// the anger does not say which player it is at.
#[test]
#[ignore = "daily"]
fn a_piglin_after_one_player_lets_another_sleep() {
    with_resident_guests(|game| {
        game.with_turn(|game, lp| {
            game.common.ui.difficulty = 2;
            let (kind, at) = ("minecraft:zombified_piglin", [8.5, 100.0, 5.5]);
            let Ok(Some(Target::Mob(id))) = game.summon_with_nbt(lp, kind, at, "{NoAI:1b}") else {
                panic!("no piglin");
            };
            let store = &lp.common.lv.store;
            let key = (store.by_id(mod_api::EntityId::new(id).unwrap()))
                .and_then(|occupant| occupant.entity_key())
                .unwrap();
            let hit_by = (game.server.lan.as_ref().unwrap().hub).conn_incarnation(13);
            assert!(hit_by.is_some());
            game.edit_living(lp, key, |living| living.selected = hit_by);
            for (target, kept_up) in [(Some(Who::Player), [false, true]), (None, [false, false])] {
                let m = lp.common.lv.bodies.mobs.get_mut(key).unwrap();
                m.extra.angry_at = Some(Who::Player);
                m.ai.target = target;
                let near = [12, 13].map(|conn| {
                    game.as_player(lp, conn, |game, lp| game.monster_near_bed(lp, HEAD))
                        .unwrap()
                });
                assert_eq!(near, kept_up, "{target:?}");
            }
        });
    });
}

/// With `universal_anger` a piglin angry at nobody in particular keeps everyone up, until the
/// anger runs out.
#[test]
#[ignore = "daily"]
fn universal_anger_is_at_every_player_while_it_lasts() {
    with_level(|game, lp| {
        let (kind, at, nbt) = ("minecraft:zombified_piglin", [8.5, 100.0, 5.5], "{NoAI:1b}");
        game.common.level_data.game_time = 100;
        let now = 100;
        for (rule, end, angry_at, near) in [
            (true, now + 1, None, true),
            (true, now, None, false),
            (true, now + 1, Some(Who::Mob(9)), false),
            (false, now + 1, None, false),
        ] {
            let value = Value::Bool(rule);
            assert!(game.common.ui.rules.set("minecraft:universal_anger", value));
            let up = keeps_up(game, lp, kind, at, nbt, |m| {
                m.extra.anger_end = end;
                m.extra.angry_at = angry_at;
            });
            assert_eq!(up, near, "rule {rule}, {} left, {angry_at:?}", end - now);
        }
    });
}

/// The player stands past the foot of the bed: a zombie 8 blocks from them but not from the
/// head lets them sleep, one near the head does not, however far from them.
#[test]
#[ignore = "daily"]
fn the_box_is_round_the_head_and_not_round_the_player() {
    for (head_z, zombie_z, sleeps) in [(2, 12.5, true), (9, 2.5, false)] {
        with_resident_guests(|game| {
            game.with_turn(|game, lp| {
                game.common.clock.set_frozen(true);
                game.common.set_day_time(&lp.common.lv, 13_000);
                game.tick_server(lp, false).unwrap();
                let registry = &game.pack.assets.registry;
                let stone = registry.default_state("minecraft:stone").unwrap();
                let bed = registry.default_state("minecraft:red_bed").unwrap();
                for (x, z) in (0..16).flat_map(|x| (0..16).map(move |z| (x, z))) {
                    lp.common.lv.world.set(x, 63, z, stone).unwrap();
                }
                for (part, z) in [("head", head_z), ("foot", head_z + 1)] {
                    let props = [("facing", "north"), ("part", part), ("occupied", "false")];
                    let state = game.common.with_props(bed, &props).unwrap();
                    lp.common.lv.world.set(5, 64, z, state).unwrap();
                }
                game.common.ui.difficulty = 2;
                let at = [5.5, 64.0, zombie_z];
                let zombie = game.summon_with_nbt(lp, "minecraft:zombie", at, "{NoAI:1b}");
                assert!(matches!(zombie, Ok(Some(Target::Mob(_)))));
                let sleeping = game
                    .as_player(lp, 12, |game, lp| {
                        lp.common.pl.creative = false;
                        lp.common.pl.player.as_mut().unwrap().position =
                            Vec3::new(5.5, 64.0, f64::from(head_z) + 4.5);
                        game.try_sleep(lp, [5, 64, head_z + 1]);
                        lp.common.pl.sleeping
                    })
                    .unwrap();
                assert_eq!(sleeping, sleeps.then_some([5, 64, head_z]));
            });
        });
    }
}
