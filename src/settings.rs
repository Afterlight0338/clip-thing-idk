//! Global app settings (danser-style categories, scoped to what a clip tool needs).
//! Saved to ~/.config/clip-thing-idk/settings.json. Each category lives in its own file
//! and has `ui(&mut self, ui)`. Project-level choices still live in `Project`; these are
//! defaults for new projects plus renderer/app behaviour.
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

pub mod appearance;
pub mod effects;
pub mod general;
pub mod video;
pub mod audio;
pub mod hud;
pub mod skin;
pub mod cursor;
pub mod objects;
pub mod playfield;
pub mod cards;
pub mod editor;

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Settings {
    pub general: general::General,
    pub appearance: appearance::Appearance,
    pub effects: effects::Effects,
    pub video: video::Video,
    pub audio: audio::Audio,
    pub hud: hud::Hud,
    pub skin: skin::Skin,
    pub cursor: cursor::Cursor,
    pub objects: objects::Objects,
    pub playfield: playfield::Playfield,
    pub cards: cards::Cards,
    pub editor: editor::Editor,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Tab { #[default] General, Appearance, Video, Audio, Hud, Skin, Cursor, Objects, Effects, Playfield, Cards, Editor }
impl Tab {
    pub const ALL: [Tab; 12] = [Tab::General, Tab::Appearance, Tab::Video, Tab::Audio, Tab::Hud, Tab::Skin, Tab::Cursor, Tab::Objects, Tab::Effects, Tab::Playfield, Tab::Cards, Tab::Editor];
    pub fn name(self) -> &'static str {
        match self {
            Tab::General => "General", Tab::Appearance => "Appearance", Tab::Effects => "Effects", Tab::Video => "Video", Tab::Audio => "Audio", Tab::Hud => "HUD",
            Tab::Skin => "Skin", Tab::Cursor => "Cursor", Tab::Objects => "Objects", Tab::Playfield => "Playfield",
            Tab::Cards => "Cards", Tab::Editor => "Editor",
        }
    }
}

pub fn path() -> PathBuf {
    PathBuf::from(std::env::var("HOME").unwrap_or_default()).join(".config/clip-thing-idk/settings.json")
}

impl Settings {
    /// Missing/broken file = defaults (a broken file is left alone, not overwritten until the next save).
    pub fn load() -> Settings {
        std::fs::read_to_string(path()).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
    }
    pub fn save(&self) -> anyhow::Result<()> {
        let p = path();
        if let Some(d) = p.parent() { std::fs::create_dir_all(d)?; }
        std::fs::write(p, serde_json::to_string_pretty(self)?)?;
        Ok(())
    }

    /// Settings window body: category list on the left, the category on the right.
    /// Returns true when anything changed (caller saves).
    pub fn ui(&mut self, ui: &mut egui::Ui, tab: &mut Tab) -> bool {
        let before = self.clone();
        ui.horizontal_top(|ui| {
            ui.vertical(|ui| {
                ui.set_width(110.0);
                for t in Tab::ALL { if ui.selectable_label(*tab == t, t.name()).clicked() { *tab = t; } }
                ui.add_space(12.0);
                if ui.button("Reset tab").on_hover_text("Back to defaults for this category").clicked() { self.reset(*tab); }
            });
            ui.separator();
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| match tab {
                Tab::General => self.general.ui(ui),
                Tab::Appearance => self.appearance.ui(ui),
                Tab::Effects => self.effects.ui(ui),
                Tab::Video => self.video.ui(ui),
                Tab::Audio => self.audio.ui(ui),
                Tab::Hud => self.hud.ui(ui),
                Tab::Skin => self.skin.ui(ui),
                Tab::Cursor => self.cursor.ui(ui),
                Tab::Objects => self.objects.ui(ui),
                Tab::Playfield => self.playfield.ui(ui),
                Tab::Cards => self.cards.ui(ui),
                Tab::Editor => self.editor.ui(ui),
            });
        });
        *self != before
    }

    fn reset(&mut self, tab: Tab) {
        let d = Settings::default();
        match tab {
            Tab::General => self.general = d.general, Tab::Appearance => self.appearance = d.appearance, Tab::Effects => self.effects = d.effects, Tab::Video => self.video = d.video, Tab::Audio => self.audio = d.audio,
            Tab::Hud => self.hud = d.hud, Tab::Skin => self.skin = d.skin, Tab::Cursor => self.cursor = d.cursor,
            Tab::Objects => self.objects = d.objects, Tab::Playfield => self.playfield = d.playfield,
            Tab::Cards => self.cards = d.cards, Tab::Editor => self.editor = d.editor,
        }
    }
}

/// The settings every part of the app reads. Set once at startup and on each change.
static CURRENT: std::sync::RwLock<Option<Settings>> = std::sync::RwLock::new(None);
pub fn current() -> Settings {
    if let Some(s) = CURRENT.read().unwrap().clone() { return s; } // guard dropped here, before set()
    let s = Settings::load();
    set(s.clone());
    s
}
pub fn set(s: Settings) { *CURRENT.write().unwrap() = Some(s); }

#[cfg(test)]
mod tests {
    #[test]
    fn roundtrip_and_partial_json() {
        let s = super::Settings::default();
        let j = serde_json::to_string(&s).unwrap();
        assert_eq!(serde_json::from_str::<super::Settings>(&j).unwrap(), s);
        // Old/partial files still load.
        let p: super::Settings = serde_json::from_str("{\"audio\":{}}").unwrap();
        assert_eq!(p, s);
    }
}
