use super::*;

fn count_data(count: i32) -> sunrise_core::nbt::Compound {
    [("count".into(), Tag::Int(count))].into()
}

macro_rules! mod_nbt {
    ($lp:expr) => {
        match $lp.common.lv.world.block_entities.get(&(1, 64, 1)) {
            Some(sunrise_level::containers::BlockEntity::Mod(m)) => m.nbt.clone(),
            _ => panic!("the cell holds no mod block entity"),
        }
    };
}

macro_rules! mod_revision {
    ($lp:expr) => {
        match $lp.common.lv.world.block_entities.get(&(1, 64, 1)) {
            Some(sunrise_level::containers::BlockEntity::Mod(m)) => m.revision(),
            _ => panic!("the cell holds no mod block entity"),
        }
    };
}

/// A counter entity at (1, 64, 1) holding `{count: 3, name: "a"}`, with no use open.
macro_rules! with_predicted_counter {
    ($seen:ident, |$game:ident, $lp:ident| $body:block) => {{
        let $seen: Seen = Arc::new(Mutex::new(Vec::new()));
        let mods: mod_api::Mods = vec![mod_api::ModEntry::new(
            "notice",
            Box::new(TestMod($seen.clone())),
        )]
        .into();
        mod_platform::testing::with_mods(mods.clone(), || {
            sunrise_gameplay_common::game::api_values::install_parts(&mods).unwrap();
            sunrise_game_data::block_entity_types::install(
                sunrise_game_data::block_entity_types::BlockEntityTypes::new(
                    [
                        ("minecraft:stone", "notice:counter"),
                        ("minecraft:copper_chest", "notice:counter"),
                        ("minecraft:exposed_copper_chest", "notice:counter"),
                        ("minecraft:weathered_copper_chest", "notice:silent"),
                    ]
                    .map(|(block, kind)| (block.into(), kind.into()))
                    .into(),
                    vec!["notice:counter".into(), "notice:silent".into()],
                    ["notice:counter".into(), "notice:silent".into()],
                ),
            )
            .unwrap();
            with_client_game(|$game| {
                $game.with_here(|$game, $lp| {
                    let (pipe, _server) = sunrise_protocol::connection::Pipe::pair();
                    $game.connect_local($lp, pipe, "Predicted").unwrap();
                    let remote = $game.client.remote.as_mut().unwrap();
                    remote.logged_in = true;
                    Arc::make_mut(&mut remote.builtin).registries.insert(
                        "minecraft:block_entity_type".into(),
                        sunrise_protocol::registry::Ids::from_names(vec![
                            "notice:counter".into(),
                            "notice:silent".into(),
                        ]),
                    );
                    let stone = $game
                        .pack
                        .assets
                        .registry
                        .default_state("minecraft:stone")
                        .unwrap();
                    $lp.common
                        .lv
                        .world
                        .chunks
                        .insert((0, 0), Arc::new(sunrise_level::chunk::Chunk::empty(0, 0)));
                    $lp.common.lv.world.set(1, 64, 1, stone).unwrap();
                    $game.sync_block_entity($lp, (1, 64, 1), None, stone);
                    let initial: sunrise_core::nbt::Compound = [
                        ("count".into(), Tag::Int(3)),
                        ("name".into(), Tag::String("a".into())),
                    ]
                    .into();
                    $game.remote_block_entity_data(
                        $lp,
                        [1, 64, 1],
                        0,
                        mod_api::BlockEntityDataSource::UpdatePacket,
                        &Tag::Compound(initial),
                    );
                    $seen.lock().unwrap().clear();
                    $body
                });
            });
        });
    }};
}

#[test]
#[ignore = "daily"]
fn predicted_entity_data_shows_at_once_on_the_same_entity() {
    if run_fresh_cases(
        "cut_layout::game::remote::block_entity_data_tests::prediction::predicted_entity_data_shows_at_once_on_the_same_entity",
        "SUNRISE_BE_DATA_SHOWN_CHILD",
        &["shown"],
    ) {
        return;
    }
    with_predicted_counter!(seen, |game, lp| {
        let key = (1, 64, 1);
        let identity = lp.common.lv.world.block_entities.generation(&key);
        let before_revision = mod_revision!(lp);
        lp.common.lv.world.dirty_sections.clear();
        game.with_use_prediction(lp, 1, [0, 64, 0], |game, lp| {
            assert!(game.predict_set_block_entity_data(lp, [1, 64, 1], &count_data(5)));
            assert_eq!(mod_nbt!(lp).get_str("count"), Some(&Tag::Int(5)));
            let after_revision = mod_revision!(lp);
            assert_ne!(
                after_revision, before_revision,
                "writing new data bumps entity revision for renderer redraw"
            );
            assert!(
                lp.common.lv.world.dirty_sections.is_empty(),
                "predict_set_block_entity_data must not remesh chunk sections"
            );
            assert!(
                !game.predict_set_block_entity_data(lp, [1, 64, 1], &count_data(5)),
                "writing identical data is a no-op"
            );
            assert_eq!(mod_revision!(lp), after_revision);
            assert!(lp.common.lv.world.dirty_sections.is_empty());
            assert!(seen.lock().unwrap().is_empty());
        });
        assert_eq!(lp.common.lv.world.block_entities.generation(&key), identity);
    });
}

