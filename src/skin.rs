//! Stable skin folder loading (hitcircle, overlay, approachcircle, cursor, numbers, slider, spinner, judgements...).
//! Owner: render agent (M6).
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// One uploaded skin sprite. `size` is in 1x skin pixels (@2x images are halved).
/// `blank` is true when the skin shipped a 1x1 transparent PNG to intentionally hide the element.
#[derive(Clone)]
pub struct Sprite {
    pub tex: egui::TextureHandle,
    pub size: egui::Vec2,
    pub blank: bool,
}

/// Sprites uploaded to one egui context, by file stem ("hitcircle", "default-3", ...).
#[derive(Default)]
pub struct SkinTextures {
    sprites: HashMap<String, Sprite>,
    anims: HashMap<String, Vec<Sprite>>,
}
impl SkinTextures {
    /// Returns the sprite if present in the skin (even if 1x1 blank).
    pub fn get(&self, name: &str) -> Option<&Sprite> { self.sprites.get(name) }
    /// Returns the sprite only if present AND not a 1x1 blank placeholder.
    pub fn visible(&self, name: &str) -> Option<&Sprite> { self.sprites.get(name).filter(|s| !s.blank) }
    /// Returns animation frames (length >= 1) if present in the skin.
    pub fn frames(&self, name: &str) -> Option<&[Sprite]> { self.anims.get(name).map(Vec::as_slice) }
}

struct DecodedImg {
    img: egui::ColorImage,
    hd: bool,
    blank: bool,
}

pub struct Skin {
    pub dir: PathBuf,
    pub name: String,
    pub version: f32,
    pub animation_framerate: f32,
    pub combo_colors: Vec<[u8; 3]>,
    pub slider_border: Option<[u8; 3]>,
    pub slider_track: Option<[u8; 3]>,
    pub slider_ball: Option<[u8; 3]>,
    pub spinner_approach_circle: Option<[u8; 3]>,
    pub allow_slider_ball_tint: bool,
    pub slider_ball_flip: bool,
    pub hitcircle_overlay_above_number: bool,
    pub cursor_centre: bool,
    pub cursor_expand: bool,
    pub cursor_rotate: bool,
    pub hitcircle_overlap: f32,
    /// skin.ini [Fonts] ScoreOverlap / ComboOverlap (1x px).
    pub score_overlap: f32,
    pub combo_overlap: f32,
    /// Decoded single sprites, uploaded lazily per context by `textures`.
    images: Vec<(String, DecodedImg)>,
    /// Decoded frame sequences ("sliderb", "sliderfollowcircle", "hit0", "hit50", "hit100").
    anims: Vec<(String, Vec<DecodedImg>)>,
}

const SPRITES: &[&str] = &[
    "hitcircle", "hitcircleoverlay", "approachcircle",
    "sliderstartcircle", "sliderstartcircleoverlay",
    "reversearrow", "sliderscorepoint", "sliderb-nd", "sliderb-spec",
    "lighting",
    "cursor", "cursormiddle", "cursortrail", "cursor-ripple",
    "spinner-background", "spinner-circle", "spinner-metre",
    "spinner-top", "spinner-bottom", "spinner-middle", "spinner-middle2", "spinner-glow",
    "spinner-approachcircle", "spinner-clear", "spinner-spin", "spinner-rpm",
];
/// Animated sprite groups: (key, separator between stem and frame index).
const ANIMS: &[(&str, &str)] = &[
    ("sliderb", ""),
    ("sliderfollowcircle", "-"),
    ("hit0", "-"),
    ("hit50", "-"),
    ("hit100", "-"),
];
/// Font sprite suffixes: `<prefix>-0..9`, then the punctuation the score/combo fonts have.
const FONT_CHARS: [&str; 14] = ["0", "1", "2", "3", "4", "5", "6", "7", "8", "9", "comma", "dot", "percent", "x"];

