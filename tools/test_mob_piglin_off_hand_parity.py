#!/usr/bin/env python3
"""What a piglin does with its off hand: a loaded `admiring_item` memory runs on, and an item without one is dealt with at once.

Each piglin is summoned from a whole saved entity in a glass cell, and its hands, inventory, drop chances and memories
are read tick by tick. What a barter gives is random, so only whether something was thrown is compared.
"""
from pathlib import Path
import sys

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "tools"))
import test_command_exec_parity as driver  # noqa: E402

CLEAR = 'setblock 0 198 5 command_block{auto:1b,Command:"kill @e[type=!player]"}'
FIELDS = ("equipment", "Inventory", "drop_chances.mainhand", "drop_chances.offhand", "drop_chances.head", "PersistenceRequired", "CannotHunt")
MEMORIES = ("admiring_item", "admiring_disabled")
FULL = "Inventory:[" + ",".join(f'{{id:"minecraft:{i}",count:64}}' for i in (
    "stone", "dirt", "oak_log", "sand", "gravel", "clay", "andesite", "granite")) + "]"
CROSSBOW = 'mainhand:{id:"minecraft:crossbow",count:1}'


def run(label, *lines):
    return [{"op": "cmd", "cmd": "/" + line, "label": label} for line in lines]


def look(label, piglin, memories):
    out = run(label, *(f"data get entity {piglin} {field}" for field in FIELDS))
    out += run(label, *(f'data get entity {piglin} Brain.memories."minecraft:{name}"' for name in memories))
    # Whether an item lies in the cell. What fits in the inventory leaves an empty stack there for a tick in vanilla,
    # which Sunrise doesn't drop.
    return out + run(label, f"execute at {piglin} as @e[type=item,distance=..4,limit=1] if items entity @s contents * "
                     "run scoreboard players set #thrown t 1")


def stack(item, count=1, components=""):
    return f'{{id:"minecraft:{item}",count:{count}{",components:{" + components + "}" if components else ""}}}'


def memory(name, ttl="", value="1b"):
    return f'"minecraft:{name}":{{value:{value}{",ttl:" + ttl if ttl else ""}}}'


def scene(number, label, off="", hands="", memories="", more="", kind="piglin", then=(), dropped="", away=0, rules=()):
    """`away`: how far along a corridor the dropped item lies."""
    piglin = f"@e[tag=s{number},limit=1]"
    # A brute has no such memories, and the tick a walking piglin reaches the gold is not compared.
    seen = MEMORIES if kind == "piglin" and (rules or not away) else ()
    # What the main hand held is always dropped when it is replaced: the chance is random otherwise.
    more = ",".join(part for part in (more, "drop_chances:{mainhand:2.0f}" if hands else "") if part)
    equipment = ",".join(part for part in (hands, "offhand:" + off if off else "") if part)
    entity = ("{Tags:[s%d],IsImmuneToZombification:1b,CanPickUpLoot:%db,equipment:{%s},Brain:{memories:{%s}}%s}"
              % (number, bool(dropped), equipment, memories, "," + more if more else ""))
    ops = run(label, CLEAR) + [{"op": "tick", "n": 3}]
    ops += run(label, "setblock 0 198 5 air", "fill 0 199 0 2 203 2 glass", "fill 1 200 1 1 202 1 air")
    if away:
        ops += run(label, "fill 2 199 0 8 203 2 glass", "fill 1 200 1 7 202 1 air")
    ops += run(label, *(f"gamerule {rule} false" for rule in rules))
    ops += [{"op": "sync_randoms", "uniquifier": 911 + 7919 * number, "entity_id": 911000 + 1000 * number, "level_seed": 911 + number}]
    ops += run(label, f"summon {kind} 1.5 200 1.5 {entity}") + look(label + " +0", piglin, seen)
    if dropped:
        ops += run(label, "summon item %s 200 1.5 {Item:%s}" % (1.5 + away, dropped))
    for step in then or (1, 1, 8, 28, 1, 1, 1, 1):
        ops += [{"op": "tick", "n": step}] if isinstance(step, int) else run(label, step % piglin if "%s" in step else step)
        ops += look(f"{label} {step}", piglin, seen)
    return label, ops + run(label, *(f"gamerule {rule} true" for rule in rules))