#[test]
#[ignore = "daily"]
fn server_data_in_a_prediction_merges_at_once_and_stays_after_the_accepted_ack() {
    if run_fresh_cases(
        "cut_layout::game::remote::block_entity_data_tests::prediction::server_data_in_a_prediction_merges_at_once_and_stays_after_the_accepted_ack",
        "SUNRISE_BE_DATA_ACCEPTED_CHILD",
        &["accepted"],
    ) {
        return;
    }
    with_predicted_counter!(seen, |game, lp| {
        use mod_api::BlockEntityDataSource::UpdatePacket;
        use sunrise_protocol::packets::play::{BlockChangedAck, Clientbound};
        let key = (1, 64, 1);
        let identity = lp.common.lv.world.block_entities.generation(&key);
        lp.common.lv.world.dirty_sections.clear();
        game.with_use_prediction(lp, 1, [0, 64, 0], |game, lp| {
            let before_predict = mod_revision!(lp);
            assert!(game.predict_set_block_entity_data(lp, [1, 64, 1], &count_data(5)));
            let after_predict = mod_revision!(lp);
            assert_ne!(after_predict, before_predict);
            game.remote_block_entity_data(
                lp,
                [1, 64, 1],
                0,
                UpdatePacket,
                &Tag::Compound(count_data(9)),
            );
            assert_ne!(mod_revision!(lp), after_predict);
            assert!(
                lp.common.lv.world.dirty_sections.is_empty(),
                "mod block entity updates must not trigger chunk section remeshes"
            );
            assert_eq!(mod_nbt!(lp).get_str("count"), Some(&Tag::Int(9)));
            assert_eq!(seen.lock().unwrap().len(), 1, "the packet notifies at once");
        });
        game.handle_packet(
            lp,
            Clientbound::BlockChangedAck(BlockChangedAck { sequence: 1 }),
        )
        .unwrap();
        let nbt = mod_nbt!(lp);
        assert_eq!(nbt.get_str("count"), Some(&Tag::Int(9)));
        assert_eq!(nbt.get_str("name"), None);
        assert_eq!(lp.common.lv.world.block_entities.generation(&key), identity);
        assert_eq!(seen.lock().unwrap().len(), 1, "the ack adds no notice");
    });
}

#[test]
#[ignore = "daily"]
fn predicted_entity_data_survives_an_ack_without_a_server_update() {
    if run_fresh_cases(
        "cut_layout::game::remote::block_entity_data_tests::prediction::predicted_entity_data_survives_an_ack_without_a_server_update",
        "SUNRISE_BE_DATA_STAYS_CHILD",
        &["stays"],
    ) {
        return;
    }
    with_predicted_counter!(seen, |game, lp| {
        use sunrise_protocol::packets::play::{BlockChangedAck, Clientbound};
        let key = (1, 64, 1);
        let identity = lp.common.lv.world.block_entities.generation(&key);
        game.with_use_prediction(lp, 1, [0, 64, 0], |game, lp| {
            assert!(game.predict_set_block_entity_data(lp, [1, 64, 1], &count_data(5)));
        });
        assert_eq!(mod_nbt!(lp).get_str("count"), Some(&Tag::Int(5)));
        // No server data came, and the ack settles the use: the predicted write stays.
        game.handle_packet(
            lp,
            Clientbound::BlockChangedAck(BlockChangedAck { sequence: 1 }),
        )
        .unwrap();
        let nbt = mod_nbt!(lp);
        assert_eq!(nbt.get_str("count"), Some(&Tag::Int(5)));
        assert_eq!(nbt.get_str("name"), None);
        assert_eq!(lp.common.lv.world.block_entities.generation(&key), identity);
        assert!(seen.lock().unwrap().is_empty());
    });
}

#[test]
#[ignore = "daily"]
fn overlapping_uses_keep_the_newest_write_through_both_acks() {
    if run_fresh_cases(
        "cut_layout::game::remote::block_entity_data_tests::prediction::overlapping_uses_keep_the_newest_write_through_both_acks",
        "SUNRISE_BE_DATA_OVERLAP_CHILD",
        &["overlap"],
    ) {
        return;
    }
    with_predicted_counter!(seen, |game, lp| {
        use sunrise_protocol::packets::play::{BlockChangedAck, Clientbound};
        let key = (1, 64, 1);
        let identity = lp.common.lv.world.block_entities.generation(&key);
        game.with_use_prediction(lp, 1, [0, 64, 0], |game, lp| {
            assert!(game.predict_set_block_entity_data(lp, [1, 64, 1], &count_data(5)));
        });
        game.with_use_prediction(lp, 2, [0, 64, 0], |game, lp| {
            assert!(game.predict_set_block_entity_data(lp, [1, 64, 1], &count_data(7)));
        });
        assert_eq!(mod_nbt!(lp).get_str("count"), Some(&Tag::Int(7)));
        game.handle_packet(
            lp,
            Clientbound::BlockChangedAck(BlockChangedAck { sequence: 1 }),
        )
        .unwrap();
        assert_eq!(mod_nbt!(lp).get_str("count"), Some(&Tag::Int(7)));
        game.handle_packet(
            lp,
            Clientbound::BlockChangedAck(BlockChangedAck { sequence: 2 }),
        )
        .unwrap();
        assert_eq!(mod_nbt!(lp).get_str("count"), Some(&Tag::Int(7)));
        assert_eq!(mod_nbt!(lp).get_str("name"), None);
        assert_eq!(lp.common.lv.world.block_entities.generation(&key), identity);
        assert!(seen.lock().unwrap().is_empty());
    });
}

