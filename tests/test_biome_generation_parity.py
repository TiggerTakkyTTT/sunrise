import json
import unittest
from tools import test_biome_generation_parity as generation


class BiomeGenerationCorpusTests(unittest.TestCase):
    def test_router_preset_seed_and_clipped_generation_coverage(self):
        bundle = {'settings': {'minecraft:overworld': json.dumps({'noise': {'min_y': -64, 'height': 384}})},
                  'presets': {'minecraft:overworld': '[]', 'minecraft:nether': '[]'}}
        all_fixtures = list(generation.corpus(bundle))
        self.assertEqual({f.get('source', 'multi') for f in all_fixtures}, {'multi', 'fixed', 'checkerboard', 'end'})
        fixtures = [f for f in all_fixtures if 'source' not in f and not f.get('retrogen')]
        self.assertEqual(all_fixtures, list(generation.corpus(bundle)))
        self.assertEqual(len(fixtures), 12)
        self.assertEqual(sum(f['repeats'] for f in fixtures), 16)
        self.assertEqual({f['preset'] for f in fixtures}, set(bundle['presets']))
        self.assertEqual({f['legacy'] for f in fixtures}, {False, True})
        self.assertTrue(any(f['write_min'] > f['min'] for f in fixtures))
        self.assertTrue(any(abs(f['cx']) > 1_000_000 for f in fixtures))
        for f in fixtures:
            self.assertEqual(len(f['queries']), 180)
            self.assertTrue(any(q[1] < f['min'] for q in f['queries']))
            self.assertTrue(any(q[1] >= f['min'] + f['height'] for q in f['queries']))

    def test_upgrade_height_all_sources_and_retained_cave_candidates(self):
        bundle = {'settings': {
            'minecraft:overworld': json.dumps({'noise': {'min_y': -64, 'height': 384}}),
            'minecraft:end': json.dumps({'noise': {'min_y': 0, 'height': 128}})},
            'presets': {'minecraft:overworld': '[]', 'minecraft:nether': '[]'}}
        fixtures = [f for f in generation.corpus(bundle) if f.get('retrogen')]
        self.assertEqual(len(fixtures), 48)
        self.assertEqual({f['setting'] for f in fixtures}, {'minecraft:overworld'})
        self.assertEqual({f.get('source', 'multi') for f in fixtures}, {'multi', 'fixed', 'checkerboard', 'end'})
        self.assertEqual({f['fixed_biome'] for f in fixtures if 'fixed_biome' in f},
                         {'minecraft:lush_caves', 'minecraft:dripstone_caves', 'minecraft:deep_dark',
                          'minecraft:ice_caves'})
        self.assertTrue(all((f['write_min'], f['write_max'], f['repeats']) == (-64, -1, 2) for f in fixtures))
        self.assertTrue(all(any(q[1] == 0 for q in f['queries']) for f in fixtures))

    def test_ice_caves_selection_includes_boundary_depth_and_multiple_seed_candidates(self):
        bundle = {'settings': {
            'minecraft:overworld': json.dumps({'noise': {'min_y': -64, 'height': 384}}),
            'minecraft:end': json.dumps({'noise': {'min_y': 0, 'height': 128}})},
            'presets': {'minecraft:overworld': '[]', 'minecraft:nether': '[]'}}
        selected = generation.select_ice_caves_fixtures(list(generation.corpus(bundle)), bundle)
        fixed = [f for f in selected if 'fixed_biome' in f]
        natural = [f for f in selected if 'fixed_biome' not in f]
        self.assertEqual(len(fixed), 2)
        self.assertTrue(all(f['fixed_biome'] == 'minecraft:ice_caves' and f['retrogen'] for f in fixed))
        self.assertEqual(len(natural), 3)
        boundary, warm, other_seed = natural
        self.assertEqual((boundary['seed'], boundary['cx'], boundary['cz']), (0, -7637, -1461))
        self.assertEqual(boundary['queries'], [[-122182, -18, -23374], [-122182, -18, -23378]])
        target, neighbor = boundary['queries']
        self.assertEqual(target[:2], neighbor[:2])
        self.assertEqual(sum(abs(a - b) for a, b in zip(target, neighbor)), 4)
        self.assertNotEqual(target[2] // 16, neighbor[2] // 16)

        self.assertEqual((warm['seed'], warm['cx'], warm['cz']), (0, -7638, -1459))
        self.assertEqual(warm['queries'], [[-122198, -14, -23342], [-122202, -14, -23342]])
        target, neighbor = warm['queries']
        self.assertEqual(target[1], -14)
        self.assertEqual(sum(abs(a - b) for a, b in zip(target, neighbor)), 4)
        self.assertEqual(target[0] // 16, neighbor[0] // 16)
        self.assertNotEqual(boundary['queries'][0][1], warm['queries'][0][1])
        self.assertEqual((other_seed['seed'], other_seed['cx'], other_seed['cz']), (20260607, 3312, 8139))
        self.assertEqual(other_seed['queries'], [[53006, -34, 130234], [53006, -34, 130238]])
        self.assertEqual(sum(abs(a - b) for a, b in zip(*other_seed['queries'])), 4)
        self.assertNotEqual(other_seed['seed'], boundary['seed'])
        self.assertFalse(any(f.get('retrogen', False) for f in natural))

        decoy = dict(boundary, seed=1)
        candidates = [decoy, boundary, warm, other_seed]

        def output_rows(fixture, queries):
            rows = ['fill 0']
            for section in range(fixture['height'] // 16):
                rows.append(f'section {section}')
                rows.extend(['biome minecraft:plains'] * 64)
            rows.extend(f'query {biome}' for biome in queries)
            return rows

        outputs = generation.oracle_query_outputs(
            output_rows(decoy, ['minecraft:plains', 'minecraft:plains']) +
            output_rows(boundary, ['minecraft:ice_caves', 'minecraft:frozen_ocean']) +
            output_rows(warm, ['minecraft:ice_caves', 'minecraft:warm_probe']) +
            output_rows(other_seed, ['minecraft:ice_caves', 'minecraft:deep_cold_ocean']), candidates)
        temperatures = {
            'minecraft:ice_caves': 0.0,
            'minecraft:frozen_ocean': 0.0,
            'minecraft:warm_probe': 0.05,
            'minecraft:deep_cold_ocean': 0.5,
        }
        self.assertEqual(
            generation.select_natural_ice_caves_candidates(candidates, outputs, temperatures),
            [boundary, warm, other_seed],
        )
        with self.assertRaisesRegex(ValueError, 'two distinct Ice Caves samples'):
            generation.select_natural_ice_caves_candidates(
                [boundary], [['minecraft:ice_caves', 'minecraft:frozen_ocean']], temperatures,
            )
        with self.assertRaisesRegex(ValueError, 'warmer biome'):
            generation.select_natural_ice_caves_candidates(
                [boundary, warm],
                [['minecraft:ice_caves', 'minecraft:frozen_ocean'], ['minecraft:ice_caves', 'minecraft:frozen_ocean']],
                temperatures,
            )
        with self.assertRaisesRegex(ValueError, 'multiple seeds'):
            generation.select_natural_ice_caves_candidates(
                [boundary, warm],
                [['minecraft:ice_caves', 'minecraft:frozen_ocean'], ['minecraft:ice_caves', 'minecraft:warm_probe']],
                temperatures,
            )


if __name__ == '__main__':
    unittest.main()
