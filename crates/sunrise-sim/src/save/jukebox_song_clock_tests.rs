use super::*;
use crate::containers::{BlockEntity, Jukebox};

fn input(clock: Option<i64>, with_record: bool) -> Tag {
    let record = if with_record {
        "RecordItem:{id:\"minecraft:music_disc_cat\",count:1,components:{\"minecraft:custom_data\":{h032:1}}},"
    } else {
        ""
    };
    let clock = clock.map_or(String::new(), |n| format!("ticks_since_song_started:{n}L,"));
    nbt::parse_snbt(&format!(
        "{{id:\"minecraft:jukebox\",x:4,y:200,z:4,{record}{clock}}}"
    ))
    .unwrap()
    .0
}
fn record_kept(tag: &Tag) {
    let record = tag.get("RecordItem").expect("actual modeled record");
    assert_eq!(
        record.get("id"),
        Some(&Tag::String("minecraft:music_disc_cat".into()))
    );
    assert_eq!(record.get("count"), Some(&Tag::Int(1)));
    assert_eq!(
        record
            .get("components")
            .and_then(|c| c.get("minecraft:custom_data"))
            .and_then(|c| c.get("h032")),
        Some(&Tag::Int(1))
    );
}

#[test]
fn playlist_position_round_trips_and_clears_with_an_empty_scan() {
    let mut raw = input(Some(41), true);
    let Tag::Compound(fields) = &mut raw else {
        unreachable!()
    };
    fields.insert("playlist_position".into(), Tag::Int(17));
    let (pos, mut jukebox) = decode_block_entity(&raw).unwrap();
    let encode = |jukebox: &BlockEntity| {
        block_entity_encode::encode(pos, jukebox, "minecraft:jukebox", &Default::default())
    };
    let loaded = encode(&jukebox);
    let BlockEntity::Jukebox(model) = &mut jukebox else {
        unreachable!()
    };
    assert_eq!(model.playlist_position, Some(17));
    assert_eq!(loaded.get("playlist_position"), Some(&Tag::Int(17)));
    model.playlist_position = None;
    let advanced = encode(&jukebox);
    let saved = merge_block_entity(&raw, &loaded, &advanced, false);
    assert!(saved.get("playlist_position").is_none());
    record_kept(&saved);
}

#[test]
fn paired_playlist_jukebox_and_chest_contents_round_trip_through_block_entity_codecs() {
    // This fixture exercises both entities through the same block-entity NBT codecs used by
    // chunk persistence. It does not exercise region-file/chunk save and reload.
    let mut jukebox_tag = input(Some(41), true);
    let Tag::Compound(fields) = &mut jukebox_tag else {
        unreachable!()
    };
    fields.insert("playlist_position".into(), Tag::Int(17));
    let chest_tag = nbt::parse_snbt(
        r#"{id:"minecraft:chest",x:5,y:200,z:4,Items:[{Slot:4b,id:"minecraft:music_disc_cat",count:2}]}"#,
    )
    .unwrap()
    .0;

    let round_trip = |raw: &Tag, entity_id: &str| {
        let (pos, entity) = decode_block_entity(raw).expect("block entity loads");
        let encoded = block_entity_encode::encode(pos, &entity, entity_id, &Default::default());
        let (loaded_pos, reloaded) = decode_block_entity(&encoded).expect("encoded entity reloads");
        assert_eq!(loaded_pos, pos);
        block_entity_encode::encode(loaded_pos, &reloaded, entity_id, &Default::default())
    };

    let jukebox = round_trip(&jukebox_tag, "minecraft:jukebox");
    let chest = round_trip(&chest_tag, "minecraft:chest");

    assert_eq!(jukebox.get("playlist_position"), Some(&Tag::Int(17)));
    assert_eq!(
        jukebox.get("ticks_since_song_started"),
        Some(&Tag::Long(41))
    );
    record_kept(&jukebox);
    assert_eq!(
        chest.get("Items"),
        chest_tag.get("Items"),
        "the playlist chest's slot and stack must survive alongside the jukebox cursor"
    );
}