#[test]
#[ignore = "daily"]
fn several_packets_in_one_prediction_merge_in_order_at_once_and_stay_after_the_ack() {
    if run_fresh_cases(
        "cut_layout::game::remote::block_entity_data_tests::prediction::several_packets_in_one_prediction_merge_in_order_at_once_and_stay_after_the_ack",
        "SUNRISE_BE_DATA_PACKETS_CHILD",
        &["packets"],
    ) {
        return;
    }
    with_predicted_counter!(seen, |game, lp| {
        use mod_api::BlockEntityDataSource::UpdatePacket;
        use sunrise_protocol::packets::play::{BlockChangedAck, Clientbound};
        game.with_use_prediction(lp, 1, [0, 64, 0], |game, lp| {
            assert!(game.predict_set_block_entity_data(lp, [1, 64, 1], &count_data(5)));
            assert!(game.predict_set_block_entity_data(lp, [1, 64, 1], &count_data(6)));
            assert_eq!(mod_nbt!(lp).get_str("count"), Some(&Tag::Int(6)));
            game.remote_block_entity_data(
                lp,
                [1, 64, 1],
                0,
                UpdatePacket,
                &Tag::Compound(count_data(9)),
            );
            game.remote_block_entity_data(
                lp,
                [1, 64, 1],
                0,
                UpdatePacket,
                &Tag::Compound(count_data(11)),
            );
            assert_eq!(mod_nbt!(lp).get_str("count"), Some(&Tag::Int(11)));
        });
        game.handle_packet(
            lp,
            Clientbound::BlockChangedAck(BlockChangedAck { sequence: 1 }),
        )
        .unwrap();
        let nbt = mod_nbt!(lp);
        assert_eq!(nbt.get_str("count"), Some(&Tag::Int(11)));
        assert_eq!(nbt.get_str("name"), None);
        let counts: Vec<Option<Tag>> = seen
            .lock()
            .unwrap()
            .iter()
            .map(|record| record.3.get_str("count").cloned())
            .collect();
        assert_eq!(
            counts,
            vec![Some(Tag::Int(9)), Some(Tag::Int(11)),],
            "each server packet notifies once in order"
        );
    });
}

#[test]
#[ignore = "daily"]
fn entity_data_is_refused_outside_a_use_and_at_unloaded_absent_or_vanilla_cells() {
    if run_fresh_cases(
        "cut_layout::game::remote::block_entity_data_tests::prediction::entity_data_is_refused_outside_a_use_and_at_unloaded_absent_or_vanilla_cells",
        "SUNRISE_BE_DATA_REFUSED_CHILD",
        &["refused"],
    ) {
        return;
    }
    with_predicted_counter!(seen, |game, lp| {
        let before = mod_nbt!(lp);
        let stone = game
            .pack
            .assets
            .registry
            .default_state("minecraft:stone")
            .unwrap();
        let chest = game
            .pack
            .assets
            .registry
            .default_state("minecraft:chest")
            .unwrap();
        // A loaded cell with no block entity.
        lp.common.lv.world.set(5, 64, 5, stone).unwrap();
        // A vanilla chest entity: not a mod entity.
        lp.common.lv.world.set(4, 64, 4, chest).unwrap();
        let vanilla = Tag::Compound(
            [
                ("id".into(), Tag::String("minecraft:chest".into())),
                ("x".into(), Tag::Int(4)),
                ("y".into(), Tag::Int(64)),
                ("z".into(), Tag::Int(4)),
            ]
            .into(),
        );
        let (_, entity) =
            sunrise_sim::save::decode_block_entity(&vanilla, &Default::default()).unwrap();
        lp.common.lv.world.block_entities.insert((4, 64, 4), entity);

        assert!(
            !game.predict_set_block_entity_data(lp, [1, 64, 1], &count_data(5)),
            "outside a use"
        );
        assert_eq!(mod_nbt!(lp), before);
        game.with_use_prediction(lp, 1, [0, 64, 0], |game, lp| {
            assert!(
                !game.predict_set_block_entity_data(lp, [100, 64, 100], &count_data(5)),
                "unloaded"
            );
            assert!(
                !game.predict_set_block_entity_data(lp, [5, 64, 5], &count_data(5)),
                "absent"
            );
            assert!(
                !game.predict_set_block_entity_data(lp, [4, 64, 4], &count_data(5)),
                "vanilla"
            );
        });
        assert_eq!(mod_nbt!(lp), before);
        assert_eq!(
            seen.lock().unwrap().len(),
            0,
            "refused writes notify nothing"
        );
    });
}