impl Skin {
    pub fn load(dir: &Path) -> anyhow::Result<Skin> {
        // Recursive case-insensitive map of relative path (using '/') -> real path (covers HitCirclePrefix subfolders).
        let mut files = HashMap::new();
        collect_files(dir, "", 3, &mut files);
        let mut skin = Skin {
            dir: dir.to_path_buf(),
            name: dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
            version: 1.0,
            animation_framerate: -1.0,
            combo_colors: vec![],
            slider_border: None,
            slider_track: None,
            slider_ball: None,
            spinner_approach_circle: None,
            allow_slider_ball_tint: false,
            slider_ball_flip: false,
            hitcircle_overlay_above_number: true,
            cursor_centre: true,
            cursor_expand: true,
            cursor_rotate: true,
            hitcircle_overlap: -2.0,
            score_overlap: 0.0,
            combo_overlap: 0.0,
            images: vec![],
            anims: vec![],
        };
        // font sets: our stem -> skin.ini prefix (HitCirclePrefix, ScorePrefix, ComboPrefix)
        let mut fonts = [("default", "default".to_string()), ("score", "score".to_string()), ("combo", "score".to_string())];
        if let Some(ini) = files.get("skin.ini").and_then(|p| std::fs::read(p).ok()) {
            let ini = String::from_utf8_lossy(&ini);
            let ini = ini.strip_prefix('\u{feff}').unwrap_or(&ini);
            let mut combos: Vec<(u32, [u8; 3])> = vec![];
            let mut section = "";
            for raw_line in ini.lines() {
                let line = raw_line.split("//").next().unwrap_or("").trim();
                if line.is_empty() { continue; }
                if let Some(sec) = line.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
                    section = sec.trim();
                    continue;
                }
                if !matches!(section, "" | "General" | "Colours" | "Fonts") { continue; }
                let Some((k, v)) = line.split_once(':') else { continue };
                let (k, v) = (k.trim(), v.trim());
                match k {
                    "Name" => skin.name = v.to_string(),
                    "Version" => {
                        skin.version = if v.eq_ignore_ascii_case("latest") { 2.7 } else { v.parse().unwrap_or(1.0) };
                    }
                    "AnimationFramerate" => skin.animation_framerate = v.parse().unwrap_or(-1.0),
                    "AllowSliderBallTint" => if let Some(b) = parse_bool(v) { skin.allow_slider_ball_tint = b; },
                    "SliderBallFlip" => if let Some(b) = parse_bool(v) { skin.slider_ball_flip = b; },
                    "HitCircleOverlayAboveNumber" | "HitCircleOverlayAboveNumer" => {
                        if let Some(b) = parse_bool(v) { skin.hitcircle_overlay_above_number = b; }
                    }
                    "CursorCentre" => if let Some(b) = parse_bool(v) { skin.cursor_centre = b; },
                    "CursorExpand" => if let Some(b) = parse_bool(v) { skin.cursor_expand = b; },
                    "CursorRotate" => if let Some(b) = parse_bool(v) { skin.cursor_rotate = b; },
                    "SliderBorder" => skin.slider_border = parse_rgb(v),
                    "SliderTrackOverride" => skin.slider_track = parse_rgb(v),
                    "SliderBall" => skin.slider_ball = parse_rgb(v),
                    "SpinnerApproachCircle" => skin.spinner_approach_circle = parse_rgb(v),
                    "HitCircleOverlap" => skin.hitcircle_overlap = v.parse().unwrap_or(-2.0),
                    "ScoreOverlap" => skin.score_overlap = v.parse().unwrap_or(0.0),
                    "ComboOverlap" => skin.combo_overlap = v.parse().unwrap_or(0.0),
                    "HitCirclePrefix" => fonts[0].1 = v.replace('\\', "/").to_lowercase(),
                    "ScorePrefix" => fonts[1].1 = v.replace('\\', "/").to_lowercase(),
                    "ComboPrefix" => fonts[2].1 = v.replace('\\', "/").to_lowercase(),
                    _ if k.starts_with("Combo") && section == "Colours" => {
                        if let (Ok(n), Some(c)) = (k[5..].parse(), parse_rgb(v)) { combos.push((n, c)); }
                    }
                    _ => {}
                }
            }
            combos.sort_by_key(|c| c.0);
            skin.combo_colors = combos.into_iter().map(|c| c.1).collect();
        }
        // numbers may live under a prefix (e.g. "Assets/default/default")
        for (stem, prefix) in &fonts {
            let chars = if *stem == "default" { &FONT_CHARS[..10] } else { &FONT_CHARS[..] };
            for c in chars {
                if let Some(img) = load_sprite(&files, &format!("{prefix}-{c}")) {
                    skin.images.push((format!("{stem}-{c}"), img));
                }
            }
        }
        // animated sprites (sliderb, sliderfollowcircle, hit0/50/100)
        for &(name, dash) in ANIMS {
            if let Some(frames) = load_frames(&files, name, dash) {
                skin.anims.push((name.to_string(), frames));
            }
        }
        for &name in SPRITES {
            if let Some(img) = load_sprite(&files, name) {
                skin.images.push((name.to_string(), img));
            }
        }
        // a partial digit set is useless
        for stem in ["default", "score", "combo"] {
            if (0..10).any(|n| !skin.images.iter().any(|i| i.0 == format!("{stem}-{n}"))) {
                skin.images.retain(|i| !i.0.starts_with(&format!("{stem}-")));
            }
        }
        Ok(skin)
    }

    /// Milliseconds per animation frame (respecting `AnimationFramerate` when set).
    pub fn frame_ms(&self, frame_count: usize) -> f64 {
        if self.animation_framerate > 0.0 {
            1000.0 / self.animation_framerate as f64
        } else {
            1000.0 / frame_count.max(1) as f64
        }
    }

    /// Sprites uploaded to `ctx` (done once per context, cached in the context's memory).
    pub fn textures(&self, ctx: &egui::Context) -> Arc<SkinTextures> {
        let id = egui::Id::new(("skin", &self.dir));
        if let Some(t) = ctx.data(|d| d.get_temp::<Arc<SkinTextures>>(id)) { return t; }
        let upload = |label: String, d: &DecodedImg| -> Sprite {
            let tex = ctx.load_texture(label, d.img.clone(), egui::TextureOptions::LINEAR);
            let k = if d.hd { 0.5 } else { 1.0 };
            Sprite { tex, size: egui::vec2(d.img.size[0] as f32, d.img.size[1] as f32) * k, blank: d.blank }
        };
        let sprites = self.images.iter().map(|(name, d)| (name.clone(), upload(format!("skin/{name}"), d))).collect();
        let anims = self.anims.iter().map(|(name, frames)| {
            let v = frames.iter().enumerate().map(|(i, d)| upload(format!("skin/{name}/{i}"), d)).collect();
            (name.clone(), v)
        }).collect();
        let t = Arc::new(SkinTextures { sprites, anims });
        ctx.data_mut(|d| d.insert_temp(id, t.clone()));
        t
    }
}

