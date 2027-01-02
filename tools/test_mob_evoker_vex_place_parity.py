#!/usr/bin/env python3
"""Where the vexes of an evoker appear: each at the middle of its block's floor, facing south.

Command blocks look at every new vex before it moves. When the evoker casts is random, so only the places are compared.
"""
from pathlib import Path
import sys

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "tools"))
import test_command_exec_parity as driver  # noqa: E402

NEW = "@e[type=vex,tag=!seen]"
CHAIN = [f"execute as {NEW} at @s align xyz positioned ~.5 ~ ~.5 if entity @s[distance=..0.001] run tag @s add middle",
         f"execute as {NEW} at @s align xyz if entity @s[distance=..0.001] run tag @s add corner",
         f"tag @e[type=vex,tag=!seen,y_rotation=0] add south", f"tag {NEW} add seen"]


def run(label, *lines, **more):
    return [{"op": "cmd", "cmd": "/" + line, "label": label, **more} for line in lines]


def groups():
    ops = run("setup", "forceload add 0 0", "gamerule spawn_mobs false", "gamerule mob_griefing false", "gamerule advance_time false", "time set midnight",
              "difficulty normal", "gamemode spectator @s", "tp @s 8.5 230 60", record=False)
    ops += [{"op": "wait_chunks", "chunks": [[0, 0]]}, {"op": "settle"}]
    ops += run("setup", "fill 0 199 0 15 206 15 glass strict", "fill 1 200 1 14 205 14 air strict",
               *["setblock %d 196 0 %s[facing=east]{auto:1b,Command:\"%s\"}" % (
                   i, "chain_command_block" if i else "repeating_command_block", line) for i, line in enumerate(CHAIN)],
               "summon evoker 4.3 200 4.7 {Tags:[evoker],PersistenceRequired:1b}",
               "summon iron_golem 11.5 200 11.5 {NoAI:1b,attributes:[{id:\"minecraft:max_health\",base:1024}],Health:1024f}", record=False)
    ops += [{"op": "tick", "n": 1200}]
    ops += run("cast", "execute store result score all n if entity @e[tag=seen]", record=False)
    ops += run("cast", "execute if entity @e[tag=seen,tag=middle]", record=False, trace=True)
    ops += run("cast", "execute if entity @e[tag=middle,limit=1]", "execute unless entity @e[tag=corner]", "execute unless entity @e[tag=seen,tag=!middle]",
               "execute unless entity @e[tag=seen,tag=!south]")
    return [("evoker", ops)]


if __name__ == "__main__":
    driver.corpus_module.groups = groups
    raise SystemExit(driver.main())
