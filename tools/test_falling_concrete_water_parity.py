#!/usr/bin/env python3
"""Falling concrete powder turns solid on the tick it reaches water.

`FallingBlockEntity.tick` lands concrete powder in water without waiting for the ground: at its own block, or, moving
faster than a block a tick, at the first water source its path crosses. Powder is dropped over water in vanilla and in
Sunrise, and the entity and the column of blocks are compared after every tick.
"""
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT))
from tools import test_command_exec_parity as driver

Y = 200
POWDER = 'white_concrete_powder'
# name, blocks from Y up (Y - 1 is stone), falling block
SCENES = [
    ('one source', ['water'], POWDER),
    ('three deep', ['water', 'water', 'water'], POWDER),
    ('flowing', ['water[level=2]'], POWDER),
    ('falling water', ['water[level=8]', 'water[level=8]'], POWDER),
    ('waterlogged slab', ['oak_slab[type=bottom,waterlogged=true]'], POWDER),
    ('waterlogged top slab', ['oak_slab[type=top,waterlogged=true]'], POWDER),
    ('waterlogged fence', ['oak_fence[waterlogged=true]'], POWDER),
    ('waterlogged leaves', ['oak_leaves[waterlogged=true,persistent=true]'], POWDER),
    ('seagrass', ['seagrass', 'water'], POWDER),
    ('kelp', ['kelp', 'kelp'], POWDER),
    ('bubble column', ['water', 'water', 'water'], POWDER),
    ('lava', ['lava'], POWDER),
    ('dry', [], POWDER),
    ('powder snow', ['powder_snow'], POWDER),
    ('sand', ['water', 'water'], 'sand'),
    ('anvil', ['water', 'water'], 'anvil'),
    ('gravel', ['water', 'water'], 'gravel'),
]
# Blocks above Y, ticks to watch.
DROPS = [(1.0, 16), (3.0, 20), (8.0, 30), (8.4, 30), (30.0, 50), (60.0, 70)]
# Thrown along x, faster than a block a tick: name, blocks at (x, blocks above Y, z from the lane), height, Motion,
# falling block.
LANES = [
    ('across a source', [(10, 1, 0, 'water')], 1.8, (1.5, 0.0, 0.0), POWDER),
    ('across flowing water', [(10, 1, 0, 'water[level=2]')], 1.8, (1.5, 0.0, 0.0), POWDER),
    ('across three sources', [(x, 1, 0, 'water') for x in (10, 11, 12)], 1.8, (1.5, 0.0, 0.0), POWDER),
    ('along a wall into a source', [(7, 1, 1, 'stone'), (8, 1, 1, 'stone'), (11, 1, 0, 'water')], 1.8,
     (1.5, 0.0, 0.05), POWDER),
    ('over a corner into a source', [(7, 2, 0, 'stone'), (8, 1, 0, 'water'), (9, 1, 0, 'water'), (8, 0, 0, 'water')],
     6.0, (1.2, -0.7, 0.0), POWDER),
    ('against a block behind a source', [(9, 1, 0, 'water'), (10, 1, 0, 'stone')], 1.8, (1.5, 0.0, 0.0), POWDER),
    ('across a waterlogged top slab', [(10, 1, 0, 'oak_slab[type=top,waterlogged=true]')], 1.4, (1.5, 0.0, 0.0),
     POWDER),
    ('gravel across a source', [(10, 1, 0, 'water')], 1.8, (1.5, 0.0, 0.0), 'gravel'),
]
# Start along x, times the speed.
THROWS = [(0.0, 1.0), (0.35, 1.0), (0.7, 1.0), (0.2, 2.0)]


