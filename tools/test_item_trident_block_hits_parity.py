#!/usr/bin/env python3
"""A thrown trident reaches the block it hits, and lets go of a block it breaks.

`AbstractArrow.onHitBlock` remembers the block's state, then calls `BlockState.onProjectileHit`: a target block is
powered, a big dripleaf tilts, a bell rings, and a pot, a chorus flower or a speleothem breaks. Each trident is
watched for up to thirty ticks in vanilla and in Sunrise, with the blocks and the thrower's statistics.
"""
import hashlib
import struct
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT))
from tools import test_command_exec_parity as driver

Y = 200
DOWN, EAST, WEST, SOUTH = (0, -1, 0), (1, 0, 0), (-1, 0, 0), (0, 0, 1)
# UUIDUtil.createOfflinePlayerUUID("Player")
_digest = bytearray(hashlib.md5(b'OfflinePlayer:Player').digest())
_digest[6] = _digest[6] & 0x0f | 0x30
_digest[8] = _digest[8] & 0x3f | 0x80
OWNER = 'Owner:[I;' + ','.join(str(n) for n in struct.unpack('>4i', bytes(_digest))) + ']'


def enchanted(name):
    return f'{OWNER},item:{{id:"minecraft:trident",count:1,components:{{"minecraft:enchantments":{{"minecraft:{name}":3}}}}}}'


TARGET = [f'target[power={n}]' for n in range(16)]
LEAF = [f'big_dripleaf[tilt={t}]' for t in ('none', 'unstable', 'partial', 'full')]
# name, block, the block under it, flight, offset of the hit from the centre, trident data, states to look for.
SCENES = [
    ('target from above', 'target', 'dirt', DOWN, (0, 0, 0), OWNER, TARGET),
    ('target off centre', 'target', 'dirt', DOWN, (0.3, 0, 0.1), OWNER, TARGET),
    ('target from the side', 'target', 'dirt', EAST, (0, 0.2, 0), OWNER, TARGET),
    ('target, nobody\'s trident', 'target', 'dirt', EAST, (0, 0, 0), '', TARGET),
    ('target, loyalty', 'target', 'dirt', EAST, (0, 0, 0), enchanted('loyalty'), TARGET),
    ('dripleaf', 'big_dripleaf', 'clay', DOWN, (0, 0, 0), OWNER, LEAF),
    ('dripleaf, loyalty', 'big_dripleaf', 'clay', DOWN, (0, 0, 0), enchanted('loyalty'), LEAF),
    ('floor bell on its side', 'bell[facing=east,attachment=floor]', 'dirt', EAST, (0, 0, 0), OWNER, ['bell']),
    ('floor bell across', 'bell[facing=north,attachment=floor]', 'dirt', EAST, (0, 0, 0), OWNER, ['bell']),
    ('floor bell from above', 'bell[facing=east,attachment=floor]', 'dirt', DOWN, (0, 0, 0), OWNER, ['bell']),
    ('floor bell on its bar', 'bell[facing=east,attachment=floor]', 'dirt', EAST, (0, 0.4, 0), OWNER, ['bell']),
    ('ceiling bell', 'bell[facing=north,attachment=ceiling]', 'dirt', WEST, (0, 0, 0), OWNER, ['bell']),
    ('wall bell', 'bell[facing=east,attachment=double_wall]', 'dirt', SOUTH, (0, 0, 0), OWNER, ['bell']),
    ('bell, loyalty', 'bell[facing=east,attachment=floor]', 'dirt', EAST, (0, 0, 0), enchanted('loyalty'), ['bell']),
    ('bell, channeling', 'bell[facing=east,attachment=floor]', 'dirt', EAST, (0, 0, 0), enchanted('channeling'), ['bell']),
    ('dripstone', 'pointed_dripstone', 'dirt', DOWN, (0, 0, 0), OWNER, ['air']),
    ('sulfur spike', 'sulfur_spike', 'dirt', DOWN, (0, 0, 0), OWNER, ['air']),
    ('chorus flower', 'chorus_flower', 'end_stone', DOWN, (0, 0, 0), OWNER, ['air']),
    ('decorated pot', 'decorated_pot', 'dirt', EAST, (0, 0, 0), OWNER, ['air']),
    ('decorated pot, loyalty', 'decorated_pot', 'dirt', EAST, (0, 0, 0), enchanted('loyalty'), ['air']),
    ('stone', 'stone', 'dirt', DOWN, (0, 0, 0), OWNER, ['stone']),
]
FIELDS = ('Pos', 'Motion', 'life', 'DealtDamage', 'inGround')
STATS = ('target_hit', 'bell_ring')


