//! `/damage` on what hangs on a block: a filled frame loses its item, then breaks, and the rest breaks at once.
use crate::game::native_entity_refs::tests::{
    prepare_entity_ticking_neighborhood, with_resident_game,
};
use sunrise_core::position::ChunkPos;
use sunrise_gameplay_common::game::chat_common::ChatCommonGameExt1 as _;

type Game<'a> = crate::game::ServerGame<'a>;
type Turn = crate::game::server_side::ServerTurn;

/// The stored result of `command`.
fn run(game: &mut Game<'_>, lp: &mut Turn, command: &str) -> i32 {
    assert!(game.run_command(lp, "scoreboard players set r da -1"));
    let _ = game.run_command(
        lp,
        &format!("execute store result score r da run {command}"),
    );
    game.score
        .board
        .score("r", "da")
        .map_or(i32::MIN, |s| s.value)
}

#[test]
#[ignore = "daily"]
fn damage_breaks_what_hangs_on_a_block() {
    with_resident_game(|game| {
        game.with_turn(|game, lp| {
            game.set_allow_commands(true);
            game.build_registries();
            prepare_entity_ticking_neighborhood(game, lp, ChunkPos::new(0, 0));
            assert!(game.run_command(lp, "scoreboard objectives add da dummy"));
            assert!(game.run_command(lp, "fill 0 100 4 8 104 4 stone"));
            let one = "@e[tag=t,limit=1]";
            let held = "execute if entity @e[tag=t,nbt={Item:{}}]";
            let there = "execute if entity @e[tag=t]";
            for (kind, data, hits) in [
                // (the command after `damage`, its result, holds an item, is there)
                (
                    "item_frame",
                    "Facing:2b,Item:{id:\"stone\"}",
                    vec![("1", 1, 0, 1), ("1", 1, 0, 0)],
                ),
                (
                    "glow_item_frame",
                    "Facing:2b,Item:{id:\"stone\"}",
                    vec![("1 explosion", 1, 0, 0)],
                ),
                (
                    "item_frame",
                    "Facing:2b,Fixed:1b,Item:{id:\"stone\"}",
                    vec![("1", 0, 1, 1), ("1 out_of_world", 1, 0, 0)],
                ),
                (
                    "item_frame",
                    "Facing:2b,Invulnerable:1b,Item:{id:\"stone\"}",
                    vec![("1", 0, 1, 1)],
                ),
                (
                    "painting",
                    "facing:2b,variant:\"kebab\"",
                    vec![("1", 1, 0, 0)],
                ),
            ] {
                let summon = format!("summon {kind} 3 102 3 {{Tags:[t],{data}}}");
                assert!(game.run_command(lp, &summon), "{summon}");
                for (hit, result, item, left) in hits {
                    let hurt = run(game, lp, &format!("damage {one} {hit}"));
                    // A test that finds nothing stores 0.
                    let seen = (hurt, run(game, lp, held), run(game, lp, there));
                    assert_eq!(seen, (result, item, left), "{summon}: {hit}");
                }
                let _ = game.run_command(lp, "kill @e[tag=t]");
            }
        });
    });
}
