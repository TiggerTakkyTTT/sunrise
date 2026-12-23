//! `DebugLevelSource`: the `minecraft:debug` generator of the Debug world preset,
//! a grid of every block state floating over a layer of barriers, plus (26.4)
//! a catalogue grid of every creatable entity type in the negative X/Z quadrant.
use crate::chunk::{Chunk, LevelShape};
use sunrise_core::nbt::{Compound, Tag};
use sunrise_level::chunk_streamer::ChunkGenerator;
use sunrise_world::registry::BlockRegistry;

/// `DebugLevelSource.HEIGHT`: the layer the block states stand in.
pub const HEIGHT: i32 = 70;
/// `DebugLevelSource.BARRIER_HEIGHT`.
pub const BARRIER_HEIGHT: i32 = 60;
/// `DebugLevelSource.ENTITY_SPACING`: spacing between entity catalogue columns.
pub const ENTITY_SPACING: i32 = 8;
/// `DebugLevelSource.MOB_HEIGHT`: Y coordinate for adult/non-ageable catalogue entities.
pub const MOB_HEIGHT: i32 = 70;
/// `DebugLevelSource.MOB_BABY_HEIGHT`: Y coordinate for age-locked baby catalogue entities.
pub const MOB_BABY_HEIGHT: i32 = 76;

