//! osu!(lazer) visual theme and user-configurable UI/export fonts.
use crate::settings::appearance::Appearance;
use egui::{
    Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Margin, Stroke,
    TextStyle, Visuals, epaint::Shadow, style::HandleShape, vec2,
};
use std::path::Path;
use std::sync::Arc;

pub const BOLD_FAMILY: &str = "bold";

// osu!lazer OverlayColourScheme.Pink (hue ~333 deg, desaturated purple-grey surfaces + #ff66ab accent).
const BG_DEEP: Color32 = Color32::from_rgb(21, 17, 19);      // #151113 inputs / wells
const BG_PANEL: Color32 = Color32::from_rgb(28, 23, 25);     // #1c1719 main panels (Background6)
const BG_WINDOW: Color32 = Color32::from_rgb(35, 28, 32);    // #231c20 floating windows / popups
const BG_SURFACE: Color32 = Color32::from_rgb(42, 34, 38);   // #2a2226 elevated surfaces (Background5)
const BG_BUTTON: Color32 = Color32::from_rgb(46, 37, 42);    // #2e252a buttons / collapsing headers
const BG_CONTROL: Color32 = Color32::from_rgb(57, 48, 52);   // #393034 slider rails / checkboxes (Background4)
const BG_HOVER: Color32 = Color32::from_rgb(70, 57, 64);     // #463940 hovered controls (Background3)
const BORDER: Color32 = Color32::from_rgb(59, 48, 53);       // #3b3035 subtle dividers
const BORDER_CTRL: Color32 = Color32::from_rgb(78, 64, 71);  // #4e4047 control borders
const TEXT_MAIN: Color32 = Color32::from_rgb(236, 230, 233); // #ece6e9 readable off-white
const TEXT_WEAK: Color32 = Color32::from_rgb(164, 149, 157); // #a4959d secondary / muted
const PINK: Color32 = Color32::from_rgb(255, 102, 171);      // #ff66ab osu! pink
const PINK_LIGHT: Color32 = Color32::from_rgb(255, 153, 199);// #ff99c7 active rim
const PINK_SEL: Color32 = Color32::from_rgb(212, 58, 130);   // #d43a82 selected fills & slider trail

/// Apply the osu!lazer dark theme (visuals, spacing, corners, typography) to an egui Context.
pub fn apply(ctx: &egui::Context) {
    ctx.set_theme(egui::Theme::Dark);
    ctx.all_styles_mut(|style| {
        let mut v = Visuals::dark();
        v.panel_fill = BG_PANEL;
        v.window_fill = BG_WINDOW;
        v.window_stroke = Stroke::new(1.0, BORDER_CTRL);
        v.window_corner_radius = CornerRadius::same(10);
        v.window_shadow = Shadow {
            offset: [0, 8],
            blur: 24,
            spread: 2,
            color: Color32::from_black_alpha(140),
        };
        v.popup_shadow = Shadow {
            offset: [0, 4],
            blur: 14,
            spread: 0,
            color: Color32::from_black_alpha(120),
        };
        v.menu_corner_radius = CornerRadius::same(8);
        v.extreme_bg_color = BG_DEEP;
        v.faint_bg_color = BG_SURFACE;
        v.code_bg_color = BG_SURFACE;
        v.weak_text_color = Some(TEXT_WEAK);
        v.hyperlink_color = PINK;
        v.warn_fg_color = Color32::from_rgb(255, 204, 34);
        v.error_fg_color = Color32::from_rgb(255, 92, 118);
        v.text_cursor.stroke = Stroke::new(2.0, PINK);
        v.slider_trailing_fill = true;
        v.handle_shape = HandleShape::Circle;
        v.collapsing_header_frame = true;

        v.selection.bg_fill = PINK_SEL;
        v.selection.stroke = Stroke::new(1.5, Color32::WHITE);

        v.widgets.noninteractive.weak_bg_fill = BG_SURFACE;
        v.widgets.noninteractive.bg_fill = BG_SURFACE;
        v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, BORDER);
        v.widgets.noninteractive.fg_stroke = Stroke::new(1.0, TEXT_MAIN);
        v.widgets.noninteractive.corner_radius = CornerRadius::same(6);

        v.widgets.inactive.weak_bg_fill = BG_BUTTON;
        v.widgets.inactive.bg_fill = BG_CONTROL;
        v.widgets.inactive.bg_stroke = Stroke::new(1.0, BORDER_CTRL);
        v.widgets.inactive.fg_stroke = Stroke::new(1.3, Color32::from_rgb(242, 236, 239));
        v.widgets.inactive.corner_radius = CornerRadius::same(6);

        v.widgets.hovered.weak_bg_fill = BG_HOVER;
        v.widgets.hovered.bg_fill = BG_HOVER;
        v.widgets.hovered.bg_stroke = Stroke::new(1.5, PINK);
        v.widgets.hovered.fg_stroke = Stroke::new(1.5, Color32::WHITE);
        v.widgets.hovered.corner_radius = CornerRadius::same(6);
        v.widgets.hovered.expansion = 0.5;

        v.widgets.active.weak_bg_fill = PINK;
        v.widgets.active.bg_fill = PINK;
        v.widgets.active.bg_stroke = Stroke::new(1.5, PINK_LIGHT);
        v.widgets.active.fg_stroke = Stroke::new(2.0, Color32::WHITE);
        v.widgets.active.corner_radius = CornerRadius::same(6);
        v.widgets.active.expansion = 0.5;

        v.widgets.open.weak_bg_fill = BG_HOVER;
        v.widgets.open.bg_fill = BG_SURFACE;
        v.widgets.open.bg_stroke = Stroke::new(1.5, PINK);
        v.widgets.open.fg_stroke = Stroke::new(1.2, Color32::WHITE);
        v.widgets.open.corner_radius = CornerRadius::same(6);

        style.visuals = v;

        style.spacing.item_spacing = vec2(6.0, 6.0);
        style.spacing.button_padding = vec2(8.5, 4.5);
        style.spacing.window_margin = Margin::same(12);
        style.spacing.menu_margin = Margin::same(8);
        style.spacing.indent = 16.0;
        style.spacing.interact_size = vec2(38.0, 24.0);
        style.spacing.slider_width = 160.0;
        style.spacing.icon_width = 16.0;
        style.spacing.icon_width_inner = 9.0;

        let bold = FontFamily::Name(BOLD_FAMILY.into());
        style.text_styles.insert(TextStyle::Small, FontId::new(11.5, FontFamily::Proportional));
        style.text_styles.insert(TextStyle::Body, FontId::new(14.5, FontFamily::Proportional));
        style.text_styles.insert(TextStyle::Button, FontId::new(14.0, FontFamily::Proportional));
        style.text_styles.insert(TextStyle::Monospace, FontId::new(13.5, FontFamily::Monospace));
        style.text_styles.insert(TextStyle::Heading, FontId::new(19.0, bold));
    });
}

