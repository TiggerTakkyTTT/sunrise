#!/usr/bin/env python3
"""`/damage` on the entities attached to a block: item frames, paintings, cushions and leash knots.

Every damage type on every kind, then who is behind the damage, the gamerules, fixed and invulnerable ones, what drops
and where, and what an explosion, fire and lava do to them.
"""
from pathlib import Path
import sys

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "tools"))
import test_command_exec_parity as driver  # noqa: E402

TYPES = """arrow bad_respawn_point cactus campfire cramming dragon_breath drown dry_out ender_pearl explosion fall
falling_anvil falling_block falling_stalactite fireball fireworks fly_into_wall freeze generic generic_kill hot_floor
in_fire in_wall indirect_magic lava lightning_bolt mace_smash magic mob_attack mob_attack_no_aggro mob_projectile
on_fire out_of_world outside_border player_attack player_explosion sonic_boom spear spit stalagmite starve sting
sulfur_cube_hot sweet_berry_bush thorns thrown trident unattributed_fireball wind_charge wither wither_skull""".split()
AT = "4.5 200.5 2.5"
APPLE = 'Item:{id:"minecraft:apple",count:1}'
KINDS = {
    "frame": f"item_frame {AT} {{Facing:3b,Tags:[t],{APPLE}}}",
    "glow": f"glow_item_frame {AT} {{Facing:3b,Tags:[t],{APPLE}}}",
    "empty": f"item_frame {AT} {{Facing:3b,Tags:[t]}}",
    "fixed": f"item_frame {AT} {{Facing:3b,Tags:[t],Fixed:1b,{APPLE}}}",
    "fixed empty": f"item_frame {AT} {{Facing:3b,Tags:[t],Fixed:1b}}",
    "safe": f"item_frame {AT} {{Facing:3b,Tags:[t],Invulnerable:1b,{APPLE}}}",
    "painting": f'painting {AT} {{facing:0b,Tags:[t],variant:"minecraft:kebab"}}',
    "safe painting": f'painting {AT} {{facing:0b,Tags:[t],Invulnerable:1b,variant:"minecraft:kebab"}}',
    "cushion": "cushion 4.5 200 4.5 {Tags:[t]}",
    "safe cushion": "cushion 4.5 200 4.5 {Tags:[t],Invulnerable:1b}",
    "knot": "leash_knot 7 200 2 {Tags:[t]}",
    "safe knot": "leash_knot 7 200 2 {Tags:[t],Invulnerable:1b}",
}
ONE = "@e[tag=t,limit=1]"
# Only what drops here: the terrain below drops items of its own, each engine at its own time.
HERE = "type=item,x=-8,y=190,z=-8,dx=32,dy=40,dz=32"


def run(label, *lines):
    return [{"op": "cmd", "cmd": "/" + line, "label": label} for line in lines]


def quiet(label, *lines):
    """Commands whose count follows random fire and blasts: traced, not compared."""
    return [{**op, "record": False, "trace": True} for op in run(label, *lines)]


def sources_of_damage(label):
    """The cleanup between two groups takes them away, so every group that names them summons its own."""
    return run(label, "summon pig 1.5 200 10.5 {Tags:[mob],NoAI:1b,Invulnerable:1b}",
               "summon armor_stand 2.5 200 10.5 {Tags:[stand],Invulnerable:1b}",
               "summon arrow 3.5 200 10.5 {Tags:[arrow],NoGravity:1b}", "execute if entity @e[tag=mob]")


def look(label):
    """What is left of it and what dropped."""
    return run(label, f"data get entity {ONE} Item", "execute if entity @e[tag=t]", f"execute if entity @e[{HERE}]",
               f"execute as @e[{HERE},sort=nearest] run data get entity @s Item")


def clear(label):
    return run(label, f"kill @e[{HERE}]", "kill @e[tag=t]")


def hit(label, kind, *damages):
    ops = clear(label) + run(label, "summon " + KINDS[kind])
    for damage in damages:
        ops += run(f"{label} {damage}", f"damage {ONE} {damage}") + look(f"{label} {damage}")
    return ops


