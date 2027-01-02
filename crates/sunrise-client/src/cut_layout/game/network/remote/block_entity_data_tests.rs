//! End-to-end client receive notices with independent tag values.
#![cfg(feature = "client")]
use mod_api::{BlockEntityPart, BlockPart, Hooks, Registrar};
use std::sync::{Arc, Mutex};
use sunrise_gameplay_common::game::remote::Tag;
use {
    crate::game::server_side::native_entity_refs::tests::with_client_game,
    sunrise_gameplay::game::native_entity_refs::tests::run_fresh_cases,
};

type Seen = Arc<
    Mutex<
        Vec<(
            mod_api::BlockEntityDataSource,
            [i32; 3],
            sunrise_core::nbt::Compound,
            sunrise_core::nbt::Compound,
        )>,
    >,
>;
struct Observer(Seen);
#[mod_api::sunrise_part]
impl BlockPart for Observer {}
#[mod_api::sunrise_part]
impl BlockEntityPart for Observer {
    fn block_entity_data_received(&self, event: &mut mod_api::BlockEntityDataReceivedEvent<'_>) {
        let (pos, nbt) = event
            .subject
            .with_view(|view| (view.position(), view.nbt().clone()))
            .expect("live resident client block entity");
        self.0
            .lock()
            .unwrap()
            .push((event.source, pos, event.tag.clone(), nbt));
    }
}
struct TestMod(Seen);
#[mod_api::__subscriptions]
impl Hooks for TestMod {
    fn register(&self, r: &mut dyn Registrar, _: &mod_api::RegistrationContext) {
        let kind = r.block_entity_type("counter").blocks(&[]).build();
        r.block_entity_part(&kind, Observer(self.0.clone()))
            .unwrap();
        r.block_entity_type("silent").blocks(&[]).build();
    }
}
#[test]
#[ignore = "daily"]
fn block_entity_data_received_after_merge() {
    if run_fresh_cases(
        "cut_layout::game::remote::block_entity_data_tests::block_entity_data_received_after_merge",
        "SUNRISE_RECEIVED_CHILD",
        &["receive"],
    ) {
        return;
    }
    let seen = Arc::new(Mutex::new(Vec::new()));
    let mods: mod_api::Mods = vec![mod_api::ModEntry::new(
        "notice",
        Box::new(TestMod(seen.clone())),
    )]
    .into();
    mod_platform::testing::with_mods(mods.clone(), || {
        sunrise_gameplay_common::game::api_values::install_parts(&mods).unwrap();
        sunrise_game_data::block_entity_types::install(
            sunrise_game_data::block_entity_types::BlockEntityTypes::new(
                [
                    ("minecraft:stone".into(), "notice:counter".into()),
                    ("minecraft:dirt".into(), "notice:silent".into()),
                ]
                .into(),
                vec!["notice:counter".into(), "notice:silent".into()],
                ["notice:counter".into(), "notice:silent".into()],
            ),
        )
        .unwrap();
        with_client_game(|game| {
            game.with_here(|game, lp| {
                let (pipe, _server) = sunrise_protocol::connection::Pipe::pair();
                game.connect_local(lp, pipe, "Notice").unwrap();
                game.client.remote.as_mut().unwrap().logged_in = true;
                Arc::make_mut(&mut game.client.remote.as_mut().unwrap().builtin)
                    .registries
                    .insert(
                        "minecraft:block_entity_type".into(),
                        sunrise_protocol::registry::Ids::from_names(vec![
                            "notice:counter".into(),
                            "notice:silent".into(),
                            "minecraft:chest".into(),
                        ]),
                    );

                use mod_api::BlockEntityDataSource::{Chunk, UpdatePacket};
                let stone = game
                    .pack
                    .assets
                    .registry
                    .default_state("minecraft:stone")
                    .unwrap();
                let mut column = sunrise_level::chunk::Chunk::empty(0, 0);
                column.set(1, 64, 1, stone.0);
                column.set(3, 64, 3, stone.0);
                let tag = |n| Tag::Compound([("count".into(), Tag::Int(n))].into());
                let mut packet = sunrise_protocol::packets::play::LevelChunkWithLight {
                    x: 0,
                    z: 0,
                    chunk: sunrise_protocol::chunk::ChunkData {
                        heightmaps: Vec::new(),
                        buffer: Vec::new(),
                        block_entities: vec![sunrise_protocol::chunk::BlockEntityInfo {
                            packed_xz: 0x11,
                            y: 64,
                            kind: 0,
                            tag: Tag::Compound(Default::default()),
                        }],
                    },
                    light: sunrise_protocol::chunk::LightData {
                        sky_mask: Vec::new(),
                        block_mask: Vec::new(),
                        empty_sky_mask: Vec::new(),
                        empty_block_mask: Vec::new(),
                        sky: Vec::new(),
                        block: Vec::new(),
                    },
                };
                let format = game.client.remote.as_ref().unwrap().chunk_format.clone();
                game.remote_chunk(lp, &packet, Some((&format, Ok(column.clone()))));
                assert_eq!(seen.lock().unwrap().len(), 0, "chunk empty");
                packet.chunk.block_entities[0].tag = tag(3);
                game.remote_chunk(lp, &packet, Some((&format, Ok(column.clone()))));
                assert_eq!(seen.lock().unwrap().len(), 1, "chunk content");
                assert_eq!(seen.lock().unwrap()[0].0, Chunk);
                seen.lock().unwrap().clear();
                game.remote_block_entity_data(
                    lp,
                    [1, 64, 1],
                    0,
                    UpdatePacket,
                    &Tag::Compound(Default::default()),
                );
                assert_eq!(seen.lock().unwrap().len(), 1, "packet empty");
                assert_eq!(seen.lock().unwrap()[0].0, UpdatePacket);
                assert!(seen.lock().unwrap()[0].2.is_empty());
                assert_eq!(
                    seen.lock().unwrap()[0].3.get_str("count"),
                    Some(&Tag::Int(3))
                );
                seen.lock().unwrap().clear();
                game.remote_block_entity_data(lp, [1, 64, 1], 0, UpdatePacket, &Tag::End);
                assert_eq!(seen.lock().unwrap().len(), 0, "packet absent");
                // Existing entity on an invalid holder must not receive or apply data.
                let dirt = game
                    .pack
                    .assets
                    .registry
                    .default_state("minecraft:dirt")
                    .unwrap();
                lp.common.lv.world.set(1, 64, 1, dirt).unwrap();
                game.remote_block_entity_data(lp, [1, 64, 1], 0, UpdatePacket, &tag(9));
                assert_eq!(seen.lock().unwrap().len(), 0, "invalid holder");
                // Packet order is deliberately different from position order.
                packet.chunk.block_entities = vec![
                    sunrise_protocol::chunk::BlockEntityInfo {
                        packed_xz: 0x33,
                        y: 64,
                        kind: 0,
                        tag: tag(7),
                    },
                    sunrise_protocol::chunk::BlockEntityInfo {
                        packed_xz: 0x11,
                        y: 64,
                        kind: 0,
                        tag: Tag::Compound(
                            [
                                ("count".into(), Tag::Int(3)),
                                ("name".into(), Tag::String("a".into())),
                            ]
                            .into(),
                        ),
                    },
                ];
                game.remote_chunk(lp, &packet, Some((&format, Ok(column))));
                {
                    let records = seen.lock().unwrap();
                    assert_eq!(records.len(), 2);
                    assert_eq!(
                        [(records[0].0, records[0].1), (records[1].0, records[1].1)],
                        [(Chunk, [3, 64, 3]), (Chunk, [1, 64, 1])]
                    );
                }
                seen.lock().unwrap().clear();
                game.remote_block_entity_data(lp, [1, 64, 1], 0, UpdatePacket, &tag(5));
                game.remote_block_entity_data(lp, [1, 64, 1], 0, UpdatePacket, &tag(5));
                let records = seen.lock().unwrap();
                assert_eq!(records.len(), 2, "identical packets each notify");
                for (source, position, arrived, merged) in records.iter() {
                    assert_eq!(*source, UpdatePacket);
                    assert_eq!(*position, [1, 64, 1]);
                    assert_eq!(*arrived, [("count".into(), Tag::Int(5))].into());
                    assert_eq!(merged.get_str("count"), Some(&Tag::Int(5)));
                    assert_eq!(merged.get_str("name"), Some(&Tag::String("a".into())));
                }
                drop(records);
                seen.lock().unwrap().clear();
                lp.common.lv.world.set(2, 64, 2, dirt).unwrap();
                game.sync_block_entity(lp, (2, 64, 2), None, dirt);
                game.remote_block_entity_data(lp, [2, 64, 2], 1, UpdatePacket, &tag(7));
                game.remote_block_entity_data(lp, [4, 64, 4], 0, UpdatePacket, &tag(9));
                game.remote_block_entity_data(lp, [1, 64, 1], 1, UpdatePacket, &tag(11));
                let vanilla = Tag::Compound(
                    [
                        ("id".into(), Tag::String("minecraft:chest".into())),
                        ("x".into(), Tag::Int(4)),
                        ("y".into(), Tag::Int(64)),
                        ("z".into(), Tag::Int(4)),
                    ]
                    .into(),
                );
                let (_, chest) =
                    sunrise_sim::save::decode_block_entity(&vanilla, &Default::default()).unwrap();
                lp.common.lv.world.block_entities.insert((4, 64, 4), chest);
                game.remote_block_entity_data(lp, [4, 64, 4], 2, UpdatePacket, &tag(13));
                assert_eq!(
                    seen.lock().unwrap().len(),
                    0,
                    "silent, absent, mismatched, and vanilla entities"
                );
            });
        });
    });
}

