#!/usr/bin/env python3
"""Burning projectiles other than arrows light the block they hit, or prime it.

`AbstractCandleBlock`, `CampfireBlock` and `TntBlock` answer any projectile that is on fire: a fire charge from a
dispenser, a blaze's or a ghast's fireball, a snowball that flew through fire. `mob_griefing` holds a mob's shot back
from campfires and TNT, not from candles; `tnt_explodes` and an adventure player hold back TNT. The blocks, the fire
left beside them and the primed TNT are compared every tick in vanilla and in Sunrise.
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
PLAYER = 'Owner:[I;' + ','.join(str(n) for n in struct.unpack('>4i', bytes(_digest))) + ']'
BLOCKS = {
    'candle': 'candle[candles=4]', 'colored candle': 'blue_candle[candles=4]', 'wet candle': 'candle[candles=4,waterlogged=true]',
    'lit candle': 'candle[candles=4,lit=true]', 'candle cake': 'candle_cake', 'colored candle cake': 'red_candle_cake',
    'campfire': 'campfire[lit=false]', 'soul campfire': 'soul_campfire[lit=false]',
    'wet campfire': 'campfire[lit=false,waterlogged=true]', 'tnt': 'tnt', 'stone': 'stone',
}
SOLID = ('candle cake', 'campfire', 'tnt', 'stone')
RULES = {'no griefing': ['/gamerule mob_griefing false'], 'no tnt': ['/gamerule tnt_explodes false'],
         'adventure': ['/gamemode adventure']}
RESET = ['/gamerule mob_griefing true', '/gamerule tnt_explodes true', '/gamemode creative']


def cases():
    """name, block, what shoots it, rules."""
    for block in BLOCKS:
        yield block, 'dispenser down', None
        yield block, 'small_fireball down', None
    for block in SOLID:
        yield block, 'dispenser east', None
        yield block, 'small_fireball east', None
        yield block, 'fireball down', None
    for block in ('candle', 'candle cake', 'campfire', 'tnt'):
        yield block, 'snowball down', None
        yield block, 'cold snowball down', None
        yield block, 'arrow down', None
        yield block, 'wither_skull down', None
        for rule in (None, 'no griefing', 'no tnt'):
            yield block, 'blaze down', rule
        yield block, 'gone blaze down', 'no griefing'
        yield block, 'arrow of a gone blaze down', 'no griefing'
        if block in ('campfire', 'tnt'):
            for away in ('moved', 'Nether'):
                for rule in (None, 'no griefing'):
                    yield block, f'{away} blaze down', rule
                    yield block, f'arrow of a {away} blaze down', rule
        for rule in (None, 'no griefing', 'adventure'):
            yield block, 'player down', rule
        for rule in ('no griefing', 'no tnt'):
            yield block, 'dispenser down', rule
    # The fire beside the block, which a mob's fireball needs `mob_griefing` for.
    for shot in ('blaze', 'gone blaze', 'moved blaze', 'Nether blaze'):
        yield 'stone', f'{shot} down', 'no griefing'


def spot(n):
    """The z of case n. A fire asks for its next tick 30 to 39 ticks ahead, and that tick stays when the fire is
    cleared: a later case's fire at the same place would get it early and could burn the TNT, by chance."""
    return 2 + 4 * (n % 4)


def shots(kind, n):
    """The commands that shoot at (8, Y, z)."""
    z = spot(n)
    kind, way = kind.rsplit(' ', 1)
    down = way == 'down'
    at = f'8.5 {Y + 2.2} {z}.5' if down else f'6.2 {Y + 0.4} {z}.5'
    motion = 'Motion:[0d,-0.6d,0d]' if down else 'Motion:[0.6d,0d,0d]'
    if kind == 'dispenser':
        # Close by, as its aim is drawn from the level's random numbers.
        x, y = (8, Y + 2) if down else (6, Y)
        return [f'/setblock {x} {y} {z} dispenser[facing={way}]{{Items:[{{Slot:0b,id:"minecraft:fire_charge",count:1}}]}}',
                f'/setblock {x} {y + 1} {z} redstone_block']
    if kind == 'blaze':
        return [f'/summon blaze 13.5 {Y} 13.5 {{NoAI:1b,Silent:1b,UUID:[I;1,2,3,{n}]}}',
                f'/summon small_fireball {at} {{{motion},Owner:[I;1,2,3,{n}]}}']
    if kind.endswith(('gone blaze', 'moved blaze', 'Nether blaze')):
        # Slow and from higher up, so that a killed blaze is removed (20 ticks) before the hit. The others live on in
        # the Nether: one goes there after the shot, one was never here.
        shot = ('arrow', 'Motion:[0d,-0.2d,0d],NoGravity:1b,Fire:100s') if kind.startswith('arrow') else (
            'small_fireball', 'Motion:[0d,-0.19d,0d],acceleration_power:0.01d')
        here = '/execute in the_nether run summon' if kind.endswith('Nether blaze') else '/summon'
        then = {'gone': ['/kill @e[type=blaze]'],
                'moved': ['/execute in the_nether run tp @e[type=blaze] 8.5 100 8.5']}.get(kind.split()[-2], [])
        return [f'{here} blaze 13.5 {Y} 13.5 {{NoAI:1b,Silent:1b,UUID:[I;1,2,3,{n}]}}',
                f'/summon {shot[0]} 8.5 {Y + 6.2} {z}.5 {{{shot[1]},Owner:[I;1,2,3,{n}]}}', *then]
    if kind == 'player':
        return [f'/summon small_fireball {at} {{{motion},{PLAYER}}}']
    data = {'snowball': ',Fire:100s', 'arrow': ',Fire:100s', 'wither_skull': ',Fire:100s',
            'fireball': ',ExplosionPower:0b'}.get(kind, '')
    return [f'/summon {kind.removeprefix("cold ")} {at} {{{motion}{data}}}']


