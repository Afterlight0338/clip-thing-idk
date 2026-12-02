use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// Paths. `None` = auto-detect (env var / known locations), same as before settings existed.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct General {
    /// osu!stable install dir (the one holding osu!.db, Songs, Replays).
    pub stable_dir: Option<PathBuf>,
    /// osu!lazer data dir (the one holding client.realm and files/).
    pub lazer_dir: Option<PathBuf>,
    /// Extra folders scanned for .osr files in the replay library.
    pub replay_dirs: Vec<PathBuf>,
    /// Default folder for new exports.
    pub output_dir: Option<PathBuf>,
    /// Fetch rank, country and picture from the osu! API for the cards.
    pub fetch_profiles: bool,
    /// Env-style file with OSU_CLIENT_ID / OSU_CLIENT_SECRET (None = ~/.config/osu-api.env).
    pub api_file: Option<PathBuf>,
}

impl Default for General {
    fn default() -> Self { General { stable_dir: None, lazer_dir: None, replay_dirs: vec![], output_dir: None, fetch_profiles: true, api_file: None } }
}

/// Text field + Browse + clear for an optional folder. Empty text = None (auto).
fn dir_row(ui: &mut egui::Ui, label: &str, hint: &str, auto: &str, dir: &mut Option<PathBuf>) {
    ui.label(label).on_hover_text(hint);
    ui.horizontal(|ui| {
        let mut s = dir.as_ref().map(|p| p.display().to_string()).unwrap_or_default();
        if ui.add(egui::TextEdit::singleline(&mut s).hint_text(auto).desired_width(260.0)).changed() {
            *dir = (!s.trim().is_empty()).then(|| PathBuf::from(s.trim()));
        }
        if ui.button("Browse…").clicked() {
            if let Some(p) = rfd::FileDialog::new().pick_folder() { *dir = Some(p); }
        }
        if dir.is_some() && ui.small_button("✕").on_hover_text("Back to auto-detect").clicked() { *dir = None; }
    });
    ui.end_row();
}

impl General {
    pub fn ui(&mut self, ui: &mut egui::Ui) {
        ui.heading("osu! API");
        ui.checkbox(&mut self.fetch_profiles, "Show players' rank, country and picture")
            .on_hover_text("Fetched with your osu! API v2 client (OSU_CLIENT_ID / OSU_CLIENT_SECRET), cached for a day");
        ui.horizontal(|ui| {
            ui.label("Credentials file");
            let mut s = self.api_file.as_ref().map(|p| p.display().to_string()).unwrap_or_default();
            if ui.add(egui::TextEdit::singleline(&mut s).hint_text("~/.config/osu-api.env").desired_width(220.0)).changed() {
                self.api_file = (!s.trim().is_empty()).then(|| PathBuf::from(s.trim()));
            }
            if ui.button("Browse…").clicked() { if let Some(p) = rfd::FileDialog::new().pick_file() { self.api_file = Some(p); } }
        });
        ui.add_space(8.0);
        ui.heading("Game folders");
        ui.weak("Leave empty to auto-detect. Takes effect on next restart / library rescan.");
        egui::Grid::new("general_paths").num_columns(2).spacing([12.0, 6.0]).show(ui, |ui| {
            dir_row(ui, "osu!stable", "Install folder containing osu!.db, Songs and Replays.\nOverrides CLIP_STABLE_DIR.", "auto (CLIP_STABLE_DIR / known installs)", &mut self.stable_dir);
            dir_row(ui, "osu!lazer data", "Lazer data folder containing client.realm and files/.", "auto (~/.local/share/osu)", &mut self.lazer_dir);
        });

        ui.add_space(8.0);
        ui.heading("Extra replay folders");
        ui.weak("Scanned for .osr files in addition to the stable/lazer defaults.");
        let mut remove = None;
        for (i, d) in self.replay_dirs.iter().enumerate() {
            ui.horizontal(|ui| {
                if ui.small_button("✕").on_hover_text("Remove").clicked() { remove = Some(i); }
                ui.label(d.display().to_string());
            });
        }
        if let Some(i) = remove { self.replay_dirs.remove(i); }
        if ui.button("Add folder…").clicked() {
            if let Some(p) = rfd::FileDialog::new().pick_folder() {
                if !self.replay_dirs.contains(&p) { self.replay_dirs.push(p); }
            }
        }

        ui.add_space(8.0);
        ui.heading("Export");
        egui::Grid::new("general_export").num_columns(2).spacing([12.0, 6.0]).show(ui, |ui| {
            dir_row(ui, "Output folder", "Default folder for new exports.", "auto (~/Videos/clip-thing)", &mut self.output_dir);
        });
    }
}
