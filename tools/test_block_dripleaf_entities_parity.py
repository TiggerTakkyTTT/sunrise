#!/usr/bin/env python3
"""Everything that stands on a big dripleaf tilts it, not only players.

`BigDripleafBlock.entityInside` takes any entity on the ground whose feet are high enough in the block, in that
entity's own tick, unless the leaf is powered. Mobs, items, orbs, boats, minecarts, armor stands, lit TNT and falling
blocks land on leaves; some leaves are powered, some lose their power under the mob, and some items slide over a row of
leaves. The same summons run in vanilla and in Sunrise; each leaf's tilt is read after every tick, and where the bodies
end up at a few of them.
"""
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT))
from tools import test_command_exec_parity as driver

STILL = ('attributes:[{id:"minecraft:movement_speed",base:0d},{id:"minecraft:jump_strength",base:0d}],Silent:1b,'
         'Rotation:[0f,0f]')
COAL = 'Item:{id:"minecraft:coal",count:3},Motion:'
# What lands (and how far beside the leaf's middle), its tags, and how high above the leaf's block it starts.
LANDS = [
    ('cow', f'{{{STILL}}}', 1.5), ('husk', f'{{{STILL}}}', 1.0), ('chicken', f'{{{STILL},EggLayTime:9999}}', 1.5),
    ('iron_golem', f'{{{STILL}}}', 1.2), ('spider', f'{{{STILL}}}', 1.2), ('armadillo', f'{{{STILL}}}', 0.9375),
    ('horse', f'{{{STILL}}}', 2.0), ('item', f'{{{COAL}[0d,0d,0d]}}', 1.5), ('item', f'{{{COAL}[0d,0d,0d]}}', 0.9375),
    ('experience_orb', '{Value:3s}', 1.5), ('oak_boat', '', 1.5), ('oak_chest_boat', '', 1.0),
    ('minecart', '', 1.5), ('chest_minecart', '', 1.0),
    ('armor_stand', '', 1.5), ('armor_stand', '{Small:1b}', 1.0), ('armor_stand', '{Marker:1b}', 0.9375),
    ('armor_stand', '{NoGravity:1b,OnGround:1b}', 0.9375), ('tnt', '{fuse:200,Motion:[0d,0d,0d]}', 1.5),
    ('falling_block', '{BlockState:{Name:"minecraft:sand"},Time:1}', 2.0),
    ('cow', f'{{{STILL},NoAI:1b}}', 0.9375),
    ('cow', f'{{{STILL},Passengers:[{{id:"minecraft:chicken",Silent:1b,EggLayTime:9999}}]}}', 1.5),
    ('marker', '', 0.9375), ('interaction', '', 0.9375), ('item_display', '', 0.9375),
    ('cow:0.5', f'{{{STILL}}}', 1.5), ('item:0.4', f'{{{COAL}[0d,0d,0d]}}', 1.5),
    ('item:0.8', f'{{{COAL}[0d,0d,0d]}}', 1.5),
]
# Things thrown along a row of four leaves.
SLIDES = [
    ('item', f'{{{COAL}[0.4d,0d,0d]}}'), ('item', f'{{{COAL}[1.6d,-0.2d,0d]}}'),
    ('item', f'{{{COAL}[0.3d,0d,0.05d]}}'), ('experience_orb', '{Value:1s,Motion:[0.5d,0d,0d]}'),
    ('oak_boat', '{Motion:[0.6d,0d,0d]}'), ('minecart', '{Motion:[0.6d,0d,0d]}'),
    ('tnt', '{fuse:200,Motion:[0.5d,0d,0d]}'),
]
LEAF = 200
SIZE = 63