def groups():
    out = [("start", run(
        "start", "forceload add 0 0", "gamerule spawn_mobs false", "difficulty normal", "time set noon",
        "fill 0 199 0 15 199 15 stone", "fill 0 200 0 15 206 15 air", "fill 0 200 1 15 203 1 stone",
        "setblock 7 200 2 oak_fence", "gamemode survival @s", "tp @s 4.5 200 8.5 180 0",
    ) + [{"op": "wait_chunks", "chunks": [[0, 0]]}, {"op": "settle"}])]
    for kind in KINDS:
        ops = []
        for ty in TYPES:
            ops += hit(kind, kind, f"1 minecraft:{ty}")
        out.append((f"types {kind}", ops))
    # Who is behind it, in every mode of the player.
    sources = ["by @s", "by @e[tag=mob,limit=1]", "by @e[tag=stand,limit=1]", "by @e[tag=arrow,limit=1]",
               "by @e[tag=arrow,limit=1] from @s", "by @e[tag=arrow,limit=1] from @e[tag=mob,limit=1]", "at 1 200 1"]
    for mode in ("survival", "creative", "adventure"):
        for kind in KINDS:
            ops = run(mode, f"gamemode {mode} @s") + sources_of_damage(mode)
            for source in sources:
                for ty in ("player_attack", "mob_attack", "explosion", "out_of_world"):
                    ops += hit(f"{mode} {kind}", kind, f"0 minecraft:{ty} {source}", f"0 minecraft:{ty} {source}")
            out.append((f"sources {mode} {kind}", ops + run(mode, "gamemode survival @s")))
    for rule in ("mob_griefing", "entity_drops"):
        ops = run(rule, f"gamerule {rule} false") + sources_of_damage(rule)
        for kind in KINDS:
            for damage in ("1", "1 minecraft:mob_attack by @e[tag=mob,limit=1]", "1 minecraft:explosion by @e[tag=mob,limit=1]",
                           "1 minecraft:player_attack by @s"):
                ops += hit(f"no {rule} {kind}", kind, damage, damage)
        out.append((f"no {rule}", ops + run(rule, f"gamerule {rule} true")))
    # Amounts, names, where the drops land, drop chance, a comparator behind the frame.
    ops = []
    for amount in ("0", "0.5", "1000"):
        for kind in ("frame", "painting", "cushion", "knot"):
            ops += hit(f"amount {amount}", kind, amount, amount, amount)
    ops += run("drop chance", "gamerule entity_drops true")
    for chance in ("0f", "1f"):
        ops += clear("drop chance") + run("drop chance", f"summon item_frame {AT} {{Facing:3b,Tags:[t],ItemDropChance:{chance},{APPLE}}}",
                                          f"damage {ONE} 1") + look("drop chance") + run("drop chance", f"damage {ONE} 1") + look("drop chance")
    for facing, at, wall in (("0b", "10.5 200.5 5.5", "10 201 5"), ("1b", "10.5 200.5 5.5", "10 199 5"), ("4b", "10.5 200.5 5.5", "11 200 5")):
        ops += clear("where") + run("where", f"setblock {wall} stone", f"summon item_frame {at} {{Facing:{facing},Tags:[t],{APPLE}}}")
        for _ in range(2):
            ops += run(f"where {facing}", f"damage {ONE} 1", f"execute as @e[{HERE}] run data get entity @s Pos",
                       f"data get entity @e[{HERE},limit=1] PickupDelay", f"kill @e[{HERE}]")
        if wall != "10 199 5":
            ops += run("where", f"setblock {wall} air")
    for kind in ("painting", "cushion"):
        ops += hit("where", kind, "1") + run(f"where {kind}", f"data get entity @e[{HERE},limit=1] Pos")
    out.append(("amounts and places", ops))
    ops = []
    for kind in ("frame", "empty", "glow"):
        data = KINDS[kind][:-1] + ',CustomName:"Bob"}'
        ops += clear("named") + run(f"named {kind}", "summon " + data, f"damage {ONE} 1") + look("named") + run("named", f"damage {ONE} 1") + look("named")
    out.append(("named", ops))
    ops = run("comparator", "setblock 4 200 0 comparator[facing=south]", "kill @e[tag=t]", "summon " + KINDS["frame"], "data merge entity %s {ItemRotation:3b}" % ONE)
    for step in range(3):
        ops += [{"op": "tick", "n": 4}] + run(f"comparator {step}", "data get block 4 200 0 OutputSignal", f"damage {ONE} 1")
    out.append(("comparator", ops + run("comparator", "setblock 4 200 0 air")))
    # A knot with a pig on it: the lead goes too.
    ops = clear("lead") + run("lead", "summon pig 8.5 200 4.5 {Tags:[led],NoAI:1b,leash:[I;7,200,2]}") + [{"op": "tick", "n": 3}]
    ops += run("lead", "execute if entity @e[type=leash_knot]", "damage @e[type=leash_knot,limit=1] 1 minecraft:lava",
               "execute if entity @e[type=leash_knot]") + [{"op": "tick", "n": 3}]
    ops += run("lead", "data get entity @e[tag=led,limit=1] leash", f"execute as @e[{HERE}] run data get entity @s Item", "kill @e[tag=led]")
    out.append(("lead", ops))
    # The other ways to be hurt.
    for name, start, wait in (("tnt", "summon tnt 4.5 200 4.5 {fuse:1}", 3), ("fire", f"data merge entity {ONE} {{Fire:200s}}", 60),
                              ("lava", "fill 4 200 2 4 200 2 lava", 40), ("lightning", f"execute at {ONE} run summon lightning_bolt ~ ~ ~", 5),
                              ("arrow", "summon arrow 4.5 200.55 5 {Motion:[0d,0d,-1.5d],NoGravity:1b,Tags:[shot]}", 8)):
        for rule in ("true", "false"):
            ops = run(name, f"gamerule mob_griefing {rule}")
            for kind in ("frame", "empty", "fixed", "safe", "painting", "knot", "cushion"):
                label = f"{name} {rule} {kind}"
                ops += clear(label) + run(label, "summon " + KINDS[kind], start) + [{"op": "tick", "n": wait}]
                ops += run(label, f"data get entity {ONE} Item", "execute if entity @e[tag=t]", f"execute if entity @e[{HERE}]",
                           f'execute if entity @e[{HERE},nbt={{Item:{{id:"minecraft:apple"}}}}]', "kill @e[tag=shot]")
                ops += quiet(label, "fill 0 200 2 6 203 15 air", "fill 0 199 0 15 199 15 stone", "fill 0 200 1 15 203 1 stone",
                             "setblock 7 200 2 oak_fence")
            out.append((f"{name} mob_griefing {rule}", ops + run(name, "gamerule mob_griefing true")))
    return out


if __name__ == "__main__":
    driver.corpus_module.groups = groups
    raise SystemExit(driver.main())
