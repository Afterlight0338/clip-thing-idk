use serde::{Deserialize, Serialize};

/// Stateless visual effects applied in `render::draw` (preview and export).
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Effects {
    /// Master switch: off = no effects at all (render with `active()`).
    pub enabled: bool,
    /// Draw the Flashlight mod's darkness on FL replays (off = show the whole playfield).
    pub flashlight: bool,
    /// Soft combo-coloured additive glow on hit circle / slider head hits.
    pub hit_lighting: bool,
    pub hit_lighting_intensity: f32,
    /// Deterministic sparks flying out from 300/100 hits.
    pub hit_particles: bool,
    pub hit_particles_intensity: f32,
    /// Expanding ring at the cursor on each key press.
    pub cursor_ripples: bool,
    pub cursor_ripples_intensity: f32,
    /// Background brighten and playfield border/HUD accent pulse on beats during kiai.
    pub kiai_pulse: bool,
    pub kiai_pulse_intensity: f32,
    /// Accent flash and scale pop on the combo counter at every 100 combo.
    pub combo_milestone: bool,
    pub combo_milestone_intensity: f32,
    /// Short red edge vignette pulse on a miss.
    pub miss_vignette: bool,
    pub miss_vignette_intensity: f32,
}

impl Default for Effects {
    fn default() -> Self {
        Self {
            enabled: true,
            flashlight: true,
            hit_lighting: true,
            hit_lighting_intensity: 1.0,
            hit_particles: true,
            hit_particles_intensity: 0.5,
            cursor_ripples: true,
            cursor_ripples_intensity: 1.0,
            kiai_pulse: true,
            kiai_pulse_intensity: 1.0,
            combo_milestone: true,
            combo_milestone_intensity: 1.0,
            miss_vignette: true,
            miss_vignette_intensity: 0.6,
        }
    }
}

impl Effects {
    /// What the renderer should use: everything off when the master switch is off.
    pub fn active(self) -> Self {
        if self.enabled { self } else {
            Self { enabled: false, flashlight: self.flashlight, hit_lighting: false, hit_particles: false, cursor_ripples: false, kiai_pulse: false, combo_milestone: false, miss_vignette: false, ..self }
        }
    }

    pub fn ui(&mut self, ui: &mut egui::Ui) {
        ui.weak("Applied the same in the preview and the exported video.");
        ui.checkbox(&mut self.enabled, "Effects on").on_hover_text("Master switch for everything below");
        ui.checkbox(&mut self.flashlight, "Flashlight darkness on FL replays").on_hover_text("Off shows the whole playfield on FL plays");
        ui.add_space(4.0);
        let self_enabled = self.enabled;
        egui::Grid::new("vfx_effects").num_columns(3).striped(true).spacing([12.0, 6.0]).show(ui, |ui| {
            for h in ["Effect", "On", "Intensity"] { ui.strong(h); }
            ui.end_row();
            for (name, tip, on, val) in [
                (
                    "Hit lighting",
                    "Soft combo-coloured additive glow on hit circles and slider heads (~600 ms fade)",
                    &mut self.hit_lighting,
                    &mut self.hit_lighting_intensity,
                ),
                (
                    "Hit burst particles",
                    "Small deterministic sparks flying out from 300 and 100 hits (~400 ms fade)",
                    &mut self.hit_particles,
                    &mut self.hit_particles_intensity,
                ),
                (
                    "Cursor ripples",
                    "Expanding ring at the cursor position on each key press",
                    &mut self.cursor_ripples,
                    &mut self.cursor_ripples_intensity,
                ),
                (
                    "Kiai glow",
                    "Gently lifts the background and lights the playfield border during kiai (no strobing)",
                    &mut self.kiai_pulse,
                    &mut self.kiai_pulse_intensity,
                ),
                (
                    "Combo milestone flash",
                    "Brief accent flash and scale pop on the combo counter at every 100 combo",
                    &mut self.combo_milestone,
                    &mut self.combo_milestone_intensity,
                ),
                (
                    "Miss vignette",
                    "Short red vignette pulse around the frame edges on a miss",
                    &mut self.miss_vignette,
                    &mut self.miss_vignette_intensity,
                ),
            ] {
                ui.label(name).on_hover_text(tip);
                ui.add_enabled(self_enabled, egui::Checkbox::without_text(on)).on_hover_text(tip);
                ui.add_enabled(self_enabled && *on, egui::Slider::new(val, 0.0..=2.0).fixed_decimals(2).suffix("x"))
                    .on_hover_text(tip);
                ui.end_row();
            }
        });
    }
}
