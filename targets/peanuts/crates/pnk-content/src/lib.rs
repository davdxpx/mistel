//! `.pnk`-side display configuration (`pnk-display/1`) and content recipe (`mistel-content-patch/1`) validator.

#![deny(unsafe_code)]

pub mod display;
pub mod mod_kit;
pub mod recipe;
pub(crate) mod toml_util;

pub use display::{parse_screen_config, ReplayRule, ScreenConfig, ScreenFillGrade};
pub use mod_kit::{
    format_port_tsv, parse_mod_manifest, parse_port_tsv, validate_romfs_only_path, CoopCompat, ModManifest, PortEntry,
    PortManifest,
};
pub use recipe::{
    parse_content_recipe, recipe_layers, validate_content_recipe, validate_content_recipe_with_scope, ContentLayer,
    ContentPatch, ContentRecipeFile, ContentRecipeValidation, ScaleFloatAction, TargetScope,
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_screen_config_and_rejects_unsafe_engine_rules() {
        let valid = br#"format = "pnk-display/1"

[support]
min_aspect = 1.0
max_aspect = 2.4
modes = ["native_fill", "16:9"]
grade = "full"

[ui]
mode = "reanchor"
engine_rules = "display/ui_ue.toml"
safe_area_margin_pct = 1.5
"#;
        let cfg = parse_screen_config(valid).unwrap();
        assert_eq!(cfg.grade, ScreenFillGrade::Full);
        assert_eq!(cfg.engine_rules.as_deref(), Some("display/ui_ue.toml"));

        let bad_rules = br#"format = "pnk-display/1"

[support]
min_aspect = 1.0
max_aspect = 2.4
grade = "full"

[ui]
engine_rules = "../prod.keys"
"#;
        assert_eq!(parse_screen_config(bad_rules).unwrap_err().code, "schema:ui.engine_rules");

        let forbidden_rules = br#"format = "pnk-display/1"

[support]
min_aspect = 1.0
max_aspect = 2.4
grade = "full"

[ui]
engine_rules = "display/prod.keys"
"#;
        assert_eq!(parse_screen_config(forbidden_rules).unwrap_err().code, "forbidden");
    }

    #[test]
    fn validates_content_recipe_layers_and_zero_game_data() {
        let valid = br#"format = "mistel-content-patch/1"
layer = "kit_content"

[[patch]]
id = "online-label"
kind = "msbt"
target = "romfs:UI/Message/*/Common.szs!Common.msbt"
expect_format = "msbt"

[[patch]]
id = "hud-tweak"
layer = "display"
kind = "json"
target = "romfs:UI/Hud.json"
expect_sha256 = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef"
"#;
        let val = validate_content_recipe("content/online.toml", valid).unwrap();
        assert_eq!(val.default_layer, ContentLayer::KitContent);
        assert_eq!(val.layers, vec![ContentLayer::KitContent, ContentLayer::Display]);
        assert_eq!(val.recipe.patches.len(), 2);

        let bad_layer = br#"format = "mistel-content-patch/1"
layer = "unknown_domain"

[[patch]]
id = "bad"
kind = "msbt"
target = "romfs:UI/Common.msbt"
expect_format = "msbt"
"#;
        assert_eq!(validate_content_recipe("content/bad.toml", bad_layer).unwrap_err().code, "recipe.unknown_layer");

        let forbidden_target = br#"format = "mistel-content-patch/1"

[[patch]]
id = "leak"
kind = "json"
target = "romfs:exefs/main.nso"
expect_format = "json"
"#;
        assert_eq!(validate_content_recipe("content/leak.toml", forbidden_target).unwrap_err().code, "forbidden");

        let traversal_target = br#"format = "mistel-content-patch/1"

[[patch]]
id = "escape"
kind = "json"
target = "romfs:../../secret.json"
expect_format = "json"
"#;
        assert_eq!(validate_content_recipe("content/escape.toml", traversal_target).unwrap_err().code, "path");

        let scale_ok = br#"format = "mistel-content-patch/1"

[[patch]]
id = "turf-scale"
kind = "byml"
target = "romfs:Pack/Terrain.pack.zs!Param/*.byml"
expect_format = "byml"

[[patch.scale_float]]
key = "Vegetation/*/Density"
factor = 0.5
min = 0.1
max = 1.0
expect_min = 0.5
expect_max = 2.0
inner_filter = "Param/Grass*.byml"
"#;
        let scaled = validate_content_recipe("content/turf.toml", scale_ok).unwrap();
        assert_eq!(scaled.recipe.patches[0].scale_float.len(), 1);
        assert_eq!(scaled.recipe.patches[0].scale_float[0].factor, 0.5);

        let scale_wrong_kind = br#"format = "mistel-content-patch/1"

[[patch]]
id = "bad"
kind = "msbt"
target = "romfs:UI/Common.msbt"
expect_format = "msbt"

[[patch.scale_float]]
key = "A"
factor = 0.5
"#;
        assert_eq!(
            validate_content_recipe("content/bad_scale.toml", scale_wrong_kind).unwrap_err().code,
            "schema:patch.scale_float"
        );
    }

    #[test]
    fn validates_mod_manifest_port_tsv_and_romfs_only_lock() {
        let valid_mod = br#"format = "pnk-mod/1"
id = "example-mod"
name = "Example Mod"
version = "1.0.0"
title_id = "0100000000ABC000"
port_level = 2
romfs_only = true
target_build_ids = ["A1B2C3D4E5F6071899AABBCCDDEEFF00"]
coop_compat = "requires_same_mod"
recipes = ["content/tracks.toml"]
changelog = "Initial port."
"#;
        let mf = parse_mod_manifest(valid_mod).unwrap();
        assert_eq!(mf.port_level, 2);
        assert_eq!(mf.coop_compat, CoopCompat::RequiresSameMod);
        assert!(mf.romfs_only);

        let code_mod = br#"format = "pnk-mod/1"
id = "bad-mod"
name = "Bad Mod"
version = "1.0.0"
title_id = "0100000000ABC000"
port_level = 1
romfs_only = false
"#;
        assert_eq!(parse_mod_manifest(code_mod).unwrap_err().code, "policy:romfs_only");

        let mod_exefs_recipe = br#"format = "mistel-content-patch/1"
layer = "mod"

[[patch]]
id = "bad-code-target"
kind = "json"
target = "exefs:main"
expect_format = "json"
"#;
        assert_eq!(
            validate_content_recipe("content/mod.toml", mod_exefs_recipe).unwrap_err().code,
            "policy:romfs_only"
        );
        for bad in ["skyline/plugins/test.nro", "romfs:sub/patch.ips", "romfs:../escape.json"] {
            assert_eq!(validate_romfs_only_path(bad, "test").unwrap_err().code, "policy:romfs_only");
        }

        let sha = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
        let port = PortManifest {
            port_id: "example-port".into(),
            version: "2.0.0".into(),
            port_level: 2,
            recipe_sha256: sha.into(),
            previous_version: Some("1.0.0".into()),
            entries: vec![PortEntry {
                romfs_path: "romfs:UI/Common.msbt".into(),
                source_archive: "menu.sarc".into(),
                sha256: sha.into(),
            }],
        };
        let tsv = format_port_tsv(&port).unwrap();
        let reparsed = parse_port_tsv(tsv.as_bytes()).unwrap();
        assert_eq!(reparsed, port);
    }
}
