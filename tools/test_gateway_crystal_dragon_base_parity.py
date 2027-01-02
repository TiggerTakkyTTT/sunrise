#!/usr/bin/env python3
"""An end crystal goes through portals, and an end crystal's and a dragon's saved `Fire` and `Air` are vanilla's.

`EndCrystal.tick` runs `applyEffectsFromBlocks` and `handlePortal` one after the other, so a crystal in a portal goes through
in the tick it met it. The former also puts its fire out (`Entity.fireImmune`), as `Entity.baseTick` does the dragon's.
`LivingEntity.baseTick` gives the dragon back 4 of its air a tick, or takes 1 while its eyes are in water.
"""
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT))
from tools import test_command_exec_parity as driver

GATEWAY = 'end_gateway{Age:200L,exit_portal:[I;8,210,8],ExactTeleport:1b}'
# name, portal, crystal's place and data, ticks
CRYSTALS = [(f'{name} at {x} {y} {z}{own}', block, (x, y, z), own, 4)
            for name, block in (('gateway', GATEWAY), ('nether portal', 'nether_portal[axis=x]'), ('end portal', 'end_portal'))
            for x, y, z in ((2.5, 200.2, 2.5), (3.9, 200.2, 2.5), (4.1, 200.2, 2.5), (2.5, 198.3, 2.5), (2.5, 197.9, 2.5),
                            (2.5, 200.8, 3.9))
            for own in ('', ',PortalCooldown:2', ',Fire:90s', ',Fire:-20s')
            if name == 'gateway' or own == ',PortalCooldown:2']
# With a floor under the crystal and at the exit, where its fire stays.
FLOOR = ', on a floor'
CRYSTALS += [(name + own + FLOOR, block, at, own, 4) for name, block, at, own, _ in CRYSTALS]
CRYSTALS += [('gateway, one after another', GATEWAY, (2.5, 200.2, 2.5), '', 45)]
# The last one dies at once.
DRAGONS = ['Fire:90s', 'Air:100s', 'Air:-30s', 'Air:299s,Fire:5s', 'Air:400s', 'NoAI:0b,Air:20s,Fire:-20s',
           'Health:0f,Air:50s,Fire:40s,DragonDeathTime:100']


