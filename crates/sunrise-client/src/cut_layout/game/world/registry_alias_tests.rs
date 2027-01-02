//! A mod that renamed or merged its content opens a world saved under the old IDs, saves it under the new ones, and
//! no longer needs its aliases for it. Aliases are frozen once per process, so each stage is its own process.
use mod_api::{
    Block, BlocksEvent, Hooks, Item, ItemsEvent, ModEntry, Mods, Registrar, RegistrationContext,
    prelude::ItemsHost,
};
use std::{
    path::{Path, PathBuf},
    time::{Duration, Instant},
};
use sunrise_core::vanilla_bytes::Writer;
use sunrise_gameplay::game::{
    ServerGame,
    native_entity_refs::tests::{run_fresh_cases, with_game_at},
    native_guest_turn_tests::{add_fixture_guest_listening, open_fixture_hub},
    server_side::ServerTurn,
    world_loading::WorldRequest,
};
use sunrise_gameplay_common::game::{
    chat_common::ChatCommonGameExt1 as _, mods::ModsState, native_hooks::base::BaseGameExt1 as _,
    tables::GameItems as _,
};
use sunrise_items::items::ItemStack;
use sunrise_mod_package::selection::LaunchArguments;
use sunrise_protocol::{buf::Codec, packets::configuration::RegistryData, registry::Builtin};
use sunrise_sim::{advancements::Progress, lan::Out};

/// Text that shows an old ID on hover, as a translation's argument and in the dialog a click opens.
const TEXT: &str = r#"{translate:"a",with:[{text:"b",hover_event:{action:"show_item",id:"demo:old_ruby",
    components:{"minecraft:lock":{items:"demo:old_ruby"}}}}],click_event:{action:"show_dialog",dialog:{
    type:"minecraft:notice",title:"c",body:[{type:"minecraft:item",item:{id:"demo:old_ruby"}}]}}}"#;

/// The mod before the rename.
struct Before;
#[mod_api::__subscriptions]
impl Hooks for Before {
    fn register(&self, r: &mut dyn Registrar, _: &RegistrationContext) {
        for id in ["old_crate", "old_barrel"] {
            let block = format!("demo:{id}");
            r.block_entity_type(id).blocks(&[&block]).build();
        }
    }
    fn blocks(&self, _: &RegistrationContext, event: &mut BlocksEvent<'_>) {
        for (id, template) in [
            ("demo:old_crate", "minecraft:white_glazed_terracotta"),
            ("demo:old_barrel", "minecraft:barrel"),
        ] {
            event.register(Block::new(id, template)).unwrap();
        }
    }
    fn items(&self, _: &RegistrationContext, event: &mut ItemsEvent<'_>) {
        for id in ["demo:old_ruby", "demo:old_gem"] {
            event.register(Item::new(id, "minecraft:stick")).unwrap();
        }
    }
}

/// The mod after it: the crate and the ruby have new IDs, the barrel and the gem are vanilla's now.
struct After {
    aliases: bool,
}
#[mod_api::__subscriptions]
impl Hooks for After {
    fn register(&self, r: &mut dyn Registrar, _: &RegistrationContext) {
        r.block_entity_type("crate").blocks(&["demo:crate"]).build();
        if self.aliases {
            for (from, to) in [
                ("older_crate", "old_crate"),
                ("old_crate", "crate"),
                ("old_barrel", "minecraft:barrel"),
            ] {
                r.block_alias(from, to).unwrap();
                r.item_alias(from, to).unwrap();
                r.block_entity_type_alias(from, to).unwrap();
            }
            r.item_alias("old_ruby", "ruby").unwrap();
            r.item_alias("old_gem", "minecraft:diamond").unwrap();
        }
    }
    fn blocks(&self, _: &RegistrationContext, event: &mut BlocksEvent<'_>) {
        event
            .register(Block::new(
                "demo:crate",
                "minecraft:white_glazed_terracotta",
            ))
            .unwrap();
    }
    fn items(&self, _: &RegistrationContext, event: &mut ItemsEvent<'_>) {
        event
            .register(Item::new("demo:ruby", "minecraft:stick"))
            .unwrap();
    }
}