def program():
    ops = []

    def cmd(text, label, **more):
        ops.append({'op': 'cmd', 'cmd': text, 'label': label, **more})

    for rule in ('spawn_mobs', 'advance_time', 'advance_weather', 'spawn_phantoms'):
        cmd(f'/gamerule {rule} false', rule)
    cmd('/gamerule random_tick_speed 0', 'random ticks')
    cmd('/gamemode creative', 'mode', record=False)
    cmd('/forceload add 0 0', 'force')
    cmd('/execute in the_nether run forceload add 0 0', 'force the Nether')
    cmd(f'/setblock 1 {Y + 12} 1 barrier', 'perch')
    cmd(f'/tp @s 1.5 {Y + 13} 1.5', 'perch the player', record=False)
    ops.append({'op': 'settle', 'required_chunks': [[0, 0]]})
    for n, (block, shot, rule) in enumerate(cases()):
        z = spot(n)
        name = f'{shot} on {block}' + (f', {rule}' if rule else '')
        for text in RESET:
            cmd(text, f'{name}: reset', record=False)
        cmd('/kill @e[type=!player]', f'{name}: kill', record=False)
        cmd(f'/fill 0 {Y - 1} 0 15 {Y + 8} 15 air strict', f'{name}: clear', record=False)
        ops.append({'op': 'tick', 'n': 3})
        cmd('/kill @e[type=!player]', f'{name}: kill', record=False)
        cmd(f'/fill 0 {Y - 1} 0 15 {Y - 1} 15 stone', f'{name}: floor')
        cmd(f'/setblock 8 {Y} {z} {BLOCKS[block]}', f'{name}: block', expect_result=1)
        for text in RULES.get(rule, ()):
            cmd(text, f'{name}: rule', record=False)
        ops.append({'op': 'tick', 'n': 1})
        sync = {'op': 'sync_randoms', 'uniquifier': 7300 + n, 'entity_id': 7_300_000 + 256 * n, 'level_seed': 7300 + n}
        ops.append(sync)
        for text in shots(shot, n):
            cmd(text, f'{name}: shoot', expect_result=1)
        base = BLOCKS[block].split('[')[0]
        if any(f'{away} blaze' in shot for away in ('gone', 'moved', 'Nether')):
            ops.append({'op': 'tick', 'n': 25})
            cmd('/execute if entity @e[type=blaze]', f'{name}: the blaze is alive in some dimension',
                **({} if 'gone' in shot else {'expect_result': 1}))
            cmd(f'/execute positioned 8 {Y} 8 if entity @e[type=blaze,distance=0..]', f'{name}: the blaze is here')
            cmd(f'/execute if block 8 {Y} {z} {base}', f'{name}: before the hit')
            cmd('/execute if entity @e[type=!player]', f'{name}: the shot is still there')
        for tick in range(1, 13):
            if shot.startswith('wither_skull'):
                # The skull explodes on the TNT, whose short fuse is drawn from the level's random numbers. A tick draws
                # another amount of them in vanilla and in Sunrise even without a skull, so they are set before each tick.
                ops.append({**sync, 'entity_id': sync['entity_id'] + 16 * tick})
            ops.append({'op': 'tick', 'n': 1})
            label = f'{name} tick {tick}'
            cmd(f'/execute if block 8 {Y} {z} {base}', f'{label} block')
            if base not in ('tnt', 'stone'):
                cmd(f'/execute if block 8 {Y} {z} {base}[lit=true]', f'{label} lit')
            for x, y in ((8, Y), (8, Y + 1), (7, Y)):
                cmd(f'/execute if block {x} {y} {z} fire', f'{label} fire at {x} {y}')
            for field in ('fuse', 'owner'):
                cmd(f'/data get entity @e[type=tnt,limit=1] {field}', f'{label} tnt {field}')
    for text in RESET:
        cmd(text, 'reset', record=False)
    return ops


def main():
    if '--work-dir' not in sys.argv:
        sys.argv += ['--work-dir', str(driver.lab.LOCAL / 'item-burning-projectile-blocks')]
    driver.corpus_module.groups = lambda: [('burning projectile blocks', program())]
    return driver.main()


if __name__ == '__main__':
    raise SystemExit(main())
