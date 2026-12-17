use {
    crate::game::server_side::native_entity_refs::tests::with_client_game,
    sunrise_gameplay::game::native_entity_refs::tests::run_fresh_cases,
};
#[path = "helpers.rs"]
mod helpers;
use helpers::{assert_icon, batch, fixture, glint_vertices};
use std::{collections::BTreeSet, sync::Arc};
use sunrise_core::nbt::Tag;
use sunrise_protocol::{
    buf::{Codec, Reader},
    item::{Component, Stack, WirePatch, component, custom},
    packets::play::{Advancement, AdvancementDisplay, UpdateAdvancements},
};
use sunrise_sim::{
    advancements::{Progress, Tree},
    lan::{ServerAdvancements, data::SyncData},
};

/// The 26.4 `what_goes_around_comes_around` display is an Ice Ball task with
/// `show_toast=true`; completing its direct-hit criterion must enqueue that
/// exact advancement toast on the client.
#[test]
#[ignore = "daily"]
fn an_ice_ball_frostbite_advancement_shows_its_vanilla_toast() {
    use sunrise_client_gameplay::game::toast_manager::Toast as QueuedToast;

    with_client_game(|game| {
        game.with_here(|game, lp| {
            game.init_remote_for_replay(lp).unwrap();
            let builtin = game.client.remote.as_ref().unwrap().builtin.clone();
            let icon = Stack::new(
                builtin
                    .get("minecraft:item")
                    .unwrap()
                    .id("minecraft:ice_ball")
                    .unwrap(),
                1,
            );
            let component = |key: &str| {
                sunrise_core::nbt::parse_snbt(&format!("{{translate:\"{key}\"}}"))
                    .unwrap()
                    .0
            };
            let id = "minecraft:adventure/what_goes_around_comes_around";
            let criterion = "kill_frostbite_with_ice_ball";
            game.remote_advancements(
                lp,
                UpdateAdvancements {
                    reset: true,
                    added: vec![
                        Advancement {
                            id: "minecraft:adventure/kill_a_mob".into(),
                            parent: None,
                            display: None,
                            requirements: Vec::new(),
                            telemetry: false,
                            x: 0.0,
                            y: 0.0,
                        },
                        Advancement {
                            id: id.into(),
                            parent: Some("minecraft:adventure/kill_a_mob".into()),
                            display: Some(AdvancementDisplay {
                                title: component(
                                    "advancements.adventure.what_goes_around_comes_around.title",
                                ),
                                description: component(
                                    "advancements.adventure.what_goes_around_comes_around.description",
                                ),
                                icon,
                                frame: 0,
                                show_toast: true,
                                hidden: false,
                                background: None,
                            }),
                            requirements: vec![vec![criterion.into()]],
                            telemetry: false,
                            x: 0.0,
                            y: 0.0,
                        },
                    ],
                    removed: Vec::new(),
                    progress: Vec::new(),
                    show: true,
                },
            );
            assert!(game.client.toast_manager.queued.is_empty(), "initial reset is quiet");
            game.remote_advancements(
                lp,
                UpdateAdvancements {
                    reset: false,
                    added: Vec::new(),
                    removed: Vec::new(),
                    progress: vec![(id.into(), vec![(criterion.into(), Some(1))])],
                    show: true,
                },
            );
            let [QueuedToast::Advancement(toast)] = game.client.toast_manager.queued.as_slices().0
            else {
                panic!("the completed Ice Ball advancement must queue one toast")
            };
            assert_eq!(toast.icon.item.as_ref(), "minecraft:ice_ball");
            assert_eq!(toast.title.component(), serde_json::json!({"translate":"advancements.toast.task"}));
            assert_eq!(
                toast.description.as_ref().unwrap().component(),
                serde_json::json!({"translate":"advancements.adventure.what_goes_around_comes_around.title"})
            );
        });
    });
}

