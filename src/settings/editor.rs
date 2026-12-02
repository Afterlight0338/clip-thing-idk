use crate::project::{Length, Orientation, Transition};
use serde::{Deserialize, Serialize};

/// Clip-editing defaults: applied to new projects and at startup.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Editor {
    /// "Auto highlight" target length.
    pub highlight_len: Length,
    /// New project: transition between segments (None = per segment).
    pub default_transition: Option<Transition>,
    pub snap_cuts: bool,
    pub orientation: Orientation,
    pub camera_follow: bool,
    pub camera_smoothing: f32,
    pub camera_zoom: f32,
    /// Arrow-key seek step, seconds (Shift = one frame).
    pub seek_step_s: f64,
}

impl Default for Editor {
    fn default() -> Self {
        Self {
            highlight_len: Length::S30, default_transition: None, snap_cuts: true,
            orientation: Orientation::Vertical, camera_follow: false, camera_smoothing: 0.85, camera_zoom: 1.0,
            seek_step_s: 5.0,
        }
    }
}

impl Editor {
    pub fn ui(&mut self, ui: &mut egui::Ui) {
        ui.weak("Defaults for new projects (and the editor at startup).");
        egui::Grid::new("editor_settings").num_columns(2).spacing([12.0, 6.0]).show(ui, |ui| {
            ui.label("Auto highlight length");
            ui.horizontal(|ui| {
                let label = |l: Length| match l { Length::Custom(_) => "Custom".into(), l => format!("{}s", l.seconds().unwrap_or(0.0)) };
                egui::ComboBox::from_id_salt("ed_hl").selected_text(label(self.highlight_len)).show_ui(ui, |ui| {
                    for l in [Length::S15, Length::S30, Length::S60] { ui.selectable_value(&mut self.highlight_len, l, label(l)); }
                    if ui.selectable_label(matches!(self.highlight_len, Length::Custom(_)), "Custom").clicked() && !matches!(self.highlight_len, Length::Custom(_)) {
                        self.highlight_len = Length::Custom(45.0);
                    }
                });
                if let Length::Custom(s) = &mut self.highlight_len { ui.add(egui::DragValue::new(s).range(5.0..=600.0).suffix(" s")); }
            });
            ui.end_row();

            ui.label("Transition");
            egui::ComboBox::from_id_salt("ed_tr").selected_text(self.default_transition.map(|t| format!("{t:?}")).unwrap_or("Per segment".into())).show_ui(ui, |ui| {
                ui.selectable_value(&mut self.default_transition, None, "Per segment");
                for t in [Transition::Fade, Transition::Cut, Transition::Zoom, Transition::Flash, Transition::None] {
                    ui.selectable_value(&mut self.default_transition, Some(t), format!("{t:?}"));
                }
            });
            ui.end_row();

            ui.label("Snap cuts to beats");
            ui.checkbox(&mut self.snap_cuts, "");
            ui.end_row();

            ui.label("Orientation");
            ui.horizontal(|ui| {
                ui.selectable_value(&mut self.orientation, Orientation::Vertical, "Vertical 9:16");
                ui.selectable_value(&mut self.orientation, Orientation::Horizontal, "Horizontal 16:9");
            });
            ui.end_row();

            ui.label("Camera follows cursor");
            ui.checkbox(&mut self.camera_follow, "");
            ui.end_row();

            ui.label("Camera smoothing");
            ui.add(egui::Slider::new(&mut self.camera_smoothing, 0.0..=1.0));
            ui.end_row();

            ui.label("Camera zoom");
            ui.add(egui::Slider::new(&mut self.camera_zoom, 1.0..=3.0).suffix("×"));
            ui.end_row();

            ui.label("Arrow-key seek step");
            ui.add(egui::DragValue::new(&mut self.seek_step_s).range(0.1..=60.0).speed(0.1).suffix(" s"));
            ui.end_row();
        });
    }
}
