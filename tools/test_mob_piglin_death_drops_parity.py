#!/usr/bin/env python3
"""What a killed piglin leaves: what its off hand and inventory held falls once, and only when mobs drop loot.

Each mob stands in a glass cell and is killed by one `/damage`, by a player, by a mob or by nothing, or by `/kill`. How
much of each item lies in the cell is read before its body is gone and after.
"""
from pathlib import Path
import sys

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "tools"))
import test_command_exec_parity as driver  # noqa: E402

CLEAR = 'setblock 0 198 5 command_block{auto:1b,Command:"kill @e[type=!player]"}'
FULL = "Inventory:[" + ",".join(f'{{id:"minecraft:{i}",count:64}}' for i in (
    "stone", "dirt", "oak_log", "sand", "gravel", "clay", "andesite", "granite")) + "]"
STONE = 'Inventory:[{id:"minecraft:stone",count:3}]'
CROSSBOW = "crossbow"


def run(label, *lines):
    return [{"op": "cmd", "cmd": "/" + line, "label": label} for line in lines]


def look(label, items):
    # Near the cell only: the world below drops items of its own.
    return run(label, *(f"execute positioned 1.5 200 1.5 if items entity @e[type=item,distance=..8] contents minecraft:{item}" for item in items))


def scene(number, label, off="", main="", by="player", more="", kind="piglin", sure=(), never=(), rule="", components=""):
    """`sure` slots always drop what they hold and `never` slots don't: the chance is random otherwise."""
    mob = f"@e[tag=s{number},limit=1]"
    chances = [f"{slot}:{'2.0f' if slot in sure else '0.0f'}" for slot in ("mainhand", "offhand") if slot in (*sure, *never)]
    held = [f'{slot}:{{id:"minecraft:{item}",count:1{components if slot == "offhand" else ""}}}'
            for slot, item in (("mainhand", main), ("offhand", off)) if item]
    entity = ("{Tags:[s%d],IsImmuneToZombification:1b,CanPickUpLoot:0b,NoAI:1b,equipment:{%s},drop_chances:{%s}%s}"
              % (number, ",".join(held), ",".join(chances), "," + more if more else ""))
    # The mobs of the last scene go without random loot of their own.
    ops = run(label, "gamerule mob_drops false", CLEAR) + [{"op": "tick", "n": 3}]
    ops += run(label, "gamerule mob_drops true", "setblock 0 198 5 air", "fill 0 199 0 2 203 2 glass", "fill 1 200 1 1 202 1 air")
    if rule:
        ops += run(label, f"gamerule {rule} false")
    ops += [{"op": "sync_randoms", "uniquifier": 331 + 7919 * number, "entity_id": 331000 + 1000 * number, "level_seed": 331 + number}]
    ops += run(label, f"summon {kind} 1.5 200 1.5 {entity}")
    hit = f"damage {mob} 1000 minecraft:generic"
    if by == "player":
        hit = f"damage {mob} 1000 minecraft:player_attack by @p"
    elif by == "kill":
        hit = f"kill {mob}"
    elif by:
        ops += run(label, "summon %s 5.5 200 1.5 {Tags:[other],NoAI:1b,NoGravity:1b,IsImmuneToZombification:1b}" % by)
        hit = f"damage {mob} 1000 minecraft:mob_attack by @e[tag=other,limit=1]"
    items = sorted({item for item in (off, main, "stone", "granite") if item})
    ops += [{"op": "tick", "n": 2}] + run(label, f"data get entity {mob} equipment", f"data get entity {mob} Inventory", hit)
    for step in (1, 5, 30):
        ops += [{"op": "tick", "n": step}] + look(f"{label} +{step}", items)
    return label, ops + (run(label, f"gamerule {rule} true") if rule else [])


def cases():
    zombie = "minecraft:zombie"
    for age, baby in (("adult", ""), ("baby", ",IsBaby:1b")):
        for rule in ("", "mob_drops"):
            for off in ("golden_sword", "stick", "gold_ingot", "shield"):
                for bag, inventory in (("full", FULL), ("three stone", STONE)):
                    for by in ("player", zombie) if bag == "full" else ("player",):
                        for sure in ("offhand", ""):
                            yield dict(label=f"{age} {off} {bag} by {by} {'sure' if sure else 'never'} {rule}", off=off, main=CROSSBOW, by=by,
                                       more=inventory + baby, sure=("mainhand", sure), never=() if sure else ("offhand",), rule=rule)
        for by in ("", "kill", "minecraft:piglin", "minecraft:hoglin"):
            yield dict(label=f"{age} golden_sword full by [{by}]", off="golden_sword", main=CROSSBOW, by=by, more=FULL + baby,
                       sure=("mainhand", "offhand"))
            yield dict(label=f"{age} empty main hand, stick full by [{by}]", off="stick", by=by, more=FULL + baby, sure=("offhand",))
    for off in ("golden_sword", "stick"):
        yield dict(label=f"{off} that vanishes", off=off, main=CROSSBOW, more=FULL, sure=("mainhand", "offhand"),
                   components=',components:{"minecraft:enchantments":{"minecraft:vanishing_curse":1}}')
    for kind in ("piglin_brute", "zombie", "drowned", "skeleton", "pillager", "zombified_piglin", "fox"):
        for by in ("player", zombie):
            yield dict(label=f"{kind} by {by}", kind=kind, off="stick", main="golden_axe", by=by, sure=("mainhand",), never=("offhand",))
        yield dict(label=f"{kind}, no drops", kind=kind, off="stick", main="golden_axe", sure=("mainhand", "offhand"), rule="mob_drops")


def groups():
    start = run("start", "forceload add 0 0", "gamerule spawn_mobs false", "gamerule show_advancement_messages false", "difficulty normal", "time set midnight",
                "fill -1 199 -1 9 204 6 air", "gamemode spectator @s", "tp @s 5 203 5")
    out = [("start", start + [{"op": "wait_chunks", "chunks": [[0, 0]]}, {"op": "settle"}])]
    return out + [scene(number, **case) for number, case in enumerate(cases())]


if __name__ == "__main__":
    driver.corpus_module.groups = groups
    raise SystemExit(driver.main())
