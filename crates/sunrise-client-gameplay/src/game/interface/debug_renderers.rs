//! The debug options screen's renderer entries (26.4 `DebugRenderer`): the
//! water levels, heightmaps, collision boxes, light levels, sturdy faces and
//! server chunk statuses (`visualize_chunks_on_server`) around the camera.
//! Lines join the debug gizmos; fills and billboard texts go with the entities'
//! translucent geometry, as the test markers do.
//!
//! No-ops, for want of the data: `chunk_section_paths`,
//! `chunk_section_octree` and `chunk_section_visibility` (Sunrise culls on
//! the GPU, with no section occlusion graph or octree),
//! `visualize_sky_light_sections` (the light engine's section data) and
//! `visualize_entity_supporting_blocks` (`Entity.mainSupportingBlockPos`).
use crate::game::ClientGame;
use sunrise_client::{
    block_entity_render::vertex_light,
    debug_chart::srgb_lerp,
    gizmos::{self as g, Gizmos},
    hud::HudBatch,
    hud_layout::abgr,
    mesher::Vertex,
};
use sunrise_core::{geometry::Vec3, position::BlockPos};
use sunrise_game_data::text::Text;
use sunrise_world::{collision_context::CollisionContext, heightmap::HeightmapType};

/// `WaterDebugRenderer`'s fill: `ARGB.colorFromFloat(0.15F, 0, 1, 0)`.
const WATER_FILL: u32 = 0x2600_FF00;
/// `SolidFaceRenderer`'s fill (-2130771968).
const SOLID_FACE_FILL: u32 = 0x80FF_0000;
/// `TextGizmo.Style.DEFAULT_SCALE`.
const TEXT_SCALE: f32 = 0.32;
/// `ChunkDebugRenderer` radius in chunks around the camera.
const CHUNK_DEBUG_RADIUS: i32 = 12;
/// `ChunkDebugRenderer` billboard text scale (`TextGizmo.Style.whiteAndCentered().withScale(2.4F)`).
const CHUNK_DEBUG_TEXT_SCALE: f32 = 2.4;
/// `HeightMapRenderer.BOX_HEIGHT`.
const BOX_HEIGHT: f64 = 0.09375;

/// Vanilla 26.4 `ChunkStatus` name for `ChunkDebugRenderer` (`visualize_chunks_on_server`).
pub(in crate::game::client_side) fn server_chunk_status_label(
    status: Option<sunrise_level::level_loading::Status>,
) -> &'static str {
    use sunrise_level::level_loading::Status;
    match status {
        None => "null",
        Some(Status::Empty) => "empty",
        Some(Status::StructureStarts) => "structure_starts",
        Some(Status::StructureReferences) => "structure_references",
        Some(Status::Biomes) => "biomes",
        Some(Status::Terrain) => "noise",
        Some(Status::Features) => "features",
        Some(Status::InitializeLight) => "initialize_light",
        Some(Status::Light) => "light",
        Some(Status::Spawn) => "spawn",
        Some(Status::Full) => "full",
    }
}

/// Lines rendered by `ChunkDebugRenderer` for one chunk column.
pub(in crate::game::client_side) fn chunk_debug_lines(
    client_loaded: bool,
    server_status: Option<Option<sunrise_level::level_loading::Status>>,
) -> Vec<String> {
    let mut lines = vec![if client_loaded {
        "Client: ".to_owned()
    } else {
        "Client: 0n/a".to_owned()
    }];
    if let Some(status) = server_status {
        lines.push(format!("Server: {}", server_chunk_status_label(status)));
    }
    lines
}