#[test]
#[ignore = "daily"]
fn predicted_entity_data_strips_engine_keys_preserves_shapes_and_refuses_too_deep() {
    if run_fresh_cases(
        "cut_layout::game::remote::block_entity_data_tests::prediction::predicted_entity_data_strips_engine_keys_preserves_shapes_and_refuses_too_deep",
        "SUNRISE_BE_DATA_GUARDRAILS_CHILD",
        &["guardrails"],
    ) {
        return;
    }
    with_predicted_counter!(seen, |game, lp| {
        use sunrise_level::containers::{BlockEntity, PublishedShapes, SHAPES_KEY};

        let shapes = Arc::new(
            PublishedShapes::new(mod_api::BlockEntityShapes {
                outline: vec![],
                collision: vec![[0.0, 0.0, 0.0, 1.0, 0.5, 1.0]],
            })
            .unwrap(),
        );
        if let Some(BlockEntity::Mod(m)) = lp.common.lv.world.block_entities.get_mut(&(1, 64, 1)) {
            assert!(m.set_shapes(Some(Arc::clone(&shapes))));
        }

        let mut payload = count_data(8);
        payload.insert("id".into(), Tag::String("other:bad".into()));
        payload.insert("x".into(), Tag::Int(99));
        payload.insert("y".into(), Tag::Int(99));
        payload.insert("z".into(), Tag::Int(99));
        payload.insert(
            SHAPES_KEY.into(),
            Tag::Compound(sunrise_core::nbt::Compound::new()),
        );

        let mut deep_tag = Tag::Int(1);
        for _ in 0..513 {
            deep_tag = Tag::Compound([("n".into(), deep_tag)].into());
        }
        let deep_payload: sunrise_core::nbt::Compound = [("deep".into(), deep_tag)].into();

        lp.common.lv.world.dirty_sections.clear();
        game.with_use_prediction(lp, 1, [0, 64, 0], |game, lp| {
            let before_rev = mod_revision!(lp);
            assert!(game.predict_set_block_entity_data(lp, [1, 64, 1], &payload));
            let nbt = mod_nbt!(lp);
            assert_eq!(nbt, count_data(8));
            assert_eq!(nbt.get_str("id"), None);
            assert_eq!(nbt.get_str("x"), None);
            assert_eq!(nbt.get_str("y"), None);
            assert_eq!(nbt.get_str("z"), None);
            assert_eq!(nbt.get_str(SHAPES_KEY), None);
            let after_rev = mod_revision!(lp);
            assert_ne!(after_rev, before_rev);
            assert!(lp.common.lv.world.dirty_sections.is_empty());

            match lp.common.lv.world.block_entities.get(&(1, 64, 1)) {
                Some(BlockEntity::Mod(m)) => {
                    assert_eq!(m.id(), "notice:counter");
                    assert_eq!(
                        m.shapes().map(PublishedShapes::boxes),
                        Some(shapes.boxes()),
                        "predicted data must preserve published shapes"
                    );
                }
                _ => panic!("the cell holds no mod block entity"),
            }

            assert!(
                !game.predict_set_block_entity_data(lp, [1, 64, 1], &deep_payload),
                "payload deeper than 512 levels must be refused"
            );
            assert_eq!(mod_nbt!(lp), count_data(8));
            assert_eq!(mod_revision!(lp), after_rev);
        });
        assert!(seen.lock().unwrap().is_empty());
    });
}

#[test]
#[ignore = "daily"]
fn displacing_and_restoring_a_block_restores_the_retained_entity_at_ack() {
    if run_fresh_cases(
        "cut_layout::game::remote::block_entity_data_tests::prediction::displacing_and_restoring_a_block_restores_the_retained_entity_at_ack",
        "SUNRISE_BE_DATA_ABA_CHILD",
        &["aba"],
    ) {
        return;
    }
    with_predicted_counter!(seen, |game, lp| {
        use sunrise_protocol::packets::play::{BlockChangedAck, Clientbound};

        let stone = game
            .pack
            .assets
            .registry
            .default_state("minecraft:stone")
            .unwrap();
        let dirt = game
            .pack
            .assets
            .registry
            .default_state("minecraft:dirt")
            .unwrap();
        let flags = mod_api::BlockUpdateFlags::NEIGHBORS;

        game.with_use_prediction(lp, 1, [0, 64, 0], |game, lp| {
            assert!(game.predict_set_block(lp, [1, 64, 1], dirt, flags));
            assert!(lp.common.lv.world.block_entities.get(&(1, 64, 1)).is_none());
            assert!(game.predict_set_block(lp, [1, 64, 1], stone, flags));
            assert!(game.predict_set_block_entity_data(lp, [1, 64, 1], &count_data(5)));
            assert_eq!(mod_nbt!(lp).get_str("count"), Some(&Tag::Int(5)));
            assert_eq!(mod_nbt!(lp).get_str("name"), None);
        });

        game.handle_packet(
            lp,
            Clientbound::BlockChangedAck(BlockChangedAck { sequence: 1 }),
        )
        .unwrap();
        let nbt = mod_nbt!(lp);
        assert_eq!(nbt.get_str("count"), Some(&Tag::Int(3)));
        assert_eq!(nbt.get_str("name"), Some(&Tag::String("a".into())));
        assert!(seen.lock().unwrap().is_empty());
    });
}

/// The server's block changes to one that keeps the block entity while a prediction hides it: the
/// hidden one returns at the ack if it is valid for that block, and the block gets its own if not.
#[test]
#[ignore = "daily"]
fn a_kept_server_change_under_a_prediction_restores_only_a_valid_entity() {
    if run_fresh_cases(
        "cut_layout::game::remote::block_entity_data_tests::prediction::a_kept_server_change_under_a_prediction_restores_only_a_valid_entity",
        "SUNRISE_BE_DATA_KEPT_CHANGE_CHILD",
        &["kept_change"],
    ) {
        return;
    }
    with_predicted_counter!(seen, |game, lp| {
        use sunrise_protocol::packets::play::{BlockChangedAck, BlockUpdate, Clientbound};

        let state = |game: &sunrise_client_gameplay::game::ClientGame<'_>, name: &str| {
            game.pack.assets.registry.default_state(name).unwrap()
        };
        let update = |state: sunrise_world::registry::BlockStateId| {
            Clientbound::BlockUpdate(BlockUpdate {
                pos: [1, 64, 1],
                state: state.0 as i32,
            })
        };
        let copper = state(game, "minecraft:copper_chest");
        let exposed = state(game, "minecraft:exposed_copper_chest");
        let weathered = state(game, "minecraft:weathered_copper_chest");
        let dirt = state(game, "minecraft:dirt");
        for (sequence, changes, kind, count) in [
            (
                1,
                &[exposed, copper, exposed][..],
                "notice:counter",
                Some(Tag::Int(3)),
            ),
            (2, &[weathered][..], "notice:silent", None),
            // Not valid for the second block, it does not come back for the third.
            (3, &[weathered, exposed][..], "notice:counter", None),
        ] {
            game.handle_packet(lp, update(copper)).unwrap();
            game.remote_block_entity_data(
                lp,
                [1, 64, 1],
                0,
                mod_api::BlockEntityDataSource::UpdatePacket,
                &Tag::Compound(count_data(3)),
            );
            game.with_use_prediction(lp, sequence, [0, 64, 0], |game, lp| {
                let flags = mod_api::BlockUpdateFlags::NEIGHBORS;
                assert!(game.predict_set_block(lp, [1, 64, 1], dirt, flags));
            });
            assert!(!lp.common.lv.world.block_entities.contains_key(&(1, 64, 1)));
            for &change in changes {
                game.handle_packet(lp, update(change)).unwrap();
            }
            game.handle_packet(
                lp,
                Clientbound::BlockChangedAck(BlockChangedAck { sequence }),
            )
            .unwrap();
            assert_eq!(
                lp.common.lv.world.block(1, 64, 1),
                changes[changes.len() - 1]
            );
            let entity = lp.common.lv.world.block_entities.get(&(1, 64, 1));
            assert_eq!(entity.unwrap().id(), kind, "case {sequence}");
            assert_eq!(
                mod_nbt!(lp).get_str("count"),
                count.as_ref(),
                "case {sequence}"
            );
            // Another block, so the next case starts with a new block entity.
            game.handle_packet(lp, update(dirt)).unwrap();
        }
        seen.lock().unwrap().clear();
    });
}

