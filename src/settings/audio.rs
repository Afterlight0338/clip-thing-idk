use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Audio {
    /// Music volume for new projects (0..1).
    pub music_volume: f32,
    /// Hitsound volume for new projects (0..1).
    pub hitsound_volume: f32,
    /// Hitsounds enabled for new projects.
    pub hitsounds_on: bool,
    /// Default clip fade in/out for new projects.
    pub fade_ms: f64,
    /// Shifts hitsounds relative to the music/video (positive = later).
    pub hitsound_offset_ms: f64,
    /// Use skin/fallback samples instead of the beatmap's custom samples.
    pub ignore_beatmap_samples: bool,
    /// Play every hitsound at full volume instead of the beatmap's sample volume.
    pub ignore_beatmap_volume: bool,
    /// Editor preview playback volume (0..1). Does not affect exports.
    pub preview_volume: f32,
}

impl Default for Audio {
    fn default() -> Self {
        Self {
            music_volume: 0.8,
            hitsound_volume: 0.6,
            hitsounds_on: true,
            fade_ms: 400.0,
            hitsound_offset_ms: 0.0,
            ignore_beatmap_samples: false,
            ignore_beatmap_volume: false,
            preview_volume: 1.0,
        }
    }
}

fn pct(ui: &mut egui::Ui, v: &mut f32, hover: &str) {
    let mut p = *v * 100.0;
    if ui.add(egui::Slider::new(&mut p, 0.0..=100.0).suffix("%").fixed_decimals(0)).on_hover_text(hover).changed() {
        *v = p / 100.0;
    }
}

impl Audio {
    pub fn ui(&mut self, ui: &mut egui::Ui) {
        ui.strong("New projects");
        egui::Grid::new("settings_audio_defaults").num_columns(2).spacing([16.0, 6.0]).show(ui, |ui| {
            ui.label("Music volume");
            pct(ui, &mut self.music_volume, "Starting music volume for new projects.");
            ui.end_row();
            ui.label("Hitsound volume");
            pct(ui, &mut self.hitsound_volume, "Starting hitsound volume for new projects.");
            ui.end_row();
            ui.label("Hitsounds");
            ui.checkbox(&mut self.hitsounds_on, "on by default").on_hover_text("Whether new projects mix hitsounds in.");
            ui.end_row();
            ui.label("Fade in/out");
            ui.add(egui::Slider::new(&mut self.fade_ms, 0.0..=3000.0).suffix(" ms").fixed_decimals(0))
                .on_hover_text("Default audio fade at the start and end of a clip.");
            ui.end_row();
        });
        ui.add_space(8.0);
        ui.strong("Hitsounds");
        egui::Grid::new("settings_audio_hitsounds").num_columns(2).spacing([16.0, 6.0]).show(ui, |ui| {
            ui.label("Hitsound offset");
            ui.add(egui::Slider::new(&mut self.hitsound_offset_ms, -200.0..=200.0).suffix(" ms").fixed_decimals(0))
                .on_hover_text("Shifts hitsounds against the music and video. Positive = later. Takes effect when the replay is next loaded.");
            ui.end_row();
            ui.label("Beatmap samples");
            ui.checkbox(&mut self.ignore_beatmap_samples, "ignore")
                .on_hover_text("Use your skin's (or built-in) samples instead of the map's custom hitsounds. Takes effect on next replay load.");
            ui.end_row();
            ui.label("Beatmap volume");
            ui.checkbox(&mut self.ignore_beatmap_volume, "ignore")
                .on_hover_text("Play every hitsound at full volume instead of the map's per-section sample volume. Takes effect on next replay load.");
            ui.end_row();
        });
        ui.add_space(8.0);
        ui.strong("Preview");
        egui::Grid::new("settings_audio_preview").num_columns(2).spacing([16.0, 6.0]).show(ui, |ui| {
            ui.label("Preview volume");
            pct(ui, &mut self.preview_volume, "Editor playback volume only; exports are unaffected. Applies on next play.");
            ui.end_row();
        });
    }
}