/// Build `ChunkDebugRenderer` billboard entries for all chunks within `radius` of `center`.
pub(in crate::game::client_side) fn chunk_debug_billboards(
    center: [i32; 2],
    cam_y: f64,
    radius: i32,
    client_loaded: impl Fn(i32, i32) -> bool,
    snapshot: Option<&sunrise_gameplay_common::game::integrated_link::ChunkLoadDebugSnapshot>,
) -> Vec<([f64; 3], String, u32, f32)> {
    let mut out = Vec::new();
    let y = cam_y * 0.85;
    for chunk_x in center[0] - radius..=center[0] + radius {
        for chunk_z in center[1] - radius..=center[1] + radius {
            let server_status = snapshot.and_then(|snap| {
                let dx = chunk_x - center[0];
                let dz = chunk_z - center[1];
                if dx.abs() > snap.radius || dz.abs() > snap.radius {
                    return None;
                }
                let diameter = (2 * snap.radius + 1) as usize;
                let idx = (dx + snap.radius) as usize * diameter + (dz + snap.radius) as usize;
                snap.cells.get(idx).copied()
            });
            let lines = chunk_debug_lines(client_loaded(chunk_x, chunk_z), server_status);
            let mut y_offset = 0.0;
            for line in lines {
                out.push((
                    [
                        f64::from(chunk_x * 16 + 8),
                        y + y_offset,
                        f64::from(chunk_z * 16 + 8),
                    ],
                    line,
                    0xFFFF_FFFF,
                    CHUNK_DEBUG_TEXT_SCALE,
                ));
                y_offset -= 2.0;
            }
        }
    }
    out
}

/// `HeightMapRenderer.getColor`, for the client chunk's heightmaps.
fn heightmap_color(kind: HeightmapType) -> u32 {
    match kind {
        HeightmapType::WorldSurfaceWg => 0xFFFF_FF00,
        HeightmapType::OceanFloorWg => 0xFFFF_00FF,
        HeightmapType::WorldSurface => 0xFF00_B200,
        HeightmapType::OceanFloor => 0xFF00_007F,
        HeightmapType::MotionBlocking => 0xFF00_4C4C,
        HeightmapType::MotionBlockingNoLeaves => 0xFF00_7F7F,
    }
}

/// `BlockPos.betweenClosed` of the cube `radius` around `center`.
fn cube(center: [i32; 3], radius: i32) -> impl Iterator<Item = [i32; 3]> {
    let r = -radius..=radius;
    r.clone().flat_map(move |dy| {
        let r = r.clone();
        r.clone().flat_map(move |dz| {
            r.clone()
                .map(move |dx| [center[0] + dx, center[1] + dy, center[2] + dz])
        })
    })
}

