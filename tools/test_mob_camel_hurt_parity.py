#!/usr/bin/env python3
"""A camel that is hit is on its feet at once: its `LastPoseTick`, counted from the clock, right after each kind of hit."""
from pathlib import Path
import sys

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "tools"))
import test_command_exec_parity as driver  # noqa: E402

CAMEL = "@e[tag=it,limit=1]"
KILL = 'setblock 0 198 5 command_block{auto:1b,Command:"kill @e[type=!player]"}'
# What is done to the sitting camel, one step after the other.
HITS = {
    "a hit": ["damage {} 1 generic"],
    "a mob's hit": ["damage {} 1 mob_attack by @e[tag=other,limit=1]"],
    "fall": ["damage {} 1 fall"],
    "nothing left of the damage": ["effect give {} resistance 10 4", "damage {} 1 generic"],
    "no damage": ["damage {} 0 generic"],
    "invulnerable": ["damage {} 1 generic"],
    "fire with fire resistance": ["effect give {} fire_resistance 10", "damage {} 1 on_fire"],
    "absorbed": ["effect give {} absorption 10 4", "damage {} 1 generic"],
    "a second hit no stronger": ["damage {} 2 generic", "data merge entity {} {{LastPoseTick:-1L}}", "damage {} 2 generic"],
    "a second hit stronger": ["damage {} 2 generic", "data merge entity {} {{LastPoseTick:-1L}}", "damage {} 3 generic"],
    "the last hit": ["damage {} 1000 generic"],
}


def run(label, *lines, **more):
    return [{"op": "cmd", "cmd": "/" + line, "label": label, **more} for line in lines]


def tick(n):
    return [{"op": "tick", "n": n}]


def quiet(*lines):
    return run("setup", *lines, record=False)


def tall(label):
    """Whether its box reaches two blocks up, as a standing camel's does."""
    return run(label, "execute positioned 4 202 4 if entity @e[tag=it,dx=0,dy=0,dz=0]")


def when(label):
    """How long ago the pose changed; a sitting camel's tick is negative."""
    ops = quiet("scoreboard players set pose n -99999", f"execute store result score pose n run data get entity {CAMEL} LastPoseTick",
                "execute store result score now n run time query gametime")
    return ops + run(label, "execute if score pose n matches 0.. run scoreboard players operation pose n -= now n", "scoreboard players get pose n")


def pose(label):
    return when(label) + tall(label)


def groups():
    out = [("start", quiet(
        "forceload add 0 0", "scoreboard objectives add n dummy", "gamerule spawn_mobs false", "gamerule advance_time false", "difficulty normal",
        "time set noon", "gamemode spectator @s", "tp @s 4.5 230 40") + [{"op": "wait_chunks", "chunks": [[0, 0]]}, {"op": "settle"}] + tick(100))]
    for kind in ("camel", "camel_husk"):
        for data in ("NoAI:1b,", "NoAI:1b,Age:-24000,"):
            for name, steps in HITS.items():
                label = f"{kind} {{{data}}} {name}"
                ops = quiet(KILL) + tick(3) + quiet("setblock 0 198 5 air", "kill @e[type=!player]") + tick(25) + quiet("kill @e[type=!player]") + tick(2)
                ops += quiet("fill 0 199 0 8 205 8 glass strict", "fill 1 200 1 7 204 7 air strict",
                             "summon %s 4.5 200 4.5 {Tags:[it],PersistenceRequired:1b,%sLastPoseTick:-1L}" % (kind, data + ("Invulnerable:1b," if name == "invulnerable" else "")),
                             "summon pig 1.5 200 1.5 {Tags:[other],NoAI:1b}") + tick(5) + pose(label + ", before")
                # The tick of a camel that `data merge` sat down again, or that is dead, says nothing about the hit.
                look = tall if name in ("a second hit no stronger", "the last hit") else pose
                for step in steps:
                    after = f"{label}, after {step.split()[0]}"
                    ops += run(label, step.format(CAMEL)) + (tall if step.startswith("data") else look)(after)
                ops += tick(1) + look(label + " +1")
                out.append((label, ops))
    return out + [air(*case) for case in AIR] + [early(*case) for case in EARLY] + [asleep(*case) for case in ASLEEP] + [awake(i, *case) for i, case in enumerate(AWAKE)]


# A sitting camel in the air grows around its middle, and stays clear of the floor (its top is at 200) and the ceiling (at 205).
AIR = [(kind, data, name, y, hit) for kind in ("camel", "camel_husk") for data in ("", "Age:-24000,") for name, y, hit in (
    ("in the air", 202.0, "damage {} 1 generic"), ("in the air, pushed", 202.0, "damage {} 1 mob_attack by @e[tag=other,limit=1]"),
    ("just above the floor", 200.3, "damage {} 1 generic"), ("just below the ceiling", 203.9, "damage {} 1 generic"),
    ("across a section", 208.4, "damage {} 1 generic"), ("in the air, no damage", 202.0, "damage {} 0 generic"), ("falling", 203.5, "damage {} 1 generic"))]