/// `chain:second` keeps `chain:first`'s block entity and `chain:third` only the second's.
fn with_chained_counters(
    test: impl FnOnce(
        &mut sunrise_client_gameplay::game::ClientGame<'_>,
        &mut sunrise_client_gameplay::game::ClientTurn,
    ),
) {
    use sunrise_mod_package::{Package, content::Content};
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("chain.smod");
    let manifest = "id = \"chain\"\nname = \"Chain\"\nversion = \"1.0\"\napi = \"0.2\"\nside = \"both\"\ncapabilities = [\"registries\"]\n";
    let files: &[(&str, &[u8])] = &[
        (
            "data/chain/sunrise/block/first.json",
            br#"{"template":"minecraft:stone"}"#,
        ),
        (
            "data/chain/sunrise/block/second.json",
            br##"{"template":"minecraft:stone","keep_block_entity_from":"#chain:first"}"##,
        ),
        (
            "data/chain/sunrise/block/third.json",
            br##"{"template":"minecraft:stone","keep_block_entity_from":"#chain:second"}"##,
        ),
        (
            "data/chain/tags/block/first.json",
            br#"{"values":["chain:first"]}"#,
        ),
        (
            "data/chain/tags/block/second.json",
            br#"{"values":["chain:second"]}"#,
        ),
    ];
    std::fs::write(&path, Package::write_files(manifest, files).unwrap()).unwrap();
    let package = Package::read(&path).unwrap();
    let mods = [sunrise_sim::mod_content::ContentMod {
        id: "chain".into(),
        content: Content::read(&path, &package.manifest).unwrap(),
        jars: Vec::new(),
    }];
    let base = crate::prepared_test_root::prepared_root(&[]);
    let root = sunrise_sim::mod_content::test_fixtures::resource_root_fixture(
        &base,
        dir.path(),
        &mods,
        dir.path(),
    )
    .unwrap();
    sunrise_game_data::block_entity_types::install(
        sunrise_game_data::block_entity_types::BlockEntityTypes::new(
            ["chain:first", "chain:second", "chain:third"]
                .map(|block| (block.into(), "chain:counter".into()))
                .into(),
            vec!["chain:counter".into()],
            ["chain:counter".into()],
        ),
    )
    .unwrap();
    crate::game::server_side::native_entity_refs::tests::with_game_role_client(
        root,
        sunrise_gameplay_common::game::execution_role::ExecutionRole::Client,
        |game| {
            game.with_here(|game, lp| {
                let (pipe, _server) = sunrise_protocol::connection::Pipe::pair();
                game.connect_local(lp, pipe, "Chained").unwrap();
                let remote = game.client.remote.as_mut().unwrap();
                remote.logged_in = true;
                Arc::make_mut(&mut remote.builtin).registries.insert(
                    "minecraft:block_entity_type".into(),
                    sunrise_protocol::registry::Ids::from_names(vec!["chain:counter".into()]),
                );
                let chunk = sunrise_level::chunk::Chunk::empty(0, 0);
                lp.common.lv.world.chunks.insert((0, 0), Arc::new(chunk));
                test(game, lp);
            });
        },
    );
}

