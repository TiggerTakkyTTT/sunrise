//! What the renderer holds, for status, soak tests and memory reports (`sunrise-ctl memory`,
//! `scene_replay --memory`): resident sections, and the bytes of its largest
//! GPU resources and of its per-section bookkeeping.

use std::{collections::HashMap, mem::size_of, ops::Deref};

use super::{Renderer, SectionKey, arena, flat, texture_bytes, visbuffer};
use crate::fast_hash::FxHashMap;

/// One column in the client chunk section status overlay.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ChunkSectionStatusCell {
    /// The ARGB color of the column's furthest rendering progress.
    pub color: u32,
    /// At least one section was visible in the last world frame.
    pub visible: bool,
}

fn section_status_color(mesh: bool, compiling: bool, loaded: bool, lit: bool) -> u32 {
    // DebugEntryChunkSectionStatus.getColorForSection.
    match (mesh, compiling, loaded, lit) {
        (true, _, _, _) => 0xff00_ff00,
        (_, true, _, _) => 0xffff_ff00,
        (_, _, false, _) => 0xffff_0000,
        (_, _, _, false) => 0xffff_cccc,
        _ => 0xff00_0000,
    }
}

impl Renderer {
    /// Enable the primary visibility list while the debug profile needs it,
    /// including sections whose draw is GPU culled.
    pub fn set_chunk_section_status_visible(&mut self, visible: bool) {
        self.chunk_section_status_visible = visible;
        if !visible {
            self.chunk_section_status_view = None;
        }
    }

    /// The last world frame's view diameter and client section status in
    /// X-major, Z-minor order around its rendered camera's column.
    pub fn chunk_section_status(
        &self,
        world: &sunrise_level::world::World,
        streaming: &crate::streaming::MeshStreamer,
    ) -> Option<(i32, Vec<ChunkSectionStatusCell>)> {
        let ((center_x, center_z), radius) = self.chunk_section_status_view?;
        let radius = radius.max(0);
        let diameter = 2 * radius + 1;
        let width = diameter as usize;
        let base_x = center_x - radius;
        let base_z = center_z - radius;
        let mut cells = Vec::with_capacity(width * width);
        for x in base_x..=center_x + radius {
            for z in base_z..=center_z + radius {
                let mut mesh = false;
                let mut compiling = false;
                for y in (0..world.layout().sections() as i32).rev() {
                    let key = (x, y, z);
                    if self
                        .sections
                        .find(key)
                        .is_some_and(|section| section.solid != 0 || section.translucent != 0)
                    {
                        mesh = true;
                        break;
                    }
                    compiling |= streaming.is_meshing(key);
                }
                cells.push(ChunkSectionStatusCell {
                    color: section_status_color(
                        mesh,
                        compiling,
                        world.chunks.contains_key(&(x, z)),
                        streaming.is_lit(x, z),
                    ),
                    visible: false,
                });
            }
        }
        for &(_, (x, _, z), _) in &self.visible_renderable_scratch {
            let (x, z) = (
                x.wrapping_sub(base_x) as usize,
                z.wrapping_sub(base_z) as usize,
            );
            if x < width && z < width {
                cells[x * width + z].visible = true;
            }
        }
        Some((diameter, cells))
    }
}

#[cfg(test)]
#[test]
fn chunk_section_status_prioritizes_rendering_progress_over_column_data() {
    assert_eq!(section_status_color(true, true, false, false), 0xff00_ff00);
    assert_eq!(section_status_color(false, true, false, false), 0xffff_ff00);
    assert_eq!(
        section_status_color(false, false, false, false),
        0xffff_0000
    );
    assert_eq!(section_status_color(false, false, true, false), 0xffff_cccc);
    assert_eq!(section_status_color(false, false, true, true), 0xff00_0000);
}

type SectionBlock = ([i32; 3], u32);
type SectionBlocks = FxHashMap<SectionKey, Vec<SectionBlock>>;

/// Block-entity or light-source lists, with their total capacity maintained as
/// meshes come and go. Only read access to the backing map is exposed.
#[derive(Default)]
pub(crate) struct SectionLists {
    lists: SectionBlocks,
    entries: usize,
}

impl SectionLists {
    /// Replace the list and report whether the membership or state changed.
    pub(super) fn update(&mut self, key: SectionKey, blocks: &[SectionBlock]) -> bool {
        if blocks.is_empty() {
            return self.remove(&key);
        }
        let list = blocks.to_vec();
        self.entries += list.capacity();
        let old = self.lists.insert(key, list);
        self.entries -= old.as_ref().map_or(0, Vec::capacity);
        old.as_deref() != Some(blocks)
    }

