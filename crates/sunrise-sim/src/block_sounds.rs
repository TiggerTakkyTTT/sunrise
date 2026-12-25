//! A block state's sound type as its parts answer (`IBlockExtension.getSoundType`): what the game
//! reads to play a block's step, fall, place or break sound, or a sniffer's dig.
use crate::blocks::BlockFacts;
use crate::mobs::{Mob, MobWorld};
use crate::motion::FrictionLevel;
use crate::store::base::EntityBase;
use mod_api::{BlockSoundCause, BlockSoundType};
use std::borrow::Cow;
use sunrise_core::position::BlockPos;
use sunrise_world::registry::BlockStateId;

/// Resolve a peer's block sound registry using its numeric holder order.
pub fn synced_registry(
    root: &std::path::Path,
    dynamic: &sunrise_protocol::registry::Dynamic,
) -> Result<Option<sunrise_game_data::block_sound_set::BlockSoundSetRegistry>, String> {
    use sunrise_game_data::block_sound_set::{BlockSoundSet, BlockSoundSetRegistry};
    let key = "minecraft:block_sound_set";
    let Some(entries) = dynamic.registries.get(key) else {
        return Ok(None);
    };
    let known = if entries.iter().any(|(_, data)| data.is_none()) {
        Some(BlockSoundSetRegistry::load_data_root(&root.join("data"))?)
    } else {
        None
    };
    let mut registry = BlockSoundSetRegistry::default();
    for (id, data) in entries {
        let set = match data {
            Some(tag) => BlockSoundSet::from_json(&sunrise_game_data::scoreboard::tag_to_json(tag))
                .map_err(|error| format!("{id}: {error}"))?,
            None => known
                .as_ref()
                .and_then(|known| known.get(id))
                .cloned()
                .ok_or_else(|| format!("missing known-pack block sound set {id}"))?,
        };
        registry.insert_set(id, set)?;
    }
    for (tag, members) in dynamic.tags.get(key).into_iter().flatten() {
        let members = members
            .iter()
            .map(|&raw| {
                entries
                    .get(raw as usize)
                    .map(|(name, _)| name.clone())
                    .ok_or_else(|| format!("{tag}: unknown block sound set wire id {raw}"))
            })
            .collect::<Result<Vec<_>, _>>()?;
        registry.insert_tag(tag, members)?;
    }
    Ok(Some(registry))
}

/// Ask subscribing parts for the sound type of `state` at `pos` (`IBlockExtension.getSoundType`),
/// with the read-only level the question is asked in. `own` is the state's already-resolved sound type. `None` means no part answered and the
/// caller can keep borrowing `own`. The caller reads the sound needed for `cause`.
/// `entity` is the stepping, landing, placing or digging entity's id and type, or `None` for a
/// break or a placement by no entity.
#[inline(never)]
pub fn native_sound_type(
    level: FrictionLevel<'_>,
    pos: BlockPos,
    state: BlockStateId,
    entity: Option<(u32, &str)>,
    cause: BlockSoundCause,
    own: &BlockSoundType,
) -> Option<BlockSoundType> {
    crate::native_client_hooks::sound_type(level, pos, state, entity, cause, own)
}

/// The sound type of `state` at `pos` for `cause`: the state's own (`facts`), through
/// [`native_sound_type`].
pub fn sound_type<'a>(
    level: FrictionLevel<'_>,
    facts: &'a BlockFacts,
    pos: BlockPos,
    state: BlockStateId,
    entity: Option<(u32, &str)>,
    cause: BlockSoundCause,
) -> Cow<'a, BlockSoundType> {
    sound_properties(level, facts, pos, state, entity, cause).0
}

fn sound_properties<'a>(
    level: FrictionLevel<'_>,
    facts: &'a BlockFacts,
    pos: BlockPos,
    state: BlockStateId,
    entity: Option<(u32, &str)>,
    cause: BlockSoundCause,
) -> (Cow<'a, BlockSoundType>, bool) {
    let (own, wooden) = facts.sound_properties(state);
    match native_sound_type(level, pos, state, entity, cause, &own) {
        Some(answer) => {
            let wooden =
                sunrise_game_data::block_sound_set::is_legacy_wood_identity(answer.identity);
            (Cow::Owned(answer), wooden)
        }
        None => (own, wooden),
    }
}

impl MobWorld<'_> {
    /// The sound type of `state` at `pos` that the mob `m` steps or lands on (`cause`), as the
    /// block's parts answer.
    pub(crate) fn block_sound_type(
        &self,
        m: &Mob,
        base: &EntityBase,
        [x, y, z]: [i32; 3],
        state: BlockStateId,
        cause: BlockSoundCause,
    ) -> (Cow<'_, BlockSoundType>, bool) {
        let (pos, entity) = (
            BlockPos::new(x, y, z),
            Some((base.id.get(), m.kind.id.as_str())),
        );
        let level = FrictionLevel {
            world: self.world,
            registry: self.registry,
            context: self.loop_context,
            side: self.side,
            coefficient: &|_| None,
        };
        sound_properties(level, self.facts, pos, state, entity, cause)
    }
}
