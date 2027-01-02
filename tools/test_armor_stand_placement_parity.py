#!/usr/bin/env python3
"""Armor stands and end crystals placed where an entity stands, as in vanilla.

`ArmorStandItem.useOn` and `EndCrystalItem.useOn` refuse the item when `Level.getEntities(null, box)` finds any entity.
A survival player uses both items on a block with each summonable entity in the way, on some of them again with the
entity just inside and just outside the box, and next to and under their own feet. A dispenser never asks.
"""
import json
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT))
from tools import lab
from tools import test_command_exec_parity as driver

ITEMS = ('armor_stand', 'end_crystal')
NBT = {'item': '{Item:{id:"minecraft:stone",count:1}}', 'interaction': '{width:0.5f,height:0.5f}',
       'falling_block': '{BlockState:{Name:"minecraft:sand"}}'}
# Around the box of the stand, 0.25 to 0.75 wide and 1.975 high, and around the crystal's cell, 1 wide and 2 high.
EDGES = [(kind, (x, y, .5)) for kind, width in (('item', .25), ('marker', 0), ('interaction', .5), ('pig', .9), ('arrow', .5),
                                                ('item_display', 0), ('oak_boat', 1.375), ('minecart', .98))
         for x in (.75 + width / 2 - .01, .75 + width / 2 + .01, 1 + width / 2 - .01, 1 + width / 2 + .01) for y in (0, )]
EDGES += [(kind, (.5, y, .5)) for kind in ('item', 'marker', 'pig', 'experience_orb') for y in (1.97, 1.98, 1.99, 2, 2.01)]
EDGES += [('item', (.5, y, .5)) for y in (-.24, -.25, -.26)] + [('marker', (x, .5, .5)) for x in (0, .01, .25, .26)]
SIDE, STEP, Y = 13, 5, 200
MIDDLE = STEP * (SIDE // 2) + 2

# Not compared: what the killed drop is random.
CLEAR = {'op': 'cmd', 'cmd': '/kill @e[type=!player]', 'record': False}


def kinds():
    skip = {'player', 'fishing_bobber', 'ender_dragon'}
    names = json.loads((lab.RESOURCES / 'entity-types.json').read_text(encoding='utf-8'))
    return sorted({name.removeprefix('minecraft:') for name in names} - skip)


def cmd(text, label=None):
    return {'op': 'cmd', 'cmd': '/' + text, **({'label': label} if label else {})}


def start():
    ops = [cmd(text) for text in (
        'forceload add 0 0 79 79', 'gamerule spawn_mobs false', 'gamerule random_tick_speed 0', 'difficulty normal',
        'gamemode creative', f'setblock {MIDDLE} {Y + 6} {MIDDLE} barrier', f'tp @s {MIDDLE}.5 {Y + 7} {MIDDLE}.5 0 0')]
    ops.append({'op': 'settle', 'required_chunks': [[x, z] for x in range(5) for z in range(5)]})
    for range_ in ('block', 'entity'):
        ops.append(cmd(f'attribute @s minecraft:{range_}_interaction_range base set 64'))
    return ops + [cmd('effect give @s resistance infinite 4 true'), cmd('gamemode survival'), {'op': 'tick', 'n': 5}]


def use(item, at, what, reach=1.2):
    x, y, z = at
    placed = f'@e[type={item},tag=!there,x={x}.5,y={y + 1},z={z}.5,distance=..{reach}]'
    return [cmd(f'item replace entity @s weapon.mainhand with {item}'), {'op': 'use_block', 'pos': [x, y, z], 'face': 1},
            cmd(f'execute if entity {placed}', f'{item}, {what}: placed'),
            cmd('execute if items entity @s weapon.mainhand *', f'{item}, {what}: kept'), cmd('clear @s')]


def cells(cases):
    """One case a cell, with no tick between the summons and the last use."""
    for item in ITEMS:
        for first in range(0, len(cases), SIDE * SIDE):
            ops = start()
            chosen = [(STEP * (i % SIDE) + 2, Y, STEP * (i // SIDE) + 2, case)
                      for i, case in enumerate(cases[first:first + SIDE * SIDE])]
            for x, y, z, _ in chosen:
                ops.append(cmd(f'setblock {x} {y} {z} obsidian'))
            for x, y, z, (kind, (dx, dy, dz)) in chosen:
                nbt = NBT.get(kind, '{}')
                nbt = nbt[:-1] + (',' if len(nbt) > 2 else '') + 'Tags:["there"]}'
                ops.append(cmd(f'summon {kind} {x + dx:.4f} {y + 1 + dy:.4f} {z + dz:.4f} {nbt}', f'{kind} for {item}'))
            for x, y, z, (kind, by) in chosen:
                ops += use(item, (x, y, z), f'{kind} at {by}')
            yield f'{item}, {first}', ops + [CLEAR, {'op': 'tick', 'n': 25}, CLEAR]


def own_body():
    ops = start() + [cmd(f'fill 38 {Y} 38 44 {Y} 44 obsidian'), cmd(f'tp @s 40.5 {Y + 1} 40.5 0 0'), {'op': 'settle'},
                     {'op': 'tick', 'n': 20}, {'op': 'settle'}]
    for mode in ('survival', 'creative'):
        ops.append(cmd(f'gamemode {mode}'))
        for item in ITEMS:
            for x, z in ((40, 40), (41, 40), (40, 39), (42, 42)):
                ops += use(item, (x, Y, z), f'own body at 40 40, {mode}, on {x} {z}') + [CLEAR]
    return ops


def dispensers():
    ops = start()
    cases = [(facing, kind) for facing in ('up', 'east') for kind in ('item', 'pig', 'armor_stand', 'marker', 'oak_boat',
                                                                     'item_display', 'interaction', 'arrow')]
    spots = [(5 + STEP * (i % 8), Y, 5 + STEP * (i // 8), *case) for i, case in enumerate(cases)]
    for x, y, z, facing, kind in spots:
        front = (x, y + 1, z) if facing == 'up' else (x + 1, y, z)
        nbt = NBT.get(kind, '{}')
        nbt = nbt[:-1] + (',' if len(nbt) > 2 else '') + 'Tags:["there"]}'
        ops += [cmd(f'setblock {x + 1} {y - 1} {z} stone'),
                cmd(f'setblock {x} {y} {z} dispenser[facing={facing}]{{Items:[{{Slot:0b,id:"minecraft:armor_stand",count:1}}]}}'),
                cmd(f'summon {kind} {front[0]}.5 {front[1]} {front[2]}.5 {nbt}'),
                cmd(f'setblock {x} {y - 1} {z} redstone_block')]
    ops.append({'op': 'tick', 'n': 6})
    for x, y, z, facing, kind in spots:
        what = f'dispenser {facing} into {kind}'
        ops += [cmd(f'execute if entity @e[type=armor_stand,tag=!there,x={x}.5,y={y},z={z}.5,distance=..2.4]', f'{what}: placed'),
                cmd(f'execute if items block {x} {y} {z} container.* *', f'{what}: kept')]
    return ops


def main():
    if '--work-dir' not in sys.argv:
        sys.argv += ['--work-dir', str(driver.lab.LOCAL / 'armor-stand-placement')]
    driver.corpus_module.groups = lambda: [
        *((f'every kind, {name}', ops) for name, ops in cells([(kind, (.5, .5, .5)) for kind in kinds()])),
        *((f'edges, {name}', ops) for name, ops in cells(EDGES)),
        ('own body', own_body()), ('dispensers', dispensers()),
    ]
    return driver.main()


if __name__ == '__main__':
    raise SystemExit(main())
