use serde::{Deserialize, Serialize};

/// How hit objects are drawn (read by render.rs each frame).
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Objects {
    pub approach_circles: bool,
    pub combo_numbers: bool,
    pub slider_follow_circle: bool,
    /// Slider bodies grow head -> tail as they appear.
    pub snaking_in: bool,
    /// Slider bodies shrink behind the ball on the last span.
    pub snaking_out: bool,
    /// Off = 300s are hidden (stable default).
    pub show_300: bool,
    pub judgement_scale: f32,
}

impl Default for Objects {
    fn default() -> Self {
        Self { approach_circles: true, combo_numbers: true, slider_follow_circle: true, snaking_in: true, snaking_out: false, show_300: false, judgement_scale: 1.0 }
    }
}

impl Objects {
    pub fn ui(&mut self, ui: &mut egui::Ui) {
        ui.heading("Circles");
        ui.checkbox(&mut self.approach_circles, "Approach circles");
        ui.checkbox(&mut self.combo_numbers, "Combo numbers");
        ui.heading("Sliders");
        ui.checkbox(&mut self.slider_follow_circle, "Follow circle");
        ui.checkbox(&mut self.snaking_in, "Snaking in");
        ui.checkbox(&mut self.snaking_out, "Snaking out");
        ui.heading("Judgements");
        ui.checkbox(&mut self.show_300, "Show 300s");
        ui.add(egui::Slider::new(&mut self.judgement_scale, 0.25..=2.0).text("Judgement scale"));
    }
}
