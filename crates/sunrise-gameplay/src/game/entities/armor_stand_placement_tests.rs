//! `ArmorStandItem.useOn` and `EndCrystalItem.useOn` where an entity of any kind stands in the way.
use super::*;
use crate::game::native_entity_refs::tests::{prepare_entity_ticking_neighborhood, with_game_at};
use sunrise_core::position::ChunkPos;
use sunrise_gameplay_common::game::chat_common::ChatCommonGameExt1 as _;
use sunrise_gameplay_common::game::dragon_common::DragonCommonGameExt1 as _;

#[test]
#[ignore = "daily"]
fn any_entity_in_its_box_refuses_an_armor_stand_and_a_crystal() {
    let root = crate::prepared_test_root::prepared_root(&[
        sunrise_core::prepared_test_support::SERVER_INPUTS,
        sunrise_core::prepared_test_support::WORLDGEN_INPUTS,
    ]);
    with_game_at(root, |game| {
        game.options.dedicated = Some(Vec::new());
        game.with_turn(|game, lp| {
            prepare_entity_ticking_neighborhood(game, lp, ChunkPos::new(0, 0));
            game.build_registries();
            for command in ["forceload add 0 0", "setblock 4 200 4 obsidian"] {
                assert!(game.as_console(lp, |g, lp| g.run_command(lp, command)));
            }
            let fits = |game: &ServerGame<'_>, lp: &ServerTurn| {
                let hit = sunrise_gameplay_common::hit::Hit {
                    pos: [4, 200, 4],
                    face: [0, 1, 0],
                    point: [4.5, 201.0, 4.5],
                    inside: false,
                };
                let stack = sunrise_items::items::ItemStack::new("minecraft:armor_stand", 1);
                let stand = (game.common).armor_stand_spawn(&lp.common, &hit, &stack, |room| {
                    game.server_entity_in(lp, room)
                });
                (stand.is_some(), game.end_crystal_fits(lp, hit.pos))
            };
            assert_eq!(fits(game, lp), (true, true), "nothing there");
            for (kind, nbt) in [
                ("item", r#"{Item:{id:"minecraft:stone",count:1}}"#),
                ("pig", "{}"),
                ("armor_stand", "{}"),
                ("arrow", "{}"),
                ("experience_orb", "{}"),
                ("oak_boat", "{}"),
                ("minecart", "{}"),
                ("tnt", "{}"),
                ("end_crystal", "{}"),
                ("marker", "{}"),
                ("item_display", "{}"),
                ("interaction", "{}"),
                ("area_effect_cloud", "{Radius:0.5f}"),
            ] {
                // Beside the block, then in it.
                for (x, free) in [(7.5, true), (4.5, false)] {
                    let id = format!("minecraft:{kind}");
                    game.summon_with_nbt(lp, &id, [x, 201.5, 4.5], nbt)
                        .unwrap()
                        .unwrap_or_else(|| panic!("no {kind}"));
                    assert_eq!(fits(game, lp), (free, free), "{kind} at {x}");
                }
                let away = "tp @e 4.5 260 4.5";
                assert!(game.as_console(lp, |g, lp| g.run_command(lp, away)));
                assert_eq!(fits(game, lp), (true, true), "after the {kind}");
            }
        });
    });
}