#[test]
#[ignore = "daily"]
fn a_data_update_during_a_prediction_leaves_the_live_entity_alone_and_reaches_the_kept_one() {
    if run_fresh_cases(
        "cut_layout::game::remote::block_entity_data_tests::a_data_update_during_a_prediction_leaves_the_live_entity_alone_and_reaches_the_kept_one",
        "SUNRISE_PREDICTED_CHILD",
        &["identity"],
    ) {
        return;
    }
    let seen = Arc::new(Mutex::new(Vec::new()));
    let mods: mod_api::Mods = vec![mod_api::ModEntry::new(
        "notice",
        Box::new(TestMod(seen.clone())),
    )]
    .into();
    mod_platform::testing::with_mods(mods.clone(), || {
        sunrise_gameplay_common::game::api_values::install_parts(&mods).unwrap();
        sunrise_game_data::block_entity_types::install(
            sunrise_game_data::block_entity_types::BlockEntityTypes::new(
                [("minecraft:stone".into(), "notice:counter".into())].into(),
                vec!["notice:counter".into(), "notice:silent".into()],
                ["notice:counter".into(), "notice:silent".into()],
            ),
        )
        .unwrap();
        with_client_game(|game| {
            game.with_here(|game, lp| {
                use mod_api::BlockEntityDataSource::UpdatePacket;
                use sunrise_protocol::packets::play::{BlockChangedAck, Clientbound};
                let (pipe, _server) = sunrise_protocol::connection::Pipe::pair();
                game.connect_local(lp, pipe, "Predicted").unwrap();
                let remote = game.client.remote.as_mut().unwrap();
                remote.logged_in = true;
                Arc::make_mut(&mut remote.builtin).registries.insert(
                    "minecraft:block_entity_type".into(),
                    sunrise_protocol::registry::Ids::from_names(vec![
                        "notice:counter".into(),
                        "notice:silent".into(),
                    ]),
                );
                let registry = &game.pack.assets.registry;
                let stone = registry.default_state("minecraft:stone").unwrap();
                let planks = registry.default_state("minecraft:oak_planks").unwrap();
                let chunk = sunrise_level::chunk::Chunk::empty(0, 0);
                lp.common.lv.world.chunks.insert((0, 0), Arc::new(chunk));
                lp.common.lv.world.set(1, 64, 1, stone).unwrap();
                game.sync_block_entity(lp, (1, 64, 1), None, stone);
                let tag = |n| Tag::Compound([("count".into(), Tag::Int(n))].into());
                game.remote_block_entity_data(lp, [1, 64, 1], 0, UpdatePacket, &tag(3));

                // The cell went to another block and back: its live entity is new, the first is kept.
                let flags = mod_api::BlockUpdateFlags::NEIGHBORS;
                game.with_use_prediction(lp, 1, [0, 64, 0], |game, lp| {
                    for state in [planks, stone] {
                        assert!(game.predict_set_block(lp, [1, 64, 1], state, flags));
                    }
                });
                seen.lock().unwrap().clear();
                let key = (1, 64, 1);
                let identity = lp.common.lv.world.block_entities.generation(&key);
                game.remote_block_entity_data(lp, [1, 64, 1], 0, UpdatePacket, &tag(5));
                assert_eq!(lp.common.lv.world.block_entities.generation(&key), identity);
                assert_eq!(
                    seen.lock().unwrap().len(),
                    1,
                    "one notice, from the live entity"
                );
                assert_eq!(
                    seen.lock().unwrap()[0].3.get_str("count"),
                    Some(&Tag::Int(5))
                );

                // The ack brings the kept entity back, with what the server said since.
                let ack = Clientbound::BlockChangedAck(BlockChangedAck { sequence: 1 });
                game.handle_packet(lp, ack).unwrap();
                seen.lock().unwrap().clear();
                let empty = Tag::Compound(Default::default());
                game.remote_block_entity_data(lp, [1, 64, 1], 0, UpdatePacket, &empty);
                assert_eq!(seen.lock().unwrap().len(), 1);
                assert_eq!(
                    seen.lock().unwrap()[0].3.get_str("count"),
                    Some(&Tag::Int(5))
                );
            });
        });
    });
}