/// A content mod and a data pack of the world in `saves` that still name the old IDs.
fn stale_data(home: &Path, saves: &Path) -> ModsState {
    let dir = home.join("stale");
    let write = |path: &str, text: &str| {
        let path = match path.starts_with("datapacks") {
            true => saves.join(path),
            false => dir.join(path),
        };
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    };
    write(
        "sunrise-mod.toml",
        "id = \"stale\"\nname = \"Stale\"\nversion = \"1.0.0\"\napi = \"0.2\"\nside = \"both\"\ncapabilities = [\"registries\"]\n",
    );
    write(
        "data/stale/tags/block/crates.json",
        r#"{"values":["demo:old_crate"]}"#,
    );
    write(
        "data/stale/tags/item/rubies.json",
        r#"{"values":["demo:old_ruby"]}"#,
    );
    write(
        "datapacks.json",
        r#"{"enabled":["vanilla","file/stale"],"disabled":[]}"#,
    );
    write(
        "datapacks/stale/pack.mcmeta",
        r#"{"pack":{"description":"Stale","min_format":94,"max_format":94}}"#,
    );
    write(
        "datapacks/stale/data/stale/tags/item/gems.json",
        r#"{"values":["demo:old_gem"]}"#,
    );
    write(
        "datapacks/stale/data/stale/recipe/gem.json",
        r#"{"type":"minecraft:crafting_shapeless","ingredients":["demo:old_ruby"],"result":{"id":"demo:old_gem","count":2}}"#,
    );
    write(
        "datapacks/stale/data/stale/recipe/locked.json",
        r#"{"type":"minecraft:stonecutting","ingredient":"demo:old_gem","result":{"id":"demo:old_crate","components":{"minecraft:lock":{"items":"demo:old_ruby"}}}}"#,
    );
    write(
        "datapacks/stale/data/stale/loot_table/locked.json",
        r#"{"type":"minecraft:chest","pools":[{"rolls":1,"entries":[{"type":"minecraft:item","name":"minecraft:chest","modifier":{"type":"minecraft:set_components","components":{"minecraft:lock":{"items":"demo:old_ruby"}}}}]}]}"#,
    );
    write(
        "datapacks/stale/data/stale/advancement/shown.json",
        r#"{"display":{"icon":{"id":"demo:old_ruby","components":{"minecraft:lock":{"items":"demo:old_ruby"}}},"title":{"text":"a","hover_event":{"action":"show_item","id":"demo:old_gem"}},"description":"b","background":"minecraft:gui/advancements/backgrounds/stone"},"criteria":{"never":{"trigger":"minecraft:impossible"}}}"#,
    );
    write(
        "datapacks/stale/data/stale/jukebox_song/ruby.json",
        r#"{"sound_event":"minecraft:music_disc.cat","length_in_seconds":1.0,"comparator_output":1,"description":{"text":"a","hover_event":{"action":"show_item","id":"demo:old_ruby"}}}"#,
    );
    write(
        "datapacks/stale/data/stale/loot_table/gift.json",
        r#"{"type":"minecraft:chest","pools":[{"rolls":1,"entries":[{"type":"minecraft:item","name":"demo:old_ruby"}]}]}"#,
    );
    write(
        "datapacks/stale/data/stale/advancement/ruby.json",
        r#"{"criteria":{"held":{"trigger":"minecraft:inventory_changed","conditions":{"items":[{"items":"demo:old_ruby"}]}}}}"#,
    );
    write(
        "datapacks/stale/data/stale/enchantment/keen.json",
        r#"{"description":"Keen","max_level":1,"weight":1,"anvil_cost":1,"min_cost":{"base":1,"per_level_above_first":0},"max_cost":{"base":2,"per_level_above_first":0},"slots":["mainhand"],"supported_items":"demo:old_ruby","primary_items":["demo:old_ruby"],"effects":{"minecraft:hit_block":[{"effect":{"type":"minecraft:all_of","effects":[
            {"type":"minecraft:spawn_particles","particle":{"type":"item","item":"demo:old_ruby"},"horizontal_position":{"type":"in_bounding_box"},"vertical_position":{"type":"in_bounding_box"},"horizontal_velocity":{},"vertical_velocity":{},"speed":1.0},
            {"type":"minecraft:spawn_particles","particle":{"type":"block","block_state":"demo:old_crate"},"horizontal_position":{"type":"in_bounding_box"},"vertical_position":{"type":"in_bounding_box"},"horizontal_velocity":{},"vertical_velocity":{},"speed":1.0}]}}]}}"#,
    );
    write(
        "datapacks/stale/data/stale/dialog/gift.json",
        r#"{"type":"minecraft:notice","title":"Gift","body":{"type":"minecraft:item","item":"demo:old_ruby"}}"#,
    );
    write(
        "datapacks/stale/data/stale/loot_table/known.json",
        r#"{"neoforge:conditions":[{"type":"neoforge:registered","value":"demo:old_ruby"}],"type":"minecraft:chest","pools":[{"rolls":1,"entries":[{"type":"minecraft:item","name":"demo:old_gem"}]}]}"#,
    );
    write(
        "data/stale/sunrise/creative_tab/retired.json",
        r#"{"title":"Retired","icon":"demo:old_crate","items":["demo:old_crate","demo:old_ruby","demo:old_gem"]}"#,
    );
    let mut sources = ModsState {
        dev: vec![dir],
        ..Default::default()
    };
    sources.select(home, &["stale".to_owned()].into());
    sources
}