/// The settled block holds the server's block entity, whatever the predicted block kept.
#[test]
#[ignore = "daily"]
fn a_predicted_block_passes_on_only_the_block_entity_the_server_still_has() {
    if run_fresh_cases(
        "cut_layout::game::remote::block_entity_data_tests::prediction::a_predicted_block_passes_on_only_the_block_entity_the_server_still_has",
        "SUNRISE_BE_DATA_CHAIN_CHILD",
        &["chain"],
    ) {
        return;
    }
    with_chained_counters(|game, lp| {
        use sunrise_protocol::packets::play::{BlockChangedAck, BlockUpdate, Clientbound};
        let [first, second, third, dirt] = [
            "chain:first",
            "chain:second",
            "chain:third",
            "minecraft:dirt",
        ]
        .map(|name| game.pack.assets.registry.default_state(name).unwrap());
        let update = |state: sunrise_world::registry::BlockStateId| {
            Clientbound::BlockUpdate(BlockUpdate {
                pos: [1, 64, 1],
                state: state.0 as i32,
            })
        };
        let behaviours = game.common.res.behaviours();
        assert!(behaviours.keeps_block_entity(first, second));
        assert!(behaviours.keeps_block_entity(second, third));
        assert!(!behaviours.keeps_block_entity(first, third));
        assert!(!behaviours.keeps_block_entity(second, first));

        for (sequence, (case, predicted, changes, sent, count)) in (1..).zip([
            ("another block", &[second][..], &[third][..], None, None),
            ("its data", &[second], &[third], Some(9), Some(9)),
            ("there and back", &[second], &[dirt, second], None, None),
            ("on to the same", &[second, third], &[third], None, None),
            ("accepted", &[second], &[second], None, Some(3)),
            ("one further", &[second], &[second, third], None, Some(3)),
            ("refused", &[second], &[], None, Some(3)),
            ("refused twice", &[second, third], &[], None, Some(3)),
            ("refused, sent", &[second, third], &[], Some(9), Some(9)),
        ]) {
            let data = |count| Tag::Compound(count_data(count));
            let packet = mod_api::BlockEntityDataSource::UpdatePacket;
            game.handle_packet(lp, update(first)).unwrap();
            game.remote_block_entity_data(lp, [1, 64, 1], 0, packet, &data(3));
            game.with_use_prediction(lp, sequence, [0, 64, 0], |game, lp| {
                for &state in predicted {
                    let flags = mod_api::BlockUpdateFlags::NEIGHBORS;
                    assert!(game.predict_set_block(lp, [1, 64, 1], state, flags));
                }
            });
            for &change in changes {
                game.handle_packet(lp, update(change)).unwrap();
            }
            if let Some(count) = sent {
                game.remote_block_entity_data(lp, [1, 64, 1], 0, packet, &data(count));
            }
            game.handle_packet(
                lp,
                Clientbound::BlockChangedAck(BlockChangedAck { sequence }),
            )
            .unwrap();
            let settled = changes.last().copied().unwrap_or(first);
            assert_eq!(lp.common.lv.world.block(1, 64, 1), settled, "{case}");
            let count = count.map(Tag::Int);
            assert_eq!(mod_nbt!(lp).get_str("count"), count.as_ref(), "{case}");
            // Another block, so the next case starts with a new block entity.
            game.handle_packet(lp, update(dirt)).unwrap();
        }

        // The predicted block's own, over a block with none, does not outlast it.
        let sequence = 10;
        game.with_use_prediction(lp, sequence, [0, 64, 0], |game, lp| {
            let flags = mod_api::BlockUpdateFlags::NEIGHBORS;
            assert!(game.predict_set_block(lp, [1, 64, 1], second, flags));
            assert!(game.predict_set_block_entity_data(lp, [1, 64, 1], &count_data(5)));
        });
        game.handle_packet(lp, update(third)).unwrap();
        let ack = Clientbound::BlockChangedAck(BlockChangedAck { sequence });
        game.handle_packet(lp, ack).unwrap();
        assert_eq!(lp.common.lv.world.block(1, 64, 1), third);
        assert_eq!(mod_nbt!(lp).get_str("count"), None);
    });
}

fn named_data(count: i32, name: &str) -> Tag {
    let mut data = count_data(count);
    data.insert("name".into(), Tag::String(name.into()));
    Tag::Compound(data)
}

/// Data that comes for the server's block while another block is predicted there waits for the
/// server's block to show, and goes in then, before any later data and never over it.
#[test]
#[ignore = "daily"]
fn data_that_waited_behind_a_prediction_goes_in_when_the_servers_block_shows() {
    if run_fresh_cases(
        "cut_layout::game::remote::block_entity_data_tests::prediction::data_that_waited_behind_a_prediction_goes_in_when_the_servers_block_shows",
        "SUNRISE_BE_DATA_WAITED_CHILD",
        &["waited"],
    ) {
        return;
    }
    with_chained_counters(|game, lp| {
        use sunrise_protocol::packets::play::{BlockChangedAck, BlockUpdate, Clientbound};
        #[derive(Clone, Copy)]
        enum Sent {
            Block(sunrise_world::registry::BlockStateId),
            Data(i32),
        }
        use Sent::{Block, Data};
        let [first, second, third, dirt] = [
            "chain:first",
            "chain:second",
            "chain:third",
            "minecraft:dirt",
        ]
        .map(|name| game.pack.assets.registry.default_state(name).unwrap());
        let update = |state: sunrise_world::registry::BlockStateId| {
            Clientbound::BlockUpdate(BlockUpdate {
                pos: [1, 64, 1],
                state: state.0 as i32,
            })
        };
        let ack = |sequence| Clientbound::BlockChangedAck(BlockChangedAck { sequence });
        let packet = mod_api::BlockEntityDataSource::UpdatePacket;
        let flags = mod_api::BlockUpdateFlags::NEIGHBORS;
        let third_shows = [
            (
                "between and after",
                &[Block(second), Data(9), Block(third), Data(10)][..],
                10,
            ),
            (
                "both between",
                &[Block(second), Data(9), Data(10), Block(third)],
                10,
            ),
            (
                "both after",
                &[Block(second), Block(third), Data(9), Data(10)],
                10,
            ),
            (
                "lower last",
                &[Block(second), Data(10), Block(third), Data(9)],
                9,
            ),
            (
                "one, then two",
                &[Block(second), Data(9), Block(third), Data(10), Data(8)],
                8,
            ),
            (
                "of a block gone since",
                &[Block(first), Data(9), Block(second), Block(third), Data(10)],
                10,
            ),
        ];
        let mut sequence = 0;
        for (case, sent, count) in third_shows {
            sequence += 1;
            game.handle_packet(lp, update(dirt)).unwrap();
            game.with_use_prediction(lp, sequence, [0, 64, 0], |game, lp| {
                assert!(game.predict_set_block(lp, [1, 64, 1], third, flags));
            });
            // The first data also names the counter, the later ones only count.
            let mut named = false;
            for &sent in sent {
                match sent {
                    Block(state) => game.handle_packet(lp, update(state)).unwrap(),
                    Data(count) => {
                        let tag = match std::mem::replace(&mut named, true) {
                            false => named_data(count, case),
                            true => Tag::Compound(count_data(count)),
                        };
                        game.remote_block_entity_data(lp, [1, 64, 1], 0, packet, &tag);
                    }
                }
            }
            for when in ["before the ack", "after the ack"] {
                assert_eq!(lp.common.lv.world.block(1, 64, 1), third, "{case}, {when}");
                let nbt = mod_nbt!(lp);
                assert_eq!(
                    nbt.get_str("count"),
                    Some(&Tag::Int(count)),
                    "{case}, {when}"
                );
                let name = Tag::String(case.into());
                assert_eq!(nbt.get_str("name"), Some(&name), "{case}, {when}");
                game.handle_packet(lp, ack(sequence)).unwrap();
            }
        }

        // The player's own next use shows the server's block.
        for hidden_again in [false, true] {
            sequence += 2;
            game.handle_packet(lp, update(dirt)).unwrap();
            game.with_use_prediction(lp, sequence - 1, [0, 64, 0], |game, lp| {
                assert!(game.predict_set_block(lp, [1, 64, 1], third, flags));
            });
            game.handle_packet(lp, update(second)).unwrap();
            game.remote_block_entity_data(lp, [1, 64, 1], 0, packet, &named_data(9, "own"));
            game.with_use_prediction(lp, sequence, [0, 64, 0], |game, lp| {
                assert!(game.predict_set_block(lp, [1, 64, 1], second, flags));
            });
            assert_eq!(mod_nbt!(lp).get_str("count"), Some(&Tag::Int(9)));
            let later = Tag::Compound(count_data(10));
            game.remote_block_entity_data(lp, [1, 64, 1], 0, packet, &later);
            if hidden_again {
                sequence += 1;
                game.with_use_prediction(lp, sequence, [0, 64, 0], |game, lp| {
                    assert!(game.predict_set_block(lp, [1, 64, 1], dirt, flags));
                });
            }
            game.handle_packet(lp, ack(sequence)).unwrap();
            assert_eq!(lp.common.lv.world.block(1, 64, 1), second);
            let nbt = mod_nbt!(lp);
            assert_eq!(nbt.get_str("count"), Some(&Tag::Int(10)), "{hidden_again}");
            let name = Tag::String("own".into());
            assert_eq!(nbt.get_str("name"), Some(&name), "{hidden_again}");
        }
    });
}

