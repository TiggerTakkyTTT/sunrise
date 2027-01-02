//! `CollectingNeighborUpdater` reads each neighbour with `Level.getBlockState`, which loads its
//! chunk; `Level.updateNeighbourForOutputSignal` asks `hasChunkAt` first.
use super::tests::{TestLevel, fixture};
use super::*;
use std::{cell::RefCell, collections::HashSet};

const NEIGHBORS_ONLY: i32 = flags::UPDATE_NEIGHBORS | flags::UPDATE_KNOWN_SHAPE;

/// A level whose chunks outside `loaded` read as air until something loads them.
struct SparseLevel {
    inner: TestLevel,
    air: BlockStateId,
    loaded: HashSet<ChunkPos>,
    loads: Vec<ChunkPos>,
    /// `neighborChanged` of each block that is not air.
    heard: RefCell<Vec<(BlockPos, BlockStateId)>>,
}
impl BlockEntityNeighbors for SparseLevel {}
impl LevelAccess for SparseLevel {
    fn block_state(&self, pos: BlockPos) -> BlockStateId {
        if self.is_loaded(pos) {
            self.inner.block_state(pos)
        } else {
            self.air
        }
    }
    fn set_raw(&mut self, pos: BlockPos, state: BlockStateId) -> Option<BlockStateId> {
        self.is_loaded(pos)
            .then(|| self.inner.set_raw(pos, state))?
    }
    fn is_loaded(&self, pos: BlockPos) -> bool {
        self.loaded.contains(&pos.chunk())
    }
    fn load_chunk_at(&mut self, _: &mut Ticks, pos: BlockPos) {
        let chunk = pos.chunk();
        assert!(self.loaded.insert(chunk), "asked only when not loaded");
        self.loads.push(chunk);
    }
    fn random(&mut self) -> &mut LevelRandom {
        self.inner.random()
    }
    fn game_time(&self) -> i64 {
        0
    }
    fn observe_neighbor_changed(
        &mut self,
        _: &mut Ticks,
        pos: BlockPos,
        state: BlockStateId,
        _: BlockId,
        _: bool,
    ) {
        if state != self.air {
            self.heard.borrow_mut().push((pos, state));
        }
    }
}

fn state(name: &str) -> BlockStateId {
    fixture()
        .registry
        .default_state(&format!("minecraft:{name}"))
        .unwrap()
}

/// Chunk `loaded` alone, with `blocks` in place whether their chunks are loaded or not.
fn sparse(loaded: ChunkPos, blocks: &[(BlockPos, BlockStateId)]) -> SparseLevel {
    let behaviours = &fixture().behaviours;
    let mut inner = TestLevel::new(behaviours);
    for &(pos, state) in blocks {
        inner.set_raw(pos, state);
    }
    SparseLevel {
        inner,
        air: behaviours.air(),
        loaded: [loaded].into(),
        loads: Vec::new(),
        heard: RefCell::new(Vec::new()),
    }
}

/// The last block of chunk 0, 0 toward the east, and its neighbour in chunk 1, 0.
const EDGE: BlockPos = BlockPos::new(15, 70, 8);
const ACROSS: BlockPos = BlockPos::new(16, 70, 8);

#[test]
#[ignore = "daily"]
fn a_shape_update_loads_the_chunk_it_reaches() {
    let b = &fixture().behaviours;
    let fence = state("oak_fence");
    let mut level = sparse(ChunkPos::new(0, 0), &[(ACROSS, fence)]);
    let mut ticks = Ticks::new(0);
    assert!(b.set_block(
        &mut level,
        &mut ticks,
        EDGE,
        state("stone"),
        flags::UPDATE_CLIENTS
    ));
    assert_eq!(level.loads, [ChunkPos::new(1, 0)]);
    let joined = fixture().registry.state(level.block_state(ACROSS)).unwrap();
    assert_eq!(joined.properties.get("west").unwrap(), "true");
    assert!(level.heard.borrow().is_empty(), "no neighbour update asked");
}

#[test]
#[ignore = "daily"]
fn a_neighbour_update_loads_the_chunk_it_reaches() {
    let b = &fixture().behaviours;
    let stone = state("stone");
    // `updateNeighborsAt`, of a block write that updates no shape.
    let mut level = sparse(ChunkPos::new(0, 0), &[(ACROSS, stone)]);
    let mut ticks = Ticks::new(0);
    assert!(b.set_block(&mut level, &mut ticks, EDGE, stone, NEIGHBORS_ONLY));
    assert_eq!(level.loads, [ChunkPos::new(1, 0)]);
    assert_eq!(*level.heard.borrow(), [(ACROSS, stone)]);

    // `neighborChanged(pos, block, orientation)`, of one block.
    let mut level = sparse(ChunkPos::new(0, 0), &[(ACROSS, stone)]);
    b.sim(&mut level, &mut ticks)
        .neighbor_changed_at(ACROSS, fixture().behaviours.block(stone));
    assert_eq!(level.loads, [ChunkPos::new(1, 0)]);
    assert_eq!(*level.heard.borrow(), [(ACROSS, stone)]);
}

#[test]
#[ignore = "daily"]
fn an_update_past_the_level_loads_nothing() {
    let b = &fixture().behaviours;
    let edge = BlockPos::new(29_999_999, 70, 8);
    let mut level = sparse(edge.chunk(), &[]);
    let mut ticks = Ticks::new(0);
    assert!(b.set_block(
        &mut level,
        &mut ticks,
        edge,
        state("stone"),
        flags::UPDATE_ALL
    ));
    assert!(level.loads.is_empty());
}

#[test]
#[ignore = "daily"]
fn a_comparator_update_skips_an_unloaded_chunk() {
    let b = &fixture().behaviours;
    let comparator = state("comparator");
    let mut level = sparse(
        ChunkPos::new(0, 0),
        &[(EDGE, state("chest")), (ACROSS, comparator)],
    );
    let mut ticks = Ticks::new(0);
    b.container_changed(&mut level, &mut ticks, EDGE);
    assert!(level.loads.is_empty());
    assert!(level.heard.borrow().is_empty());

    level.loaded.insert(ChunkPos::new(1, 0));
    b.container_changed(&mut level, &mut ticks, EDGE);
    assert_eq!(level.heard.borrow().first(), Some(&(ACROSS, comparator)));
}