fn collect_files(dir: &Path, prefix: &str, depth: usize, out: &mut HashMap<String, PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for entry in rd.flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().to_lowercase();
        let key = if prefix.is_empty() { name } else { format!("{prefix}/{name}") };
        if path.is_dir() {
            if depth > 0 { collect_files(&path, &key, depth - 1, out); }
        } else if key.ends_with(".png") || key == "skin.ini" {
            out.insert(key, path);
        }
    }
}

fn parse_bool(v: &str) -> Option<bool> {
    if v.eq_ignore_ascii_case("true") { Some(true) }
    else if v.eq_ignore_ascii_case("false") { Some(false) }
    else { v.parse::<i32>().ok().map(|n| n != 0) }
}

fn parse_rgb(v: &str) -> Option<[u8; 3]> {
    let p: Vec<u8> = v.split(',').filter_map(|x| x.trim().parse().ok()).collect();
    (p.len() >= 3).then(|| [p[0], p[1], p[2]])
}

/// `name@2x.png` preferred, then `name.png`. Path may contain '/' (HitCirclePrefix).
fn load_sprite(files: &HashMap<String, PathBuf>, name: &str) -> Option<DecodedImg> {
    let stem = name.trim_start_matches('/');
    for (suffix, hd) in [("@2x.png", true), (".png", false)] {
        let key = format!("{stem}{suffix}");
        let Some(path) = files.get(&key) else { continue };
        let Ok(img) = image::open(path) else { continue };
        let img = img.to_rgba8();
        let blank = img.width() <= 1 && img.height() <= 1 && img.pixels().all(|p| p[3] == 0);
        let size = [img.width() as usize, img.height() as usize];
        return Some(DecodedImg {
            img: egui::ColorImage::from_rgba_unmultiplied(size, img.as_raw()),
            hd,
            blank,
        });
    }
    None
}

/// Loads `name{dash}0`, `name{dash}1`, ... if present (and non-blank), else static `name`.
fn load_frames(files: &HashMap<String, PathBuf>, name: &str, dash: &str) -> Option<Vec<DecodedImg>> {
    if let Some(first) = load_sprite(files, &format!("{name}{dash}0")) {
        if !first.blank {
            let mut frames = vec![first];
            for i in 1..120 {
                let Some(f) = load_sprite(files, &format!("{name}{dash}{i}")) else { break };
                frames.push(f);
            }
            return Some(frames);
        }
        // numbered frame 0 exists as 1x1 blank -> keep as blank unless static is non-blank
        if let Some(st) = load_sprite(files, name).filter(|s| !s.blank) {
            return Some(vec![st]);
        }
        return Some(vec![first]);
    }
    load_sprite(files, name).map(|s| vec![s])
}