#[test]
#[ignore = "daily"]
fn sync_block_entity_keeps_mod_entity_when_behaviours_keep_it() {
    if run_fresh_cases(
        "cut_layout::game::remote::block_entity_data_tests::sync_block_entity_keeps_mod_entity_when_behaviours_keep_it",
        "SUNRISE_KEEP_BE_CLIENT_CHILD",
        &["keep_be"],
    ) {
        return;
    }
    crate::test_log::install();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let mods: mod_api::Mods = vec![mod_api::ModEntry::new(
        "notice",
        Box::new(TestMod(seen.clone())),
    )]
    .into();
    mod_platform::testing::with_mods(mods.clone(), || {
        sunrise_gameplay_common::game::api_values::install_parts(&mods).unwrap();
        sunrise_game_data::block_entity_types::install(
            sunrise_game_data::block_entity_types::BlockEntityTypes::new(
                [
                    ("minecraft:copper_chest".into(), "notice:counter".into()),
                    (
                        "minecraft:exposed_copper_chest".into(),
                        "notice:counter".into(),
                    ),
                    (
                        "minecraft:weathered_copper_chest".into(),
                        "notice:silent".into(),
                    ),
                    ("minecraft:stone".into(), "notice:counter".into()),
                ]
                .into(),
                vec!["notice:counter".into(), "notice:silent".into()],
                ["notice:counter".into(), "notice:silent".into()],
            ),
        )
        .unwrap();
        with_client_game(|game| {
            game.with_here(|game, lp| {
                use mod_api::BlockEntityDataSource::UpdatePacket;
                let (pipe, _server) = sunrise_protocol::connection::Pipe::pair();
                game.connect_local(lp, pipe, "KeepBe").unwrap();
                let remote = game.client.remote.as_mut().unwrap();
                remote.logged_in = true;
                Arc::make_mut(&mut remote.builtin).registries.insert(
                    "minecraft:block_entity_type".into(),
                    sunrise_protocol::registry::Ids::from_names(vec![
                        "notice:counter".into(),
                        "notice:silent".into(),
                    ]),
                );
                let registry = &game.pack.assets.registry;
                let containers = [
                    ("minecraft:chest", "minecraft:barrel"),
                    ("minecraft:barrel", "minecraft:chest"),
                    ("minecraft:chest", "minecraft:trapped_chest"),
                    ("minecraft:trapped_chest", "minecraft:chest"),
                ]
                .map(|(old, new)| {
                    let state = |name| registry.default_state(name).unwrap();
                    (state(old), state(new))
                });
                let copper = registry.default_state("minecraft:copper_chest").unwrap();
                let exposed = registry
                    .default_state("minecraft:exposed_copper_chest")
                    .unwrap();
                let weathered = registry
                    .default_state("minecraft:weathered_copper_chest")
                    .unwrap();
                let stone = registry.default_state("minecraft:stone").unwrap();
                let chunk = sunrise_level::chunk::Chunk::empty(0, 0);
                lp.common.lv.world.chunks.insert((0, 0), Arc::new(chunk));
                let pos = (1, 64, 1);
                lp.common.lv.world.set(1, 64, 1, copper).unwrap();
                game.sync_block_entity(lp, pos, None, copper);
                let tag = |n| Tag::Compound([("count".into(), Tag::Int(n))].into());
                game.remote_block_entity_data(lp, [1, 64, 1], 0, UpdatePacket, &tag(42));
                let original_gen = lp.common.lv.world.block_entities.generation(&pos);

                // Changing to a block where keeps_block_entity is true preserves the Mod entity.
                lp.common.lv.world.set(1, 64, 1, exposed).unwrap();
                game.sync_block_entity(lp, pos, Some(copper), exposed);
                assert_eq!(
                    lp.common.lv.world.block_entities.generation(&pos),
                    original_gen,
                    "kept transition preserves client Mod block entity identity"
                );
                seen.lock().unwrap().clear();
                let empty = Tag::Compound(Default::default());
                game.remote_block_entity_data(lp, [1, 64, 1], 0, UpdatePacket, &empty);
                assert_eq!(
                    seen.lock().unwrap()[0].3.get_str("count"),
                    Some(&Tag::Int(42)),
                    "kept transition preserves client Mod block entity data"
                );

                // Changing to a block where keeps_block_entity is false replaces the Mod entity,
                // even though both blocks share the same BlockEntityType.
                lp.common.lv.world.set(1, 64, 1, stone).unwrap();
                game.sync_block_entity(lp, pos, Some(exposed), stone);
                assert_ne!(
                    lp.common.lv.world.block_entities.generation(&pos),
                    original_gen,
                    "non-kept transition replaces client Mod block entity"
                );
                seen.lock().unwrap().clear();
                game.remote_block_entity_data(lp, [1, 64, 1], 0, UpdatePacket, &empty);
                assert_eq!(
                    seen.lock().unwrap()[0].3.get_str("count"),
                    None,
                    "replaced client Mod block entity starts with fresh data"
                );

                // One kept but of a type not valid for the new block makes way for its own.
                let id = |lp: &sunrise_client_gameplay::game::ClientTurn| {
                    let entity = lp.common.lv.world.block_entities.get(&pos);
                    entity.map(|entity| entity.id().to_owned())
                };
                lp.common.lv.world.set(1, 64, 1, exposed).unwrap();
                game.sync_block_entity(lp, pos, Some(stone), exposed);
                assert_eq!(id(lp).as_deref(), Some("notice:counter"));
                lp.common.lv.world.set(1, 64, 1, weathered).unwrap();
                crate::test_log::clear();
                game.sync_block_entity(lp, pos, Some(exposed), weathered);
                assert_eq!(id(lp).as_deref(), Some("notice:silent"));
                // The client's level says it as the server's does.
                let logged = crate::test_log::records();
                let told = logged.iter().filter(|(_, line)| {
                    line.starts_with("Found mismatched block entity @ BlockPos{x=1, y=64, z=1}: type = notice:counter, state = Block{minecraft:weathered_copper_chest}[")
                });
                assert_eq!(told.count(), 1, "{logged:?}");

                // A block that keeps the old one's gets its own when there was none.
                lp.common.lv.world.block_entities.remove(&pos);
                lp.common.lv.world.set(1, 64, 1, copper).unwrap();
                game.sync_block_entity(lp, pos, Some(weathered), copper);
                assert_eq!(id(lp).as_deref(), Some("notice:counter"));

                // Vanilla's 27-slot containers keep nothing of each other either.
                for (from, to) in containers {
                    lp.common.lv.world.block_entities.remove(&pos);
                    lp.common.lv.world.set(1, 64, 1, from).unwrap();
                    game.sync_block_entity(lp, pos, None, from);
                    let first = lp.common.lv.world.block_entities.generation(&pos);
                    assert!(first.is_some(), "{from:?}");
                    lp.common.lv.world.set(1, 64, 1, to).unwrap();
                    game.sync_block_entity(lp, pos, Some(from), to);
                    let second = lp.common.lv.world.block_entities.generation(&pos);
                    assert!(second.is_some() && second != first, "{from:?} to {to:?}");
                }
            });
        });
    });
}

mod prediction;
