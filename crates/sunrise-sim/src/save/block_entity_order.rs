//! A saved block entity's place in its chunk's load and save order.
use super::{Chunk, FxHashMap, SaveTables, Tag, block_entity_pos, number};

/// One surviving block entity of a chunk being encoded or inspected in Java's save order.
#[derive(Clone, Copy)]
pub(super) enum SavedBlockEntity<'a> {
    Modelled(&'a crate::containers::BlockEntity),
    Raw(&'a Tag),
}

/// `BlockEntity.getPosFromTag`: the saved `x`, `y`, `z`, moved into `chunk` when the tag names
/// another chunk, so the load order lists the block entity where it loads.
pub(super) fn saved_at(e: &Tag, chunk: [i32; 2]) -> Option<(i32, i32, i32)> {
    let int = |k: &str| number(e.get(k)).map(|v| v as i32);
    Some(block_entity_pos((int("x")?, int("y")?, int("z")?), chunk))
}

/// Every live modelled and surviving raw block entity in `chunk`, in
/// `ChunkAccess.getBlockEntitiesPos` order: entries present when the chunk loaded enter the map
/// first in their saved order, followed by any added since.
pub(super) fn ordered_entries<'a>(
    chunk: &'a Chunk,
    tables: Option<&SaveTables>,
) -> Vec<((i32, i32, i32), SavedBlockEntity<'a>)> {
    let extras = chunk.saved.as_deref();
    let mut by_pos: FxHashMap<(i32, i32, i32), SavedBlockEntity<'_>> = FxHashMap::default(); // LOOKUP
    let mut positions: Vec<(i32, i32, i32)> = Vec::with_capacity(
        chunk.block_entities.len() + extras.map_or(0, |e| e.block_entities.len()),
    );
    for (p, e) in &chunk.block_entities {
        if by_pos.insert(*p, SavedBlockEntity::Modelled(e)).is_none() {
            positions.push(*p);
        }
    }
    if let Some(extras) = extras {
        for raw in &extras.block_entities {
            let pos = saved_at(raw, [chunk.x, chunk.z]).unwrap_or_else(|| {
                (
                    number(raw.get("x")).unwrap_or(0) as i32,
                    number(raw.get("y")).unwrap_or(0) as i32,
                    number(raw.get("z")).unwrap_or(0) as i32,
                )
            });
            let state = chunk.get(pos.0 & 15, pos.1, pos.2 & 15) as usize;
            let still_there =
                tables.is_none_or(|t| t.block_entity.get(state).copied().unwrap_or(true));
            if still_there && !by_pos.contains_key(&pos) {
                by_pos.insert(pos, SavedBlockEntity::Raw(raw));
                positions.push(pos);
            }
        }
    }
    save_order(chunk, &positions)
        .into_iter()
        .map(|pos| (pos, by_pos[&pos]))
        .collect()
}

/// The positions of all modelled and surviving raw block entities in `chunk`, in Java's save order.
pub fn block_entity_save_order(chunk: &Chunk, tables: Option<&SaveTables>) -> Vec<(i32, i32, i32)> {
    ordered_entries(chunk, tables)
        .into_iter()
        .map(|(pos, _)| pos)
        .collect()
}

fn save_order(chunk: &Chunk, live: &[(i32, i32, i32)]) -> Vec<(i32, i32, i32)> {
    let mut here: Vec<_> = live.to_vec();
    here.sort_unstable();
    here.dedup();
    if here.len() < 2 {
        return here;
    }
    let mut put: Vec<_> = chunk
        .saved
        .as_deref()
        .into_iter()
        .flat_map(|saved| {
            let ordered = saved.block_entity_order.as_slice();
            let fallback = ordered
                .is_empty()
                .then(|| saved.block_entity_sources.iter().map(|(p, _)| *p));
            ordered
                .iter()
                .copied()
                .chain(fallback.into_iter().flatten())
        })
        .filter(|p| here.binary_search(p).is_ok())
        .collect();
    put.extend(here);
    sunrise_level::block_entities::chunk_save_order(put)
}
