use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Cursor {
    pub show: bool,
    /// Multiplier on the cursor sprite / fallback dot.
    pub scale: f32,
    /// Grow/shrink the cursor with circle size (1.0 at CS4).
    pub scale_with_cs: bool,
    pub show_trail: bool,
    /// How far back the trail reaches, ms.
    pub trail_ms: f32,
    /// Multiplier on how many trail stamps are drawn.
    pub trail_density: f32,
    /// Multiplier on trail stamp size.
    pub trail_scale: f32,
    /// 1v1 cursor colours (P1, P2), sRGB.
    pub colors: [[u8; 3]; 2],
}

impl Default for Cursor {
    fn default() -> Self {
        Self {
            show: true,
            scale: 1.0,
            scale_with_cs: false,
            show_trail: true,
            trail_ms: 150.0,
            trail_density: 1.0,
            trail_scale: 1.0,
            colors: [[255, 102, 170], [90, 200, 255]],
        }
    }
}

impl Cursor {
    pub fn ui(&mut self, ui: &mut egui::Ui) {
        ui.checkbox(&mut self.show, "Show cursor");
        ui.add(egui::Slider::new(&mut self.scale, 0.25..=3.0).text("Cursor scale"));
        ui.checkbox(&mut self.scale_with_cs, "Scale cursor with circle size");
        ui.separator();
        ui.checkbox(&mut self.show_trail, "Show trail");
        ui.add_enabled_ui(self.show_trail, |ui| {
            ui.add(egui::Slider::new(&mut self.trail_ms, 20.0..=600.0).text("Trail length (ms)"));
            ui.add(egui::Slider::new(&mut self.trail_density, 0.25..=4.0).text("Trail density"));
            ui.add(egui::Slider::new(&mut self.trail_scale, 0.25..=3.0).text("Trail scale"));
        });
        ui.separator();
        ui.label("1v1 cursor colours");
        for (i, c) in self.colors.iter_mut().enumerate() {
            ui.horizontal(|ui| {
                ui.color_edit_button_srgb(c);
                ui.label(format!("Player {}", i + 1));
            });
        }
    }
}