def shot(kind, x, z, flight, offset, data):
    """The summon 2.1 blocks from the block at (x, Y, z)."""
    at = [c + 0.5 + o - 2.1 * f for c, o, f in zip((x, Y, z), offset, flight)]
    motion = ','.join(f'{1.5 * f}d' for f in flight)
    return f'/summon {kind} ' + ' '.join(f'{v:.4f}' for v in at) + f' {{Tags:["shot"],Motion:[{motion}]' + (f',{data}' if data else '') + '}'


def program():
    ops = []

    def cmd(text, label, **more):
        ops.append({'op': 'cmd', 'cmd': text, 'label': label, **more})

    def start(n, label, block, floor):
        cmd(f'/fill 0 {Y - 1} 0 15 {Y + 8} 15 air strict', f'{label}: clear', record=False)
        cmd('/kill @e[type=!player]', f'{label}: kill', record=False)
        ops.append({'op': 'tick', 'n': 2})
        cmd(f'/fill 0 {Y - 1} 0 15 {Y - 1} 15 {floor}', f'{label}: floor')
        cmd(f'/setblock 8 {Y} 8 {block}', f'{label}: block', expect_result=1)
        ops.append({'op': 'tick', 'n': 1})
        ops.append({'op': 'sync_randoms', 'uniquifier': 7100 + n, 'entity_id': 7_100_000 + 256 * n, 'level_seed': 7100 + n})

    for rule in ('spawn_mobs', 'advance_time', 'advance_weather', 'spawn_phantoms'):
        cmd(f'/gamerule {rule} false', rule)
    cmd('/gamerule random_tick_speed 0', 'random ticks')
    cmd('/gamemode creative', 'mode', record=False)
    cmd('/forceload add 0 0', 'force')
    cmd(f'/setblock 8 {Y + 12} 8 barrier', 'perch')
    cmd(f'/tp @s 8.5 {Y + 13} 8.5', 'perch the thrower', record=False)
    ops.append({'op': 'settle', 'required_chunks': [[0, 0]]})
    for stat in STATS:
        cmd(f'/scoreboard objectives add {stat} minecraft.custom:minecraft.{stat}', stat)
        cmd(f'/scoreboard players set @s {stat} 0', stat)

    for n, (name, block, floor, flight, offset, data, states) in enumerate(SCENES):
        start(n, name, block, floor)
        cmd(shot('trident', 8, 8, flight, offset, data), f'{name}: throw', expect_result=1)
        # A returning trident is watched until the thrower, whom the vanilla side does not tick, would catch it.
        returns = 'loyalty' in name
        for tick in range(1, 16 if returns else 31):
            ops.append({'op': 'tick', 'n': 1})
            for field in FIELDS[:-1] if returns else FIELDS:
                cmd(f'/data get entity @e[tag=shot,limit=1] {field}', f'{name} tick {tick} {field}')
            for state in states:
                cmd(f'/execute if block 8 {Y} 8 {state}', f'{name} tick {tick} {state}')
        for stat in STATS:
            cmd(f'/scoreboard players get @s {stat}', f'{name}: {stat}')
    return ops


def main():
    if '--work-dir' not in sys.argv:
        sys.argv += ['--work-dir', str(driver.lab.LOCAL / 'item-trident-block-hits')]
    driver.corpus_module.groups = lambda: [('trident block hits', program())]
    return driver.main()


if __name__ == '__main__':
    raise SystemExit(main())
