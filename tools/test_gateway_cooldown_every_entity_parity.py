#!/usr/bin/env python3
"""Entities of many kinds take an End gateway's cooldown on vanilla's tick.

`Entity.checkInsideBlocks` gives `EndGatewayBlock.entityInside` the one `MutableBlockPos` its walk moves, and
`Level.blockEvent` keeps it, so the event that sets the gateway's 40 ticks again runs at the last block of the box the
entity was in. How long the gateway stays closed depends on the size, the place and the move of the entity that closed
it: 41 ticks after a minecart or an item, 40 after a boat or primed TNT.

The cases of `test_gateway_cooldown_trip_parity` with many kinds: alone with a portal cooldown of its own, two in one
gateway, two kinds on one tick, fast ones flying through, and one in two gateways side by side.
"""
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT))
from tools import test_command_exec_parity as driver
from tools import test_gateway_cooldown_trip_parity as trip

KINDS = {kind: '' for kind in (
    'oak_boat', 'oak_chest_boat', 'bamboo_raft', 'bamboo_chest_raft', 'minecart', 'chest_minecart', 'furnace_minecart',
    'hopper_minecart', 'tnt_minecart', 'spawner_minecart', 'armor_stand', 'arrow', 'spectral_arrow', 'trident',
    'experience_orb', 'snowball', 'egg', 'experience_bottle', 'marker', 'item_display', 'block_display', 'text_display',
    'interaction', 'ender_pearl', 'small_fireball', 'wind_charge',
    'shulker_bullet')}
KINDS |= {'pig': ',NoAI:1b', 'zombie': ',NoAI:1b', 'bat': ',NoAI:1b', 'ghast': ',NoAI:1b', 'spider': ',NoAI:1b',
          'item': ',Item:{id:"minecraft:coal"}', 'tnt': ',fuse:200s',
          'falling_block': ',BlockState:{Name:"minecraft:sand"},Time:1', 'firework_rocket': ',LifeTime:200'}
STILL = '0d,0d,0d'


def one(kind, tag, more='', x=2.5, y=200.2, z=2.5, motion=STILL):
    # Two different items, which do not merge.
    own = KINDS[kind].replace('coal', 'stone') if tag == 'b' else KINDS[kind]
    return f'{kind} {x} {y} {z} {{Tags:["{tag}"],NoGravity:1b,Motion:[{motion}]{own}{more}}}'


CASES = []
for k in KINDS:
    CASES += [(f'{k} and {k}', 200, [one(k, 'a'), one(k, 'b')], 50, {})]
    CASES += [(f'{k} cooling {n}', 200, [one(k, 'a', f',PortalCooldown:{n}')], n + 8, {}) for n in (20, 45)]
# Not a boat with a pig, which it picks up, nor with an item, which it pushes out.
PAIRS = 'oak_boat', 'minecart', 'pig', 'item', 'tnt', 'snowball', 'arrow'
CASES += [(f'{a} then {b}', 200, [one(a, 'a'), one(b, 'b')], 50, {}) for a in PAIRS for b in PAIRS
          if a != b and {a, b} not in ({'oak_boat', 'pig'}, {'oak_boat', 'item'})]
CASES += [(f'{k} flying {motion} from {x} {y} {z}', 200, [one(k, 'a', '', x, y, z, motion)], 60,
           {8: '/summon ' + one('item', 'b')})
          for k in ('arrow', 'minecart', 'item', 'oak_boat', 'tnt', 'pig', 'falling_block', 'shulker_bullet')
          for x, y, z, motion in (
              (-2.5, 200.3, 2.5, '3d,0d,0d'), (7.5, 200.3, 2.8, '-3d,0d,0d'), (2.5, 206.5, 2.5, '0d,-3d,0d'),
              (2.2, 194.5, 2.5, '0d,3d,0d'), (-3.5, 205.6, -2.5, '2.1d,-1.9d,1.7d'),
              (8.3, 204.9, 7.9, '-1.7d,-1.3d,-1.5d'), (1.4, 200.3, 2.5, '0.4d,0d,0d'))]
CASES += [(f'{k} in two gateways, next at {x}', 200, [one(k, 'a', '', 3.0), one('item', 'b', '', x)], 50,
           {0: trip.BOTH})
          for k in ('minecart', 'pig', 'item', 'tnt', 'arrow', 'falling_block') for x in (2.5, 3.5)]


def main():
    if '--work-dir' not in sys.argv:
        sys.argv += ['--work-dir', str(driver.lab.LOCAL / 'gateway-cooldown-every-entity')]
    trip.CASES = CASES
    driver.corpus_module.groups = lambda: [('gateway cooldown every entity', trip.program())]
    return driver.main()


if __name__ == '__main__':
    raise SystemExit(main())
