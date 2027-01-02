#!/usr/bin/env python3
"""A monster near a bed keeps a player from sleeping there: how near, measured from what, and which monsters.

The player clicks from several places round the bed, so a check from the player and one from the bed part ways.
"""
from pathlib import Path
import sys

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "tools"))
import test_command_exec_parity as driver  # noqa: E402

HEAD = (8, 200, 8)
STEP = {"north": (0, -1), "south": (0, 1), "east": (1, 0), "west": (-1, 0)}


def run(label, *lines, **more):
    return [{"op": "cmd", "cmd": "/" + line, "label": label, **more} for line in lines]


def tick(n):
    return [{"op": "tick", "n": n}]


def foot(facing):
    return (HEAD[0] - STEP[facing][0], HEAD[1], HEAD[2] - STEP[facing][1])


def at(pos):
    return "%d %d %d" % tuple(pos)


def scene(label, lines, facing="north", part="foot", stand=(8.5, 200, 10.5), before=(), wait=0):
    """A new bed, the lines, and one click; the bed is occupied when the player lies in it."""
    low = foot(facing)
    ops = run(label, f"setblock {at(HEAD)} air", f"setblock {at(low)} air") + run(label, "kill @e[type=!player]", record=False)
    ops += run(label, f"tp @s {stand[0]} {stand[1]} {stand[2]} 180 0")
    # The dead stay for 20 ticks.
    ops += tick(22) + run(label, "kill @e[type=!player]", record=False)
    ops += run(label, f"setblock {at(low)} red_bed[facing={facing},part=foot]", f"setblock {at(HEAD)} red_bed[facing={facing},part=head]")
    ops += run(label, *lines, *before) + (tick(wait) if wait else [])
    ops += [{"op": "use_block", "pos": list(HEAD if part == "head" else low), "face": 1}]
    return ops + run(label, f"execute if block {at(HEAD)} red_bed[occupied=true]", f"execute if block {at(low)} red_bed[occupied=true]",
                     "data get entity @s Pos", "data get entity @s respawn")


def mob(kind, x, y, z, extra=""):
    return "summon %s %.4f %.4f %.4f {Tags:[m],NoAI:1b,NoGravity:1b,PersistenceRequired:1b%s}" % (kind, x, y, z, extra)


def groups():
    out = [("start", run(
        "start", "forceload add -16 -16 31 31", "gamerule spawn_mobs false", "gamerule mob_drops false", "difficulty normal", "time set midnight",
        "gamerule advance_time false", "gamerule advance_weather false", "fill -4 199 -4 20 199 20 stone", "fill -4 200 -4 20 213 20 air",
        "gamemode survival @s", "effect give @s resistance infinite 5 true",
    ) + [{"op": "wait_chunks", "chunks": [[x, z] for x in range(-1, 2) for z in range(-1, 2)]}, {"op": "settle"}])]
    size = {"zombie": (0.6, 1.95), "spider": (1.4, 0.9), "silverfish": (0.4, 0.3), "ravager": (1.95, 2.2), "enderman": (0.6, 2.9)}
    cx, cy, cz = HEAD[0] + 0.5, HEAD[1], HEAD[2] + 0.5
    for kind, (wide, tall) in size.items():
        ops = []
        for by in (-0.35, -0.02, 0.02, 0.35):
            near = 8 + wide / 2 + by
            spots = {"east": (cx + near, cy, cz), "west": (cx - near, cy, cz), "south": (cx, cy, cz + near), "north": (cx, cy, cz - near),
                     "corner": (cx + near, cy, cz + near), "above": (cx, cy + 5 + by, cz), "below": (cx, cy - 5 - tall - by, cz)}
            for name, spot in spots.items():
                ops += scene(f"{kind} {name} {by}", [mob(kind, *spot)])
        out.append((f"edges {kind}", ops))
    # The same edges with the player on each side, the bed turned and either half clicked.
    ops = []
    for facing in STEP:
        for stand in ((5.7, 200, 8.5), (11.3, 200, 8.5), (8.5, 200, 5.7), (11.3, 200, 11.3)):
            for part in ("head", "foot"):
                for name, spot in (("east", (cx + 8.2, cy, cz)), ("east out", (cx + 8.4, cy, cz)), ("north", (cx, cy, cz - 8.2)), ("north out", (cx, cy, cz - 8.4)),
                                   ("above", (cx, cy + 4.9, cz)), ("above out", (cx, cy + 5.1, cz))):
                    ops += scene(f"{facing} {stand} {part} {name}", [mob("zombie", *spot)], facing, part, stand)
    out.append(("sides", ops))
    ops = []
    for kind in ("zombie", "zombified_piglin", "piglin", "piglin_brute", "hoglin", "zoglin", "slime", "magma_cube", "ghast", "phantom", "shulker", "vex", "warden",
                 "creeper", "guardian", "witch", "wither", "giant", "breeze", "creaking", "endermite", "blaze", "drowned", "pillager", "zombie_horse", "bee", "cow",
                 "armor_stand"):
        ops += scene(kind, [mob(kind, 12.5, 200, 8.5)])
    for mode in ("creative", "adventure", "survival"):
        ops += run(mode, f"gamemode {mode} @s") + scene(mode, [mob("zombie", 12.5, 200, 8.5)])
    ops += scene("nobody", [])
    # Tall ones whose feet are in a section too low to be looked at, and one just high enough.
    # They reach their size in their first tick.
    for kind, scale, low in (("giant", 2, 174), ("zombie", 10, 175.8)):
        for y in (low, 176.5):
            ops += scene(f"{kind} x{scale} from {y}", [mob(kind, 8.5, y, 8.5, ',attributes:[{id:"minecraft:scale",base:%d}]' % scale)], wait=2)
    out.append(("kinds", ops))
    # A dying monster is still there until its body goes.
    ops = []
    for kind in ("zombie", "spider", "silverfish"):
        for wait in (0, 1, 10, 19, 20, 21):
            ops += scene(f"dying {kind} {wait}", [mob(kind, 12.5, 200, 8.5)], before=("kill @e[tag=m]",), wait=wait)
    out.append(("dying", ops))
    # A zombified piglin counts only while it is angry at this player.
    ops = []
    me = "data modify entity @e[tag=m,limit=1] angry_at set from entity @s UUID"
    other = "data modify entity @e[tag=m,limit=1] angry_at set from entity @e[tag=c,limit=1] UUID"
    until = "data modify entity @e[tag=m,limit=1] anger_end_time set value %sL"
    cow = "summon cow 14.5 200 8.5 {Tags:[c],NoAI:1b}"
    cases = {
        "calm": [], "at me": [until % 99999999, me], "at me, no end": [me], "at me, over": [until % 1, me], "at a cow": [cow, until % 99999999, other],
        "at nobody": [until % 99999999],
    }
    for rule in ("false", "true"):
        ops += run(rule, f"gamerule universal_anger {rule}")
        for name, lines in cases.items():
            for wait in (0, 2):
                ops += scene(f"{name} {rule} {wait}", [mob("zombified_piglin", 12.5, 200, 8.5)], before=lines, wait=wait)
    ops += run("end", "gamerule universal_anger false")
    # Peaceful takes them away only in the next tick; the click comes before it.
    for kind in ("zombified_piglin", "zombie"):
        ops += scene(f"{kind}, just peaceful", [mob(kind, 12.5, 200, 8.5)], before=cases["at me"] * (kind != "zombie") + ["difficulty peaceful"])
        ops += run("end", "difficulty normal")
    out.append(("angry piglin", ops))
    return out


if __name__ == "__main__":
    driver.corpus_module.groups = groups
    raise SystemExit(driver.main())
