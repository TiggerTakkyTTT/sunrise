#[derive(Clone, Copy)]
pub(super) enum Step {
    PrepareLevel,
    Effects,
    PlayerUsing,
    PostprocessChunks,
    Blocks,
    Spawners,
    SaveFrozenChunks,
    ChunkMapTick,
    BlockEvents,
    DragonFight,
    Lecterns,
    Entities,
    ContainerViewers,
    ResolveEntityPortals,
    End,
    FlushEntityChanges,
    HubLevelPass,
    Sleep,
    MovingPistons,
    BlockEntities,
    Sculk,
    BlockEntityServers,
    LoadEntities,
    ClearPendingEntities,
    GameTests,
    PublishBossBars,
}

pub(super) enum Phase {
    Always(&'static [Step]),
    Running(&'static [Step]),
    Frozen(&'static [Step]),
}

pub(super) const LEVEL_SCHEDULE: &[Phase] = {
    use Phase::{Always, Frozen, Running};
    use Step::*;

    &[
        Always(&[PrepareLevel, Effects, PlayerUsing, PostprocessChunks]),
        Running(&[Blocks, Spawners]),
        Frozen(&[SaveFrozenChunks]),
        Always(&[ChunkMapTick]),
        Running(&[BlockEvents, DragonFight, Lecterns]),
        Always(&[Entities]),
        Running(&[ContainerViewers, ResolveEntityPortals, End]),
        Always(&[FlushEntityChanges, HubLevelPass, Sleep]),
        Running(&[MovingPistons, BlockEntities, Sculk, BlockEntityServers]),
        Always(&[LoadEntities, ClearPendingEntities]),
        Running(&[GameTests]),
        Always(&[PublishBossBars]),
    ]
};