def program():
    ops = []

    def cmd(text, label, result=None):
        op = {'op': 'cmd', 'cmd': text, 'label': label}
        if result is not None:
            op['expect_result'] = result
        ops.append(op)

    def tick():
        ops.append({'op': 'tick', 'n': 1})

    cmd('/gamerule spawn_mobs false', 'no spawns')
    cmd('/gamerule show_advancement_messages false', 'no advancement messages')
    cmd('/execute in minecraft:the_end run tp @s 28.5 230 8.5', 'to the End, out of the way')
    ops.append({'op': 'settle'})
    for name, block, (x, y, z), own, ticks in CRYSTALS:
        cmd('/setblock 2 200 2 ' + block, name + ': portal', 1)
        if name.endswith(FLOOR):
            cmd(f'/setblock {int(x)} {int(y) - 1} {int(z)} stone', name + ': floor', 1)
            cmd('/setblock 8 209 8 stone', name + ': floor at the exit', 1)
        for tag in 'ab' if ticks > 9 else 'a':
            cmd(f'/summon end_crystal {x} {y} {z} {{Tags:["{tag}"]{own}}}', f'{name}: summon {tag}', 1)
        for n in range(1, ticks + 1):
            tick()
            for tag in 'ab' if ticks > 9 else 'a':
                cmd(f'/execute if entity @e[tag={tag},x=2,y=197,z=2,dx=2,dy=4,dz=2]', f'{name}: {tag} here at {n}')
                cmd(f'/execute if entity @e[tag={tag},x=8,y=210,z=8,dx=0,dy=0,dz=0]', f'{name}: {tag} through at {n}')
                for what in ('Fire', 'Air'):
                    cmd(f'/data get entity @e[tag={tag},limit=1] {what}', f'{name}: {tag} {what} at {n}')
            # Its fire is lit where the trip took it.
            for where in (f'{int(x)} {int(y)} {int(z)}', '8 210 8'):
                cmd(f'/execute if block {where} fire', f'{name}: fire at {where} at {n}')
        cmd('/tp @e[type=end_crystal] 0 -300 0', name + ': below the world')
        cmd('/kill @e[type=end_crystal]', name + ': kill')
        cmd('/fill 1 196 1 4 203 4 air', name + ': remove')
        cmd('/fill 7 209 7 9 212 9 air', name + ': remove at the exit')
        tick()
    # The fire it lights is the one its place calls for, where it stands and at the exit of a gateway.
    planks = tuple(f'{x} {y} {z}' for x, y, z in ((1, 0, 0), (0, 1, 0), (0, 0, -1)))
    for what, below, beside in (('soul sand', 'soul_sand', ()), ('soul soil', 'soul_soil', ()), ('stone', 'stone', ()),
                                ('planks', 'oak_planks', ()), ('nothing by planks', 'air', planks),
                                ('stone by planks', 'stone', planks), ('soul sand by planks', 'soul_sand', planks),
                                ('a slab by planks', 'oak_slab', planks[:1])):
        for through in (False, True):
            x, y, z = (8, 210, 8) if through else (2, 200, 2)
            name = f'crystal over {what}' + (' at the exit' if through else '')
            cmd(f'/setblock {x} {y - 1} {z} {below}', name + ': below')
            for side in beside:
                dx, dy, dz = map(int, side.split())
                cmd(f'/setblock {x + dx} {y + dy} {z + dz} oak_planks', name + ': beside', 1)
            if through:
                cmd('/setblock 2 200 2 ' + GATEWAY, name + ': portal', 1)
            cmd('/summon end_crystal 2.5 200.2 2.5', name + ': summon', 1)
            tick()
            sides = (f'fire[{side}=true]' for side in ('north', 'east', 'south', 'west', 'up'))
            for fire in ('fire', 'soul_fire', *sides):
                cmd(f'/execute if block {x} {y} {z} {fire}', f'{name}: {fire}')
            cmd('/tp @e[type=end_crystal] 0 -300 0', name + ': below the world')
            cmd('/kill @e[type=end_crystal]', name + ': kill')
            cmd('/fill 1 196 1 4 203 4 air', name + ': remove')
            cmd('/fill 7 209 7 9 212 9 air', name + ': remove at the exit')
            tick()
    # The fight's own dragon, once it has come. No dragon drops experience: the orbs' sizes are random.
    cmd('/gamerule mob_drops false', 'no drops')
    ops.append({'op': 'tick', 'n': 40})
    cmd('/kill @e[type=ender_dragon]', 'the End: kill its dragon')
    ops.append({'op': 'tick', 'n': 205})
    for wet in (False, True):
        if wet:
            # The dragon's eyes are 6.8 over its feet.
            cmd('/fill -30 205 -30 -28 208 -28 water', 'water at its eyes')
        for own in DRAGONS:
            name = f'dragon {own}' + (' in water' if wet else '')
            data = ','.join(filter(None, ('' if 'NoAI' in own else 'NoAI:1b', own)))
            cmd(f'/summon ender_dragon -28.5 200 -28.5 {{{data}}}', name, 1)
            for n in range(1, 26 if wet else 13):
                if n > 1:
                    tick()
                for what in ('Fire', 'Air', 'Health'):
                    cmd(f'/data get entity @e[type=ender_dragon,limit=1] {what}', f'{name}: {what} at {n}')
            # Sunrise holds one dragon in a level: the next waits until this one's death has ended.
            cmd('/kill @e[type=ender_dragon]', name + ': kill')
            ops.append({'op': 'tick', 'n': 205})
            cmd('/execute if entity @e[type=ender_dragon]', name + ': gone')
    # The highest its eyes are in water: a source's surface is at 8/9 of the block, or at the top under a sturdy block.
    cmd('/fill -30 205 -30 -28 208 -28 air', 'no water at its eyes')
    for what, y, over in (('in the top of a source under stone', 200.15, 'stone'), ('in the top of a source under air', 200.15, 'air'),
                          ('at the bottom of stone over a source', 200.19999980926514, 'stone'),
                          ('at a source\'s surface', 200.08888870477676, 'air'), ('over a source\'s surface', 200.0889, 'air')):
        name = 'dragon with its eyes ' + what
        cmd('/fill -30 206 -30 -28 206 -28 water', name + ': water')
        cmd(f'/fill -30 207 -30 -28 207 -28 {over}', name + ': over it')
        cmd(f'/summon ender_dragon -28.5 {y} -28.5 {{NoAI:1b,Air:100s}}', name, 1)
        for n in range(1, 9):
            ops.append({'op': 'tick', 'n': 1})
            cmd('/data get entity @e[type=ender_dragon,limit=1] Air', f'{name}: Air at {n}')
        cmd('/kill @e[type=ender_dragon]', name + ': kill')
        ops.append({'op': 'tick', 'n': 205})
        cmd('/execute if entity @e[type=ender_dragon]', name + ': gone')
        cmd('/fill -30 206 -30 -28 207 -28 air', name + ': remove')
    return ops


def main():
    if '--work-dir' not in sys.argv:
        sys.argv += ['--work-dir', str(driver.lab.LOCAL / 'crystal-dragon-base')]
    driver.corpus_module.groups = lambda: [('crystal and dragon base', program())]
    return driver.main()


if __name__ == '__main__':
    raise SystemExit(main())