/// Skin folder currently selected in stable (`Skin =` in `osu!.<user>.cfg`).
pub fn current_stable_skin() -> Option<PathBuf> {
    for root in [crate::data::stable::stable_dir().as_path()] {
        if !root.is_dir() { continue; }
        // several users' cfgs can exist: the most recently written one is the active user
        let Some(cfg) = std::fs::read_dir(root).ok().into_iter().flatten().flatten()
            .filter(|e| { let n = e.file_name().to_string_lossy().into_owned(); n.starts_with("osu!.") && n.ends_with(".cfg") && n != "osu!.cfg" })
            .max_by_key(|e| e.metadata().and_then(|m| m.modified()).ok())
        else { continue };
        let Ok(raw) = std::fs::read(cfg.path()) else { continue };
        let text = String::from_utf8_lossy(&raw);
        let Some(skin) = text.lines().find_map(|l| {
            let (k, v) = l.split_once('=')?;
            (k.trim() == "Skin").then(|| v.trim().to_string())
        }) else { continue };
        let dir = root.join("Skins").join(&skin);
        if dir.is_dir() { return Some(dir); }
    }
    None
}

#[cfg(test)]
mod tests {
    #[test]
    fn loads_current_stable_skin() {
        let Some(dir) = super::current_stable_skin() else { eprintln!("no stable skin, skipped"); return };
        let s = super::Skin::load(&dir).unwrap();
        eprintln!("skin {:?}: {} sprites, {} anims, combos {:?}", s.name, s.images.len(), s.anims.len(), s.combo_colors);
        assert!(!s.images.is_empty());
    }

    #[test]
    fn parses_skin_ini_quirks_and_subfolders() {
        let dir = std::env::temp_dir().join(format!("clip_skin_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("Assets/Default")).unwrap();
        std::fs::write(
            dir.join("skin.ini"),
            "\u{feff}[General]\nName: TestSkin\nVersion: latest\nAllowSliderBallTint: 1\nHitCircleOverlayAboveNumer: 0\nCursorExpand: 0\nCursorRotate: 0\n[Colours]\n//Combo1: 1, 2, 3\nCombo2: 10, 20, 30\nCombo1: 100, 150, 200\nSliderBorder: 80, 80, 80\nSliderTrackOverride: 0, 0, 0\n[Fonts]\nHitCirclePrefix: Assets\\Default\\default\nHitCircleOverlap: 15\n[Mania]\nKeys: 4\nCombo1: 255, 0, 0\n",
        ).unwrap();
        // Write a 2x2 non-blank hitcircle and a 1x1 transparent hitcircleoverlay
        let mut solid = image::RgbaImage::new(2, 2);
        for p in solid.pixels_mut() { *p = image::Rgba([255, 255, 255, 255]); }
        solid.save(dir.join("hitcircle.png")).unwrap();
        let blank = image::RgbaImage::from_pixel(1, 1, image::Rgba([0, 0, 0, 0]));
        blank.save(dir.join("hitcircleoverlay.png")).unwrap();
        for n in 0..10 {
            solid.save(dir.join(format!("Assets/Default/default-{n}@2x.png"))).unwrap();
        }
        let s = super::Skin::load(&dir).unwrap();
        assert_eq!(s.name, "TestSkin");
        assert!((s.version - 2.7).abs() < 1e-4);
        assert!(s.allow_slider_ball_tint);
        assert!(!s.hitcircle_overlay_above_number);
        assert!(!s.cursor_expand);
        assert!(!s.cursor_rotate);
        assert_eq!(s.combo_colors, vec![[100, 150, 200], [10, 20, 30]]);
        assert_eq!(s.slider_border, Some([80, 80, 80]));
        assert_eq!(s.slider_track, Some([0, 0, 0]));
        assert_eq!(s.hitcircle_overlap, 15.0);
        // Case-insensitive subfolder default-0..9 loaded and 1x1 blank overlay preserved as blank
        assert!(s.images.iter().any(|(k, d)| k == "default-0" && d.hd && !d.blank));
        assert!(s.images.iter().any(|(k, d)| k == "hitcircleoverlay" && d.blank));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
