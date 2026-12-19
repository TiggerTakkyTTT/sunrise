import unittest

from tools.test_material_stage_parity import carving_fixture


class MaterialStageCarvingFixtureTests(unittest.TestCase):
    def setUp(self):
        self.facts = {
            "defaults": {
                "minecraft:grass_block": 1,
                "minecraft:mycelium": 2,
                "minecraft:dirt": 3,
                "minecraft:bedrock": 4,
            }
        }

    def test_synthetic_mask_covers_chunk_edges_and_both_filter_modes(self):
        fixture = carving_fixture(
            {"min": -64, "height": 256, "sea": 63}, self.facts
        )

        self.assertEqual(fixture["filters"], [0, 1])
        self.assertIn([15, 15, -63, 184], fixture["spans"])
        self.assertIn([8, 8, -63, 184], fixture["spans"])
        self.assertTrue(any(state == 4 for _, _, _, state in fixture["initial"]))

    def test_generated_mask_fixtures_do_not_stack_test_masks(self):
        fixture = carving_fixture(
            {"min": -64, "height": 256, "sea": 63, "biome_source": "multi_noise"},
            self.facts,
        )

        self.assertEqual(fixture["filters"], [])
        self.assertTrue(fixture["spans"])


if __name__ == "__main__":
    unittest.main()
