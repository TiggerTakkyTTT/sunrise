#!/usr/bin/env python3
"""A boat or an item frame that does not fit where it is placed still takes an entity id.

`BoatItem.use` and `HangingEntityItem.useOn` build the entity before they check its place. Two experience orbs of one
value merge when their ids are a multiple of 40 apart, so of 40 orbs summoned after the click, the one that merges with
an orb summoned before it tells how many ids the click took.
"""
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT))
from tools import test_command_exec_parity as driver  # noqa: E402

WALL = '/setblock 4 201 6 stone'
FRAME = '/summon item_frame 8 201 7 {Facing:3b,Fixed:1b}'
LOOK = {'op': 'use_item', 'yaw': 0.0, 'pitch': 0.0}
CLICK = {'op': 'use_block', 'pos': [8, 201, 6], 'face': 3}
SOLID = '/setblock 8 201 6 stone'
CASES = [
    ('no click', 'stone', [], None),
    ('a boat in a wall', 'oak_boat', [WALL], LOOK),
    ('a raft in a wall', 'bamboo_raft', [WALL], LOOK),
    ('a chest boat in a wall', 'oak_chest_boat', [WALL], LOOK),
    ('a boat at nothing', 'oak_boat', [], LOOK),
    ('a boat that fits', 'oak_boat', ['/setblock 4 200 6 grass_block', '/setblock 4 201 6 short_grass'], LOOK),
    ('a boat in a boat', 'oak_boat', ['/setblock 4 200 6 grass_block', '/setblock 4 201 6 short_grass',
                                     '/summon oak_boat 4.5 201.5 6.5 {NoGravity:1b}'], LOOK),
    ('a frame that fits', 'item_frame', [SOLID], CLICK),
    ('a frame on a frame', 'item_frame', [SOLID, FRAME], CLICK),
    ('a glow frame on a frame', 'glow_item_frame', [SOLID, FRAME], CLICK),
    ('a painting on a frame', 'painting', [SOLID, FRAME], CLICK),
]
ORB = '/summon experience_orb 28.5 205 28.5 {Value:3s,NoGravity:1b,Tags:["%s"]}'


def cmd(text, label, **extra):
    return {'op': 'cmd', 'cmd': text, 'label': label, **extra}


def program(mode):
    ops = [cmd(text, 'setup') for text in ('/gamemode ' + mode, '/gamerule spawn_mobs false', '/forceload add 0 0 31 31')]
    ops += [{'op': 'settle'}, cmd('/fill 0 199 0 31 199 31 stone', 'setup'), cmd('/tp @s 4.5 200 3.5 0 0', 'setup'),
            {'op': 'tick', 'n': 40, 'pace_ms': 50, 'label': 'setup'}]
    sequence = 0
    for name, item, setup, use in CASES:
        # Mobs of the world itself may still come and go: how many there were is not compared.
        ops.append(cmd('/kill @e[type=!player]', name, record=False))
        ops += [cmd(text, name) for text in (
            '/fill 0 200 0 12 205 12 air', '/fill 0 199 0 31 199 31 stone', f'/item replace entity @s weapon.mainhand with {item}', *setup)]
        ops += [{'op': 'tick', 'n': 2, 'label': name}, cmd(ORB % 'first', name)]
        if use:
            sequence += 1
            ops.append({**use, 'sequence': sequence, 'label': name})
        ops += [cmd(ORB % f'o{n}', name) for n in range(1, 41)]
        ops.append({'op': 'tick', 'n': 25, 'label': name})
        ops.append(cmd('/data get entity @e[tag=first,limit=1] Count', name))
        ops += [cmd(f'/execute if entity @e[tag=o{n}]', name) for n in range(30, 41)]
        ops += [cmd(text, name) for text in (
            '/execute if entity @e[type=#boat]', '/execute if entity @e[type=item_frame]',
            '/execute if entity @e[type=glow_item_frame]', '/execute if entity @e[type=painting]', '/clear @s')]
    return ops


def main():
    driver.corpus_module.groups = lambda: [(f'entity ids of placed items, {m}', program(m)) for m in ('creative', 'survival')]
    return driver.main()


if __name__ == '__main__':
    raise SystemExit(main())
