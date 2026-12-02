use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Cards {
    /// New projects start with the intro / results card on.
    pub intro: bool,
    pub outro: bool,
    /// Card lengths in ms; 0 = the template's own length.
    pub intro_ms: f64,
    pub outro_ms: f64,
    /// Template id new projects start with; None = Auto (by mode).
    pub default_template: Option<String>,
    /// Draw the player picture / initials on cards.
    pub show_avatar: bool,
}

impl Default for Cards {
    fn default() -> Self {
        Self { intro: true, outro: true, intro_ms: 0.0, outro_ms: 0.0, default_template: None, show_avatar: true }
    }
}

impl Cards {
    pub fn ui(&mut self, ui: &mut egui::Ui) {
        ui.checkbox(&mut self.intro, "Intro card on for new projects");
        ui.checkbox(&mut self.outro, "Results (outro) card on for new projects");
        for (label, v) in [("Intro length", &mut self.intro_ms), ("Outro length", &mut self.outro_ms)] {
            ui.horizontal(|ui| {
                ui.label(label);
                ui.add(egui::DragValue::new(v).range(0.0..=20000.0).speed(50.0).suffix(" ms"));
                if *v == 0.0 { ui.weak("(template default)"); }
            });
        }
        let templates = crate::cards::builtin_templates();
        let name = |id: &Option<String>| id.as_ref()
            .map(|id| templates.iter().find(|t| &t.id == id).map(|t| t.name.clone()).unwrap_or_else(|| id.clone()))
            .unwrap_or_else(|| "Auto".into());
        ui.horizontal(|ui| {
            ui.label("Default template");
            egui::ComboBox::from_id_salt("settings_cards_template").selected_text(name(&self.default_template)).show_ui(ui, |ui| {
                ui.selectable_value(&mut self.default_template, None, "Auto");
                for t in &templates { ui.selectable_value(&mut self.default_template, Some(t.id.clone()), &t.name); }
            });
        });
        ui.checkbox(&mut self.show_avatar, "Show player picture / initials");
    }
}