#[test]
#[ignore = "daily"]
fn playlist_cursor_and_chest_contents_round_trip_with_a_chunk() {
    if !crate::fresh_process::in_fresh_test_process(
        "save::jukebox_song_clock_tests::playlist_cursor_and_chest_contents_round_trip_with_a_chunk",
    ) {
        return;
    }

    // Exercise the complete chunk NBT encode/decode path used by region saves.
    // Vanilla stores the playlist cursor on the jukebox block entity and the
    // playlist entries in the adjacent chest's normal Items list.
    let root = crate::prepared_test_root::prepared_root(&[
        &["sunrise-resources.json", "facts.json", "block-tags.json"],
        &["assets", "data/minecraft/worldgen/biome"],
    ]);
    let assets = crate::assets::Assets::load(&root).expect("assets");
    let biomes = Biomes::load(&sunrise_assets::resource_source::ResourceRoot::directory(
        root.to_path_buf(),
    ))
    .expect("biomes");

    let mut jukebox_tag = input(Some(41), true);
    let Tag::Compound(fields) = &mut jukebox_tag else {
        unreachable!()
    };
    fields.insert("playlist_position".into(), Tag::Int(17));
    let (jukebox_pos, jukebox) = decode_block_entity(&jukebox_tag).expect("jukebox load");
    let chest_tag = nbt::parse_snbt(
        r#"{id:"minecraft:chest",x:5,y:200,z:4,Items:[{Slot:4b,id:"minecraft:music_disc_cat",count:2}]}"#,
    )
    .unwrap()
    .0;
    let (chest_pos, chest) = decode_block_entity(&chest_tag).expect("chest load");

    let mut chunk = Chunk::empty(0, 0);
    let jukebox_state = assets
        .registry
        .default_state("minecraft:jukebox")
        .expect("jukebox block state")
        .0;
    let chest_state = assets
        .registry
        .default_state("minecraft:chest")
        .expect("chest block state")
        .0;
    chunk.set(jukebox_pos.0, jukebox_pos.1, jukebox_pos.2, jukebox_state);
    chunk.set(chest_pos.0, chest_pos.1, chest_pos.2, chest_state);
    chunk.block_entities = vec![(jukebox_pos, jukebox), (chest_pos, chest)];
    let saved = encode(&chunk, assets.registry, &biomes, &Default::default());
    let Some(Tag::List(saved_entities)) = saved.tag.get("block_entities") else {
        panic!("saved chunk has block entities")
    };
    let saved_jukebox = saved_entities
        .iter()
        .find(|tag| {
            tag.get("x") == Some(&Tag::Int(jukebox_pos.0))
                && tag.get("y") == Some(&Tag::Int(jukebox_pos.1))
                && tag.get("z") == Some(&Tag::Int(jukebox_pos.2))
        })
        .expect("jukebox saved in chunk NBT");
    assert_eq!(saved_jukebox.get("playlist_position"), Some(&Tag::Int(17)));
    let loaded = decode(&saved, assets.registry, &biomes).expect("saved chunk reload");
    let find = |pos| {
        loaded
            .block_entities
            .iter()
            .find(|(at, _)| *at == pos)
            .map(|(_, entity)| entity)
            .expect("block entity survived chunk reload")
    };
    let BlockEntity::Jukebox(jukebox) = find(jukebox_pos) else {
        panic!("jukebox block entity type changed")
    };
    assert_eq!(jukebox.playlist_position, Some(17));
    assert_eq!(jukebox.ticks, 41);
    record_kept(&block_entity_encode::encode(
        jukebox_pos,
        find(jukebox_pos),
        "minecraft:jukebox",
        &Default::default(),
    ));
    let BlockEntity::Chest(slots) = find(chest_pos) else {
        panic!("playlist chest block entity type changed")
    };
    let record = slots[4].as_ref().expect("playlist chest slot retained");
    assert_eq!(record.item.as_ref(), "minecraft:music_disc_cat");
    assert_eq!(record.count, 2);
}

#[test]
fn model_save_preserves_song_clock_presence_without_raw() {
    let mut failures = Vec::new();
    let mut check = |label: &str, tag: &Tag, expected: Option<i64>| {
        let got = tag.get("ticks_since_song_started").cloned();
        let want = expected.map(Tag::Long);
        if got != want {
            failures.push(format!("{label}: {got:?}, expected {want:?}"));
        }
    };
    for (label, clock, with_record) in [
        ("empty", None, false),
        ("record-only", None, true),
        ("loaded-zero", Some(0), true),
        ("loaded-41", Some(41), true),
    ] {
        let (pos, model) =
            decode_block_entity(&input(clock, with_record)).expect("actual load path");
        let BlockEntity::Jukebox(j) = &model else {
            panic!("wrong modeled type")
        };
        assert_eq!(j.record().is_some(), with_record);
        assert_eq!(j.ticks, clock.unwrap_or(0));
        // `setSongWithoutPlaying`: a saved clock, unstarted; else no song.
        assert_eq!(j.playing, clock.is_some());
        assert_eq!(j.loaded_clock, clock.is_some());
        let saved =
            block_entity_encode::encode(pos, &model, "minecraft:jukebox", &Default::default());
        let command = block_entity_encode::data(
            pos,
            &model,
            "minecraft:jukebox",
            Default::default(),
            &Default::default(),
        );
        check(label, &saved, clock);
        check(label, &command, clock);
        if with_record {
            record_kept(&saved);
            record_kept(&command);
        } else {
            assert!(saved.get("RecordItem").is_none());
        }
        if clock.is_some() {
            let mut detached = model.clone();
            let BlockEntity::Jukebox(j) = &mut detached else {
                unreachable!()
            };
            j.playing = false;
            // Decoded clock state, not this separate legacy flag, owns saving.
            let saved = block_entity_encode::encode(
                pos,
                &detached,
                "minecraft:jukebox",
                &Default::default(),
            );
            check("clock independent of legacy playing", &saved, clock);
            record_kept(&saved);
        }
    }
    let empty = BlockEntity::Jukebox(Jukebox::default());
    check(
        "default modeled/no raw",
        &block_entity_encode::encode(
            (4, 200, 4),
            &empty,
            "minecraft:jukebox",
            &Default::default(),
        ),
        None,
    );
    let raw = input(Some(41), true);
    let (pos, loaded_model) = decode_block_entity(&raw).unwrap();
    let loaded =
        block_entity_encode::encode(pos, &loaded_model, "minecraft:jukebox", &Default::default());
    let BlockEntity::Jukebox(j) = loaded_model else {
        unreachable!()
    };
    let current = BlockEntity::Jukebox(Jukebox {
        items: j.items,
        playing: true,
        ..Default::default()
    });
    let current =
        block_entity_encode::encode(pos, &current, "minecraft:jukebox", &Default::default());
    check("modeled record-only/no raw", &current, None);
    record_kept(&current);
    // The chunk writer uses this real overlay after encoding its model.
    // A stale input clock must not resurrect the removed modeled field.
    let merged = merge_block_entity(&raw, &loaded, &current, false);
    check("contradictory raw clock", &merged, None);
    record_kept(&merged);
    let canonical = crate::block_entity_nbt::canonical(&merged).unwrap();
    check(
        "chunk canonical after actual model overlay",
        &canonical,
        None,
    );
    record_kept(&canonical);
    assert!(
        failures.is_empty(),
        "modeled song clock presence mismatches: {failures:?}"
    );
}
