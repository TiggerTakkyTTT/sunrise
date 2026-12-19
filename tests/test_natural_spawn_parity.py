import random
import unittest

from tools import test_chunk_generation_parity as chunk_parity
from tools import test_natural_spawn_parity as parity


class NaturalSpawnFixtureTests(unittest.TestCase):
    def test_explicit_light_requirement_is_serialized_for_generated_cases(self):
        world = parity.World(random.Random(0))
        world.light('1,2,3,1,2,3', 4, 0)
        world.require_explicit_light()

        tokens = dict(token.split('=', 1) for token in world.tokens().split())
        self.assertEqual(tokens['requirelight'], '1')
        self.assertEqual(tokens['l0'], '1,2,3,1,2,3/4,0')

    def test_generated_ice_caves_case_covers_blocks_biomes_and_both_light_layers(self):
        _, x, y, z = parity.ICE_CAVES_GENERATED_SPAWN_SITE
        center = (x >> 4, z >> 4)
        names = ['minecraft:air', 'minecraft:packed_ice']
        chunks, lights = {}, {}
        for cx in range(center[0] - 1, center[0] + 2):
            for cz in range(center[1] - 1, center[1] + 2):
                pos = (cx, cz)
                rows = {}
                for block_y in range(-1, 4):
                    states = ['0'] * 256
                    if block_y == y - 1 and pos == center:
                        states[(z & 15) * 16 + (x & 15)] = '1'
                    rows[block_y] = ' '.join(states)
                qrow = ' '.join(['minecraft:ice_caves'] * 16)
                chunks[pos] = {'q': {-1: qrow, 0: qrow}, 'y': rows}
                lights[pos] = {
                    light_y: ('0' * 256, '0' * 256)
                    for light_y in range(parity.ICE_CAVES_GENERATED_LIGHT_Y[0], parity.ICE_CAVES_GENERATED_LIGHT_Y[1] + 1)
                }

        case = parity.generated_ice_caves_spawn_case(chunks, lights, names)
        tokens = dict(token.split('=', 1) for token in case.split()[1:])
        self.assertEqual(case.split()[0], f'ice-caves-generated/{parity.ICE_CAVES_GENERATED_SPAWN_SEED}')
        self.assertEqual(tokens['start'], f'{x},{y},{z}')
        self.assertEqual(tokens['requirelight'], '1')
        self.assertEqual(tokens['biome'], 'minecraft:plains')  # uncovered quart cells cannot default to Ice Caves

        world = parity.generated_ice_caves_spawn_world(chunks, lights, names)
        self.assertEqual(len(world.biomes), 242)

        def box_contains(item, px, py, pz):
            coords = list(map(int, item.split('/', 1)[0].split(',')))
            return coords[0] <= px <= coords[3] and coords[1] <= py <= coords[4] and coords[2] <= pz <= coords[5]

        self.assertTrue(any(box_contains(item, x, y - 1, z) and item.endswith('/minecraft:packed_ice') for item in world.blocks))
        self.assertTrue(any(box_contains(item, x, y, z) and item.endswith('/minecraft:ice_caves') for item in world.biomes))
        self.assertTrue(any(box_contains(item, x, y, z) and item.endswith('/0,0') for item in world.lights))
        with self.assertRaisesRegex(ValueError, 'leave a gap'):
            parity._assert_spawn_row_coverage(world.lights[1:], x - 20, -1, z - 20,
                                              x + 20, 3, z + 20, 'light')
