#!/usr/bin/env python3
"""How fast a mob flees while the threat itself moves: by the distance between them now.

Each mob flees over an open floor. The threat then jumps far away, dies or keeps close, and the fleeing mob's place is
read each tick.
"""
from pathlib import Path
import sys

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "tools"))
import test_command_exec_parity as driver  # noqa: E402

PAIRS = [("creeper", "cat", ""), ("creeper", "ocelot", ""), ("skeleton", "wolf", ""), ("fox", "polar_bear", ""), ("fox", "wolf", ""),
         ("rabbit", "wolf", ""), ("spider", "armadillo", "")]
KILL = 'setblock 0 198 5 command_block{auto:1b,Command:"kill @e[type=!player]"}'


def run(label, *lines, **more):
    return [{"op": "cmd", "cmd": "/" + line, "label": label, **more} for line in lines]


def tick(n):
    return [{"op": "tick", "n": n}]


def quiet(*lines):
    return run("setup", *lines, record=False)


def groups():
    out = [("start", quiet(
        "forceload add 0 0 48 48", "gamerule spawn_mobs false", "gamerule advance_time false", "gamerule mob_griefing false", "time set midnight",
        "difficulty normal", "gamemode spectator @s", "tp @s 32 240 32") + [{"op": "wait_chunks", "chunks": [[x, z] for x in range(4) for z in range(4)]}, {"op": "settle"}])]
    number = 0
    for runner, threat, data in PAIRS:
        for name, follow in (("stays", None), ("leaves", "execute as @e[tag=threat] at @s run tp @s ~ ~30 ~"),
                             ("dies", "execute as @e[tag=threat] run data merge entity @s {Health:0f}"),
                             ("follows", "execute as @e[tag=runner] at @s run tp @e[tag=threat] ~-4 200 ~")):
            number += 1
            label = f"{runner} from {threat}, which {name}"
            ops = quiet(KILL) + tick(3) + quiet("setblock 0 198 5 air", "kill @e[type=!player]") + tick(25) + quiet("kill @e[type=!player]") + tick(2)
            ops += quiet("fill 0 199 0 63 199 63 stone strict", "fill 0 200 0 63 203 63 air strict")
            ops += [{"op": "sync_randoms", "uniquifier": 7211 + 7919 * number, "entity_id": 7211000 + 1000 * number, "level_seed": 7211 + number}]
            ops += quiet("summon %s 30.5 200 30.5 {Tags:[runner],PersistenceRequired:1b%s}" % (runner, data),
                         "summon %s 26.5 200 30.5 {Tags:[threat],NoAI:1b,PersistenceRequired:1b}" % threat)
            for i in range(60):
                ops += tick(1) + run(f"{label} +{i}", *(f"data get entity @e[tag=runner,limit=1] Pos[{a}] 1000" for a in (0, 2)))
                if follow and (i == 8 or name == "follows" and i > 8):
                    ops += quiet(follow)
            out.append((label, ops))
    return out


if __name__ == "__main__":
    driver.corpus_module.groups = groups
    raise SystemExit(driver.main())
