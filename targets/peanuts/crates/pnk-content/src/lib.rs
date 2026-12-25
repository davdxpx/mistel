//! `.pnk`-side display configuration (`pnk-display/1`) and content recipe (`mistel-content-patch/1`) validator.

#![deny(unsafe_code)]

pub mod display;
pub mod recipe;
pub(crate) mod toml_util;

pub use display::{parse_screen_config, ReplayRule, ScreenConfig, ScreenFillGrade};
pub use recipe::{
    parse_content_recipe, recipe_layers, validate_content_recipe, ContentLayer, ContentPatch, ContentRecipeFile,
    ContentRecipeValidation,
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
    }
}