EARLY = [(kind, data, name) for kind in ("camel", "camel_husk") for data in ("", "Age:-24000,") for name in (
    "a command block", "fangs that tick before it", "fangs that tick after it")]


def scene(kind, data, y, first="", last=""):
    ops = quiet(KILL) + tick(3) + quiet("setblock 0 198 5 air", "kill @e[type=!player]") + tick(25) + quiet("kill @e[type=!player]") + tick(20)
    ops += quiet("fill 0 199 0 8 205 8 glass strict", "fill 1 200 1 7 204 7 air strict", *([first] if first else []),
                 "summon %s 4.5 %s 4.5 {Tags:[it],PersistenceRequired:1b,%sLastPoseTick:-1L}" % (kind, y, data), *([last] if last else []))
    return ops


def place(label):
    return run(label, f"data get entity {CAMEL} Pos", f"data get entity {CAMEL} Motion")


def air(kind, data, name, y, hit):
    label = f"{kind} {{{data}}} {name}"
    still = "" if name == "falling" else "NoAI:1b,NoGravity:1b,"
    ops = scene(kind, data + still, y, last="summon pig 1.5 200 1.5 {Tags:[other],NoAI:1b}")
    ops += tick(2) + place(label + ", before") + run(label, hit.format(CAMEL)) + place(label + ", after") + pose(label + ", after")
    return label, ops + (tick(1) + place(label + " +1") if still else [])


def early(kind, data, name):
    label = f"{kind} {{{data}}} hit by {name}"
    fangs = "summon evoker_fangs 4.5 200 4.5 {Warmup:3}"
    ops = scene(kind, data + "NoAI:1b,", 200, fangs if "before" in name else "", fangs if "after" in name else "") + tick(2)
    if "block" in name:
        ops += quiet('setblock 0 198 6 command_block{auto:1b,Command:"damage %s 1 generic"}' % CAMEL)
    if "fangs" in name:
        ops += tick(6)
    for i in range(4):
        ops += tick(1) + pose(f"{label} +{i}")
    return label, ops + quiet("setblock 0 198 6 air")


# In the chunk beside the forced one the level's time goes on and the camel does not tick.
ASLEEP = [(kind, data, hit) for kind in ("camel", "camel_husk") for data in ("", "Age:-24000,") for hit in (False, True)]


def asleep(kind, data, hit):
    label = f"{kind} {{{data}}} that does not tick, {'hit' if hit else 'left alone'}"
    ops = quiet("tp @s 4.5 230 4000") + scene(kind, data + "NoAI:1b,", 200) + tick(3) + quiet(f"tp {CAMEL} 20.5 200 4.5") + tick(20) + when(label)
    ops += run(label, f"data get entity {CAMEL} Pos") + (run(label, f"damage {CAMEL} 1 generic") if hit else []) + when(label + ", after") + tick(20)
    ops += when(label + " +20") + quiet(f"tp {CAMEL} 4.5 200 4.5") + tick(5) + when(label + ", ticking again") + tall(label + ", ticking again")
    return label, ops + quiet("tp @s 4.5 230 40")


# With AI, sitting long enough to be done with it: each tick after the hit.
AWAKE = [(kind, data, hit) for kind in ("camel", "camel_husk") for data in ("", "Age:-24000,") for hit in (
    "damage {} 1 generic", "damage {} 1 mob_attack by @e[tag=other,limit=1]", "damage {} 0 generic")]


def awake(number, kind, data, hit):
    label = f"{kind} {{{data}}} with AI, {hit.format('it')}"
    seeds = {"op": "sync_randoms", "uniquifier": 9901 + 7919 * number, "entity_id": 9901000 + 100 * number, "level_seed": 9901 + number}
    ops = scene(kind, "NoAI:1b,", 200) + quiet(f"kill {CAMEL}") + tick(25) + quiet("time set 6000") + [seeds]
    ops += quiet("summon pig 1.5 200 1.5 {Tags:[other],NoAI:1b}", "summon %s 4.5 200 4.5 {Tags:[it],PersistenceRequired:1b,%sLastPoseTick:-1L}" % (kind, data))
    ops += tick(3) + pose(label + ", before") + run(label, hit.format(CAMEL)) + pose(label + ", after")
    for i in range(1, 26):
        ops += tick(1) + pose(f"{label} +{i}") + place(f"{label} +{i}")
    return label, ops


if __name__ == "__main__":
    driver.corpus_module.groups = groups
    raise SystemExit(driver.main())