fn content_root(hooks: impl Hooks + 'static, sources: &ModsState) -> Result<PathBuf, String> {
    let mods: Mods = vec![ModEntry::new("demo", Box::new(hooks))].into();
    let base = crate::prepared_test_root::prepared_root(&[]);
    let home = std::env::current_dir().unwrap();
    let launch = LaunchArguments::parse(std::iter::empty(), &home, &home, None).unwrap();
    sunrise_level::runtime_env::runtime_environment::capture(&launch);
    crate::game::api_values::install_test_platform();
    mod_platform::__private::install(mods.clone());
    sunrise_gameplay_common::game::mods::install_registration_data(
        &base,
        home,
        Default::default(),
        Default::default(),
    )
    .map_err(|e| e.to_string())?;
    sunrise_gameplay_common::game::api_values::install_parts(&mods)
        .map_err(|errors| errors.join("\n"))?;
    sunrise_gameplay_common::game::mods::content_root(&base, sources)
        .map(|root| root.prepared().to_path_buf())
        .map_err(|e| e.to_string())
}

fn run(game: &mut ServerGame<'_>, lp: &mut ServerTurn, command: &str) {
    run_all(game, lp, [command]);
}

/// Run every command, then report the ones that failed.
fn run_all<'a>(
    game: &mut ServerGame<'_>,
    lp: &mut ServerTurn,
    commands: impl IntoIterator<Item = &'a str>,
) {
    let failed: Vec<_> = commands
        .into_iter()
        .filter_map(|command| {
            game.server.chat_capture = Some(Vec::new());
            let passed = game.run_command(lp, command);
            let said = game.server.chat_capture.take();
            (!passed).then(|| format!("{command}: {said:?}"))
        })
        .collect();
    assert!(failed.is_empty(), "{failed:#?}");
}

fn refuse(game: &mut ServerGame<'_>, lp: &mut ServerTurn, command: &str) {
    assert!(!game.run_command(lp, command), "{command}");
}

/// The world in `saves`, with chunk (0, 0) and its entities loaded.
fn open(game: &mut ServerGame<'_>, lp: &mut ServerTurn, saves: &Path, create: bool) {
    let rules = std::sync::Arc::new(sunrise_game_data::gamerules::RuleRegistry::vanilla());
    let options = sunrise_sim::world_options::WorldOptions {
        world_type: sunrise_sim::save::WorldPreset::Flat,
        rules: sunrise_game_data::gamerules::GameRules::with_registry(rules.clone(), &[]),
        ..Default::default()
    };
    let mut request = WorldRequest::new(
        "renamed",
        Some("renamed"),
        Some(1),
        true,
        create.then_some(&options),
        rules,
    )
    .unwrap();
    request.save_root = saves.to_owned();
    game.load_world(lp, request).unwrap();
    game.set_allow_commands(true);
    game.load_server_loot();
    game.build_registries();
    if create {
        run(game, lp, "forceload add 8 8");
    }
    let deadline = Instant::now() + Duration::from_secs(120);
    while !lp.common.lv.world.chunks.contains_key(&(0, 0)) {
        assert!(Instant::now() < deadline, "chunk (0, 0) did not load");
        lp.lv.streaming.wait(Duration::from_millis(5));
        game.server_update_world(lp);
    }
    game.tick_world(lp, true).unwrap();
}