    pub(super) fn remove(&mut self, key: &SectionKey) -> bool {
        let Some(old) = self.lists.remove(key) else {
            return false;
        };
        self.entries -= old.capacity();
        true
    }

    pub(super) fn remove_position(&mut self, key: SectionKey, pos: [i32; 3]) {
        if let Some(entries) = self.lists.get_mut(&key) {
            // Retain does not change the backing allocation, even when empty.
            entries.retain(|(at, _)| *at != pos);
        }
    }

    pub(super) fn retain(&mut self, mut keep: impl FnMut(&SectionKey) -> bool) {
        self.lists.retain(|key, blocks| {
            let kept = keep(key);
            if !kept {
                self.entries -= blocks.capacity();
            }
            kept
        });
    }

    pub(super) fn clear(&mut self) {
        self.lists.clear();
        self.entries = 0;
    }

    fn heap_bytes(&self) -> usize {
        self.lists.capacity() * (size_of::<SectionKey>() + size_of::<Vec<SectionBlock>>() + 1)
            + self.entries * size_of::<SectionBlock>()
    }
}

impl Deref for SectionLists {
    type Target = SectionBlocks;

    fn deref(&self) -> &Self::Target {
        &self.lists
    }
}

/// An owned renderer sample for a native capture worker. The vertex and CPU
/// counts are from the requesting frame; the backend allocator is queried
/// when the worker asks for its report, not when the snapshot is taken.
pub struct RendererMemorySnapshot {
    device: wgpu::Device,
    vertices: [u64; 2],
    cpu: [(&'static str, usize); 2],
}

#[cfg(not(target_arch = "wasm32"))]
const _: fn() = || {
    fn assert_send<T: Send>() {}
    assert_send::<RendererMemorySnapshot>();
};

impl RendererMemorySnapshot {
    /// Vertex arena allocation and vertex bytes in the resident meshes.
    pub fn section_vertex_bytes(&self) -> [u64; 2] {
        self.vertices
    }

    /// Heap bytes of renderer per-section bookkeeping, by name.
    pub fn cpu_census(&self) -> [(&'static str, usize); 2] {
        self.cpu
    }

    /// Allocated and reserved device bytes, with allocation labels largest first.
    /// Runs the backend allocator census on the calling thread.
    pub fn gpu_memory_by_label(&self) -> Option<(u64, u64, Vec<(String, u64)>)> {
        allocator_memory(&self.device)
    }
}

fn allocator_memory(device: &wgpu::Device) -> Option<(u64, u64, Vec<(String, u64)>)> {
    let report = device.generate_allocator_report()?;
    let mut by_label: HashMap<String, u64> = HashMap::new();
    for a in report.allocations {
        *by_label.entry(a.name).or_default() += a.size;
    }
    let mut labels: Vec<_> = by_label.into_iter().collect();
    labels.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    Some((
        report.total_allocated_bytes,
        report.total_reserved_bytes,
        labels,
    ))
}

impl Renderer {
    /// Copy only maintained counts and the device handle. This does not walk
    /// any residency store or ask the backend to enumerate GPU allocations.
    pub fn memory_snapshot(&self) -> RendererMemorySnapshot {
        RendererMemorySnapshot {
            device: self.device.clone(),
            vertices: self.section_vertex_bytes(),
            cpu: self.cpu_census(),
        }
    }

    /// Sections with GPU buffers, for soak tests watching residency.
    pub fn resident_sections(&self) -> usize {
        self.sections.len()
    }
    /// Whether solid quads go to the arena in the compact layout.
    pub fn packed_layout(&self) -> bool {
        self.packed_quads
    }
    /// Whether the section arena's pages are storage too (`follow_arena_layout`), and the
    /// vertices a page of it holds (`Arena::page_limit`).
    pub fn section_arena_pages(&self) -> (bool, u64) {
        (self.arena_storage, self.arena.page_vertices())
    }
    /// Whether translucent quads have an arena of their own (`follow_translucent_layout`).
    pub fn translucent_split(&self) -> bool {
        self.translucent_arena.is_some()
    }
    /// Whether the section arena's pages, and the translucent arena's where it has one, have a
    /// normal stream (`follow_arena_layout`), and the bytes of the section arena's pages.
    pub fn section_arena_normals(&self) -> (bool, bool, u64) {
        let translucent = self.translucent_arena.as_ref();
        (
            self.arena.has_normals(),
            translucent.is_some_and(|a| a.has_normals()),
            self.arena.bytes(),
        )
    }
    /// Whether the section arena keeps its quads' sources for a `shaders/` pack's terrain drawn
    /// flat or per section reading the pages (`keep_pack_sources`): with none, its pages have no
    /// sidecars.
    pub fn keeps_pack_sources(&self) -> bool {
        self.arena.sources_read()
    }
    /// Bytes allocated for section vertex arenas and used by resident sections.
    pub fn section_vertex_bytes(&self) -> [u64; 2] {
        let translucent = self.translucent_arena.as_ref();
        let arenas = self.arena.bytes() + translucent.map_or(0, arena::Arena::bytes);
        [arenas, self.sections.vertex_bytes()]
    }
    /// Bytes of the renderer's largest GPU resources, by name (`scene_replay --memory`):
    /// the terrain arenas, the quad indices, the block sprites with their mips, the LabPBR maps, a shader
    /// pack's material atlases, flat draws' buffers and the visibility buffer's.
    pub fn gpu_census(&self) -> Vec<(&'static str, u64)> {
        let textures = |t: &[wgpu::Texture]| t.iter().map(texture_bytes).sum::<u64>();
        let translucent = self.translucent_arena.as_ref();
        vec![
            ("section_arena_pages", self.arena.bytes()),
            (
                "translucent_arena_pages",
                translucent.map_or(0, arena::Arena::bytes),
            ),
            ("sorted_index_pages", self.sorted_indices.bytes()),
            ("section_vertices", self.sections.vertex_bytes()),
            ("quad_indices", self.indices.size()),
            ("block_sprites", textures(&self.sprite_textures)),
            (
                "pbr_maps",
                self.pbr_maps
                    .as_ref()
                    .map_or(0, |maps| maps.iter().flatten().map(texture_bytes).sum()),
            ),
            (
                "pack_material_atlases",
                self.pack_material_atlases.as_ref().map_or(0, |atlases| {
                    atlases.iter().map(|a| texture_bytes(a.texture())).sum()
                }),
            ),
            (
                "flat_draws",
                self.flat.as_ref().map_or(0, flat::Flat::bytes),
            ),
            (
                "visibility_buffer",
                self.visbuf.as_ref().map_or(0, visbuffer::Visbuffer::bytes),
            ),
        ]
    }
    /// Device memory the backend's allocator holds, by the label of what holds
    /// it, largest first, with its allocated and reserved totals (Vulkan and
    /// DirectX 12; none on Metal and OpenGL) (`sunrise-ctl memory`).
    pub fn gpu_memory_by_label(&self) -> Option<(u64, u64, Vec<(String, u64)>)> {
        allocator_memory(&self.device)
    }
    /// Heap bytes of the renderer's per-section bookkeeping (`sunrise-ctl memory`):
    /// resident sections and block entities by section.
    pub fn cpu_census(&self) -> [(&'static str, usize); 2] {
        [
            ("resident_sections", self.sections.heap_bytes()),
            ("block_entities", self.block_entities.heap_bytes()),
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn section_list_census_tracks_capacity_through_mesh_changes() {
        let mut lists = SectionLists::default();
        let a = (0, 0, 0);
        let b = (1, 0, 0);
        let c = (2, 0, 0);
        let first = ([0, 0, 0], 1);
        let second = ([1, 0, 0], 2);
        let check = |lists: &SectionLists, slots| {
            assert_eq!(
                lists.heap_bytes(),
                lists.capacity() * (size_of::<SectionKey>() + size_of::<Vec<SectionBlock>>() + 1)
                    + slots * size_of::<SectionBlock>()
            );
        };

        assert!(lists.update(a, &[first, second]));
        assert!(!lists.update(a, &[first, second]));
        assert!(lists.update(b, &[second]));
        check(&lists, 3);
        lists.remove_position(b, second.0);
        check(&lists, 3);
        assert!(lists.update(a, &[first]));
        assert!(lists.update(c, &[first, second]));
        check(&lists, 4);
        lists.retain(|key| *key != c);
        check(&lists, 2);
        assert!(lists.update(b, &[]));
        assert!(!lists.remove(&b));
        check(&lists, 1);
        lists.clear();
        check(&lists, 0);
    }
}
