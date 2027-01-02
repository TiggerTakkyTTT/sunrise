#!/usr/bin/env python3
"""The portal blocks a move meets are the ones vanilla's walk meets.

`Entity.checkInsideBlocks` takes a move `Entity.move` recorded one axis at a time: y first, then the greater of x and z as
the move was asked for, before anything stopped it. A way no `Entity.move` recorded is one straight line. So a move past
a corner of a portal can meet it where the line between its ends does not, and the other way round.

Every entity flies past one Nether portal, End portal or End gateway block with a portal cooldown running. Meeting the
portal starts that cooldown again (`Entity.setAsInsidePortal`), so `PortalCooldown` tells on every tick whether it did,
and nothing travels. An item inside a block has no physics and meets none.

An arrow or a trident in the ground goes on meeting the portal it stands in, but its tick ends before `Entity.baseTick`:
its cooldown does not count down until it flies again.
"""
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT))
from tools import test_command_exec_parity as driver

PORTALS = {'nether portal': 'nether_portal[axis=x]', 'end portal': 'end_portal',
           'gateway': 'end_gateway{Age:200L,exit_portal:[I;8,210,8],ExactTeleport:1b}'}
STILL = ',attributes:[{id:"minecraft:movement_speed",base:0d}]'
# width, own data
KINDS = {'item': (0.25, ',Item:{id:"minecraft:coal"}'), 'experience_orb': (0.5, ''), 'tnt': (0.98, ',fuse:200'),
         'oak_boat': (1.375, ''), 'minecart': (0.98, ''), 'pig': (0.9, STILL), 'zombie': (0.6, STILL),
         'firework_rocket': (0.25, ',LifeTime:100'), 'armor_stand': (0.5, ''), 'snowball': (0.25, ''),
         'arrow': (0.5, ''), 'ender_pearl': (0.25, ''), 'small_fireball': (0.3125, ',acceleration_power:0d'),
         'wind_charge': (0.3125, ',acceleration_power:0d'), 'shulker_bullet': (0.3125, ''),
         'falling_block': (0.98, ',BlockState:{Name:"minecraft:sand"},Time:1')}
WALL = '/fill 3 200 1 3 203 8 stone'


def moves(w):
    """name, start, motion and wall of each move past the block at 2 200 2, for a box `w` wide."""
    h, over = w / 2, 2 * (w / 2) + 1.6
    west, south = 2 - h - 0.5, 3 + h
    return [
        ('x first past the corner', (west, 200.3, south - 0.1), (1.2, 0, 1.0), False),
        ('z first past the corner', (west, 200.3, south - 0.1), (1.0, 0, 1.2), False),
        ('x and z alike', (west, 200.3, south - 0.1), (1.0, 0, 1.0), False),
        ('across the corner', (west, 200.3, south + 0.3), (over, 0, -over), False),
        ('across the corner, z first', (west, 200.3, south + 0.3), (over, 0, -over - 0.2), False),
        ('down first', (west, 201.4, 2.5), (1.0, -1.1, 0.2), False),
        ('up past it', (west, 200.3, 2.5), (1.0, 1.2, 0.2), False),
        ('far', (west - 4, 202.6, south + 4), (3.1, -1.3, -2.9), False),
        ('x first, cut by a wall', (west, 200.3, south - 0.1), (2.2, 0, 1.9), True),
        ('z first, cut by a wall', (west, 200.3, south - 0.1), (1.9, 0, 2.2), True),
        ('in it', (2.5, 200.3, 2.5), (0, 0, 0), False),
    ]