def start(ops):
    def cmd(text, label):
        ops.append({'op': 'cmd', 'cmd': '/' + text, 'label': label})

    cmd('gamerule spawn_mobs false', 'no spawns')
    cmd('gamerule random_tick_speed 0', 'no random ticks')
    cmd('gamerule mob_griefing false', 'no griefing')
    cmd('time set noon', 'noon')
    cmd(f'forceload add 0 0 {SIZE} {SIZE}', 'force')
    chunks = range((SIZE + 1) // 16)
    ops.append({'op': 'settle', 'required_chunks': [[x, z] for x in chunks for z in chunks]})
    for x in (0, 32):
        cmd(f'fill {x} 190 0 {x + 31} 190 {SIZE} stone', 'the ground the bodies fall to')
    return cmd


def leaf(cmd, x, z):
    cmd(f'setblock {x} {LEAF - 1} {z} clay', 'clay')
    cmd(f'setblock {x} {LEAF} {z} big_dripleaf[facing=north]', 'leaf')


def look(cmd, x, z, what):
    for tilt in ('none', 'unstable', 'partial', 'full'):
        cmd(f'execute if block {x} {LEAF} {z} big_dripleaf[tilt={tilt}]', f'{what}, {tilt}')


def lands(powered):
    """Every body on its own leaf: with no power (None), power all along (0), or power lost after `powered` ticks."""
    ops = []
    cmd = start(ops)
    spots = [(3 + 6 * (i % 10), 4 + 8 * (i // 10)) for i in range(len(LANDS))]
    for x, z in spots:
        leaf(cmd, x, z)
        if powered is not None:
            cmd(f'setblock {x} {LEAF} {z - 1} redstone_block', 'power')
    ops.append({'op': 'tick', 'n': 2})
    bodies = [(i, *LANDS[i][0].partition(':')[::2], *LANDS[i][1:], *spots[i]) for i in range(len(LANDS))]
    for i, kind, aside, nbt, height, x, z in bodies:
        tags = '{Tags:["b%d"]%s' % (i, ',' + nbt[1:] if nbt else '}')
        cmd(f'summon {kind} {x + 0.5 + float(aside or 0)} {LEAF + height} {z}.5 {tags}', f'{kind} {nbt[:40]}')
    for n in range(1, 41):
        ops.append({'op': 'tick', 'n': 1})
        if powered and n == powered:
            for x, z in spots:
                cmd(f'setblock {x} {LEAF} {z - 1} air', 'no power')
        for i, kind, _, nbt, height, x, z in bodies:
            look(cmd, x, z, f'{i} {kind} from {height}, tick {n}')
            # Not a marker: a volume that holds it finds none in vanilla.
            if n in (9, 25, 40) and 'Marker' not in nbt:
                box = f'positioned {x} {LEAF} {z} if entity @e[tag=b{i},dx=1,dy=3,dz=0]'
                cmd(f'execute {box}', f'{i} {kind} is up, tick {n}')
    # A leaf that is down comes back after 100 ticks.
    ops.append({'op': 'tick', 'n': 82})
    for n in range(123, 145):
        ops.append({'op': 'tick', 'n': 1})
        for i, kind, _, _, _, x, z in bodies:
            look(cmd, x, z, f'{i} {kind} back, tick {n}')
    return ops


def slides():
    ops = []
    cmd = start(ops)
    for i in range(len(SLIDES)):
        for x in range(4, 8):
            leaf(cmd, x, 4 + 6 * i)
    ops.append({'op': 'tick', 'n': 2})
    for i, (kind, nbt) in enumerate(SLIDES):
        cmd(f'summon {kind} 4.3 {LEAF}.9375 {4 + 6 * i}.5 {nbt}', f'{kind} {nbt}')
    for n in range(1, 31):
        ops.append({'op': 'tick', 'n': 1})
        for i, (kind, nbt) in enumerate(SLIDES):
            for x in range(4, 8):
                look(cmd, x, 4 + 6 * i, f'{i} {kind} {nbt[-24:]} over leaf {x - 4}, tick {n}')
    return ops


def main():
    if '--work-dir' not in sys.argv:
        sys.argv += ['--work-dir', str(driver.lab.LOCAL / 'block-dripleaf-entities')]
    driver.corpus_module.groups = lambda: [
        ('dripleaf entities, no power', lands(None)), ('dripleaf entities, powered', lands(0)),
        ('dripleaf entities, power lost', lands(20)), ('dripleaf entities, sliding', slides())]
    return driver.main()


if __name__ == '__main__':
    raise SystemExit(main())
