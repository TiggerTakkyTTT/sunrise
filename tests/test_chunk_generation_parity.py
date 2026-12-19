import unittest

from tools import test_chunk_generation_parity as parity


class ChunkGenerationParityFixtureTests(unittest.TestCase):
    def test_noise_solid_rows_parse_and_compare_as_256_bit_y_masks(self):
        vanilla_row = '0001' + '0000' * 15
        rust_row = '0000' + '0000' * 15
        vanilla = parity.parse_dump(['chunk -7637 -1461', f'o -64 {vanilla_row}'])
        rust = parity.parse_dump(['chunk -7637 -1461', f'o -64 {rust_row}'])
        self.assertEqual(vanilla[(-7637, -1461)]['o'], {-64: vanilla_row})
        self.assertEqual(parity.compare_noise_solid_rows(vanilla, vanilla, 'fixture'), 0)
        self.assertEqual(parity.compare_noise_solid_rows(vanilla, rust, 'fixture', limit=0), 1)

        with self.assertRaisesRegex(ValueError, '64 lowercase hex digits'):
            parity.parse_dump(['chunk -7637 -1461', 'o -64 0000'])

    def test_ice_caves_stage_fixtures_cover_each_stage_for_each_witness(self):
        fixtures = parity.fixtures_for_mode(ice_caves=True)
        self.assertEqual(
            parity.stage_fixtures_for_mode(),
            [(stage, fixture) for stage in ('noise', 'surface', 'carvers') for fixture in fixtures],
        )

    def test_ice_caves_mode_selects_biome_sample_and_small_and_large_feature_witnesses(self):
        self.assertEqual(parity.fixtures_for_mode(), [])
        self.assertEqual(
            parity.fixtures_for_mode(ice_caves=True),
            [
                (0, 'overworld', '-7637,-1461,-7637,-1461',
                 'natural Ice Caves quart sample at -122182,-18,-23374'),
                (0, 'overworld', '-7633,-1460,-7633,-1460',
                 'natural Ice Caves feature witness at -7633,-1460'),
                (0, 'overworld', '-7632,-1462,-7632,-1462',
                 'natural Ice Caves large icicle witness at -7632,-1462'),
            ],
        )

    def test_vanilla_feature_witness_checks_counts_and_glow_lichen_absence(self):
        names = [
            'minecraft:air',
            'minecraft:ice_crystal[facing=up,waterlogged=false]',
            'minecraft:icicle[attached=true,thickness=tip,vertical_direction=down,waterlogged=false]',
            'minecraft:brittle_ice[age=0]',
            'minecraft:glow_lichen[up=true]',
        ]
        blocks = '1 2 2 ' + '3 ' * 12
        chunk = {'q': {0: 'minecraft:ice_caves'}, 'y': {0: blocks.strip()}}
        chunks = {(-7633, -1460): chunk}
        expected = {
            'minecraft:ice_crystal': 1,
            'minecraft:icicle': 2,
            'minecraft:brittle_ice': 12,
            'minecraft:glow_lichen': 0,
        }
        self.assertEqual(parity.assert_vanilla_ice_caves_feature_witness(chunks, names), expected)

        chunks[(-7633, -1460)] = {'q': chunk['q'], 'y': {0: blocks + '4'}}
        with self.assertRaisesRegex(ValueError, 'block counts'):
            parity.assert_vanilla_ice_caves_feature_witness(chunks, names)

    def test_vanilla_large_icicle_witness_requires_packed_ice(self):
        names = ['minecraft:packed_ice']
        chunk = {'q': {0: 'minecraft:ice_caves'}, 'y': {0: '0 0 0'}}
        chunks = {(-7632, -1462): chunk}
        self.assertEqual(parity.assert_vanilla_ice_caves_large_feature_witness(chunks, names), 3)

        chunks[(-7632, -1462)] = {'q': chunk['q'], 'y': {0: ''}}
        with self.assertRaisesRegex(ValueError, 'no packed ice'):
            parity.assert_vanilla_ice_caves_large_feature_witness(chunks, names)

    def test_light_dump_requires_every_explicit_sky_and_block_row(self):
        sky = 'f' * 256
        block = '0' * 256
        parsed = parity.parse_light_dump(
            ['chunk -7633 -1460', f'l -2 {sky} {block}', f'l -1 {sky} {block}'], -2, -1,
        )
        self.assertEqual(parsed[(-7633, -1460)], {-2: (sky, block), -1: (sky, block)})
        self.assertEqual(parity.compare_light_dumps(parsed, parsed), [])

        with self.assertRaisesRegex(ValueError, 'incomplete light rows'):
            parity.parse_light_dump(['chunk -7633 -1460', f'l -2 {sky} {block}'], -2, -1)
        with self.assertRaisesRegex(ValueError, '256 lowercase hex digits'):
            parity.parse_light_dump(['chunk -7633 -1460', 'l -2 0 0'], -2, -2)

    def test_seed_zero_generated_ice_caves_spawn_site_contract(self):
        names = ['minecraft:air', 'minecraft:packed_ice']
        x, y, z = -122124, -2, -23349
        local_x, local_z = x & 15, z & 15
        qrow = ['minecraft:plains'] * 16
        qrow[((local_z >> 2) * 4) + (local_x >> 2)] = 'minecraft:ice_caves'

        def state_row(block_id):
            states = ['0'] * 256
            states[local_z * 16 + local_x] = str(block_id)
            return ' '.join(states)

        chunk = {
            'q': {-1: ' '.join(qrow)},
            'y': {-3: state_row(1), -2: state_row(0), -1: state_row(0)},
        }
        self.assertEqual(
            parity.assert_ice_caves_spawn_site({(x >> 4, z >> 4): chunk}, names),
            (x, y, z),
        )
        chunk['q'][-1] = 'minecraft:plains ' * 16
        with self.assertRaisesRegex(ValueError, 'not in Ice Caves'):
            parity.assert_ice_caves_spawn_site({(x >> 4, z >> 4): chunk}, names)


if __name__ == '__main__':
    unittest.main()