impl ClientGame<'_> {
    /// `CollisionBoxRenderer`: the block collisions within 6 of the camera
    /// entity's box, white.
    pub(in crate::game::client_side) fn debug_renderer_gizmos(
        &self,
        lp: &crate::game::ClientTurn,
        g: &mut Gizmos,
    ) {
        if !self.debug_entry("visualize_collision_boxes") {
            return;
        }
        let Some(p) = lp.common.pl.player.as_ref() else {
            return;
        };
        let bounds = p.bounds().inflate(Vec3::new(6.0, 6.0, 6.0));
        let (lo, hi) = (bounds.min_position(), bounds.max_position());
        let mut scene = sunrise_level::collisions::SceneCollisions {
            world: &lp.common.lv.world,
            binding: self.common.collision,
            subject: None,
        };
        for y in lo.y.floor() as i32..=hi.y.floor() as i32 {
            for z in lo.z.floor() as i32..=hi.z.floor() as i32 {
                for x in lo.x.floor() as i32..=hi.x.floor() as i32 {
                    let Ok(shape) = self.common.collision.collision_shape_with_context(
                        &mut scene,
                        lp.common.lv.world.block(x, y, z),
                        BlockPos::new(x, y, z),
                        &CollisionContext::empty(false),
                    ) else {
                        continue;
                    };
                    let at = [f64::from(x), f64::from(y), f64::from(z)];
                    for b in shape.boxes() {
                        let (min, max) = (b.min_position(), b.max_position());
                        g.cuboid(
                            [at[0] + min.x, at[1] + min.y, at[2] + min.z],
                            [at[0] + max.x, at[1] + max.y, at[2] + max.z],
                            g::WHITE,
                            g::STROKE_WIDTH,
                        );
                    }
                }
            }
        }
    }

    /// The fill and text renderers' geometry for this frame.
    pub(in crate::game::client_side) fn debug_renderer_geometry(
        &mut self,
        lp: &mut crate::game::ClientTurn,
        camera: glam::DVec3,
        out: &mut Vec<Vertex>,
    ) {
        let water = self.debug_entry("visualize_water_levels");
        let heightmap = self.debug_entry("visualize_heightmap");
        let block_light = self.debug_entry("visualize_block_light_levels");
        let sky_light = self.debug_entry("visualize_sky_light_levels");
        let solid = self.debug_entry("visualize_solid_faces");
        let server_chunks = self.debug_entry("visualize_chunks_on_server");
        let Some(p) = lp.common.pl.player.as_ref() else {
            return;
        };
        if !(water || heightmap || block_light || sky_light || solid || server_chunks) {
            return;
        }
        let feet = [p.position.x, p.position.y, p.position.z].map(|v| v.floor() as i32);
        let eye = camera.to_array().map(|v| v.floor() as i32);
        let mut fills: Vec<([[f64; 3]; 4], u32)> = Vec::new();
        let mut texts: Vec<([f64; 3], String, u32, f32)> = Vec::new();
        if water {
            self.water_level_shapes(lp, feet, &mut fills, &mut texts);
        }
        if heightmap {
            self.heightmap_shapes(lp, eye, &mut fills);
        }
        if block_light || sky_light {
            light_level_texts(lp, self, eye, block_light, sky_light, &mut texts);
        }
        if solid {
            self.solid_face_shapes(lp, eye, &mut fills);
        }
        if server_chunks && let Some(server) = &self.client.integrated {
            let center = [eye[0] >> 4, eye[2] >> 4];
            let snapshot = server.chunk_load_status(Some((lp.common.lv.dim(), center)));
            texts.extend(chunk_debug_billboards(
                center,
                camera.y,
                CHUNK_DEBUG_RADIUS,
                |cx, cz| lp.common.lv.world.chunks.contains_key(&(cx, cz)),
                snapshot.as_deref(),
            ));
        }
        let start = out.len();
        self.mark_translucent_entity(start, "");
        let light = vertex_light(0xFF);
        let mut white = HudBatch::scratch([1, 1]);
        for (quad, color) in fills {
            // A plain colour: the atlas's white pixel at the fill's colour
            // (the batch takes ABGR).
            white.vertices.clear();
            white.fill(&self.client.gui.atlas, 0.0, 0.0, 1.0, 1.0, abgr(color));
            let Some(v) = white.vertices.first().copied() else {
                continue;
            };
            for corner in quad {
                out.push(Vertex {
                    normal: [0; 4],
                    pos: (glam::DVec3::from_array(corner) - camera)
                        .as_vec3()
                        .to_array(),
                    uv: v.uv,
                    layer: 0,
                    color: v.color,
                    light,
                    glint_uv: [0.0, 0.0],
                });
            }
        }
        // `Gizmos.billboardText`: centred, without a background.
        let mut patches = Vec::new();
        for (at, text, color, scale) in texts {
            patches.extend(self.name_tag_quads(
                lp,
                glam::DVec3::from_array(at) - camera,
                &[(Text::literal(text).with_color(color & 0xFF_FFFF), 0.0)],
                color >> 24,
                false,
                2,
                0,
                g::billboard_text_unit(scale),
                out,
            ));
        }
        self.client.map_patches.extend(patches);
    }

    /// `WaterDebugRenderer`: each water block within 10 of the feet filled
    /// to its height, with its amount over it.
    fn water_level_shapes(
        &self,
        lp: &crate::game::ClientTurn,
        feet: [i32; 3],
        fills: &mut Vec<([[f64; 3]; 4], u32)>,
        texts: &mut Vec<([f64; 3], String, u32, f32)>,
    ) {
        use sunrise_items::blocks::Fluid;
        for pos in cube(feet, 10) {
            let f = self
                .common
                .res
                .facts()
                .get(lp.common.lv.world.block(pos[0], pos[1], pos[2]));
            if f.fluid != Fluid::Water {
                continue;
            }
            let Some((height, _)) = self
                .common
                .fluid_height_of(&lp.common, pos[0], pos[1], pos[2], None)
            else {
                continue;
            };
            let [x, y, z] = pos.map(f64::from);
            let top = y + f64::from(height);
            let (lo, hi) = (f64::from(0.01f32), f64::from(0.99f32));
            fills.extend(
                g::cuboid_fill_quads([x + lo, y + lo, z + lo], [x + hi, top, z + hi])
                    .map(|q| (q, WATER_FILL)),
            );
            // FluidState.getAmount: a source holds 8, a flowing one its level.
            texts.push((
                [x + 0.5, top, z + 0.5],
                f.fluid_level.to_string(),
                0xFF00_0000,
                TEXT_SCALE,
            ));
        }
    }

    /// `HeightMapRenderer`: the client chunk's heightmaps of the 5x5 chunks
    /// around the camera, a small box per column, stacked by type.
    fn heightmap_shapes(
        &self,
        lp: &crate::game::ClientTurn,
        eye: [i32; 3],
        fills: &mut Vec<([[f64; 3]; 4], u32)>,
    ) {
        let (cx, cz) = (eye[0] >> 4, eye[2] >> 4);
        for chunk_x in cx - 2..=cx + 2 {
            for chunk_z in cz - 2..=cz + 2 {
                if !lp.common.lv.world.chunks.contains_key(&(chunk_x, chunk_z)) {
                    continue;
                }
                for kind in HeightmapType::ALL
                    .into_iter()
                    .filter(|k| k.send_to_client())
                {
                    let color = heightmap_color(kind);
                    for x in chunk_x * 16..chunk_x * 16 + 16 {
                        for z in chunk_z * 16..chunk_z * 16 + 16 {
                            let height =
                                f64::from(self.common.column_height(&lp.common, kind, x, z))
                                    + f64::from(kind as u8) * BOX_HEIGHT;
                            let (x, z) = (f64::from(x), f64::from(z));
                            fills.extend(
                                g::cuboid_fill_quads(
                                    [x + 0.25, height, z + 0.25],
                                    [x + 0.75, height + BOX_HEIGHT, z + 0.75],
                                )
                                .map(|q| (q, color)),
                            );
                        }
                    }
                }
            }
        }
    }

    /// `SolidFaceRenderer`: each outline box of the blocks within 6 of the
    /// camera, grown by 0.002, with its sides that are sturdy filled.
    fn solid_face_shapes(
        &self,
        lp: &crate::game::ClientTurn,
        eye: [i32; 3],
        fills: &mut Vec<([[f64; 3]; 4], u32)>,
    ) {
        // In SolidFaceRenderer's order (WEST, SOUTH, EAST, NORTH, DOWN, UP):
        // the Direction ordinal and the side's quad in `cuboid_fill_quads`.
        const SIDES: [(u8, usize); 6] = [(4, 1), (3, 3), (5, 0), (2, 2), (0, 5), (1, 4)];
        for pos in cube(eye, 6) {
            let state = lp.common.lv.world.block(pos[0], pos[1], pos[2]);
            let f = self.common.res.facts().get(state);
            if &*f.name == "minecraft:air" || f.sturdy_full == 0 {
                continue;
            }
            let at = pos.map(f64::from);
            for b in f.outline.iter() {
                let min = [at[0] + b[0], at[1] + b[1], at[2] + b[2]].map(|v| v - 0.002);
                let max = [at[0] + b[3], at[1] + b[4], at[2] + b[5]].map(|v| v + 0.002);
                let quads = g::cuboid_fill_quads(min, max);
                for (direction, side) in SIDES {
                    if f.sturdy_full & (1 << direction) != 0 {
                        fills.push((quads[side], SOLID_FACE_FILL));
                    }
                }
            }
        }
    }
}

