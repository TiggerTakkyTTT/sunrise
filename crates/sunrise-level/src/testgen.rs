//! Simple rolling terrain used only until the vanilla overworld generator is
//! bound (`--test-terrain`). Not vanilla generation.
use crate::{chunk::Chunk, chunk::LevelShape, chunk_streamer::ChunkGenerator};
use sunrise_world::registry::BlockRegistry;

pub struct TestTerrain {
    shape: LevelShape,
    stone: u32,
    dirt: u32,
    grass: u32,
    water: u32,
    sand: u32,
    bedrock: u32,
    log: u32,
    leaves: u32,
    short_grass: u32,
    plains: u16,
}
impl TestTerrain {
    pub fn new(
        registry: &BlockRegistry,
        biomes: &crate::biome::Biomes,
        shape: LevelShape,
    ) -> crate::Result<Self> {
        let id = |name: &str| -> crate::Result<u32> {
            Ok(registry
                .default_state(name)
                .ok_or_else(|| format!("missing {name}"))?
                .0)
        };
        Ok(Self {
            shape,
            stone: id("minecraft:stone")?,
            dirt: id("minecraft:dirt")?,
            grass: id("minecraft:grass_block")?,
            water: id("minecraft:water")?,
            sand: id("minecraft:sand")?,
            bedrock: id("minecraft:bedrock")?,
            log: id("minecraft:oak_log")?,
            leaves: registry
                .resolve(&sunrise_world::chunk::BlockState {
                    name: "minecraft:oak_leaves".into(),
                    properties: [
                        ("distance".to_owned(), "1".to_owned()),
                        ("persistent".to_owned(), "false".to_owned()),
                        ("waterlogged".to_owned(), "false".to_owned()),
                    ]
                    .into(),
                })?
                .0,
            short_grass: id("minecraft:short_grass")?,
            plains: biomes.id("minecraft:plains"),
        })
    }
    fn height(x: i32, z: i32) -> i32 {
        let (x, z) = (f64::from(x), f64::from(z));
        let h = 68.0 // java-math: Sunrise-only test terrain, not vanilla generation
            + 10.0 * (x / 47.0).sin() * (z / 61.0).cos() // java-math: test terrain
            + 5.0 * ((x + z) / 23.0).sin() // java-math: test terrain
            + 3.0 * (x / 11.0).cos() * (z / 13.0).sin(); // java-math: test terrain
        h as i32
    }
}
fn hash(x: i32, z: i32) -> u32 {
    let mut h = (x as u32).wrapping_mul(0x9E37_79B1) ^ (z as u32).wrapping_mul(0x85EB_CA77);
    h ^= h >> 15;
    h = h.wrapping_mul(0x2C1B_3C6D);
    h ^ (h >> 12)
}
impl ChunkGenerator for TestTerrain {
    type Worker = ();
    fn worker(&self) {}
    fn proto(&self, w: &mut (), x: i32, z: i32) -> Result<crate::chunk_streamer::Proto, String> {
        Ok(Box::new(self.generate(w, x, z)))
    }
    // The proto already has all terrain and features. The last FULL ring
    // needs these blocks for lighting without promoting its neighbours.
    fn light_view(&self, proto: &crate::chunk_streamer::Proto) -> Option<Chunk> {
        proto.downcast_ref::<Chunk>().cloned()
    }
    fn finish(&self, proto: crate::chunk_streamer::Proto) -> Chunk {
        let mut chunk = *proto.downcast::<Chunk>().expect("test terrain proto");
        chunk.fresh = true;
        chunk
    }
}
impl TestTerrain {
    fn generate(&self, _: &mut (), cx: i32, cz: i32) -> Chunk {
        let mut chunk = Chunk::with_layout(cx, cz, self.shape.column());
        for s in &mut chunk.sections {
            std::sync::Arc::make_mut(s).biomes = sunrise_core::paletted::PalettedContainer::new(
                crate::chunk::BIOME_STRATEGY,
                u32::from(self.plains),
            );
        }
        for z in 0..16 {
            for x in 0..16 {
                let (wx, wz) = (cx * 16 + x, cz * 16 + z);
                let max_y = self.shape.max_y() - 1;
                let h = Self::height(wx, wz).clamp(self.shape.min_y, max_y);
                let water_top = 62.clamp(self.shape.min_y, max_y);
                for y in self.shape.min_y..=h.max(water_top) {
                    let b = if y == self.shape.min_y {
                        self.bedrock
                    } else if y > h && y <= water_top {
                        self.water
                    } else if y < h - 3 {
                        self.stone
                    } else if h <= 63 {
                        self.sand
                    } else if y == h {
                        self.grass
                    } else {
                        self.dirt
                    };
                    chunk.set(x, y, z, b);
                }
                if h > 63 && hash(wx, wz).is_multiple_of(13) {
                    chunk.set(x, h + 1, z, self.short_grass);
                }
            }
        }
        // Trees fully inside the chunk.
        for z in 2..14 {
            for x in 2..14 {
                let (wx, wz) = (cx * 16 + x, cz * 16 + z);
                let h = Self::height(wx, wz);
                if h <= 64 || !hash(wx, wz).is_multiple_of(97) {
                    continue;
                }
                for y in h + 1..h + 6 {
                    chunk.set(x, y, z, self.log);
                }
                for dy in 3..7 {
                    let r = if dy >= 5 { 1 } else { 2 };
                    for dz in -r..=r {
                        for dx in -r..=r {
                            if chunk.get(x + dx, h + dy, z + dz) == 0 {
                                chunk.set(x + dx, h + dy, z + dz, self.leaves);
                            }
                        }
                    }
                }
            }
        }
        for s in &mut chunk.sections {
            std::sync::Arc::make_mut(s).compact();
        }
        chunk
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_terrain_stays_inside_the_dimension_build_range() {
        let terrain = TestTerrain {
            shape: LevelShape::NETHER,
            stone: 1,
            dirt: 2,
            grass: 3,
            water: 4,
            sand: 5,
            bedrock: 6,
            log: 7,
            leaves: 8,
            short_grass: 9,
            plains: 1,
        };
        let chunk = terrain.generate(&mut (), 0, 0);
        assert_eq!(chunk.min_y(), -64); // Nether chunks retain vanilla's widened column.
        assert_eq!(chunk.get(0, -1, 0), 0);
        assert_ne!(chunk.get(0, 64, 0), 0);
        assert_eq!(chunk.get(0, 256, 0), 0);
    }
}
