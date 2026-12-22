use crate::game::model_baking_completed_tests::reload;
use crate::game::native_entity_refs::tests::with_client_game;
use sunrise_client::hud::HudAtlas;
use sunrise_gameplay_common::game::test_fixtures::run_fresh_cases;

fn first_texel(atlas: &HudAtlas, rect: &sunrise_client_render::hud::Rect) -> [u8; 4] {
    let x = (rect.u0 * atlas.width as f32).round() as u32;
    let y = (rect.v0 * atlas.height as f32).round() as u32;
    let offset = ((y * atlas.width + x) * 4) as usize;
    atlas.pixels()[offset..offset + 4].try_into().unwrap()
}

#[test]
#[ignore = "daily"]
fn entity_and_gui_textures_are_republished_and_revert_on_pack_reload() {
    if run_fresh_cases(
        "game::client_side::packs::texture_reload_tests::entity_and_gui_textures_are_republished_and_revert_on_pack_reload",
        "SUNRISE_TEXTURE_RELOAD_CASE",
        &["reload"],
    ) {
        return;
    }
    let pack = std::path::Path::new("resourcepacks/texture_reload");
    std::fs::create_dir_all(pack).unwrap();
    let format = sunrise_core::version::RESOURCE_PACK_FORMAT;
    let metadata = serde_json::json!({
        "pack": {
            "description": "Texture reload fixture",
            "min_format": format,
            "max_format": format
        }
    });
    std::fs::write(pack.join("pack.mcmeta"), metadata.to_string()).unwrap();
    for (texture, w, h) in [
        ("entity/creeper/creeper.png", 64, 32),
        ("gui/sprites/widget/button.png", 16, 16),
    ] {
        let path = pack.join("assets/minecraft/textures").join(texture);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let filled: Vec<_> = (0..h).flat_map(|y| (0..w).map(move |x| [x, y])).collect();
        std::fs::write(path, super::cloud_pack_fixture::png(w, h, &filled)).unwrap();
    }
    with_client_game(|game| {
        game.with_here(|game, lp| {
            let texels = |atlas: &HudAtlas| {
                [
                    first_texel(atlas, atlas.texture_rect("entity/creeper/creeper").unwrap()),
                    first_texel(atlas, atlas.gui_rect("widget/button").unwrap()),
                ]
            };
            let initial = texels(&game.client.gui.atlas);
            let revision = game.client.gui.atlas.revision;
            game.client.settings.resource_packs = vec!["file/texture_reload".into()];
            reload(game, lp);
            assert_ne!(game.client.gui.atlas.revision, revision);
            let replacement = texels(&game.client.gui.atlas);
            assert_eq!(replacement, [[0, 0, 0, 255]; 2]);
            assert_ne!(replacement, initial);

            game.client.settings.resource_packs.clear();
            reload(game, lp);
            assert_eq!(texels(&game.client.gui.atlas), initial);
        });
    });
}