/// `LightDebugRenderer`: within 10 of the camera, the sky light where it
/// isn't full and the block light where there is some (the light engine's
/// section data, drawn with them in vanilla, Sunrise doesn't keep).
fn light_level_texts(
    lp: &crate::game::ClientTurn,
    _game: &crate::game::ClientGame<'_>,
    eye: [i32; 3],
    block: bool,
    sky: bool,
    texts: &mut Vec<([f64; 3], String, u32, f32)>,
) {
    for pos in cube(eye, 10) {
        let light = lp.common.lv.world.light(pos[0], pos[1], pos[2]);
        let (sky_light, block_light) = (light >> 4, light & 15);
        let [x, y, z] = pos.map(f64::from);
        if sky_light != 15 && sky {
            let color = srgb_lerp(f32::from(sky_light) / 15.0, 0xFF00_00FF, 0xFF00_FFFF);
            texts.push((
                [x + 0.5, y + 0.25, z + 0.5],
                sky_light.to_string(),
                color,
                TEXT_SCALE,
            ));
        }
        if block && block_light != 0 {
            let color = srgb_lerp(f32::from(block_light) / 15.0, 0xFFAA_0000, 0xFFFF_FF00);
            texts.push((
                [x + 0.5, y + 0.5, z + 0.5],
                block_light.to_string(),
                color,
                TEXT_SCALE,
            ));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sunrise_gameplay_common::game::integrated_link::ChunkLoadDebugSnapshot;
    use sunrise_level::level_loading::Status;

    #[test]
    fn server_chunk_status_labels_match_vanilla_chunk_statuses() {
        assert_eq!(server_chunk_status_label(None), "null");
        assert_eq!(server_chunk_status_label(Some(Status::Empty)), "empty");
        assert_eq!(server_chunk_status_label(Some(Status::Biomes)), "biomes");
        assert_eq!(server_chunk_status_label(Some(Status::Terrain)), "noise");
        assert_eq!(server_chunk_status_label(Some(Status::Light)), "light");
        assert_eq!(server_chunk_status_label(Some(Status::Full)), "full");
    }

    #[test]
    fn chunk_debug_lines_cover_loaded_unloaded_and_absent_server_data() {
        assert_eq!(chunk_debug_lines(false, None), vec!["Client: 0n/a"]);
        assert_eq!(chunk_debug_lines(true, None), vec!["Client: "]);
        assert_eq!(
            chunk_debug_lines(true, Some(Some(Status::Full))),
            vec!["Client: ", "Server: full"]
        );
        assert_eq!(
            chunk_debug_lines(false, Some(None)),
            vec!["Client: 0n/a", "Server: null"]
        );
    }

    #[test]
    fn chunk_debug_billboards_place_centered_lines_at_85_percent_camera_y() {
        let snapshot = ChunkLoadDebugSnapshot {
            radius: 1,
            cells: vec![
                None,
                None,
                None,
                None,
                Some(Status::Full),
                Some(Status::Light),
                None,
                None,
                None,
            ],
        };
        let entries = chunk_debug_billboards(
            [2, -1],
            100.0,
            0,
            |cx, cz| cx == 2 && cz == -1,
            Some(&snapshot),
        );
        assert_eq!(entries.len(), 2);
        assert_eq!(
            entries[0],
            ([40.0, 85.0, -8.0], "Client: ".to_owned(), 0xFFFF_FFFF, 2.4)
        );
        assert_eq!(
            entries[1],
            (
                [40.0, 83.0, -8.0],
                "Server: full".to_owned(),
                0xFFFF_FFFF,
                2.4
            )
        );
    }
}