/// The debug world's generator: every block state in registry order
/// (`ALL_BLOCKS`) on a square grid, one every other block, at `HEIGHT`,
/// and every creatable entity type in `EntityTypes` order on an 8-block grid
/// in the negative X/Z quadrant (`spawnOriginalMobs`).
pub struct DebugTerrain {
    shape: LevelShape,
    biome: u16,
    barrier: u32,
    /// `ALL_BLOCKS.size()`: block states are numbered in that order, so the
    /// state at an index is the state with that id.
    states: u32,
}
impl DebugTerrain {
    /// The generator of a world whose overworld is `minecraft:debug`.
    pub fn from_settings(
        settings: &Tag,
        registry: &BlockRegistry,
        biomes: &crate::biome::Biomes,
        shape: LevelShape,
    ) -> Option<Self> {
        let generator = settings
            .get("dimensions")?
            .get("minecraft:overworld")?
            .get("generator")?;
        if crate::save::text(generator.get("type"))?.trim_start_matches("minecraft:") != "debug" {
            return None;
        }
        Some(Self {
            shape,
            // `FixedBiomeSource(plains)`.
            biome: biomes.id("minecraft:plains"),
            barrier: registry.default_state("minecraft:barrier")?.0,
            states: u32::try_from(registry.len()).ok()?,
        })
    }
    /// `DebugLevelSource.getBlockStateFor`: the state id at a block column
    /// (air, id 0, where the grid has none).
    pub fn state_for(&self, x: i32, z: i32) -> u32 {
        grid_state(self.states, x, z)
    }
    /// `DebugLevelSource.getEntityTypeFor`: the entity type id at a block column
    /// in the negative X/Z entity catalogue grid, if any.
    pub fn entity_type_for(x: i32, z: i32) -> Option<&'static str> {
        entity_grid_type(mod_api::__private::entity_types::VANILLA_NAMES, x, z)
    }
}
/// `DebugLevelSource.GRID_WIDTH` and `GRID_HEIGHT` for `count` entries:
/// `Mth.ceil(Mth.sqrt(size))` and `ceil(size / width)`.
fn grid(count: u32) -> (i32, i32) {
    let width = (count as f32).sqrt().ceil() as i32;
    let height = (count as f32 / width as f32).ceil() as i32;
    (width, height)
}
/// `getBlockStateFor(worldX, worldZ)` as a state id.
fn grid_state(count: u32, mut x: i32, mut z: i32) -> u32 {
    let (width, height) = grid(count);
    if x > 0 && z > 0 && x % 2 != 0 && z % 2 != 0 {
        x /= 2;
        z /= 2;
        if x < width && z < height {
            let index = (x * width + z).unsigned_abs();
            if index < count {
                return index;
            }
        }
    }
    0
}
/// `DebugLevelSource.getEntityTypeFor(worldX, worldZ)` against `all_entities`.
fn entity_grid_type<'a>(
    all_entities: &'a [&'a str],
    mut world_x: i32,
    mut world_z: i32,
) -> Option<&'a str> {
    let count = u32::try_from(all_entities.len()).ok()?;
    if count == 0 {
        return None;
    }
    let (width, height) = grid(count);
    world_x = world_x.checked_neg()?;
    world_z = world_z.checked_neg()?;
    if world_x > 0 && world_z > 0 && world_x % ENTITY_SPACING == 0 && world_z % ENTITY_SPACING == 0
    {
        world_x = (world_x - 1) / ENTITY_SPACING;
        world_z = (world_z - 1) / ENTITY_SPACING;
        if world_x < width && world_z < height {
            let index = (world_x * width + world_z).unsigned_abs() as usize;
            return all_entities.get(index).copied();
        }
    }
    None
}
/// `EntityType.create(level, EntitySpawnReason.COMMAND)` returns `null` only
/// for `EntityTypes.PLAYER` (`EntityType.Builder.createNothing`).
fn is_creatable_entity(entity_id: &str) -> bool {
    entity_id != "minecraft:player"
}
/// `EntityType.getDescriptionId()`: `"entity.<namespace>.<path>"`.
fn entity_description_key(entity_id: &str) -> String {
    match entity_id.split_once(':') {
        Some((ns, path)) => format!("entity.{ns}.{path}"),
        None => format!("entity.minecraft.{entity_id}"),
    }
}
/// Build the NBT tag matching `DebugLevelSource.spawnEntity` + `addEntity`.
fn build_debug_entity_tag(
    entity_id: &str,
    world_x: i32,
    y: f64,
    world_z: i32,
    is_mob: bool,
    baby_start_age: Option<i32>,
) -> Tag {
    let mut tag = Compound::new();
    tag.insert("id".into(), Tag::String(entity_id.into()));
    tag.insert(
        "Pos".into(),
        Tag::List(vec![
            Tag::Double(f64::from(world_x).to_bits()),
            Tag::Double(y.to_bits()),
            Tag::Double(f64::from(world_z).to_bits()),
        ]),
    );
    tag.insert(
        "Rotation".into(),
        Tag::List(vec![
            Tag::Float(0.0f32.to_bits()),
            Tag::Float(0.0f32.to_bits()),
        ]),
    );
    tag.insert("Invulnerable".into(), Tag::Byte(1));
    let mut custom_name = Compound::new();
    custom_name.insert(
        "translate".into(),
        Tag::String(entity_description_key(entity_id).as_str().into()),
    );
    tag.insert("CustomName".into(), Tag::Compound(custom_name));
    if is_mob {
        tag.insert("NoAI".into(), Tag::Byte(1));
    }
    if let Some(age) = baby_start_age {
        tag.insert("Age".into(), Tag::Int(age));
        tag.insert("AgeLocked".into(), Tag::Byte(1));
    }
    Tag::Compound(tag)
}
/// `DebugLevelSource.spawnOriginalMobs` for one freshly generated chunk `(cx, cz)`.
pub fn debug_entities_for_chunk(cx: i32, cz: i32) -> Vec<Tag> {
    let mut entities = Vec::new();
    for x in 0..16 {
        for z in 0..16 {
            let world_x = cx * 16 + x;
            let world_z = cz * 16 + z;
            let Some(entity_id) = DebugTerrain::entity_type_for(world_x, world_z) else {
                continue;
            };
            if !is_creatable_entity(entity_id) {
                continue;
            }
            let species = crate::mobs::species::of_vanilla_id(entity_id);
            let is_mob = species.is_some();
            entities.push(build_debug_entity_tag(
                entity_id,
                world_x,
                f64::from(MOB_HEIGHT),
                world_z,
                is_mob,
                None,
            ));
            if let Some(species) = species
                && crate::mobs::finalize::ageable(species)
                && crate::mobs::species::can_be_a_baby(species)
            {
                let start_age = crate::mobs::finalize::baby_start_age(species);
                entities.push(build_debug_entity_tag(
                    entity_id,
                    world_x,
                    f64::from(MOB_BABY_HEIGHT),
                    world_z,
                    true,
                    Some(start_age),
                ));
            }
        }
    }
    entities
}
impl ChunkGenerator for DebugTerrain {
    type Worker = ();
    fn worker(&self) {}
    /// DebugLevelSource's proto is already its decorated column. Keep a copy
    /// for lighting a finished neighbour outside the kept area, matching the
    /// vanilla FEATURES neighbour path.
    fn light_view(&self, proto: &sunrise_level::chunk_streamer::Proto) -> Option<Chunk> {
        proto.downcast_ref::<Chunk>().cloned()
    }
    /// `DebugLevelSource.buildTerrain` builds nothing; `applyBiomeDecoration`
    /// writes the barriers and the grid.
    fn proto(
        &self,
        _: &mut (),
        cx: i32,
        cz: i32,
    ) -> std::result::Result<sunrise_level::chunk_streamer::Proto, String> {
        let mut chunk = Chunk::with_layout(cx, cz, self.shape.column());
        for s in &mut chunk.sections {
            std::sync::Arc::make_mut(s).biomes = sunrise_core::paletted::PalettedContainer::new(
                crate::chunk::BIOME_STRATEGY,
                u32::from(self.biome),
            );
        }
        for z in 0..16 {
            for x in 0..16 {
                chunk.set(x, BARRIER_HEIGHT, z, self.barrier);
                let state = self.state_for(cx * 16 + x, cz * 16 + z);
                if state != 0 {
                    chunk.set(x, HEIGHT, z, state);
                }
            }
        }
        for s in &mut chunk.sections {
            std::sync::Arc::make_mut(s).compact();
        }
        Ok(Box::new(chunk))
    }
    /// `DebugLevelSource.spawnOriginalMobs`: populate the entity catalogue once
    /// at fresh chunk generation. Saved chunks load from disk without re-running
    /// `finish`.
    fn finish(&self, proto: sunrise_level::chunk_streamer::Proto) -> Chunk {
        let mut chunk = *proto.downcast::<Chunk>().expect("debug terrain proto");
        chunk.entities = debug_entities_for_chunk(chunk.x, chunk.z);
        chunk.fresh = true;
        chunk
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `getBlockStateFor`: only odd, positive columns hold a state, in the order
    /// `x / 2 * width + z / 2`, and nothing past the last state.
    #[test]
    fn the_grid_holds_a_state_every_other_block() {
        // 1000 states: a 32 wide grid, 32 high (ceil(1000 / 32) = 32).
        assert_eq!(grid(1000), (32, 32));
        assert_eq!(grid(1), (1, 1));
        assert_eq!(grid(26_000), (162, 161));
        // Even, zero and negative columns are air.
        for (x, z) in [(2, 1), (1, 2), (0, 1), (1, 0), (-1, 1), (1, -1)] {
            assert_eq!(grid_state(1000, x, z), 0, "{x} {z}");
        }
        // (1, 1) is index 0 (air), (3, 5) is 1 * 32 + 2 = 34.
        assert_eq!(grid_state(1000, 1, 1), 0);
        assert_eq!(grid_state(1000, 3, 5), 34);
        // x = 2 * 32 + 1 maps to x / 2 = 32: index 32 * 32 + z / 2, past the 1000 states.
        assert_eq!(grid_state(1000, 65, 1), 0);
        // z = 2 * 32 + 1 is also outside the grid. Wrapping it to the next
        // row would otherwise duplicate the block at (3, 1).
        assert_eq!(grid_state(1000, 1, 65), 0);
        assert_eq!(grid_state(1000, 61, 3), 30 * 32 + 1);
    }

    #[test]
    fn light_view_keeps_a_debug_proto_column() {
        let terrain = DebugTerrain {
            shape: LevelShape::OVERWORLD,
            biome: 0,
            barrier: 0,
            states: 0,
        };
        let mut chunk = Chunk::empty(-2, 5);
        chunk.set(0, 0, 0, 42);
        let proto: sunrise_level::chunk_streamer::Proto = Box::new(chunk);
        let view = terrain.light_view(&proto).expect("debug proto light view");
        assert_eq!((view.x, view.z), (-2, 5));
        assert_eq!(view.block(0, 0, 0).0, 42);
    }

    /// `DebugLevelSource.getEntityTypeFor`: negative multiples of 8 map every
    /// vanilla entity type once in `EntityTypes` registration order.
    #[test]
    fn entity_grid_maps_every_vanilla_entity_type_once() {
        let names = mod_api::__private::entity_types::VANILLA_NAMES;
        let (width, height) = grid(names.len() as u32);
        // Positive, zero, and non-multiple-of-8 columns hold no entity.
        for (x, z) in [(0, 0), (8, 8), (-8, 8), (8, -8), (-4, -8), (-8, -7)] {
            assert_eq!(DebugTerrain::entity_type_for(x, z), None, "{x} {z}");
        }
        // (-8, -8) is index 0, (-8, -16) is index 1, (-16, -8) is index `width`.
        assert_eq!(DebugTerrain::entity_type_for(-8, -8), Some(names[0]));
        assert_eq!(DebugTerrain::entity_type_for(-8, -16), Some(names[1]));
        assert_eq!(
            DebugTerrain::entity_type_for(-16, -8),
            Some(names[width as usize])
        );
        // Past the grid bounds is empty.
        assert_eq!(
            DebugTerrain::entity_type_for(-(width + 1) * ENTITY_SPACING, -8),
            None
        );
        assert_eq!(
            DebugTerrain::entity_type_for(-8, -(height + 1) * ENTITY_SPACING),
            None
        );

        // Sweeping the full grid visits every vanilla entity type exactly once.
        let mut seen = Vec::new();
        for gx in 0..width {
            for gz in 0..height {
                let wx = -(gx + 1) * ENTITY_SPACING;
                let wz = -(gz + 1) * ENTITY_SPACING;
                if let Some(id) = DebugTerrain::entity_type_for(wx, wz) {
                    seen.push(id);
                }
            }
        }
        assert_eq!(seen.as_slice(), names);
    }

    /// `DebugLevelSource.spawnOriginalMobs`: constructs authoritative NBT across
    /// entity families, adds age-locked babies at Y=76 for baby-capable
    /// `AgeableMob`s only, skips `minecraft:player`, and runs in `finish`.
    #[test]
    fn finish_populates_catalogue_entities_across_families() {
        let terrain = DebugTerrain {
            shape: LevelShape::OVERWORLD,
            biome: 0,
            barrier: 1,
            states: 16,
        };
        let mut worker = ();
        // Positive chunk (0, 0) has blocks but no catalogue entities.
        let pos_proto = terrain.proto(&mut worker, 0, 0).unwrap();
        let pos_chunk = terrain.finish(pos_proto);
        assert!(pos_chunk.fresh);
        assert!(pos_chunk.entities.is_empty());

        // Negative chunk (-1, -1) spans world [-16, -1] x [-16, -1], hitting:
        // (-16, -16), (-16, -8), (-8, -16), (-8, -8).
        let neg_proto = terrain.proto(&mut worker, -1, -1).unwrap();
        let neg_chunk = terrain.finish(neg_proto);
        assert!(neg_chunk.fresh);
        assert!(!neg_chunk.entities.is_empty());

        // Verify (-8, -8) (`minecraft:acacia_boat`) is non-mob (no NoAI),
        // invulnerable, Y=70.0, and has translated CustomName.
        let boat = neg_chunk
            .entities
            .iter()
            .find(|t| crate::save::text(t.get("id")).as_deref() == Some("minecraft:acacia_boat"))
            .expect("acacia_boat spawned at (-8, -8)");
        assert_eq!(boat.get("Invulnerable"), Some(&Tag::Byte(1)));
        assert_eq!(boat.get("NoAI"), None);
        assert_eq!(
            boat.get("CustomName")
                .and_then(|c| crate::save::text(c.get("translate")))
                .as_deref(),
            Some("entity.minecraft.acacia_boat")
        );

        // Sweep the entire entity grid and verify key families:
        // - `minecraft:player` is never spawned.
        // - `minecraft:pig` spawns adult (Y=70, NoAI=1) + age-locked baby (Y=76, Age=-24000, AgeLocked=1).
        // - `minecraft:sniffer` baby has Age=-48000.
        // - `minecraft:frog` (AgeableMob with canBeABaby=false) and `minecraft:zombie` (not AgeableMob)
        //   spawn adult only.
        let names = mod_api::__private::entity_types::VANILLA_NAMES;
        let (width, height) = grid(names.len() as u32);
        let min_cx = (-(width * ENTITY_SPACING)).div_euclid(16);
        let min_cz = (-(height * ENTITY_SPACING)).div_euclid(16);
        let mut all = Vec::new();
        for cx in min_cx..0 {
            for cz in min_cz..0 {
                all.extend(debug_entities_for_chunk(cx, cz));
            }
        }
        let by_id = |id: &str| -> Vec<&Tag> {
            all.iter()
                .filter(|t| crate::save::text(t.get("id")).as_deref() == Some(id))
                .collect()
        };
        assert!(by_id("minecraft:player").is_empty());

        let pigs = by_id("minecraft:pig");
        assert_eq!(pigs.len(), 2, "pig should spawn adult + baby");
        assert_eq!(pigs[0].get("NoAI"), Some(&Tag::Byte(1)));
        assert_eq!(pigs[0].get("Age"), None);
        assert_eq!(pigs[1].get("NoAI"), Some(&Tag::Byte(1)));
        assert_eq!(pigs[1].get("Age"), Some(&Tag::Int(-24000)));
        assert_eq!(pigs[1].get("AgeLocked"), Some(&Tag::Byte(1)));
        let Some(Tag::List(baby_pos)) = pigs[1].get("Pos") else {
            panic!("missing Pos on baby pig");
        };
        assert_eq!(
            baby_pos[1],
            Tag::Double(f64::from(MOB_BABY_HEIGHT).to_bits())
        );

        let sniffers = by_id("minecraft:sniffer");
        assert_eq!(sniffers.len(), 2, "sniffer should spawn adult + baby");
        assert_eq!(sniffers[1].get("Age"), Some(&Tag::Int(-48000)));
        assert_eq!(sniffers[1].get("AgeLocked"), Some(&Tag::Byte(1)));

        assert_eq!(by_id("minecraft:frog").len(), 1);
        assert_eq!(by_id("minecraft:zombie").len(), 1);
    }
}
