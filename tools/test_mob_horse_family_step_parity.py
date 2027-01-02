#!/usr/bin/env python3
"""What every mount of the horse family does each tick, with and without AI: the slow heal, grazing, and each kind's own step.

The randoms of both games are set before each mob, so a heal or a bite of grass comes in the same tick or the draws differ.
A camel's brain takes seeds of its own when it is made: set once for a scene, the mobs after a camel would get other seeds.
The weather stands still: the tick it changes in differs from run to run in vanilla, and the change draws from the level's random, which camel brains draw from too.
"""
from itertools import count
from pathlib import Path
import sys

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "tools"))
import test_command_exec_parity as driver  # noqa: E402

KINDS = ("horse", "donkey", "mule", "skeleton_horse", "zombie_horse", "llama", "trader_llama", "camel", "camel_husk")
BODY = 'PersistenceRequired:1b,Silent:1b,attributes:[{id:"minecraft:max_health",base:20},{id:"minecraft:movement_speed",base:0.2}],Health:%sf,%s'
# One room per mob, so that none sees or pushes another: grass in the first row, stone in the second.
ROOMS = [(x, z) for z in (1, 9) for x in (1, 5, 9, 13)]

NUMBERS = count(1)


def run(label, *lines, **more):
    return [{"op": "cmd", "cmd": "/" + line, "label": label, **more} for line in lines]


def tick(n):
    return [{"op": "tick", "n": n}]


def quiet(*lines):
    return run("setup", *lines, record=False)


def scene(rooms):
    ops = quiet('setblock 8 198 7 command_block{auto:1b,Command:"kill @e[type=!player]"}') + tick(3)
    ops += quiet("setblock 8 198 7 air", "kill @e[type=!player]") + tick(25) + quiet("kill @e[type=!player]") + tick(20)
    ops += quiet("fill 0 199 0 15 204 15 stone strict", "fill 0 199 0 15 199 7 grass_block strict")
    ops += quiet(*(f"fill {x} 200 {z} {x + 1} 203 {z + 4} air strict" for x, z in rooms))
    return ops


def sync():
    """Seeds and entity ids no other mob of the run gets."""
    number = next(NUMBERS)
    return [{"op": "sync_randoms", "uniquifier": 5303 + 7919 * number, "entity_id": 5303000 + 100 * number, "level_seed": 5303 + number}]


def summon(kind, room, tag, health, data):
    x, z = room
    return sync() + quiet("summon %s %s.0 200 %s {Tags:[%s],%s}" % (kind, x + 1, z + 2.5, tag, BODY % (health, data)))


def look(label, tag, *fields):
    return run(label, *(f"data get entity @e[tag={tag},limit=1] {field}" for field in fields))


def long(kind, no_ai):
    """Grown and baby, half and full health, on grass and on stone, long enough for several heals and bites."""
    name = f"{kind} NoAI:{no_ai}"
    mobs = [(f"m{i}", room, health, age) for i, (room, (health, age)) in enumerate(zip(ROOMS, [(h, a) for h in (6, 20) for a in (0, -24000)] * 2))]
    ops = scene(ROOMS)
    for tag, room, health, age in mobs:
        ops += summon(kind, room, tag, health, f"Age:{age},NoAI:{no_ai}")
    for step in range(1, 13):
        ops += tick(150)
        for tag, (_, z), health, age in mobs:
            label = f"{name}, {'baby' if age else 'grown'}, health {health}, on {'grass' if z == 1 else 'stone'} +{step * 150}"
            ops += look(label, tag, "Health", "EatingHaystack", *(["Pos"] if no_ai == "0b" else []))
    return name, ops


def eating(kind, no_ai):
    """Loaded while it eats: a kind that grazes stands still and stops after 51 ticks, the others go on."""
    name = f"{kind} NoAI:{no_ai}, loaded eating"
    ops = scene(ROOMS[4:5]) + summon(kind, ROOMS[4], "m", 20, f"EatingHaystack:1b,NoAI:{no_ai}")
    for wait in (1, 49, 1, 1, 100):
        ops += tick(wait) + look(f"{name} +{wait}", "m", "EatingHaystack", "Pos")
    return name, ops


def perched(kind, no_ai):
    """A mount with a mob on its back never starts to graze; one on a slab over grass does. Tame, or it bolts with its rider."""
    name = f"{kind} NoAI:{no_ai}"
    x, z = ROOMS[1]
    ops = scene(ROOMS[:2]) + quiet(f"fill {x} 200 {z} {x + 1} 200 {z + 4} smooth_stone_slab strict")
    ops += summon(kind, ROOMS[0], "rode", 6, "Tame:1b,NoAI:%s,Passengers:[{id:silverfish,NoAI:1b,Silent:1b,PersistenceRequired:1b}]" % no_ai)
    ops += sync() + quiet("summon %s %s.0 200.5 %s {Tags:[slab],%s}" % (kind, x + 1, z + 2.5, BODY % (6, f"NoAI:{no_ai}")))
    for step in range(1, 31):
        ops += tick(40) + look(f"{name}, mob on its back +{step * 40}", "rode", "Health", "EatingHaystack")
        ops += look(f"{name}, on a slab over grass +{step * 40}", "slab", "Health", "EatingHaystack")
    return f"{name}, back and slab", ops