def program():
    ops = []

    def cmd(text, label, result=None):
        op = {'op': 'cmd', 'cmd': text, 'label': label}
        if result is not None:
            op['expect_result'] = result
        ops.append(op)

    def place(i):
        return 3 + 6 * (i % 5), 3 + 7 * (i // 5)

    for rule in ('spawn_mobs', 'advance_time', 'advance_weather'):
        cmd(f'/gamerule {rule} false', rule)
    cmd('/gamerule random_tick_speed 0', 'random ticks')
    cmd('/forceload add 0 0 31 31', 'force', 4)
    ops.append({'op': 'settle', 'required_chunks': [[0, 0], [1, 0], [0, 1], [1, 1]]})
    for n, (drop, ticks) in enumerate(DROPS):
        cmd(f'/fill 0 {Y - 1} 0 31 {Y - 1} 31 stone', f'{drop}: floor')
        ops.append({'op': 'sync_randoms', 'uniquifier': 4300 + n, 'entity_id': 4_300_000 + 1000 * n,
                    'level_seed': 4300 + n})
        for i, (name, blocks, falling) in enumerate(SCENES):
            x, z = place(i)
            cmd(f'/fill {x - 1} {Y} {z - 1} {x + 1} {Y + 3} {z + 1} glass', f'{drop}: {name} wall')
            cmd(f'/fill {x} {Y} {z} {x} {Y + 3} {z} air', f'{drop}: {name} well')
            if name == 'bubble column':
                cmd(f'/setblock {x} {Y - 1} {z} soul_sand', f'{drop}: {name} soul sand')
            for dy, block in enumerate(blocks):
                cmd(f'/setblock {x} {Y + dy} {z} {block} strict', f'{drop}: {name} block {dy}')
        ops.append({'op': 'tick', 'n': 25})
        for i, (name, _, falling) in enumerate(SCENES):
            x, z = place(i)
            cmd(f'/summon falling_block {x + 0.5} {Y + drop} {z + 0.5} '
                f'{{Tags:["f{i}"],Time:1,BlockState:{{id:"minecraft:{falling}"}}}}', f'{drop}: summon {name}', 1)
        for tick in range(1, ticks + 1):
            ops.append({'op': 'tick', 'n': 1})
            for i, (name, _, falling) in enumerate(SCENES):
                x, z = place(i)
                for field in ('Pos', 'Motion', 'Time'):
                    cmd(f'/data get entity @e[tag=f{i},limit=1] {field}', f'{drop}: {name} tick {tick} {field}')
                for dy in range(3):
                    for block in (falling, 'white_concrete', 'water'):
                        cmd(f'/execute if block {x} {Y + dy} {z} {block}', f'{drop}: {name} tick {tick} +{dy} {block}')
                cmd(f'/execute if entity @e[type=item,x={x - 1},y={Y - 1},z={z - 1},dx=2,dy=5,dz=2]',
                    f'{drop}: {name} tick {tick} items')
        cmd(f'/kill @e[type=!player,x=0,y={Y - 8},z=0,dx=32,dy=80,dz=32]', f'{drop}: kill')
        ops.append({'op': 'tick', 'n': 30})
        cmd(f'/kill @e[type=!player,x=0,y={Y - 8},z=0,dx=32,dy=80,dz=32]', f'{drop}: kill the drops')
    for n, (start, speed) in enumerate(THROWS):
        at = f'thrown {start} x{speed}'
        cmd(f'/fill 0 {Y} 0 31 {Y + 8} 31 air', f'{at}: clear')
        cmd(f'/fill 0 {Y - 1} 0 31 {Y - 1} 31 stone', f'{at}: floor')
        cmd(f'/fill 30 {Y} 0 30 {Y + 8} 31 glass', f'{at}: end')
        ops.append({'op': 'sync_randoms', 'uniquifier': 4400 + n, 'entity_id': 4_400_000 + 1000 * n,
                    'level_seed': 4400 + n})
        for i, (name, blocks, height, (mx, my, mz), falling) in enumerate(LANES):
            z = 2 + 4 * i
            for x, dy, dz, block in blocks:
                cmd(f'/setblock {x} {Y + dy} {z + dz} {block} strict', f'{at}: {name} {block}')
            cmd(f'/summon falling_block {2.5 + start} {Y + height} {z + 0.5} {{Tags:["t{i}"],Time:1,'
                f'Motion:[{mx * speed}d,{my * speed}d,{mz * speed}d],BlockState:{{id:"minecraft:{falling}"}}}}',
                f'{at}: summon {name}', 1)
        for tick in range(1, 25):
            ops.append({'op': 'tick', 'n': 1})
            for i, (name, blocks, _, _, falling) in enumerate(LANES):
                z = 2 + 4 * i
                for field in ('Pos', 'Motion', 'Time'):
                    cmd(f'/data get entity @e[tag=t{i},limit=1] {field}', f'{at}: {name} tick {tick} {field}')
                for x, dy, dz, _ in blocks:
                    for block in (falling, 'white_concrete', 'water'):
                        cmd(f'/execute if block {x} {Y + dy} {z + dz} {block}',
                            f'{at}: {name} tick {tick} {x} +{dy} {block}')
        for i, (name, _, _, _, falling) in enumerate(LANES):
            for block in ('white_concrete', falling):
                cmd(f'/fill 0 {Y} {1 + 4 * i} 29 {Y + 8} {4 + 4 * i if i < 7 else 31} glass replace {block}',
                    f'{at}: {name} count {block}')
        cmd(f'/kill @e[type=!player,x=0,y={Y - 8},z=0,dx=32,dy=80,dz=32]', f'{at}: kill')
        ops.append({'op': 'tick', 'n': 30})
        cmd(f'/kill @e[type=!player,x=0,y={Y - 8},z=0,dx=32,dy=80,dz=32]', f'{at}: kill the drops')
    return ops


def main():
    if '--work-dir' not in sys.argv:
        sys.argv += ['--work-dir', str(driver.lab.LOCAL / 'falling-concrete-water')]
    driver.corpus_module.groups = lambda: [('falling concrete in water', program())]
    return driver.main()


if __name__ == '__main__':
    raise SystemExit(main())
