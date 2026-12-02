//! Project = everything the user chose. Saved as JSON. Rule: `None` / `locked: false` means
//! "auto fills this in"; a manual edit sets it and auto never overwrites it.
use crate::export::ExportSettings;
use crate::render::HudOptions;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum Mode { #[default] Solo, Versus }

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum Orientation { #[default] Vertical, Horizontal }

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum VersusView { Overlay, #[default] Split }

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum Length { S15, S30, S60, Full, Custom(f64) }
impl Length {
    /// Target gameplay seconds (None = full play).
    pub fn seconds(self) -> Option<f64> {
        match self { Length::S15 => Some(15.0), Length::S30 => Some(30.0), Length::S60 => Some(60.0), Length::Full => None, Length::Custom(s) => Some(s) }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum Transition { Cut, #[default] Fade, Zoom, Flash, None }

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Segment {
    /// Map time ms.
    pub start: f64,
    pub end: f64,
    /// Transition INTO this segment (ignored on the first).
    pub transition: Transition,
    /// Locked segments are kept when auto re-picks highlights.
    pub locked: bool,
    /// Why auto picked it ("combo 500", "FC", "stream"...), shown on the timeline.
    pub label: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CamKey {
    /// Map time ms.
    pub t: f64,
    pub center: [f32; 2],
    pub zoom: f32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct CameraSettings {
    /// Auto-follow the cursor (vertical only). Keyframes override when present.
    pub follow: bool,
    /// 0 = raw cursor, 1 = very smooth.
    pub smoothing: f32,
    pub zoom: f32,
    pub punch_in: bool,
    pub keys: Vec<CamKey>,
}
impl Default for CameraSettings {
    // Static full-playfield view by default; following the cursor is opt-in.
    fn default() -> Self {
        let e = crate::settings::current().editor;
        Self { follow: e.camera_follow, smoothing: e.camera_smoothing, zoom: e.camera_zoom, punch_in: false, keys: vec![] }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Caption {
    /// Video time ms.
    pub t: f64,
    pub dur: f64,
    pub text: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Texts {
    /// None = auto from text templates.
    pub title: Option<String>,
    pub description: Option<String>,
    /// Which auto variant to use.
    pub variant: usize,
    /// None = auto captions.
    pub captions: Option<Vec<Caption>>,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Thumbnail {
    /// Map time of the frame. None = top highlight.
    pub time: Option<f64>,
    pub text: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct AudioSettings {
    pub music: f32,
    pub hitsounds: f32,
    pub hitsounds_on: bool,
    pub fade_ms: f64,
}
impl Default for AudioSettings {
    fn default() -> Self {
        let a = crate::settings::current().audio;
        Self { music: a.music_volume, hitsounds: a.hitsound_volume, hitsounds_on: a.hitsounds_on, fade_ms: a.fade_ms }
    }
}

/// Template element overrides: element id -> props. Empty = template defaults.
#[derive(Clone, Debug, Serialize, Deserialize, Default)]
pub struct ElementOverride {
    pub id: String,
    pub hidden: bool,
    pub pos: Option<[f32; 2]>,
    pub scale: Option<f32>,
    pub color: Option<[u8; 4]>,
    pub text: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Project {
    pub version: u32,
    pub replay: PathBuf,
    /// Manual map (.osu) when lookup fails.
    pub map_override: Option<PathBuf>,
    pub mode: Mode,
    pub opponent: Option<PathBuf>,
    pub versus_view: VersusView,
    pub orientation: Orientation,
    /// None = auto (picked from mode + orientation).
    pub template: Option<String>,
    pub overrides: Vec<ElementOverride>,
    /// None = auto suggested.
    pub length: Option<Length>,
    pub segments: Vec<Segment>,
    /// true once the user edited segments by hand; auto only refills unlocked ones then.
    pub segments_manual: bool,
    pub snap_cuts: bool,
    /// None = per-template default per cut.
    pub default_transition: Option<Transition>,
    pub camera: CameraSettings,
    pub texts: Texts,
    pub thumbnail: Thumbnail,
    /// None = the skin currently set in stable/lazer; Some("") = built-in plain style.
    pub skin: Option<PathBuf>,
    /// 1v1 opponent's skin: None = same as player 1; Some("") = built-in; else a skin folder.
    /// Split view uses it for the opponent's half; overlay shares player 1's.
    pub opp_skin: Option<PathBuf>,
    pub hud: HudOptions,
    pub export: Option<ExportSettings>,
    pub audio: AudioSettings,
    pub intro: bool,
    pub outro: bool,
}

impl Default for Project {
    fn default() -> Self {
        let s = crate::settings::current();
        let (cards, e) = (s.cards, s.editor);
        Self {
            version: 1, replay: PathBuf::new(), map_override: None, mode: Mode::Solo, opponent: None,
            versus_view: VersusView::Split, orientation: e.orientation, template: cards.default_template,
            overrides: vec![], length: None, segments: vec![], segments_manual: false, snap_cuts: e.snap_cuts,
            default_transition: e.default_transition, camera: CameraSettings::default(), texts: Texts::default(),
            thumbnail: Thumbnail::default(), skin: s.skin.default_skin, opp_skin: None, hud: HudOptions::default(), export: None,
            audio: AudioSettings::default(), intro: cards.intro, outro: cards.outro,
        }
    }
}

impl Project {
    pub fn save(&self, path: &std::path::Path) -> anyhow::Result<()> {
        std::fs::write(path, serde_json::to_string_pretty(self)?)?;
        Ok(())
    }
    pub fn load(path: &std::path::Path) -> anyhow::Result<Project> {
        Ok(serde_json::from_str(&std::fs::read_to_string(path)?)?)
    }
    pub fn export_settings(&self) -> ExportSettings {
        self.export.clone().unwrap_or_else(|| match self.orientation {
            Orientation::Vertical => ExportSettings::vertical(),
            Orientation::Horizontal => ExportSettings::horizontal(),
        })
    }
}