/// A column packet with `block` at (1, 64, 1) and its counter's data.
fn send_column(
    game: &mut sunrise_client_gameplay::game::ClientGame<'_>,
    lp: &mut sunrise_client_gameplay::game::ClientTurn,
    block: sunrise_world::registry::BlockStateId,
    count: Option<i32>,
) {
    use sunrise_protocol::{
        chunk::{BlockEntityInfo, ChunkData, LightData},
        packets::play::LevelChunkWithLight,
    };
    let mut chunk = sunrise_level::chunk::Chunk::empty(0, 0);
    chunk.set(1, 64, 1, block.0);
    let packet = LevelChunkWithLight {
        x: 0,
        z: 0,
        chunk: ChunkData {
            heightmaps: Vec::new(),
            buffer: Vec::new(),
            block_entities: vec![BlockEntityInfo {
                packed_xz: 0x11,
                y: 64,
                kind: 0,
                tag: Tag::Compound(count.map(count_data).unwrap_or_default()),
            }],
        },
        light: LightData {
            sky_mask: Vec::new(),
            block_mask: Vec::new(),
            empty_sky_mask: Vec::new(),
            empty_block_mask: Vec::new(),
            sky: Vec::new(),
            block: Vec::new(),
        },
    };
    let format = game.client.remote.as_ref().unwrap().chunk_format.clone();
    game.remote_chunk(lp, &packet, Some((&format, Ok(chunk))));
}

/// A column packet carries the server's block entities as they are now: what a prediction in the
/// column kept from before is older, and does not come back at the ack.
#[test]
#[ignore = "daily"]
fn a_column_packet_outdates_the_block_entity_a_prediction_kept() {
    if run_fresh_cases(
        "cut_layout::game::remote::block_entity_data_tests::prediction::a_column_packet_outdates_the_block_entity_a_prediction_kept",
        "SUNRISE_BE_DATA_COLUMN_CHILD",
        &["column"],
    ) {
        return;
    }
    with_chained_counters(|game, lp| {
        use sunrise_protocol::packets::play::{BlockChangedAck, BlockUpdate, Clientbound};
        let [first, second, third, dirt] = [
            "chain:first",
            "chain:second",
            "chain:third",
            "minecraft:dirt",
        ]
        .map(|name| game.pack.assets.registry.default_state(name).unwrap());
        let update = |state: sunrise_world::registry::BlockStateId| {
            Clientbound::BlockUpdate(BlockUpdate {
                pos: [1, 64, 1],
                state: state.0 as i32,
            })
        };
        let packet = mod_api::BlockEntityDataSource::UpdatePacket;
        let flags = mod_api::BlockUpdateFlags::NEIGHBORS;
        // The server's block before, the block predicted over it, what the server sends then, the
        // column's block and data, whether another prediction follows, and the count at the end.
        for (sequence, (case, before, predicted, sent, column, count, again)) in
            (1..).step_by(2).zip([
                ("waiting data", dirt, third, true, second, Some(10), false),
                ("a kept entity", first, dirt, false, first, None, false),
                ("hidden again", first, second, false, first, Some(4), true),
            ])
        {
            game.handle_packet(lp, update(dirt)).unwrap();
            game.handle_packet(lp, update(before)).unwrap();
            let old = Tag::Compound(count_data(3));
            game.remote_block_entity_data(lp, [1, 64, 1], 0, packet, &old);
            game.with_use_prediction(lp, sequence, [0, 64, 0], |game, lp| {
                assert!(game.predict_set_block(lp, [1, 64, 1], predicted, flags));
            });
            if sent {
                game.handle_packet(lp, update(column)).unwrap();
                let waits = Tag::Compound(count_data(9));
                game.remote_block_entity_data(lp, [1, 64, 1], 0, packet, &waits);
            }
            send_column(game, lp, column, count);
            let count = count.map(Tag::Int);
            assert_eq!(mod_nbt!(lp).get_str("count"), count.as_ref(), "{case}");
            if again {
                game.with_use_prediction(lp, sequence + 1, [0, 64, 0], |game, lp| {
                    assert!(game.predict_set_block(lp, [1, 64, 1], dirt, flags));
                });
            }
            let sequence = sequence + 1;
            let ack = Clientbound::BlockChangedAck(BlockChangedAck { sequence });
            game.handle_packet(lp, ack).unwrap();
            assert_eq!(lp.common.lv.world.block(1, 64, 1), column, "{case}");
            assert_eq!(
                mod_nbt!(lp).get_str("count"),
                count.as_ref(),
                "{case}, acked"
            );
        }
    });
}

