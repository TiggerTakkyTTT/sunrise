#!/usr/bin/env python3
"""A burning arrow or trident goes out inside a filled cauldron or powder snow, and changes the block.

`LayeredCauldronBlock` and `PowderSnowBlock.entityInside` answer an entity on fire before it goes out: the cauldron
loses a level (a powder snow cauldron turns to water), powder snow melts. The projectile's `mayInteract` guards both,
so `mob_griefing` holds a mob's shot back, and powder snow asks for `mob_griefing` whoever shot. The block and the
projectile's fire and place are compared every tick in vanilla and in Sunrise.
"""
import hashlib
import struct
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT))
from tools import test_command_exec_parity as driver

Y = 200
# UUIDUtil.createOfflinePlayerUUID("Player")
_digest = bytearray(hashlib.md5(b'OfflinePlayer:Player').digest())
_digest[6] = _digest[6] & 0x0f | 0x30
_digest[8] = _digest[8] & 0x3f | 0x80
OWNERS = {'': '', 'player': ',Owner:[I;' + ','.join(str(n) for n in struct.unpack('>4i', bytes(_digest))) + ']',
          'mob': ',Owner:[I;1,2,3,{n}]'}
CAULDRONS = [f'{kind}[level={level}]' for kind in ('water_cauldron', 'powder_snow_cauldron') for level in (1, 2, 3)]
BLOCKS = CAULDRONS + ['powder_snow', 'lava_cauldron', 'cauldron', 'stone']
STATES = CAULDRONS + ['cauldron', 'lava_cauldron', 'powder_snow', 'air']


def cases():
    """block, projectile, way, fire, owner, mob_griefing."""
    for block in BLOCKS:
        for kind in ('arrow', 'trident', 'snowball'):
            yield block, kind, 'down', 200, '', True
        yield block, 'arrow', 'down', 0, '', True
    for block in ('water_cauldron[level=3]', 'powder_snow_cauldron[level=2]', 'powder_snow'):
        yield block, 'spectral_arrow', 'down', 200, '', True
        for kind in ('arrow', 'trident'):
            for owner in ('player', 'mob'):
                for griefing in (True, False):
                    yield block, kind, 'down', 200, owner, griefing
            yield block, kind, 'down', 200, '', False
            yield block, kind, 'east', 200, '', True


def program():
    ops = []

    def cmd(text, label, **more):
        ops.append({'op': 'cmd', 'cmd': text, 'label': label, **more})

    for rule in ('spawn_mobs', 'advance_time', 'advance_weather', 'spawn_phantoms'):
        cmd(f'/gamerule {rule} false', rule)
    cmd('/gamerule random_tick_speed 0', 'random ticks')
    cmd('/gamemode creative', 'mode', record=False)
    cmd('/forceload add 0 0', 'force')
    cmd(f'/setblock 1 {Y + 12} 1 barrier', 'perch')
    cmd(f'/tp @s 1.5 {Y + 13} 1.5', 'perch the player', record=False)
    ops.append({'op': 'settle', 'required_chunks': [[0, 0]]})
    for n, (block, kind, way, fire, owner, griefing) in enumerate(cases()):
        name = f'{kind} {way} into {block}, fire {fire}, owner {owner or "none"}, griefing {griefing}'
        cmd('/kill @e[type=!player]', f'{name}: kill', record=False)
        cmd(f'/fill 0 {Y - 1} 0 15 {Y + 8} 15 air strict', f'{name}: clear', record=False)
        ops.append({'op': 'tick', 'n': 3})
        cmd('/kill @e[type=!player]', f'{name}: kill', record=False)
        cmd(f'/fill 0 {Y - 1} 0 15 {Y - 1} 15 stone', f'{name}: floor')
        cmd(f'/setblock 8 {Y} 8 {block}', f'{name}: block', expect_result=1)
        cmd(f'/gamerule mob_griefing {str(griefing).lower()}', f'{name}: rule', record=False)
        if owner == 'mob':
            cmd(f'/summon cow 13.5 {Y} 13.5 {{NoAI:1b,Silent:1b,UUID:[I;1,2,3,{n}]}}', f'{name}: owner', expect_result=1)
        ops.append({'op': 'tick', 'n': 1})
        ops.append({'op': 'sync_randoms', 'uniquifier': 7600 + n, 'entity_id': 7_600_000 + 256 * n, 'level_seed': 7600 + n})
        at = f'8.5 {Y + 2.4} 8.5' if way == 'down' else f'5.6 {Y + 0.6} 8.5'
        motion = '[0d,-0.9d,0d]' if way == 'down' else '[0.9d,0d,0d]'
        cmd(f'/summon {kind} {at} {{Motion:{motion},Fire:{fire}s{OWNERS[owner].format(n=n)}}}', f'{name}: shoot', expect_result=1)
        for tick in range(1, 9):
            ops.append({'op': 'tick', 'n': 1})
            label = f'{name} tick {tick}'
            for state in STATES:
                cmd(f'/execute if block 8 {Y} 8 {state}', f'{label} {state}')
            for field in ('Fire', 'Pos', 'Motion', 'inGround', 'inBlockState'):
                cmd(f'/data get entity @e[type={kind},limit=1] {field}', f'{label} {field}')
    cmd('/gamerule mob_griefing true', 'reset', record=False)
    return ops


def main():
    if '--work-dir' not in sys.argv:
        sys.argv += ['--work-dir', str(driver.lab.LOCAL / 'item-burning-arrow-extinguish')]
    driver.corpus_module.groups = lambda: [('burning arrow extinguish', program())]
    return driver.main()


if __name__ == '__main__':
    raise SystemExit(main())
