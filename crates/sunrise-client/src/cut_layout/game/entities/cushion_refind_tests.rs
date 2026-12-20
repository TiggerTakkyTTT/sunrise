//! After `entity_mount` lets a player board a cushion, the game finds the cushion again by id: one
//! a listener removed does not seat the player, and the click is spent.
use crate::game::server_side::hook_meddler_tests::with_meddler;
use sunrise_core::geometry::{Aabb, Vec3};
use sunrise_gameplay_common::game::InteractTarget;
use sunrise_gameplay_common::game::side_ops::player::PlayerSideGameExt as _;
use sunrise_items::items::ItemStack;
use sunrise_sim::entities::Cushion;
use sunrise_sim::motion::PlayerMotion;
use sunrise_sim::store::{
    base::{DEFAULT_MAX_AIR, EntityBase},
    cold::ColdBase,
    entity_store::FamilyBody,
};

#[test]
#[ignore = "daily"]
fn a_cushion_the_listener_removed_does_not_seat_the_player() {
    with_meddler(
        |host| {
            assert!(
                host.commands()
                    .run_command("kill @e[type=minecraft:cushion]")
            );
        },
        |game, gate| {
            game.with_turn(|game, lp| {
                let at = Vec3::new(2.5, 100.0, 2.5);
                let cushion = Cushion {
                    attachment_lifetime: Default::default(),
                    pos: [2, 100, 2],
                    yaw: 0.0,
                    color: 0,
                    check_interval: 0,
                    custom_name: None,
                };
                let (lo, hi) = cushion.bounds_at(at);
                let bounds = Aabb::new(
                    Vec3::new(lo[0], lo[1], lo[2]),
                    Vec3::new(hi[0], hi[1], hi[2]),
                );
                let kind = mod_api::__private::entity_types::CUSHION;
                let base = EntityBase::new(
                    mod_api::EntityId::new(953).unwrap(),
                    kind,
                    [0, 0, 0, 953],
                    at,
                    DEFAULT_MAX_AIR,
                );
                sunrise_gameplay::game::server_side::entity_io::admit_loaded_body(
                    game,
                    lp,
                    base,
                    ColdBase::new(),
                    bounds,
                    FamilyBody::for_kind(kind),
                    &[],
                    true,
                    |bodies, key| {
                        bodies.cushions.insert(key, cushion);
                    },
                )
                .unwrap();
                gate.arm();
                let click = InteractTarget {
                    id: 953,
                    location: [0.0; 3],
                };
                assert!(game.interact_cushion(lp, Some(click)), "the click is spent");
                assert!(gate.fired());
                assert!(lp.common.lv.bodies.cushions.iter().len() == 0);
                assert_eq!(game.side_player_vehicle(lp), None);
            });
        },
    );
}

/// `Cushion.interact` mounts without invoking the held pearl's item-use cooldown path (`#8248`).
#[test]
#[ignore = "daily"]
fn mounting_a_cushion_with_a_pearl_does_not_start_its_cooldown() {
    with_meddler(
        |host| {
            assert!(
                host.commands()
                    .run_command("kill @e[type=minecraft:cushion]")
            );
        },
        |game, _gate| {
            game.with_turn(|game, lp| {
                game.hold_console_body(
                    lp,
                    Box::new(PlayerMotion::new(game.motion, Vec3::new(2.5, 100.0, 2.5))),
                );
                {
                    let mut add_cushion = |id: u32, at: Vec3| {
                        let cushion = Cushion {
                            attachment_lifetime: Default::default(),
                            pos: [at.x as i32, at.y as i32, at.z as i32],
                            yaw: 0.0,
                            color: 0,
                            check_interval: 0,
                            custom_name: None,
                        };
                        let (lo, hi) = cushion.bounds_at(at);
                        let bounds = Aabb::new(
                            Vec3::new(lo[0], lo[1], lo[2]),
                            Vec3::new(hi[0], hi[1], hi[2]),
                        );
                        let kind = mod_api::__private::entity_types::CUSHION;
                        let base = EntityBase::new(
                            mod_api::EntityId::new(id).unwrap(),
                            kind,
                            [0, 0, 0, id as i32],
                            at,
                            DEFAULT_MAX_AIR,
                        );
                        sunrise_gameplay::game::server_side::entity_io::admit_loaded_body(
                            game,
                            lp,
                            base,
                            ColdBase::new(),
                            bounds,
                            FamilyBody::for_kind(kind),
                            &[],
                            true,
                            |bodies, key| {
                                bodies.cushions.insert(key, cushion);
                            },
                        )
                        .unwrap();
                    };
                    add_cushion(953, Vec3::new(2.5, 100.0, 2.5));
                    add_cushion(954, Vec3::new(4.5, 100.0, 2.5));
                    add_cushion(955, Vec3::new(6.5, 100.0, 2.5));
                }

                let pearl = ItemStack::new("minecraft:ender_pearl", 1);
                let item = game
                    .common
                    .res
                    .items()
                    .get(&pearl.item)
                    .expect("the vanilla pearl item");
                let group = sunrise_items::cooldowns::group(&pearl, item.use_cooldown.as_ref());
                lp.common.pl.selected = 0;
                lp.common.pl.inventory[0] = Some(pearl.clone());
                lp.common.pl.offhand = None;
                assert!(
                    game.interact_entity(
                        lp,
                        Some(InteractTarget {
                            id: 953,
                            location: [0.0; 3],
                        }),
                    )
                    .unwrap()
                );
                assert_eq!(game.side_player_vehicle(lp), Some(953));
                assert!(!lp.common.pl.cooldowns.is_on_cooldown(&group));
                assert_eq!(
                    lp.common.pl.inventory[0].as_ref().map(|stack| stack.count),
                    Some(1)
                );

                // An off-hand pearl is untouched when the main hand is empty and the player mounts.
                lp.common.pl.inventory[0] = None;
                lp.common.pl.offhand = Some(pearl);
                assert!(
                    game.interact_entity(
                        lp,
                        Some(InteractTarget {
                            id: 954,
                            location: [0.0; 3],
                        }),
                    )
                    .unwrap()
                );
                assert_eq!(game.side_player_vehicle(lp), Some(954));
                assert!(!lp.common.pl.cooldowns.is_on_cooldown(&group));
                assert_eq!(
                    lp.common.pl.offhand.as_ref().map(|stack| stack.count),
                    Some(1)
                );

                lp.common.pl.offhand = None;
                assert!(
                    game.interact_entity(
                        lp,
                        Some(InteractTarget {
                            id: 955,
                            location: [0.0; 3],
                        }),
                    )
                    .unwrap()
                );
                assert_eq!(game.side_player_vehicle(lp), Some(955));
                assert!(!lp.common.pl.cooldowns.is_on_cooldown(&group));
            });
        },
    );
}