/// `LevelChunk.replaceWithPacketData` loads a column's data into its block entities at once: a
/// prediction there that has yet to hear of the column's block neither holds it back nor loses it.
#[test]
#[ignore = "daily"]
fn a_column_packet_loads_its_data_before_the_block_update_reaches_a_prediction() {
    if run_fresh_cases(
        "cut_layout::game::remote::block_entity_data_tests::prediction::a_column_packet_loads_its_data_before_the_block_update_reaches_a_prediction",
        "SUNRISE_BE_DATA_COLUMN_FIRST_CHILD",
        &["column_first"],
    ) {
        return;
    }
    with_chained_counters(|game, lp| {
        use sunrise_protocol::packets::play::{BlockChangedAck, BlockUpdate, Clientbound};
        let [first, second, third, dirt] = [
            "chain:first",
            "chain:second",
            "chain:third",
            "minecraft:dirt",
        ]
        .map(|name| game.pack.assets.registry.default_state(name).unwrap());
        let update = |state: sunrise_world::registry::BlockStateId| {
            Clientbound::BlockUpdate(BlockUpdate {
                pos: [1, 64, 1],
                state: state.0 as i32,
            })
        };
        let packet = mod_api::BlockEntityDataSource::UpdatePacket;
        let flags = mod_api::BlockUpdateFlags::NEIGHBORS;
        // The server's block before, the block predicted over it, the column's block, the data
        // sent between the column and the block update, and the count at the end.
        for (sequence, (case, before, predicted, column, sent, count)) in (1..).zip([
            ("over no block entity", dirt, third, third, None, 10),
            ("then more data", dirt, third, third, Some(12), 12),
            ("over one it does not keep", first, third, third, None, 10),
            ("over one it keeps", first, second, second, None, 10),
            ("over a dug one", first, dirt, second, None, 10),
            ("another block", dirt, third, second, None, 10),
        ]) {
            game.handle_packet(lp, update(dirt)).unwrap();
            game.handle_packet(lp, update(before)).unwrap();
            game.remote_block_entity_data(lp, [1, 64, 1], 0, packet, &named_data(3, "old"));
            game.with_use_prediction(lp, sequence, [0, 64, 0], |game, lp| {
                assert!(game.predict_set_block(lp, [1, 64, 1], predicted, flags));
            });
            send_column(game, lp, column, Some(10));
            assert_eq!(lp.common.lv.world.block(1, 64, 1), column, "{case}");
            assert_eq!(mod_nbt!(lp), count_data(10), "{case}");
            if let Some(count) = sent {
                let data = Tag::Compound(count_data(count));
                game.remote_block_entity_data(lp, [1, 64, 1], 0, packet, &data);
                assert_eq!(mod_nbt!(lp), count_data(count), "{case}");
            }
            let ack = Clientbound::BlockChangedAck(BlockChangedAck { sequence });
            for (packet, when) in [(update(column), "updated"), (ack, "acked")] {
                game.handle_packet(lp, packet).unwrap();
                assert_eq!(lp.common.lv.world.block(1, 64, 1), column, "{case}, {when}");
                assert_eq!(mod_nbt!(lp), count_data(count), "{case}, {when}");
            }
        }

        // With no block update the ack writes the older block over the column's, as any block goes
        // over another: it keeps the column's block entity or gets its own.
        for (sequence, before, column, held) in [
            (11, second, first, count_data(10)),
            (12, first, third, Default::default()),
        ] {
            game.handle_packet(lp, update(dirt)).unwrap();
            game.handle_packet(lp, update(before)).unwrap();
            game.remote_block_entity_data(lp, [1, 64, 1], 0, packet, &named_data(3, "old"));
            game.with_use_prediction(lp, sequence, [0, 64, 0], |game, lp| {
                assert!(game.predict_set_block(lp, [1, 64, 1], dirt, flags));
            });
            send_column(game, lp, column, Some(10));
            let ack = Clientbound::BlockChangedAck(BlockChangedAck { sequence });
            game.handle_packet(lp, ack).unwrap();
            assert_eq!(lp.common.lv.world.block(1, 64, 1), before, "{sequence}");
            assert_eq!(mod_nbt!(lp), held, "{sequence}");
        }
    });
}