def own(kind, no_ai, data, fields):
    """The step only this kind has."""
    name = f"{kind} NoAI:{no_ai}, {data}"
    x, z = ROOMS[4]
    ops = scene(ROOMS[4:5])
    if "LastPoseTick" in data:
        ops += quiet(f"fill {x} 200 {z} {x + 1} 200 {z + 4} water strict")
    ops += sync() + quiet("summon %s %s.0 200 %s {Tags:[m],Silent:1b,NoAI:%s,%s}" % (kind, x + 1, z + 2.5, no_ai, data))
    for wait in (1, 1, 5, 5):
        ops += tick(wait) + run(f"{name} +{wait}", "execute if entity @e[tag=m]")
        ops += look(f"{name} +{wait}", "m", *fields)
        if "LastPoseTick" in data:
            ops += run(f"{name} +{wait}", f"execute positioned {x} 202 {z} if entity @e[tag=m,dx=1,dy=0,dz=4]")
    return name, ops


def brain(kind, no_ai):
    """A camel loaded with a saved brain makes its brain twice."""
    name = f"{kind} NoAI:{no_ai}, saved brain"
    ops = scene(ROOMS[4:5]) + summon(kind, ROOMS[4], "m", 6, "Brain:{memories:{}},NoAI:%s" % no_ai)
    for step in range(1, 31):
        ops += tick(40) + look(f"{name} +{step * 40}", "m", "Health", "EatingHaystack", *(["Pos"] if no_ai == "0b" else []))
    return name, ops


def changed(kind):
    """`/data` loads the camel again in place: its brain is made once more, unless the data has no `Brain`."""
    entity = "entity @e[tag=%s,limit=1]"
    commands = {"merged": f"data merge {entity} {{Health:5f}}", "modified": f"data modify {entity} Health set value 5f", "brainless": f"data remove {entity} Brain"}
    ops = scene(ROOMS[4:7])
    for room, tag in zip(ROOMS[4:7], commands):
        ops += summon(kind, room, tag, 6, "NoAI:1b")
    ops += tick(5) + quiet(*(command % tag for tag, command in commands.items()))
    for step in range(1, 31):
        ops += tick(40)
        for tag in commands:
            ops += look(f"{kind} {tag} +{step * 40}", tag, "Health", "EatingHaystack")
    return f"{kind} changed by /data", ops


def next_after(kind):
    """The mob made after `/data` changed a camel, or a horse, which has no brain: its random comes from the seeds the command left."""
    entity = "entity @e[tag=%s,limit=1]"
    second = ("modified", f"data modify {entity} Health set value 5f") if kind == "horse" else ("brainless", f"data remove {entity} Brain")
    commands = dict([("merged", f"data merge {entity} {{Health:5f}}"), second])
    ops = scene(ROOMS[4:8])
    for (tag, command), first, (x, z) in zip(commands.items(), ROOMS[4:6], ROOMS[6:8]):
        ops += summon(kind, first, tag, 6, "NoAI:1b") + quiet(command % tag)
        ops += quiet("summon horse %s.0 200 %s {Tags:[after_%s],%s}" % (x + 1, z + 2.5, tag, BODY % (6, "NoAI:1b")))
    for step in range(1, 31):
        ops += tick(40)
        for tag in commands:
            ops += look(f"the horse after a {kind} {tag} +{step * 40}", f"after_{tag}", "Health", "EatingHaystack")
    return f"the mob after a {kind} changed by /data", ops


def foal(kind):
    """A bred foal keeps going to its bred parent."""
    name = f"bred {kind}"
    x, z = ROOMS[4]
    ops = scene([]) + quiet(f"fill {x} 200 {z} {x + 12} 203 {z + 4} air strict")
    ops += summon(kind, (x + 10, z), "parent", 20, "Bred:1b,NoAI:1b") + summon(kind, (x, z), "m", 20, "Bred:1b,Age:-24000,NoAI:0b")
    for wait in (5, 10, 20, 20):
        ops += tick(wait) + look(f"{name} +{wait}", "m", "Pos")
    return name, ops


OWN = [("trader_llama", "DespawnDelay:8", ("DespawnDelay",)), ("skeleton_horse", "SkeletonTrap:1b,SkeletonTrapTime:17990", ("SkeletonTrapTime",)),
       ("camel", "PersistenceRequired:1b,LastPoseTick:-1L", ("Health",)), ("camel_husk", "PersistenceRequired:1b,LastPoseTick:-1L", ("Health",))]


def groups():
    out = [("start", quiet(
        "forceload add 0 0", "gamerule spawn_mobs false", "gamerule advance_time false", "gamerule advance_weather false", "gamerule random_tick_speed 0", "gamerule mob_griefing false",
        "difficulty normal", "time set midnight", "weather clear", "gamemode spectator @s", "tp @s 60 230 60") + [{"op": "wait_chunks", "chunks": [[0, 0]]}, {"op": "settle"}])]
    scenes = [(long, kind, no_ai) for no_ai in ("1b", "0b") for kind in KINDS] + [(eating, kind, no_ai) for no_ai in ("1b", "0b") for kind in KINDS]
    scenes += [(own, kind, no_ai, data, fields) for no_ai in ("1b", "0b") for kind, data, fields in OWN] + [(foal, kind) for kind in KINDS]
    scenes += [(perched, kind, no_ai) for no_ai in ("1b", "0b") for kind in KINDS]
    scenes += [(brain, kind, no_ai) for no_ai in ("1b", "0b") for kind in ("camel", "camel_husk")]
    scenes += [(changed, kind) for kind in ("camel", "camel_husk")]
    scenes += [(next_after, kind) for kind in ("camel", "camel_husk", "horse")]
    return out + [make(*rest) for make, *rest in scenes]


if __name__ == "__main__":
    driver.corpus_module.groups = groups
    raise SystemExit(driver.main())
