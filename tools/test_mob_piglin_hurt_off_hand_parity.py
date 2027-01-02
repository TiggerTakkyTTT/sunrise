#!/usr/bin/env python3
"""A hit on a piglin that holds something in its off hand: what goes, what stays and what it remembers.

Each piglin stands in a glass cell and is hurt once by `/damage`, by a player, by a mob or by nothing. Its hands,
inventory and drop chances are read before the hit, right after it and a few ticks later. What a hurt
piglin is angry at is not compared here.
"""
from pathlib import Path
import sys

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "tools"))
import test_command_exec_parity as driver  # noqa: E402

OTHER = "@e[tag=other,limit=1]"
CLEAR = 'setblock 0 198 5 command_block{auto:1b,Command:"kill @e[type=!player]"}'
FIELDS = ("equipment", "Inventory", "drop_chances.mainhand", "drop_chances.offhand", "drop_chances.head", "PersistenceRequired", "Health")
FULL = "Inventory:[" + ",".join(f'{{id:"minecraft:{i}",count:64}}' for i in (
    "stone", "dirt", "oak_log", "sand", "gravel", "clay", "andesite", "granite")) + "]"
CROSSBOW = '{id:"minecraft:crossbow",count:1}'
ADMIRING = '"minecraft:admiring_item":{value:1b,ttl:100L}'


def run(label, *lines):
    return [{"op": "cmd", "cmd": "/" + line, "label": label} for line in lines]


def look(label, piglin):
    out = run(label, *(f"data get entity {piglin} {field}" for field in FIELDS))
    # Whether an item lies in the cell. What fits in the inventory leaves an empty stack there for a tick in vanilla,
    # which Sunrise doesn't drop.
    return out + run(label, f"execute at {piglin} as @e[type=item,distance=..4,limit=1] if items entity @s contents * "
                     "run scoreboard players set #thrown t 1")


def stack(item, count=1, components=""):
    return f'{{id:"minecraft:{item}",count:{count}{",components:{" + components + "}" if components else ""}}}'


def scene(number, label, off, by, hands="", more="", kind="piglin"):
    piglin = f"@e[tag=s{number},limit=1]"
    # What the main hand held is always dropped when it is replaced: the chance is random otherwise.
    more = ",".join(part for part in (more, "drop_chances:{mainhand:2.0f}" if hands else "") if part)
    equipment = ",".join(part for part in ("mainhand:" + hands if hands else "", "offhand:" + off if off else "") if part)
    entity = ("{Tags:[s%d],IsImmuneToZombification:1b,CanPickUpLoot:0b,equipment:{%s},Brain:{memories:{%s}}%s}"
              % (number, equipment, ADMIRING, "," + more if more else ""))
    ops = run(label, CLEAR) + [{"op": "tick", "n": 3}]
    ops += run(label, "setblock 0 198 5 air", "fill 0 199 0 2 203 2 glass", "fill 1 200 1 1 202 1 air")
    ops += [{"op": "sync_randoms", "uniquifier": 677 + 7919 * number, "entity_id": 677000 + 1000 * number, "level_seed": 677 + number}]
    ops += run(label, f"summon {kind} 1.5 200 1.5 {entity}")
    hit = f"damage {piglin} 1 minecraft:generic"
    if by == "player":
        hit = f"damage {piglin} 1 minecraft:player_attack by @p"
    elif by:
        ops += run(label, "summon %s 5.5 200 1.5 {Tags:[other],NoAI:1b,NoGravity:1b,IsImmuneToZombification:1b}" % by)
        hit = f"damage {piglin} 1 minecraft:mob_attack by {OTHER}"
    ops += [{"op": "tick", "n": 3}] + look(label + " before", piglin) + run(label, hit)
    for step in (1, 1, 5, 20):
        ops += [{"op": "tick", "n": step}] + look(f"{label} +{step}", piglin)
    return label, ops


def cases():
    # A piglin without AI is hurt by a player only: Sunrise answers a mob's hit in its AI step.
    blocks = '"minecraft:blocks_attacks":{}'
    items = {
        "shield": stack("shield"), "named shield": stack("shield", 1, '"minecraft:custom_name":"Wall"'),
        "ingot": stack("gold_ingot"), "sword": stack("golden_sword"), "helmet": stack("golden_helmet"),
        "stick": stack("stick"), "stick that blocks": stack("stick", 1, blocks),
        "ingot that blocks": stack("gold_ingot", 1, blocks), "five sticks": stack("stick", 5),
        "five ingots": stack("gold_ingot", 5), "nothing": ""}
    for age, more in (("adult", ""), ("baby", "IsBaby:1b")):
        for name, off in items.items():
            for hands in ("", CROSSBOW, stack("golden_axe")):
                for by in ("player", "minecraft:zombie"):
                    yield dict(label=f"{age} {name} {hands[15:30]} by {by}", off=off, by=by, hands=hands, more=more)
        for by in ("", "minecraft:piglin", "minecraft:piglin_brute", "minecraft:hoglin", "minecraft:arrow"):
            for name in ("shield", "ingot", "stick"):
                yield dict(label=f"{age} {name} by {by}", off=items[name], by=by, hands=CROSSBOW, more=more)
        for name in ("shield", "ingot", "stick", "sword"):
            yield dict(label=f"{age} {name} full inventory", off=items[name], by="player", hands=CROSSBOW,
                       more=FULL + ("," + more if more else ""))
            yield dict(label=f"{age} {name} without AI", off=items[name], by="player", hands=CROSSBOW,
                       more="NoAI:1b" + ("," + more if more else ""))
    for by in ("player", "minecraft:zombie", "minecraft:piglin_brute"):
        for name in ("shield", "ingot", "stick", "sword"):
            yield dict(label=f"brute {name} by {by}", off=items[name], by=by, hands=stack("golden_axe"), kind="piglin_brute")
            yield dict(label=f"brute {name} empty hand by {by}", off=items[name], by=by, kind="piglin_brute")


def groups():
    start = run("start", "scoreboard objectives add t dummy", "forceload add 0 0", "gamerule spawn_mobs false", "difficulty normal", "time set noon",
                "fill -1 199 -1 9 204 6 air", "gamemode spectator @s", "tp @s 5 203 5")
    out = [("start", start + [{"op": "wait_chunks", "chunks": [[0, 0]]}, {"op": "settle"}])]
    return out + [scene(number, **case) for number, case in enumerate(cases())]


if __name__ == "__main__":
    driver.corpus_module.groups = groups
    raise SystemExit(driver.main())