#[test]
#[ignore = "daily"]
fn advancement_icons_reach_local_and_remote_ui_surfaces() {
    const FLAG: &str = "SUNRISE_ADVANCEMENT_ICONS_CHILD";
    if run_fresh_cases(
        "cut_layout::game::client_side::advancements_client::icons::tests::advancement_icons_reach_local_and_remote_ui_surfaces",
        FLAG,
        &["local", "remote", "refused", "invalid"],
    ) {
        return;
    }
    let case = std::env::var(FLAG).unwrap();
    let refused = matches!(case.as_str(), "refused" | "invalid");
    if refused {
        // Process-isolated: never changes another test's installed codec table.
        custom::install(1_000_000, vec!["sunrise_test:refused".into()]).unwrap();
    }
    struct NoSources;
    impl sunrise_world::rows::RegistryRows for NoSources {
        fn row(
            &self,
            _: sunrise_world::rows::RowRegistry,
            _: &sunrise_core::identifier::Identifier,
        ) -> Option<u32> {
            None
        }
        fn has_tag(
            &self,
            _: sunrise_world::rows::RowRegistry,
            _: &sunrise_core::identifier::Identifier,
            _: u32,
        ) -> bool {
            false
        }
    }
    impl sunrise_world::loot::bind::GenerationSources for NoSources {
        fn rows(&self) -> &dyn sunrise_world::rows::RegistryRows {
            self
        }
        fn has_entry(
            &self,
            _: sunrise_world::loot::kinds::RegistryKind,
            _: &sunrise_core::identifier::Identifier,
        ) -> bool {
            false
        }
        fn has_tag(
            &self,
            _: sunrise_world::loot::kinds::RegistryKind,
            _: &sunrise_core::identifier::Identifier,
        ) -> bool {
            false
        }
        fn has_row_tag(
            &self,
            _: sunrise_world::rows::RowRegistry,
            _: &sunrise_core::identifier::Identifier,
        ) -> bool {
            false
        }
        fn has_param_set(&self, _: &sunrise_core::identifier::Identifier) -> bool {
            false
        }
        fn registered(&self) -> Option<&dyn sunrise_world::loot::bind::LootRegistry> {
            None
        }
    }
    with_client_game(|game| {
        game.with_here(|game, lp| {
            let tree = Tree::load(
                &fixture().join("data"),
                sunrise_world::loot::default_generation(),
                &NoSources,
            );
            if case == "local" {
                use sunrise_game_data::text::Text;
                use sunrise_gameplay_common::game::advancements_common::text_of;
                use {
                    sunrise_client_gameplay::game::client_side::advancement_toast::Toast,
                    sunrise_client_gameplay::game::client_side::advancement_toast::toast_label,
                };
                game.adv.tree = Arc::new(tree);
                lp.common.pl.adv_loaded = true;
                let tree = game.adv.tree.clone();
                for a in &tree.list {
                    lp.common
                        .pl
                        .adv_progress
                        .grant(&a.id, "done", "2026-01-01 00:00:00 +0000");
                    if let Some(d) = a.display.as_ref().filter(|d| d.show_toast) {
                        game.add_advancement_toast(
                            lp,
                            Toast {
                                icon: d.icon.clone(),
                                frame: d.frame,
                                title: Text::translate(toast_label(d.frame).0, &[]),
                                description: Some(text_of(&d.title)),
                                slide: Default::default(),
                                recipes: Vec::new(),
                                changed: false,
                                last_changed: 0,
                            },
                        );
                    }
                }
            } else {
                game.init_remote_for_replay(lp).unwrap();
                let mut sync = SyncData::empty();
                sync.builtin = (*game.client.remote.as_ref().unwrap().builtin).clone();
                sync.advancements = ServerAdvancements::load(
                    &fixture(),
                    &sunrise_world::loot::PackOverlay::NONE,
                    Default::default(),
                    sunrise_world::loot::default_generation(),
                    &NoSources,
                );
                let mut visible = Vec::new();
                let mut progress = Progress::default();
                for a in &tree.list {
                    progress.grant(&a.id, "done", "2026-01-01 00:00:00 +0000");
                }
                let bytes = sync
                    .advancements
                    .update(&sync, &progress, &mut visible, &BTreeSet::new(), true)
                    .unwrap();
                let mut packet = UpdateAdvancements::read(&mut Reader::new(&bytes)).unwrap();
                assert!(packet.reset);
                assert_eq!(packet.added.len(), 2);
                for a in &mut packet.added {
                    let icon = &mut a.display.as_mut().unwrap().icon;
                    assert_eq!((icon.count, icon.damage()), (3, 7));
                    if refused {
                        if case == "refused" {
                            icon.added.push((1_000_000, Component::Nbt(Tag::Int(9))));
                            assert!(!custom::permitted(icon, false).unwrap());
                        } else {
                            icon.added
                                .push((component::CONTAINER, Component::Raw(vec![])));
                            assert!(custom::permitted(icon, false).is_err());
                        }
                        icon.removed.push(component::CUSTOM_NAME);
                        icon.wire = WirePatch(Some(Arc::from([255u8])));
                    }
                }
                game.remote_advancements(lp, packet);
                assert!(
                    game.client.toast_manager.queued.is_empty(),
                    "initial reset is quiet"
                );
                let changed: BTreeSet<_> = (0..tree.list.len()).collect();
                let bytes = sync
                    .advancements
                    .update(&sync, &progress, &mut visible, &changed, true)
                    .unwrap();
                let packet = UpdateAdvancements::read(&mut Reader::new(&bytes)).unwrap();
                assert!(!packet.reset);
                assert!(
                    packet.added.is_empty(),
                    "progress reuses the already converted icon"
                );
                game.remote_advancements(lp, packet);
            }
            assert_eq!(
                game.adv.tree.list.len(),
                2,
                "refused icons keep both advancements"
            );
            assert_eq!(game.client.toast_manager.queued.len(), 2);
            for (id, foil) in [
                ("sunrise_test:glint", !refused),
                ("sunrise_test:plain", false),
            ] {
                let icon = &game
                    .adv
                    .tree
                    .get(id)
                    .unwrap()
                    .display
                    .as_ref()
                    .unwrap()
                    .icon;
                assert_eq!(
                    (&*icon.item, icon.count, icon.damage),
                    ("minecraft:wooden_pickaxe", 3, if refused { 0 } else { 7 })
                );
                assert_eq!(icon.has_foil(None), foil);
                if refused {
                    assert!(
                        icon.data().is_none(),
                        "additions, removals and cached wire are stripped"
                    );
                }
            }
            let sunrise_client_gameplay::game::toast_manager::Toast::Advancement(toast) =
                &mut game.client.toast_manager.queued[0]
            else {
                panic!("expected advancement toast")
            };
            assert_eq!(
                (&*toast.icon.item, toast.icon.count, toast.icon.damage),
                ("minecraft:wooden_pickaxe", 3, if refused { 0 } else { 7 })
            );
            assert_eq!(toast.icon.has_foil(None), !refused);
            toast.slide.portion = 1.0;
            game.client.glint_frame = sunrise_client::item_render::GlintFrame {
                millis: 1_000,
                speed: 0.5,
                alpha: 0.75,
                sprite: true,
            };
            let mut toast_batch = batch();
            let sunrise_client_gameplay::game::toast_manager::Toast::Advancement(toast) =
                &game.client.toast_manager.queued[0]
            else {
                unreachable!()
            };
            game.draw_advancement_toast(lp, &mut toast_batch, toast, 0.0, 1.0);
            assert_icon(&toast_batch, 488.0, 8.0, !refused, !refused);

            game.open_advancements(lp, false);
            game.client.cursor = (0.0, 0.0);
            let mut screen = batch();
            game.draw_advancements(lp, &mut screen);
            assert_icon(&screen, 314.0, 236.0, !refused, !refused); // widget
            assert_icon(&screen, 200.0, 151.0, !refused, !refused); // glint tab
            assert_icon(&screen, 232.0, 151.0, false, !refused); // plain control tab
            let widget_glint = glint_vertices(&screen, 314.0, 236.0);
            game.client.cursor = (320.0, 240.0);
            let mut hover = batch();
            game.tick_advancements_for_size(lp, (hover.width, hover.height));
            game.draw_advancements(lp, &mut hover);
            assert_icon(&hover, 314.0, 236.0, !refused, !refused);
            assert_eq!(
                glint_vertices(&hover, 314.0, 236.0),
                widget_glint * 2,
                "hover submits the full icon again over its widget"
            );
        });
    });
}
