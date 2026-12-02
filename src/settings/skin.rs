use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Skin {
    /// Skin for new projects. Same encoding as `Project::skin`:
    /// None = game's current skin, Some("") = built-in plain, Some(dir) = that skin folder.
    pub default_skin: Option<PathBuf>,
    /// Beatmap combo colours win over the skin's (stable/danser default is skin first).
    pub beatmap_colors: bool,
    /// Use the skin's hitsound samples (off = map/built-in samples only).
    pub skin_hitsounds: bool,
    /// Draw the skin's cursor sprites (off = plain built-in cursor).
    pub skin_cursor: bool,
}

impl Default for Skin {
    fn default() -> Self { Self { default_skin: None, beatmap_colors: false, skin_hitsounds: true, skin_cursor: true } }
}

fn label(s: &Option<PathBuf>) -> String {
    match s {
        None => "Game's current skin".into(),
        Some(d) if d.as_os_str().is_empty() => "Built-in plain".into(),
        Some(d) => d.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| d.display().to_string()),
    }
}

/// Skin dropdown: `none_label` for None, "Built-in plain" for Some(""), then the stable Skins folders.
pub fn skin_picker(ui: &mut egui::Ui, id: &str, v: &mut Option<PathBuf>, none_label: &str) -> bool {
    let before = v.clone();
    let text = if v.is_none() { none_label.to_string() } else { label(v) };
    egui::ComboBox::from_id_salt(id).selected_text(text).width(240.0).show_ui(ui, |ui| {
        ui.selectable_value(v, None, none_label);
        ui.selectable_value(v, Some(PathBuf::new()), "Built-in plain");
        ui.separator();
        let mut dirs: Vec<PathBuf> = std::fs::read_dir(crate::data::stable::stable_dir().join("Skins")).into_iter().flatten().flatten()
            .map(|e| e.path()).filter(|p| p.is_dir()).collect();
        dirs.sort_by_key(|p| p.file_name().map(|n| n.to_string_lossy().to_lowercase()));
        if dirs.is_empty() { ui.weak("No skins found in the stable Skins folder"); }
        for d in dirs { let l = label(&Some(d.clone())); ui.selectable_value(v, Some(d), l); }
    });
    *v != before
}

impl Skin {
    pub fn ui(&mut self, ui: &mut egui::Ui) {
        ui.label("Default skin (new projects)");
        skin_picker(ui, "settings_default_skin", &mut self.default_skin, "Game's current skin");
        ui.add_space(6.0);
        ui.checkbox(&mut self.beatmap_colors, "Prefer beatmap combo colours").on_hover_text("Off: skin colours win (osu! default). On: the map's colours win when it has any.");
        ui.checkbox(&mut self.skin_hitsounds, "Use skin hitsounds").on_hover_text("Applies on the next project reload");
        ui.checkbox(&mut self.skin_cursor, "Use skin cursor");
    }
}
