use serde::{Deserialize, Serialize};

/// One HUD element: `show` seeds new projects' HUD toggles; scale/opacity apply at render time.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Element {
    pub show: bool,
    pub scale: f32,
    pub opacity: f32,
}
impl Default for Element {
    fn default() -> Self { Element { show: true, scale: 1.0, opacity: 1.0 } }
}
impl Element {
    fn hidden() -> Self { Element { show: false, ..Default::default() } }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Hud {
    pub combo: Element,
    pub score: Element,
    pub accuracy: Element,
    pub pp: Element,
    pub key_overlay: Element,
    pub hit_error_meter: Element,
    /// 1v1 tournament score bar.
    pub score_bar: Element,
    /// Lazer `.osr` files only encode Left/Right button bits (M1/M2); display and count them as K1/K2.
    pub lazer_presses_as_keys: bool,
    /// Map title / stars / mods line at the top during gameplay (the cards already show it).
    pub map_info: bool,
}
impl Default for Hud {
    fn default() -> Self {
        let e = Element::default();
        Hud {
            combo: e,
            score: e,
            accuracy: e,
            pp: e,
            key_overlay: e,
            hit_error_meter: Element::hidden(),
            score_bar: e,
            lazer_presses_as_keys: true,
            map_info: false,
        }
    }
}

impl Hud {
    pub fn ui(&mut self, ui: &mut egui::Ui) {
        ui.weak("Show = default for new projects (each project keeps its own toggles). Scale and opacity apply to every render.");
        ui.add_space(4.0);
        egui::Grid::new("hud_elements").num_columns(4).striped(true).spacing([12.0, 6.0]).show(ui, |ui| {
            for h in ["Element", "Show", "Scale", "Opacity"] { ui.strong(h); }
            ui.end_row();
            for (name, e) in [
                ("Combo", &mut self.combo), ("Score", &mut self.score), ("Accuracy", &mut self.accuracy), ("PP", &mut self.pp),
                ("Key overlay", &mut self.key_overlay), ("Hit error meter", &mut self.hit_error_meter), ("1v1 score bar", &mut self.score_bar),
            ] {
                ui.label(name);
                ui.checkbox(&mut e.show, "");
                ui.add(egui::Slider::new(&mut e.scale, 0.5..=2.0).fixed_decimals(2).suffix("x"));
                ui.add(egui::Slider::new(&mut e.opacity, 0.0..=1.0).fixed_decimals(2));
                ui.end_row();
            }
        });
        ui.add_space(8.0);
        ui.checkbox(&mut self.map_info, "Map info line during gameplay").on_hover_text("Title, stars and mods at the top while playing");
        ui.checkbox(&mut self.lazer_presses_as_keys, "Treat osu!lazer presses as K1/K2")
            .on_hover_text("osu!lazer replays only write M1/M2 bits without distinguishing keyboard vs mouse. Uncheck if you click with mouse in lazer.");
    }
}