def cases():
    admiring = memory("admiring_item", "40L")
    ingot = stack("gold_ingot")
    baby = "IsBaby:1b"
    for age, more in (("adult", ""), ("baby", baby)):
        yield dict(label=f"{age} admires an ingot", off=ingot, memories=admiring, more=more)
        yield dict(label=f"{age} admires a golden sword", off=stack("golden_sword"), memories=admiring, more=more)
        yield dict(label=f"{age} admires with a crossbow", off=ingot, hands=CROSSBOW, memories=admiring, more=more)
        yield dict(label=f"{age} admires a stick", off=stack("stick"), memories=admiring, more=more)
        yield dict(label=f"{age} admires a shield", off=stack("shield"), memories=admiring, more=more)
        for item in ("gold_ingot", "golden_sword", "golden_helmet", "stick", "shield", "gold_nugget", "porkchop"):
            yield dict(label=f"{age} {item} without the memory", off=stack(item), more=more, then=(1, 1, 5))
            yield dict(label=f"{age} {item} without the memory, crossbow", off=stack(item), hands=CROSSBOW, more=more, then=(1, 1, 5))
        for item in ("gold_ingot", "stick", "gold_nugget", "gold_block"):
            yield dict(label=f"{age} five {item}", off=stack(item, 5), more=more, then=(1, 1, 5))
            yield dict(label=f"{age} five {item}, crossbow", off=stack(item, 5), hands=CROSSBOW, more=more, then=(1, 1, 5))
        yield dict(label=f"{age} full inventory, gold block", off=stack("gold_block"), hands=CROSSBOW, memories=admiring,
                   more=FULL + ("," + more if more else ""))
        for item in ("gold_nugget", "stick", "gold_block"):
            for hands in ("", CROSSBOW):
                yield dict(label=f"{age} picks up five {item} {hands[:8]}", hands=hands, more=more, then=(400,), dropped=stack(item, 5))
        blocks = '"minecraft:blocks_attacks":{}'
        yield dict(label=f"{age} stick that blocks", off=stack("stick", 1, blocks), more=more, then=(1, 1, 5))
        yield dict(label=f"{age} shield that does not block", off=stack("shield", 1, '"!minecraft:blocks_attacks":{}'), more=more, then=(1, 1, 5))
    for ttl in ("", "0L", "1L", "5", "9223372036854775807L"):
        yield dict(label=f"time left [{ttl}]", off=ingot, memories=memory("admiring_item", ttl), then=(1, 1, 1, 3, 1, 1))
        yield dict(label=f"disabled, time left [{ttl}]", memories=memory("admiring_disabled", ttl), then=(1, 1, 1, 3, 1, 1))
    yield dict(label="value a string", off=ingot, memories=memory("admiring_item", "5L", '"yes"'), then=(1, 5, 1))
    yield dict(label="both memories", off=ingot, memories=admiring + "," + memory("admiring_disabled", "20L"))
    yield dict(label="only seen", memories=admiring, then=(3, 60))
    yield dict(label="without AI", off=ingot, memories=admiring, more="NoAI:1b", then=(5, 60))
    yield dict(label="only seen, without AI", memories=admiring, more="NoAI:1b", then=(1, 5, 60))
    yield dict(label="without AI or memory", off=ingot, more="NoAI:1b", then=(5,))
    for item in ("gold_ingot", "shield", "stick"):
        yield dict(label=f"brute {item}", off=stack(item), kind="piglin_brute", memories=admiring, then=(1, 60))
        yield dict(label=f"brute {item} without the memory", off=stack(item), kind="piglin_brute", then=(1, 60))
    # A memory beside an item that is not loved is of gold still to be fetched: the piglin walks to it.
    for item in ("", "shield", "stick", "gold_ingot"):
        off = stack(item) if item else ""
        yield dict(label=f"holds [{item}], gold three blocks away", off=off, memories=admiring, dropped=ingot, away=3, then=(2, 38))
        yield dict(label=f"holds [{item}], no griefing", off=off, memories=admiring, dropped=ingot, away=3, rules=("mob_griefing",),
                   then=(3, 5, 30, 5))
    yield dict(label="merged memory", off=ingot, memories=admiring, then=(
        10, "data merge entity %s {Brain:{memories:{" + memory("admiring_item", "9L") + "}}}", 8, 1, 1, 1))


def groups():
    start = run("start", "scoreboard objectives add t dummy", "forceload add 0 0", "gamerule spawn_mobs false", "difficulty normal", "time set noon",
                "fill -1 199 -1 9 204 6 air", "gamemode spectator @s", "tp @s 5 203 5")
    out = [("start", start + [{"op": "wait_chunks", "chunks": [[0, 0]]}, {"op": "settle"}])]
    return out + [scene(number, **case) for number, case in enumerate(cases())]


if __name__ == "__main__":
    driver.corpus_module.groups = groups
    raise SystemExit(driver.main())
