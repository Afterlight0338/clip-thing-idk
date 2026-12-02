use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Appearance {
    /// Custom UI & export regular font (.ttf / .otf). None = egui built-in default.
    pub ui_font: Option<PathBuf>,
    /// Optional bold font (.ttf / .otf) for headings and bold text. Falls back to regular.
    pub ui_font_bold: Option<PathBuf>,
    /// Global UI scale factor (1.0 = default).
    pub ui_scale: f32,
}

impl Default for Appearance {
    fn default() -> Self {
        Self { ui_font: None, ui_font_bold: None, ui_scale: 1.0 }
    }
}

fn font_row(ui: &mut egui::Ui, label: &str, hint: &str, placeholder: &str, path: &mut Option<PathBuf>) {
    ui.label(label).on_hover_text(hint);
    ui.horizontal(|ui| {
        let mut s = path.as_ref().map(|p| p.display().to_string()).unwrap_or_default();
        if ui.add(egui::TextEdit::singleline(&mut s).hint_text(placeholder).desired_width(260.0)).changed() {
            *path = (!s.trim().is_empty()).then(|| PathBuf::from(s.trim()));
        }
        if ui.button("Browse…").clicked() {
            let mut dlg = rfd::FileDialog::new().add_filter("Font", &["ttf", "otf"]);
            if let Some(dir) = path.as_deref().and_then(|p| p.parent()).filter(|d| d.is_dir()) {
                dlg = dlg.set_directory(dir);
            }
            if let Some(p) = dlg.pick_file() { *path = Some(p); }
        }
        if path.is_some() && ui.button("Clear").on_hover_text("Back to default font").clicked() {
            *path = None;
        }
    });
    ui.end_row();
}

impl Appearance {
    pub fn ui(&mut self, ui: &mut egui::Ui) {
        ui.vertical(|ui| {
            ui.heading("Fonts");
            ui.weak("Used for the app interface and exported video cards/HUD. Leave empty for the built-in font.");
            ui.add_space(4.0);
            egui::Grid::new("appearance_fonts").num_columns(2).spacing([12.0, 8.0]).show(ui, |ui| {
                font_row(
                    ui,
                    "Regular font",
                    "Primary .ttf or .otf font. Built-in fonts stay as fallback for missing glyphs and symbols.",
                    "default (built-in)",
                    &mut self.ui_font,
                );
                font_row(
                    ui,
                    "Bold font",
                    "Optional bold .ttf or .otf font for headings. Falls back to the regular font.",
                    "same as regular",
                    &mut self.ui_font_bold,
                );
            });
            for (kind, p) in [("Regular font", &self.ui_font), ("Bold font", &self.ui_font_bold)] {
                if let Some(path) = p {
                    if !path.is_file() {
                        ui.colored_label(ui.visuals().warn_fg_color, format!("{kind} not found: {}", path.display()));
                    }
                }
            }

            ui.add_space(10.0);
            ui.heading("Interface");
            egui::Grid::new("appearance_scale").num_columns(2).spacing([12.0, 8.0]).show(ui, |ui| {
                ui.label("UI scale").on_hover_text("Scale the whole interface. Applied when you release the slider.");
                ui.horizontal(|ui| {
                    // Keep a drag draft so rescaling the window doesn't move the slider under the cursor mid-drag.
                    let id = ui.id().with("ui_scale_draft");
                    let mut draft = ui.data(|d| d.get_temp::<f32>(id)).unwrap_or(self.ui_scale);
                    let resp = ui.add(
                        egui::Slider::new(&mut draft, 0.75..=2.0)
                            .step_by(0.05)
                            .fixed_decimals(2)
                            .suffix("×")
                            .update_while_editing(false),
                    );
                    if resp.dragged() {
                        ui.data_mut(|d| d.insert_temp(id, draft));
                    } else {
                        if resp.changed() || resp.drag_stopped() {
                            self.ui_scale = (draft * 20.0).round() / 20.0;
                        }
                        ui.data_mut(|d| d.remove::<f32>(id));
                    }
                    if (self.ui_scale - 1.0).abs() > 1e-3 && ui.small_button("1.00×").on_hover_text("Reset scale").clicked() {
                        self.ui_scale = 1.0;
                    }
                });
                ui.end_row();
            });
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_scale_on_partial_json() {
        let a: Appearance = serde_json::from_str("{}").unwrap();
        assert_eq!(a, Appearance::default());
        assert_eq!(a.ui_scale, 1.0);
        assert!(a.ui_font.is_none());
        assert!(a.ui_font_bold.is_none());
    }
}