/// Read an OpenType/TrueType font file; returns None on I/O error or non-font header.
fn read_font(path: &Path) -> Option<Vec<u8>> {
    let bytes = std::fs::read(path).ok()?;
    let magic = bytes.get(..4)?;
    let valid = matches!(magic, b"\x00\x01\x00\x00" | b"OTTO" | b"true" | b"ttcf");
    valid.then_some(bytes)
}

/// Build FontDefinitions with optional user regular and bold fonts ahead of egui's built-in fallbacks.
pub fn fonts(a: &Appearance) -> FontDefinitions {
    let mut defs = FontDefinitions::default();
    if let Some(bytes) = a.ui_font.as_deref().and_then(read_font) {
        defs.font_data.insert("user_regular".into(), Arc::new(FontData::from_owned(bytes)));
        defs.families
            .entry(FontFamily::Proportional)
            .or_default()
            .insert(0, "user_regular".into());
    }
    let mut bold_chain = defs
        .families
        .get(&FontFamily::Proportional)
        .cloned()
        .unwrap_or_default();
    if let Some(bytes) = a.ui_font_bold.as_deref().and_then(read_font) {
        defs.font_data.insert("user_bold".into(), Arc::new(FontData::from_owned(bytes)));
        bold_chain.insert(0, "user_bold".into());
    }
    defs.families.insert(FontFamily::Name(BOLD_FAMILY.into()), bold_chain);
    defs
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn default_fonts_define_bold_fallback() {
        let defs = fonts(&Appearance::default());
        let prop = defs.families.get(&FontFamily::Proportional).unwrap();
        let bold = defs.families.get(&FontFamily::Name(BOLD_FAMILY.into())).unwrap();
        assert!(!prop.is_empty());
        assert_eq!(bold, prop);
    }

    #[test]
    fn missing_font_falls_back_cleanly() {
        let a = Appearance {
            ui_font: Some(PathBuf::from("/nonexistent/path/missing.otf")),
            ui_font_bold: Some(PathBuf::from("/nonexistent/path/missing-bold.otf")),
            ui_scale: 1.0,
        };
        let defs = fonts(&a);
        assert!(!defs.font_data.contains_key("user_regular"));
        assert!(!defs.font_data.contains_key("user_bold"));
        assert!(!defs.families[&FontFamily::Proportional].is_empty());
    }

    #[test]
    fn valid_font_inserted_at_front_with_fallbacks() {
        let dir = std::env::temp_dir().join("clip_thing_font_test");
        let _ = std::fs::create_dir_all(&dir);
        let reg = dir.join("reg.otf");
        let bold = dir.join("bold.ttf");
        std::fs::write(&reg, b"OTTOdummyfontbytes").unwrap();
        std::fs::write(&bold, b"\x00\x01\x00\x00dummyboldbytes").unwrap();
        let a = Appearance { ui_font: Some(reg.clone()), ui_font_bold: Some(bold.clone()), ui_scale: 1.0 };
        let defs = fonts(&a);
        let prop = &defs.families[&FontFamily::Proportional];
        assert_eq!(prop[0], "user_regular");
        assert!(prop.len() > 1, "built-in fallback fonts preserved");
        let bold_fam = &defs.families[&FontFamily::Name(BOLD_FAMILY.into())];
        assert_eq!(bold_fam[0], "user_bold");
        assert_eq!(bold_fam[1], "user_regular");
        let _ = std::fs::remove_file(reg);
        let _ = std::fs::remove_file(bold);
    }
}