/// What the old world held, under the new IDs.
fn check_world(game: &mut ServerGame<'_>, lp: &mut ServerTurn) {
    for test in [
        "block 8 100 8 demo:crate[facing=east]",
        "data block 8 100 8 {id:\"demo:crate\",Amount:7}",
        "block 9 100 8 minecraft:barrel[facing=up]",
        "data block 9 100 8 {id:\"minecraft:barrel\",Items:[{Slot:4b,id:\"demo:ruby\",count:3}]}",
        "data block 10 100 8 {Items:[{Slot:0b,id:\"demo:ruby\",count:5,components:{\"minecraft:custom_name\":\"Keepsake\"}}]}",
        "data block 10 100 8 {Items:[{Slot:1b,id:\"demo:crate\",count:1,components:{\"minecraft:block_entity_data\":{id:\"demo:crate\",Amount:9}}}]}",
        "data block 11 100 8 {Items:[{Slot:0b,id:\"minecraft:diamond\",count:2}]}",
        "entity @e[type=item,nbt={Item:{id:\"minecraft:diamond\",count:6}}]",
        "data block 13 100 8 {lock:{items:[\"demo:ruby\",\"minecraft:diamond\"]}}",
        "entity @e[type=item_display,nbt={item:{id:\"demo:ruby\",components:{\"minecraft:lock\":{items:\"demo:ruby\"}}}}]",
        "entity @e[type=chest_minecart,nbt={Items:[{Slot:0b,id:\"demo:ruby\",count:4},{Slot:1b,id:\"minecraft:diamond\",count:2}]}]",
    ] {
        run(game, lp, &format!("execute if {test}"));
    }
}

