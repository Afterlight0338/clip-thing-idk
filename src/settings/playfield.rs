use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Playfield {
    /// Background dim, 0 = full bright, 1 = black.
    pub bg_dim: f32,
    /// Multiplies the fitted playfield size (on top of the camera zoom).
    pub scale: f32,
    /// osu!px kept visible around the 512x384 area when fitting it into the frame.
    pub margin: f32,
    /// Thin outline of the 512x384 playfield.
    pub border: bool,
    /// Split 1v1: one background across both halves, or a copy in each half.
    pub split_bg: SplitBg,
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub enum SplitBg { #[default] Extend, Duplicate }

impl Default for Playfield {
    fn default() -> Self { Playfield { bg_dim: 0.8, scale: 1.0, margin: 48.0, border: false, split_bg: SplitBg::Extend } }
}

impl Playfield {
    pub fn ui(&mut self, ui: &mut egui::Ui) {
        let mut dim = self.bg_dim * 100.0;
        if ui.add(egui::Slider::new(&mut dim, 0.0..=100.0).suffix("%").text("Background dim")).changed() { self.bg_dim = dim / 100.0; }
        ui.add(egui::Slider::new(&mut self.scale, 0.5..=2.0).text("Playfield scale"));
        ui.add(egui::Slider::new(&mut self.margin, 0.0..=128.0).suffix(" osu!px").text("Playfield margin"))
            .on_hover_text("Space kept around the 512x384 area (osu! uses 48)");
        ui.checkbox(&mut self.border, "Draw playfield border");
        ui.horizontal(|ui| {
            ui.label("Split 1v1 background");
            ui.selectable_value(&mut self.split_bg, SplitBg::Extend, "Extend").on_hover_text("One picture across both halves");
            ui.selectable_value(&mut self.split_bg, SplitBg::Duplicate, "Duplicate").on_hover_text("The picture repeated in each half");
        });
    }
}