def program():
    ops = []

    def cmd(text, label, result=None):
        op = {'op': 'cmd', 'cmd': text, 'label': label}
        if result is not None:
            op['expect_result'] = result
        ops.append(op)

    def play(name, portal, kind, own, at, motion, ticks, wall=None, read=('PortalCooldown', 'Pos')):
        if wall:
            cmd(wall, name + ': wall')
        cmd(f'/setblock 2 200 2 {portal}', name + ': portal', 1)
        x, y, z = (round(v, 4) for v in at)
        dx, dy, dz = (round(v, 4) for v in motion)
        cmd(f'/summon {kind} {x} {y} {z} {{Tags:["a"],PortalCooldown:100,Motion:[{dx}d,{dy}d,{dz}d]{own}}}',
            name + ': summon', 1)
        for tick in range(1, ticks + 1):
            ops.append({'op': 'tick', 'n': 1})
            for what in read:
                cmd(f'/data get entity @e[tag=a,limit=1] {what}', f'{name}: {what} at {tick}')
        cmd('/kill @e[tag=a]', name + ': kill')
        cmd('/fill 2 200 1 3 203 8 air', name + ': remove')
        cmd('/kill @e[type=item]', name + ': kill what it dropped')

    cmd('/gamerule spawn_mobs false', 'no spawns')
    cmd('/gamerule show_advancement_messages false', 'no advancement messages')
    cmd('/execute in minecraft:the_end run tp @s 28.5 230 8.5', 'to the End, out of the way')
    ops.append({'op': 'settle'})
    for portal, block in PORTALS.items():
        for kind, (width, own) in KINDS.items():
            # A pearl that changes level is another matter: here it meets gateways only.
            if kind == 'ender_pearl' and portal != 'gateway':
                continue
            # A stand without gravity has no physics.
            own += '' if kind == 'armor_stand' else ',NoGravity:1b'
            for name, at, motion, wall in moves(width):
                play(f'{kind} at the {portal}, {name}', block, kind, own, at, motion, 3, WALL if wall else None)
        # With its weight, from over the portal and past its side.
        for x in (2.5, 1.3):
            play(f'falling block that falls at the {portal}, x {x}', block, 'falling_block', KINDS['falling_block'][1],
                 (x, 203.2, 2.5), (0, 0, 0), 16)
        play(f'item in a stone beside the {portal}', block, 'item', KINDS['item'][1], (2.95, 200.3, 2.5), (0, 0, 0), 2,
             '/setblock 3 200 2 stone', ('PortalCooldown',))
        for kind in ('arrow', 'spectral_arrow', 'trident'):
            for cooldown in (100, 3, 1):
                name = f'{kind} in the ground in the {portal}, cooldown {cooldown}'
                cmd('/setblock 3 200 2 stone', name + ': wall')
                cmd('/setblock 2 200 2 ' + block, name + ': portal', 1)
                cmd(f'/summon {kind} 1.2 200.3 2.5 {{Tags:["a"],PortalCooldown:{cooldown},Motion:[2.2d,0d,0d],NoGravity:1b}}',
                    name + ': summon', 1)
                for tick in range(1, 13):
                    ops.append({'op': 'tick', 'n': 1})
                    if tick == 6:
                        cmd('/setblock 3 200 2 air', name + ': loose')
                    cmd('/data get entity @e[tag=a,limit=1] PortalCooldown', f'{name}: PortalCooldown at {tick}')
                    cmd('/execute if entity @e[tag=a,x=2,y=199,z=2,dx=3,dy=2,dz=0]', f'{name}: here at {tick}')
                cmd('/kill @e[tag=a]', name + ': kill')
                cmd('/fill 2 200 2 3 200 2 air', name + ': remove')
                cmd('/kill @e[type=item]', name + ': kill what it dropped')
    # An item that came to rest under a portal meets it for up to 3 more ticks, on ticks its id picks: of four in a row,
    # how many have each cooldown. The same fall without a portal, and items that slide on, are the controls.
    cmd('/fill 0 200 0 12 200 5 stone', 'floor under the portal')
    for portal, block in {**PORTALS, 'nothing': 'air'}.items():
        for what, x, motion in ('rest', 2.5, '0d,-3d,0d'), ('slide', 1.9, '0.6d,-3d,0d'):
            name = f'items that {what} under the {portal}'
            cmd('/setblock 2 202 2 ' + block, name + ': portal')
            for n, item in enumerate(('coal', 'stick', 'stone', 'dirt')):
                cmd(f'/summon item {x} 203.3 2.5 {{Tags:["a"],PortalCooldown:100,Motion:[{motion}],'
                    f'Item:{{id:"minecraft:{item}"}}}}', f'{name}: summon {n}', 1)
            for tick in range(1, 13):
                ops.append({'op': 'tick', 'n': 1})
                for left in (*range(288, 301), 100 - tick):
                    cmd(f'/execute if entity @e[tag=a,nbt={{PortalCooldown:{left}}}]', f'{name}: {left} left at {tick}')
            cmd('/kill @e[tag=a]', name + ': kill')
            cmd('/setblock 2 202 2 air', name + ': remove')
    return ops


def main():
    if '--work-dir' not in sys.argv:
        sys.argv += ['--work-dir', str(driver.lab.LOCAL / 'portal-walk')]
    driver.corpus_module.groups = lambda: [('portal walk', program())]
    return driver.main()


if __name__ == '__main__':
    raise SystemExit(main())