/// Every place a typed or data-driven old ID reaches the game.
fn check_old_ids(game: &mut ServerGame<'_>, lp: &mut ServerTurn) {
    let commands = [
        "setblock 8 101 8 demo:older_crate[facing=west]{Amount:3}",
        "execute if block 8 101 8 demo:crate[facing=west]{Amount:3}",
        "execute if block 8 101 8 demo:old_crate[facing=west]",
        "execute if block 8 101 8 #stale:crates",
        "data merge block 8 101 8 {id:\"demo:old_crate\",Amount:4}",
        "execute if data block 8 101 8 {id:\"demo:crate\",Amount:4}",
        "fill 1 102 1 2 102 1 demo:old_barrel[facing=south]",
        "execute if block 2 102 1 minecraft:barrel[facing=south]",
        "data merge block 2 102 1 {Items:[{Slot:0b,id:\"demo:old_gem\",count:1}]}",
        "execute if data block 2 102 1 {Items:[{Slot:0b,id:\"minecraft:diamond\"}]}",
        "data merge block 2 102 1 {components:{\"minecraft:bundle_contents\":[{id:\"demo:old_gem\",count:1}]}}",
        "execute if data block 2 102 1 {components:{\"minecraft:bundle_contents\":[{id:\"minecraft:diamond\"}]}}",
        "clone 8 101 8 8 101 8 8 103 8 filtered demo:old_crate",
        "execute if block 8 103 8 demo:crate[facing=west]",
        "item replace block 9 100 8 container.0 with demo:old_ruby[custom_data={a:1}] 4",
        "execute if data block 9 100 8 {Items:[{Slot:0b,id:\"demo:ruby\",count:4}]}",
        "execute if items block 9 100 8 container.0 demo:old_ruby[custom_data={a:1}]",
        "execute if items block 9 100 8 container.0 #stale:rubies",
        "execute if items block 11 100 8 container.0 #stale:gems",
        "loot replace block 9 100 8 container.1 loot stale:gift",
        "execute if data block 9 100 8 {Items:[{Slot:1b,id:\"demo:ruby\",count:1}]}",
        "loot replace block 9 100 8 container.5 loot stale:locked",
        "execute if data block 9 100 8 {Items:[{Slot:5b,components:{\"minecraft:lock\":{items:\"demo:ruby\"}}}]}",
        "item replace block 9 100 8 container.6 with chest[lock={items:\"demo:old_ruby\"}]",
        "execute if data block 9 100 8 {Items:[{Slot:6b,components:{\"minecraft:lock\":{items:\"demo:ruby\"}}}]}",
        "execute if items block 9 100 8 container.6 chest[lock={items:\"demo:old_ruby\"}]",
        "loot replace block 9 100 8 container.2 loot stale:known",
        "execute if data block 9 100 8 {Items:[{Slot:2b,id:\"minecraft:diamond\"}]}",
        "item replace block 9 100 8 container.3 with demo:crate[block_entity_data={id:\"demo:old_crate\",Amount:3}]",
        "execute if items block 9 100 8 container.3 demo:crate[block_entity_data={id:\"demo:old_crate\",Amount:3}]",
        "execute if items block 9 100 8 container.3 demo:crate[block_entity_data={id:\"demo:crate\",Amount:3}]",
        "summon zombie 8.5 110 8.5 {NoAI:1b,NoGravity:1b,Tags:[\"holder\"]}",
        "item replace entity @e[tag=holder] weapon.mainhand with demo:ruby",
        "enchant @e[tag=holder] stale:keen",
        "data merge entity @e[tag=holder,limit=1] {equipment:{offhand:{id:\"demo:old_gem\",count:1}}}",
        "execute if items entity @e[tag=holder] weapon.offhand minecraft:diamond",
        "kill @e[tag=holder]",
        "summon snowball 8.5 110 8.5 {Item:{id:\"demo:old_ruby\",count:1},NoGravity:1b,Tags:[\"thrown\"]}",
        "execute if entity @e[tag=thrown,nbt={Item:{id:\"demo:ruby\"}}]",
        "data merge entity @e[tag=thrown,limit=1] {Item:{id:\"demo:old_gem\",count:1}}",
        "execute if entity @e[tag=thrown,nbt={Item:{id:\"minecraft:diamond\"}}]",
        "kill @e[tag=thrown]",
        "setblock 12 101 8 decorated_pot{sherds:{front:{id:\"demo:old_ruby\"}},item:{id:\"demo:old_ruby\",count:2}}",
        "execute if data block 12 101 8 {item:{id:\"demo:ruby\",count:2}}",
        "data merge block 12 101 8 {components:{\"minecraft:bundle_contents\":[{id:\"demo:old_gem\",count:1}]}}",
        "execute if data block 12 101 8 {components:{\"minecraft:bundle_contents\":[{id:\"minecraft:diamond\"}]}}",
        "setblock 12 101 8 air",
    ];
    run_all(game, lp, commands);
    let crafted = game.recipes().craft(
        &game.loop_context,
        &[Some(ItemStack::new("demo:ruby", 1))],
        1,
    );
    assert_eq!(crafted, Some(ItemStack::new("minecraft:diamond", 2)));
    let result = game.recipe_result(lp, r#"{"id":"demo:old_gem","count":2}"#);
    assert_eq!(
        result.unwrap(),
        Some(ItemStack::new("minecraft:diamond", 2))
    );
    let ingredient = game.recipe_ingredient(lp, r#"["demo:old_ruby"]"#);
    assert_eq!(*ingredient.unwrap().unwrap().order, ["demo:ruby"]);
    let held = |game: &mut ServerGame<'_>, lp: &mut ServerTurn, id: &str| {
        lp.common.pl.inventory[0] = Some(ItemStack::new(id, 1));
        game.check_inventory_trigger(lp);
        lp.common.pl.inventory[0] = None;
        lp.common.pl.adv_progress.has("stale:ruby", "held")
    };
    assert!(!held(game, lp, "minecraft:stick"));
    assert!(held(game, lp, "demo:ruby"));
    for (old, new) in [
        ("demo:old_crate", "demo:crate"),
        ("demo:older_crate", "demo:crate"),
    ] {
        assert_eq!(
            mod_api::__private::block_key(old).unwrap(),
            mod_api::__private::block_key(new).unwrap()
        );
        assert_eq!(
            mod_api::__private::item_key(old).unwrap(),
            mod_api::__private::item_key(new).unwrap()
        );
    }
}

/// Nothing a client is sent names an old ID: neither the data it joins with nor what commands show it.
fn check_sent(game: &mut ServerGame<'_>, lp: &mut ServerTurn) {
    let mut wrong = Vec::new();
    let mut clean = |what: &str, bytes: &[u8]| {
        if let Some(at) = bytes.windows(8).position(|at| at == b"demo:old") {
            let end = bytes.len().min(at + 40);
            let old = String::from_utf8_lossy(&bytes[at.saturating_sub(80)..end]);
            wrong.push(format!("{what}: {old}"));
        }
    };
    open_fixture_hub(game, lp);
    let guest = add_fixture_guest_listening(game, 12);
    let hub = &mut game.server.lan.as_mut().unwrap().hub;
    let sync = hub.sync().clone();
    hub.update_guest(12, |guest| {
        guest.loaded = true;
        guest.load_timeout = 0;
        guest.center = Some((0, 0));
        guest.sent_chunks.extend([(0, 0)]);
    })
    .unwrap();
    let mut registries = Writer::new();
    for packet in sync.registry_packets(false, &game.server.level_shapes) {
        <RegistryData as Codec<_>>::write(&packet, &mut registries);
    }
    for sent in [
        "stale:keen",
        "stale:ruby",
        "stale:gift",
        "demo:ruby",
        "demo:crate",
    ] {
        let found = registries.data.windows(sent.len());
        assert!(found.into_iter().any(|at| at == sent.as_bytes()), "{sent}");
    }
    clean("registries", &registries.data);
    clean("recipes", &sync.recipes);
    let mut progress = Progress::default();
    progress.grant("stale:shown", "never", "2026-01-01 00:00:00 +0000");
    let (advancements, _) = sync.advancements.first_snapshot(&sync, &progress, &[], 0);
    assert!(advancements.windows(11).any(|at| at == b"stale:shown"));
    clean("advancements", &advancements);
    for command in [
        "give guest12 chest[lock={items:\"demo:old_ruby\"}]".to_owned(),
        "give guest12 demo:old_ruby[use_remainder={id:\"demo:old_gem\"},repairable={items:\"demo:old_ruby\"},can_break={blocks:\"demo:old_crate\"},debug_stick_state={}]".into(),
        format!("give guest12 stick[item_name={TEXT}]"),
        format!("tellraw guest12 {TEXT}"),
        format!("title guest12 title {TEXT}"),
        "dialog show guest12 stale:gift".into(),
        "scoreboard objectives setdisplay sidebar shown".into(),
        format!("scoreboard objectives modify shown numberformat fixed {TEXT}"),
        "scoreboard players set guest12 shown 1".into(),
        "team join shown guest12".into(),
        format!("team modify shown prefix {TEXT}"),
        "bossbar set stale:shown players guest12".into(),
        format!("bossbar set stale:shown name {{text:\"d\",extra:[{TEXT}]}}"),
        "particle block{block_state:\"demo:old_crate\"} 3 64 5 0 0 0 0 1".into(),
        "particle item{item:{id:\"demo:old_ruby\",components:{\"minecraft:lock\":{items:\"demo:old_ruby\"}}}} 3 64 5 0 0 0 0 1".into(),
        "setblock 3 64 7 chest{lock:{items:\"demo:old_ruby\"}}".into(),
        format!("setblock 3 64 8 oak_sign{{front_text:{{messages:[{TEXT},\"\",\"\",\"\"]}}}}"),
        "summon item_display 3 66 5 {item:{id:\"demo:old_ruby\",components:{\"minecraft:lock\":{items:\"demo:old_ruby\"}}}}".into(),
        format!("summon text_display 3 66 5 {{text:{TEXT}}}"),
        "summon area_effect_cloud 3 66 5 {Duration:200,custom_particle:{type:\"item\",item:\"demo:old_ruby\"}}".into(),
    ] {
        run(game, lp, &command);
        game.tick_world(lp, true).unwrap();
        let sent: Vec<u8> = guest
            .try_iter()
            .flat_map(|out| match out {
                Out::Packet(body) => vec![body],
                Out::Packets(bodies) => bodies,
                Out::Disconnect(reason) => panic!("{command}: {reason:?}"),
            })
            .flatten()
            .collect();
        clean(&command, &sent);
        if command.starts_with("give guest12 chest[lock") {
            assert!(sent.windows(9).any(|at| at == b"demo:ruby"), "{command}");
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// No file of the world in `saves` names an old ID.
fn check_saved(saves: &Path) {
    use std::io::Read as _;
    let mut folders = vec![saves.to_owned()];
    let mut read = Vec::new();
    let mut wrong = Vec::new();
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                folders.push(path);
                continue;
            }
            let bytes = std::fs::read(&path).unwrap();
            let mut texts = Vec::new();
            match path.extension().and_then(|extension| extension.to_str()) {
                Some("mca") if !bytes.is_empty() => {
                    for slot in bytes[..4096].as_chunks::<4>().0 {
                        let at = (u32::from_be_bytes(*slot) >> 8) as usize * 4096;
                        if at == 0 {
                            continue;
                        }
                        let len = u32::from_be_bytes(bytes[at..at + 4].try_into().unwrap());
                        assert_eq!(bytes[at + 4], 2, "a zlib chunk in {path:?}");
                        let mut text = Vec::new();
                        flate2::read::ZlibDecoder::new(&bytes[at + 5..at + 4 + len as usize])
                            .read_to_end(&mut text)
                            .unwrap();
                        texts.push(text);
                    }
                }
                Some("dat") if bytes.starts_with(&[0x1f, 0x8b]) => {
                    let mut text = Vec::new();
                    flate2::read::GzDecoder::new(&bytes[..])
                        .read_to_end(&mut text)
                        .unwrap();
                    texts.push(text);
                }
                Some("dat_old") => continue,
                _ => texts.push(bytes),
            }
            for text in texts {
                if let Some(at) = text.windows(8).position(|at| at == b"demo:old") {
                    let end = text.len().min(at + 40);
                    let old = String::from_utf8_lossy(&text[at.saturating_sub(80)..end]);
                    wrong.push(format!("{path:?}: {old}"));
                }
            }
            read.push(path.file_name().unwrap().to_string_lossy().into_owned());
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
    for file in ["level.dat", "world_gen_settings.dat", "r.0.0.mca"] {
        assert!(read.iter().any(|name| name == file), "{file}: {read:?}");
    }
}

/// No list a player completes or picks from has an old ID.
fn check_hidden(game: &mut ServerGame<'_>, lp: &mut ServerTurn) {
    game.build_registries();
    game.ui.registries.permission = 4;
    let commands = game.ui.dispatcher.0.clone();
    for (command, expected) in [
        ("setblock 0 0 0 demo:", vec!["demo:crate"]),
        ("give @s demo:", vec!["demo:crate", "demo:ruby"]),
    ] {
        let parsed = commands.parse(command, &game.ui.registries);
        let (_, listed) = commands.suggestions(&parsed, command.len(), &game.ui.registries);
        let listed: Vec<_> = listed.iter().map(|entry| entry.text.as_str()).collect();
        assert_eq!(listed, expected, "{command}");
    }
    let builtin = Builtin::load(&Builtin::find(&game.common.options.resources).unwrap()).unwrap();
    for registry in [
        "minecraft:block",
        "minecraft:item",
        "minecraft:block_entity_type",
    ] {
        let entries = builtin.get(registry).unwrap();
        assert!(entries.id("demo:crate").is_some(), "{registry}");
        assert!(entries.id("demo:old_crate").is_none(), "{registry}");
    }
    crate::game::server_side::native_hooks_server::build_creative_mode_tab_contents::tests::install_dedicated_holders(game, lp, 2);
    let tabs = ItemsHost::creative_tabs(
        &mut sunrise_gameplay::game::server_side::ServerAt { g: game, lp },
        mod_api::CreativeTabPermissions::Operator,
    )
    .unwrap();
    let shown: Vec<_> = tabs
        .tab("stale:retired")
        .unwrap()
        .display_items
        .iter()
        .map(|stack| stack.item())
        .collect();
    let entries = ["demo:crate", "demo:ruby", "minecraft:diamond"]
        .map(|id| mod_api::__private::item_key(id).unwrap());
    assert_eq!(shown, entries);
}

#[test]
#[ignore = "daily"]
fn a_world_saved_under_old_ids_opens_and_saves_under_the_new_ones() {
    const STAGE: &str = "SUNRISE_REGISTRY_ALIAS_STAGE";
    if run_fresh_cases(
        "cut_layout::game::server_side::registry_alias_tests::a_world_saved_under_old_ids_opens_and_saves_under_the_new_ones",
        STAGE,
        &["before", "aliased", "after"],
    ) {
        return;
    }
    let stage = std::env::var(STAGE).unwrap();
    let home = std::env::current_dir().unwrap();
    let saves = home.parent().unwrap().join("renamed-world");
    let sources = match stage.as_str() {
        "aliased" => stale_data(&home, &saves),
        "after" => {
            std::fs::remove_dir_all(saves.join("datapacks")).unwrap();
            check_saved(&saves);
            ModsState::default()
        }
        _ => ModsState::default(),
    };
    let root = match stage.as_str() {
        "before" => content_root(Before, &sources),
        stage => content_root(
            After {
                aliases: stage == "aliased",
            },
            &sources,
        ),
    }
    .unwrap();
    with_game_at(root, |game| {
        game.mods = sources;
        game.with_turn(|game, lp| {
            open(game, lp, &saves, stage == "before");
            match stage.as_str() {
                "before" => {
                    for command in [
                        format!("scoreboard objectives add shown dummy {TEXT}"),
                        format!("team add shown {TEXT}"),
                        format!("bossbar add stale:shown {TEXT}"),
                    ] {
                        run(game, lp, &command);
                    }
                    for command in [
                        "setblock 8 100 8 demo:old_crate[facing=east]{Amount:7}",
                        "setblock 9 100 8 demo:old_barrel[facing=up]{Items:[{Slot:4b,id:\"demo:old_ruby\",count:3}]}",
                        "setblock 10 100 8 chest{Items:[{Slot:0b,id:\"demo:old_ruby\",count:5,components:{\"minecraft:custom_name\":\"Keepsake\"}},{Slot:1b,id:\"demo:old_crate\",count:1,components:{\"minecraft:block_entity_data\":{id:\"demo:old_crate\",Amount:9}}}]}",
                        "setblock 11 100 8 hopper{Items:[{Slot:0b,id:\"demo:old_gem\",count:2}]}",
                        "summon item 8.5 105 8.5 {Item:{id:\"demo:old_gem\",count:6},NoGravity:1b,PickupDelay:32767s}",
                        "setblock 13 100 8 chest{lock:{items:[\"demo:old_ruby\",\"demo:old_gem\"]}}",
                        "summon item_display 8.5 105 8.5 {item:{id:\"demo:old_ruby\",count:1,components:{\"minecraft:lock\":{items:\"demo:old_ruby\"}}}}",
                        "summon chest_minecart 9.5 101 8.5 {Items:[{Slot:0b,id:\"demo:old_ruby\",count:4},{Slot:1b,id:\"demo:old_gem\",count:2}]}",
                    ] {
                        run(game, lp, command);
                    }
                }
                "aliased" => {
                    check_world(game, lp);
                    check_old_ids(game, lp);
                    check_world(game, lp);
                    // Moving the entity marks its chunk for saving, as the block changes above did.
                    run(game, lp, "tp @e[type=item] 8.5 106 8.5");
                    check_hidden(game, lp);
                    check_sent(game, lp);
                }
                _ => {
                    check_world(game, lp);
                    refuse(game, lp, "setblock 8 101 8 demo:old_crate");
                    let saved = lp.lv.save.0.raw_chunk(0, 0).unwrap();
                    let saved = sunrise_world::snbt_text::to_snbt(&saved.tag);
                    assert!(saved.contains("demo:crate"), "{saved}");
                    assert!(!saved.contains("demo:old"), "{saved}");
                }
            }
            game.save_game(lp).unwrap();
        });
    });
}

/// Aliases the finished registries refuse.
struct Refused(&'static str);
#[mod_api::__subscriptions]
impl Hooks for Refused {
    fn register(&self, r: &mut dyn Registrar, _: &RegistrationContext) {
        let (from, to) = match self.0 {
            "vanilla" => ("minecraft:stone", "minecraft:dirt"),
            "mod" => ("demo:crate", "minecraft:dirt"),
            "missing" => ("demo:old_crate", "demo:absent"),
            _ => ("demo:old_crate", "demo:older_crate"),
        };
        let declared = r.block_alias(from, to);
        assert_eq!(declared.is_err(), self.0 == "vanilla", "{declared:?}");
        if self.0 == "loop" {
            r.block_alias(to, from).unwrap();
        }
    }
    fn blocks(&self, _: &RegistrationContext, event: &mut BlocksEvent<'_>) {
        event
            .register(Block::new("demo:crate", "minecraft:stone"))
            .unwrap();
    }
}

#[test]
#[ignore = "daily"]
fn startup_refuses_an_alias_the_registries_contradict() {
    const CASE: &str = "SUNRISE_REGISTRY_ALIAS_REFUSED";
    if run_fresh_cases(
        "cut_layout::game::server_side::registry_alias_tests::startup_refuses_an_alias_the_registries_contradict",
        CASE,
        &["vanilla", "mod", "missing", "loop"],
    ) {
        return;
    }
    let (case, reason) = match std::env::var(CASE).unwrap().as_str() {
        "vanilla" => ("vanilla", "already a built-in minecraft:block entry"),
        "mod" => ("mod", "\"demo:crate\" is a registered entry"),
        "missing" => ("missing", "\"demo:absent\" is not a registered entry"),
        _ => ("loop", "the aliases form a loop"),
    };
    let error = content_root(Refused(case), &ModsState::default()).unwrap_err();
    assert!(error.contains("mod demo minecraft:block alias"), "{error}");
    assert!(error.contains(reason), "{error}");
}
