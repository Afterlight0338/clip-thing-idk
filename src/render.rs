//! Gameplay renderer: paints a frame with an egui Painter. The SAME function is used for the
//! live preview (painter from the UI) and export (painter from an offscreen egui context, see
//! `offscreen.rs`). Owner: render agent.
use crate::data::{Kind, Map, Replay, TickKind};
use crate::sim::{EventKind, Judgement, ObjState, SimResult};
use crate::skin::{SkinTextures, Sprite};
use egui::{Align2, Color32, FontId, Painter, Pos2, Rect, Shape, Stroke, Vec2, pos2, vec2};
use std::f32::consts::{PI, TAU};

pub struct PlayerView<'a> {
    pub replay: &'a Replay,
    pub sim: &'a SimResult,
    pub name: String,
    pub color: Color32,
}

#[derive(Clone, Copy, Debug)]
pub struct Camera {
    /// Centre of view in osu!px.
    pub center: Pos2,
    /// 1.0 = whole playfield fits the target rect.
    pub zoom: f32,
}
impl Default for Camera {
    fn default() -> Self { Camera { center: Pos2::new(256.0, 192.0), zoom: 1.0 } }
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct HudOptions {
    pub combo: bool,
    pub accuracy: bool,
    pub pp: bool,
    pub score: bool,
    pub hit_errors: bool,
    pub key_overlay: bool,
    /// 1v1 tournament bar at top.
    pub score_bar: bool,
    /// Combo counter in the top-right corner instead of bottom-left (bottom half of a split 1v1,
    /// so both halves' HUD hugs the divider). Not saved.
    #[serde(skip)]
    pub combo_top_right: bool,
}
impl Default for HudOptions {
    /// New projects take their toggles from Settings → HUD.
    fn default() -> Self {
        let h = crate::settings::current().hud;
        HudOptions { combo: h.combo.show, accuracy: h.accuracy.show, pp: h.pp.show, score: h.score.show, hit_errors: h.hit_error_meter.show, key_overlay: h.key_overlay.show, score_bar: h.score_bar.show, combo_top_right: false }
    }
}

pub struct Scene<'a> {
    pub map: &'a Map,
    /// 1 player (solo) or 2 (1v1 overlay: both cursors on one playfield).
    pub players: Vec<PlayerView<'a>>,
    /// Map time ms.
    pub time: f64,
    pub camera: Camera,
    pub hud: HudOptions,
    /// Background image texture (undimmed; `draw` dims it by `bg_dim`, 0 = full bright, 1 = black).
    pub bg: Option<egui::TextureId>,
    pub bg_dim: f32,
    pub skin: Option<&'a crate::skin::Skin>,
    /// Fill the rect black first. Off when the caller already painted a background (split 1v1 "extend").
    pub clear: bool,
}

/// osu!px -> screen mapping: the 512x384 playfield fits the rect like a 640x480 screen
/// (usual margins), then the camera centre/zoom is applied. Works for any rect aspect.
#[derive(Clone, Copy, Debug)]
pub struct Playfield {
    /// Screen px per osu!px.
    pub scale: f32,
    pub screen_center: Pos2,
    pub cam: Pos2,
}
impl Playfield {
    pub fn new(rect: Rect, camera: Camera) -> Playfield {
        // Fit the 512x384 playfield (+ a margin for circles at the edges) into the frame. At 16:9
        // this matches osu!'s own layout (playfield = 80% of the height); at 9:16 it fills the width
        // instead of shrinking a 640x480 "screen" and panning a camera around it.
        let ps = crate::settings::current().playfield; // margin + scale from Settings > Playfield
        let m = ps.margin.max(0.0);
        let scale = (rect.width() / (512.0 + 2.0 * m)).min(rect.height() / (384.0 + 2.0 * m)) * ps.scale.max(0.01) * camera.zoom.max(0.01);
        Playfield { scale, screen_center: rect.center(), cam: camera.center }
    }
    pub fn pos(&self, p: Pos2) -> Pos2 { self.screen_center + (p - self.cam) * self.scale }
    pub fn len(&self, l: f32) -> f32 { l * self.scale }
}

pub fn playfield_transform(rect: Rect, camera: Camera) -> impl Fn(Pos2) -> Pos2 {
    let pf = Playfield::new(rect, camera);
    move |p| pf.pos(p)
}

const PALETTE: [[u8; 3]; 4] = [[255, 112, 150], [96, 190, 255], [150, 235, 120], [255, 196, 80]];
const HIT_FADE_OUT: f64 = 240.0;
const MISS_FADE_OUT: f64 = 100.0;
/// osu! UI / cursor / spinner sprites are authored in 768p space vs 480p playfield space (480 / 768).
const UI_TO_OSU: f32 = 0.625;

/// Just the 1v1 tournament score bar across `rect` (split view draws each half with one player).
pub fn draw_score_bar(painter: &Painter, rect: Rect, scene: &Scene) {
    if scene.players.len() < 2 || !scene.hud.score_bar { return; }
    let p = painter.with_clip_rect(rect.intersect(painter.clip_rect()));
    let map = scene.map;
    let pf = Playfield::new(rect, scene.camera);
    let skin_tex = scene.skin.map(|s| s.textures(p.ctx()));
    let d = D {
        p: &p, pf, map, sim: scene.players[0].sim, t: scene.time, hd: false, replay: None, objs: crate::settings::current().objects, sk: skin_tex.as_deref(), skin: scene.skin, colors: vec![],
        r: pf.len(map.radius()), u: rect.width().min(rect.height()) / 1080.0,
    };
    d.hud_el(crate::settings::current().hud.score_bar, |d| d.score_bar(rect, scene, rect.top() + 28.0 * d.u));
}

/// Split 1v1 HUD over the whole frame: P1 (name, score, acc/pp) top-left of the top half, P2
/// bottom-right of the bottom half, and the score-difference meter on the divider. Numbers roll.
pub fn draw_split_hud(painter: &Painter, rect: Rect, divider_y: f32, scene: &Scene) {
    if scene.players.len() < 2 || !scene.hud.score_bar { return; }
    let p = painter.with_clip_rect(rect.intersect(painter.clip_rect()));
    let pf = Playfield::new(rect, scene.camera);
    let skin_tex = scene.skin.map(|s| s.textures(p.ctx()));
    let d = D {
        p: &p, pf, map: scene.map, sim: scene.players[0].sim, t: scene.time, hd: false, replay: None, objs: crate::settings::current().objects, sk: skin_tex.as_deref(), skin: scene.skin, colors: vec![],
        r: pf.len(scene.map.radius()), u: rect.width().min(rect.height()) / 1080.0,
    };
    d.hud_el(crate::settings::current().hud.score_bar, |d| d.split_hud(rect, divider_y, scene));
}

/// Paint the gameplay frame into `rect`.
pub fn draw(painter: &Painter, rect: Rect, scene: &Scene) {
    let p = painter.with_clip_rect(rect.intersect(painter.clip_rect()));
    if scene.clear { p.rect_filled(rect, 0.0, Color32::BLACK); }
    let vfx = crate::settings::current().effects.active();
    let (kiai_env, kiai_pulse) = vfx_kiai_state(scene.map, scene.time, vfx);
    if let Some(bg) = scene.bg {
        let bg_dim = vfx_kiai_bg_dim(scene.bg_dim, 0.7 * kiai_env + 0.3 * kiai_pulse, vfx);
        draw_bg(&p, rect, bg, bg_dim);
    }
    let empty = SimResult::default();
    let sim = scene.players.first().map(|pl| pl.sim).unwrap_or(&empty);
    let skin_tex = scene.skin.map(|s| s.textures(p.ctx()));
    let map = scene.map;
    let pf = Playfield::new(rect, scene.camera);
    if crate::settings::current().playfield.border {
        p.rect_stroke(Rect::from_two_pos(pf.pos(pos2(0.0, 0.0)), pf.pos(pos2(512.0, 384.0))), 0.0, egui::Stroke::new(1.0, Color32::from_white_alpha(60)), egui::StrokeKind::Middle);
    }
    // Skin combo colours take precedence over beatmap/default colours (stable/danser default),
    // unless Settings > Skin prefers beatmap colours.
    let skin_cols = scene.skin.map(|s| &s.combo_colors[..]).filter(|c| !c.is_empty());
    let map_cols = Some(&map.combo_colors[..]).filter(|c| !c.is_empty());
    let first = if crate::settings::current().skin.beatmap_colors { map_cols.or(skin_cols) } else { skin_cols.or(map_cols) };
    let colors: Vec<Color32> = first.unwrap_or(&PALETTE[..])
        .iter().map(|c| Color32::from_rgb(c[0], c[1], c[2])).collect();
    let hd = scene.players.first().is_some_and(|pl| pl.replay.mods.has("HD"));
    let d = D {
        p: &p, pf, map, sim, t: scene.time, hd, replay: scene.players.first().map(|pl| pl.replay), objs: crate::settings::current().objects, sk: skin_tex.as_deref(), skin: scene.skin, colors,
        r: pf.len(map.radius()), u: rect.width().min(rect.height()) / 1080.0,
    };
    let tail_pad = HIT_FADE_OUT + d.w50() + 220.0;
    // Pass 1: hit objects, latest first so earlier objects draw on top.
    for (i, o) in map.objects.iter().enumerate().rev() {
        if d.t < o.start - map.preempt() || d.t > o.end + tail_pad { continue; }
        match &o.kind {
            Kind::Circle => d.hit_circle(i, o.pos, o.start, o.combo_num, o.color, false),
            Kind::Slider(s) => d.slider(i, o, s),
            Kind::Spinner => d.spinner(o.start, o.end),
        }
    }
    // Pass 2: approach circles on top of all objects (osu!stable/danser order).
    for (i, o) in map.objects.iter().enumerate().rev() {
        if matches!(o.kind, Kind::Spinner) { continue; }
        if !d.objs.approach_circles || d.t < o.start - map.preempt() || d.t >= o.start { continue; }
        d.approach_circle(i, o.pos, o.start, o.color);
    }
    d.vfx_hit_lighting(vfx);
    d.vfx_hit_particles(vfx);
    d.judgements();
    if let [pl] = &scene.players[..] { if vfx.flashlight && pl.replay.mods.has("FL") { d.flashlight(rect, pl); } }
    for (k, pl) in scene.players.iter().enumerate() {
        d.vfx_cursor_ripples(pl, scene.players.len() > 1, k, vfx);
        d.cursor(pl, scene.players.len() > 1, k);
    }
    d.vfx_miss_vignette(rect, vfx);
    d.hud(rect, scene);
}

pub fn draw_bg(p: &Painter, rect: Rect, bg: egui::TextureId, dim: f32) {
    let Some([w, h]) = p.ctx().tex_manager().read().meta(bg).map(|m| m.size) else { return };
    // cover-fit: crop the uv so the image fills the rect
    let (ia, ra) = (w as f32 / h.max(1) as f32, rect.aspect_ratio());
    let uv = if ia > ra {
        let k = ra / ia;
        Rect::from_min_max(pos2(0.5 - k / 2.0, 0.0), pos2(0.5 + k / 2.0, 1.0))
    } else {
        let k = ia / ra;
        Rect::from_min_max(pos2(0.0, 0.5 - k / 2.0), pos2(1.0, 0.5 + k / 2.0))
    };
    let g = ((1.0 - dim.clamp(0.0, 1.0)) * 255.0) as u8;
    p.image(bg, rect, uv, Color32::from_gray(g));
}

/// Decode an image file and upload it to `ctx` (e.g. the map background for `Scene::bg`).
pub fn load_image_texture(ctx: &egui::Context, path: &std::path::Path) -> Option<egui::TextureHandle> {
    let img = image::ImageReader::open(path).ok()?.with_guessed_format().ok()?.decode().ok()?.to_rgba8();
    let ci = egui::ColorImage::from_rgba_unmultiplied([img.width() as usize, img.height() as usize], img.as_raw());
    Some(ctx.load_texture(path.to_string_lossy(), ci, egui::TextureOptions::LINEAR))
}

/// Cached SDF-rendered slider body textures (one slot per slider, keyed by map identity + obj index).
#[derive(Default)]
struct SliderCache {
    seq: u64,
    slots: std::collections::HashMap<u64, SliderSlot>,
}
struct SliderSlot {
    sig: (u16, u16, [u8; 3], [u8; 3], u32),
    osu_rect: Rect,
    tex: egui::TextureHandle,
    last_used: u64,
}

/// Per-frame draw state.
struct D<'a> {
    p: &'a Painter,
    pf: Playfield,
    map: &'a Map,
    sim: &'a SimResult,
    t: f64,
    hd: bool,
    /// First player's replay (spinner rotation comes from its cursor).
    replay: Option<&'a Replay>,
    /// Settings > Objects.
    objs: crate::settings::objects::Objects,
    sk: Option<&'a SkinTextures>,
    skin: Option<&'a crate::skin::Skin>,
    colors: Vec<Color32>,
    /// Circle radius in screen px.
    r: f32,
    /// HUD unit: 1.0 at 1080p (short side).
    u: f32,
}

/// What happened to a circle / slider head.
enum Fate { Hit(f64), Miss(f64) }

fn lerp_color(a: Color32, b: Color32, k: f32) -> Color32 {
    let k = k.clamp(0.0, 1.0);
    let m = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * k).round() as u8;
    Color32::from_rgb(m(a.r(), b.r()), m(a.g(), b.g()), m(a.b(), b.b()))
}
fn ease_out_quad(x: f32) -> f32 { let x = x.clamp(0.0, 1.0); 1.0 - (1.0 - x) * (1.0 - x) }
fn ease_in_quad(x: f32) -> f32 { let x = x.clamp(0.0, 1.0); x * x }
fn smoothstep(e0: f32, e1: f32, x: f32) -> f32 {
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}
fn font(size: f32) -> FontId { FontId::proportional(size.round().max(4.0)) }
fn rgb(c: [u8; 3]) -> Color32 { Color32::from_rgb(c[0], c[1], c[2]) }
fn to_rgb(c: Color32) -> [u8; 3] { [c.r(), c.g(), c.b()] }

impl D<'_> {
    fn w50(&self) -> f64 { 200.0 - 10.0 * self.map.od as f64 }
    /// Lazer/stable fade-in time: `400 ms * min(1, preempt / 450)`.
    fn fade_in(&self) -> f64 { 400.0 * (self.map.preempt() / 450.0).min(1.0) }
    fn color(&self, i: usize) -> Color32 { self.colors[i % self.colors.len()] }
    fn state(&self, i: usize) -> Option<&ObjState> { self.sim.objects.get(i) }
    fn sprite(&self, name: &str) -> Option<&Sprite> { self.sk.and_then(|s| s.get(name)) }
    fn visible_sprite(&self, name: &str) -> Option<&Sprite> { self.sk.and_then(|s| s.visible(name)) }
    fn frames(&self, name: &str) -> Option<&[Sprite]> { self.sk.and_then(|s| s.frames(name)) }

    /// Fate of the head click. No sim data = judged by time (hit exactly at `start`).
    fn fate(&self, i: usize, start: f64) -> Fate {
        match self.state(i) {
            None => Fate::Hit(start),
            Some(s) => match s.hit_time {
                Some(h) => Fate::Hit(h),
                None => Fate::Miss(start + self.w50()),
            },
        }
    }

    /// Fade-in / HD alpha at map time `at` before any hit/miss, for an object starting at `start`.
    fn approach_alpha_at(&self, start: f64, at: f64) -> f32 {
        let pre = self.map.preempt();
        let appear = start - pre;
        let a = if self.hd {
            let fi = pre * 0.4;
            if at < appear + fi { (at - appear) / fi } else { 1.0 - (at - appear - fi) / (pre * 0.3) }
        } else {
            (at - appear) / self.fade_in()
        };
        a.clamp(0.0, 1.0) as f32
    }

    /// Paints a sprite centred at `c` with size `size` (screen px), rotated by `rot` rad.
    fn draw_sprite(&self, s: &Sprite, c: Pos2, size: Vec2, rot: f32, tint: Color32) {
        if s.blank || size.x <= 0.0 || size.y <= 0.0 || tint.a() == 0 { return; }
        let mut m = egui::Mesh::with_texture(s.tex.id());
        m.add_rect_with_uv(Rect::from_center_size(c, size), Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)), tint);
        if rot != 0.0 { m.rotate(egui::emath::Rot2::from_angle(rot), c); }
        self.p.add(Shape::mesh(m));
    }

    /// Paints a sprite with custom UV rect (e.g. horizontal flip or vertical metre crop).
    fn draw_sprite_uv(&self, s: &Sprite, rect: Rect, uv: Rect, rot: f32, tint: Color32) {
        if s.blank || rect.width() <= 0.0 || rect.height() <= 0.0 || tint.a() == 0 { return; }
        let mut m = egui::Mesh::with_texture(s.tex.id());
        m.add_rect_with_uv(rect, uv, tint);
        if rot != 0.0 { m.rotate(egui::emath::Rot2::from_angle(rot), rect.center()); }
        self.p.add(Shape::mesh(m));
    }

    /// Skin sprite scaled by the stable hitcircle rule: 128px @1x = one circle diameter (`2 * r`).
    fn circle_sprite(&self, s: &Sprite, c: Pos2, k: f32, tint: Color32) {
        self.draw_sprite(s, c, s.size * (self.r / 64.0) * k, 0.0, tint);
    }

    fn hit_circle(&self, i: usize, osu: Pos2, start: f64, num: u32, color: usize, is_slider_head: bool) {
        let t = self.t;
        let mut alpha = self.approach_alpha_at(start, t);
        let mut grow = 1.0f32;
        let mut alive = true;
        match self.fate(i, start) {
            Fate::Hit(h) if t >= h => {
                alive = false;
                if self.hd {
                    let k = ((t - h) / 60.0) as f32;
                    if k >= 1.0 { return; }
                    alpha = self.approach_alpha_at(start, h) * (1.0 - ease_out_quad(k));
                } else {
                    let k = ((t - h) / HIT_FADE_OUT) as f32;
                    if k >= 1.0 { return; }
                    let end_scale = if self.skin.is_some_and(|s| s.version < 2.0) { 1.8 } else { 1.4 };
                    alpha = self.approach_alpha_at(start, h) * (1.0 - k);
                    grow = 1.0 + (end_scale - 1.0) * ease_out_quad(k);
                }
            }
            Fate::Miss(m) if t >= m => {
                alive = false;
                let k = ((t - m) / MISS_FADE_OUT) as f32;
                if k >= 1.0 { return; }
                alpha = self.approach_alpha_at(start, m) * (1.0 - k);
            }
            _ => {}
        }
        if alpha <= 0.001 { return; }
        let c = self.pf.pos(osu);
        let col = self.color(color);
        let r = self.r * grow;
        let a = |c: Color32| c.gamma_multiply(alpha);
        let (hc_opt, ov_opt) = if is_slider_head && self.sprite("sliderstartcircle").is_some() {
            (self.sprite("sliderstartcircle"), self.sprite("sliderstartcircleoverlay"))
        } else {
            (self.sprite("hitcircle"), self.sprite("hitcircleoverlay"))
        };
        if let Some(hc) = hc_opt {
            self.circle_sprite(hc, c, grow, a(col));
            let ov_above = self.skin.map_or(true, |s| s.hitcircle_overlay_above_number);
            if !ov_above {
                if let Some(ov) = ov_opt { self.circle_sprite(ov, c, grow, a(Color32::WHITE)); }
            }
            if alive && self.objs.combo_numbers {
                self.number(c, num, a(Color32::WHITE));
            }
            if ov_above {
                if let Some(ov) = ov_opt { self.circle_sprite(ov, c, grow, a(Color32::WHITE)); }
            }
        } else {
            self.p.circle_filled(c, r, a(lerp_color(Color32::BLACK, col, 0.55)));
            self.p.circle_filled(c, r * 0.78, a(col));
            self.p.circle_stroke(c, r * 0.94, Stroke::new(r * 0.12, a(Color32::WHITE)));
            if alive && self.objs.combo_numbers {
                self.number(c, num, a(Color32::WHITE));
            }
        }
    }

    fn approach_circle(&self, i: usize, osu: Pos2, start: f64, color: usize) {
        let t = self.t;
        // Stable HD hides all approach circles except the very first object.
        if self.hd && i > 0 { return; }
        if matches!(self.fate(i, start), Fate::Hit(h) if t >= h) { return; }
        let pre = self.map.preempt();
        let appear = start - pre;
        if t < appear || t >= start { return; }
        let fi = self.fade_in();
        let alpha = (((t - appear) / fi).clamp(0.0, 1.0) as f32) * 0.9;
        if alpha <= 0.001 { return; }
        let k = ((start - t) / pre) as f32; // 1 -> 0
        let scale = 1.0 + 3.0 * k;
        let c = self.pf.pos(osu);
        let col = self.color(color).gamma_multiply(alpha);
        if let Some(ac) = self.sprite("approachcircle") {
            self.circle_sprite(ac, c, scale, col);
        } else {
            self.p.circle_stroke(c, self.r * scale, Stroke::new(self.r * 0.08, col));
        }
    }

    fn number(&self, c: Pos2, num: u32, tint: Color32) {
        let digits: Vec<_> = num.to_string().bytes().map(|b| format!("default-{}", b - b'0')).collect();
        let sprites: Option<Vec<&Sprite>> = digits.iter().map(|n| self.sprite(n)).collect();
        if let Some(sp) = sprites {
            let k = self.r / 64.0 * 0.8;
            let overlap = self.skin.map_or(-2.0, |s| s.hitcircle_overlap) * k;
            let total: f32 = sp.iter().map(|s| s.size.x * k).sum::<f32>() - overlap * (sp.len() as f32 - 1.0);
            let mut x = c.x - total / 2.0;
            for s in sp {
                let w = s.size.x * k;
                self.draw_sprite(s, pos2(x + w / 2.0, c.y), s.size * k, 0.0, tint);
                x += w - overlap;
            }
        } else {
            self.p.text(c, Align2::CENTER_CENTER, num.to_string(), font(self.r * 0.85), tint);
        }
    }

    fn slider(&self, i: usize, o: &crate::data::HitObject, s: &crate::data::Slider) {
        let t = self.t;
        if s.path.is_empty() { return; }
        let pre = self.map.preempt();
        let appear = o.start - pre;
        // Body alpha: fade in over lazer fade-in (or HD 0.4*preempt), HD fades out across slider,
        // non-HD fades out over HIT_FADE_OUT (240 ms) after slider end.
        let mut body_alpha = if self.hd {
            let fi = pre * 0.4;
            let fo_start = appear + fi;
            if t < fo_start {
                ((t - appear) / fi) as f32
            } else {
                1.0 - ease_out_quad(((t - fo_start) / (o.end - fo_start).max(1.0)) as f32)
            }
        } else {
            ((t - appear) / self.fade_in()) as f32
        }
        .clamp(0.0, 1.0);
        if t > o.end {
            body_alpha = body_alpha.min((1.0 - ((t - o.end) / HIT_FADE_OUT) as f32).max(0.0));
        }
        let col = self.color(o.color);
        let (p0, p1) = self.snake(o, s);
        if body_alpha > 0.001 {
            let border_rgb = self.skin.and_then(|sk| sk.slider_border).unwrap_or([255, 255, 255]);
            let track_rgb = self.skin.and_then(|sk| sk.slider_track).unwrap_or_else(|| to_rgb(col));
            let (osu_rect, tex) = self.slider_body_texture(i, o, s, p0, p1, border_rgb, track_rgb);
            let screen_rect = Rect::from_min_max(self.pf.pos(osu_rect.min), self.pf.pos(osu_rect.max));
            self.p.image(tex.id(), screen_rect, Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)), Color32::WHITE.gamma_multiply(body_alpha));
            self.slider_ticks(o, s, body_alpha);
        }
        self.slider_reverse_arrows(o, s, p1, body_alpha);
        // Head circle sits at path[0] (slider end circle is hidden in stable).
        self.hit_circle(i, o.pos, o.start, o.combo_num, o.color, true);
        // Ball (during active slider duration).
        if t >= o.start && t <= o.end {
            self.slider_ball(o, s, col);
        }
        // Follow circle (scales in when tracking, scales out when released / at slider end).
        self.slider_follow_circle(i, o, s);
    }

    fn slider_ticks(&self, o: &crate::data::HitObject, s: &crate::data::Slider, body_alpha: f32) {
        let t = self.t;
        let pre = self.map.preempt();
        let snake_s = o.start - pre;
        let snake_e = o.start - pre * (2.0 / 3.0);
        let tick_sprite = self.sprite("sliderscorepoint");
        for tk in s.ticks.iter().filter(|tk| tk.kind == TickKind::Tick) {
            if t >= tk.t { continue; }
            let rep_prog = (tk.t - o.start) / s.span_dur;
            let (start_t, end_t) = if rep_prog < 1.0 {
                let normal_s = (tk.t - o.start) * 0.5 + o.start - pre * (2.0 / 3.0);
                let st = (rep_prog * (snake_e - snake_s) + snake_s).max(normal_s);
                (st, (st + 150.0).min(tk.t - 36.0).max(st + 1.0))
            } else {
                let span_s = o.start + s.span_dur * rep_prog.floor();
                let et = span_s + (tk.t - span_s) * 0.5;
                (et - 200.0, et)
            };
            if t < start_t { continue; }
            let mut a = ((t - start_t) / (end_t - start_t).max(1.0)).clamp(0.0, 1.0) as f32;
            if self.hd {
                let fo_s = end_t.max(tk.t - 1000.0);
                if t > fo_s { a *= (1.0 - (t - fo_s) / (tk.t - fo_s).max(1.0)).clamp(0.0, 1.0) as f32; }
            }
            a *= body_alpha;
            if a <= 0.001 { continue; }
            let scale = if t < end_t {
                0.5 + 0.7 * ((t - start_t) / (end_t - start_t).max(1.0)) as f32
            } else {
                1.2 - 0.2 * ease_out_quad(((t - end_t) / 150.0) as f32)
            };
            let pos = self.pf.pos(tk.pos);
            if let Some(sp) = tick_sprite {
                self.circle_sprite(sp, pos, scale, Color32::WHITE.gamma_multiply(a));
            } else {
                self.p.circle_filled(pos, self.r * 0.12 * scale, Color32::WHITE.gamma_multiply(a));
            }
        }
    }

    fn slider_reverse_arrows(&self, o: &crate::data::HitObject, s: &crate::data::Slider, p1: f32, body_alpha: f32) {
        if s.spans <= 1 { return; }
        let t = self.t;
        let pre = self.map.preempt();
        let rs = self.sprite("reversearrow");
        let total = *s.cum_len.last().unwrap_or(&0.0);
        // Repeat `k` (1..s.spans) occurs at the end of span `k - 1`.
        for k in 1..s.spans {
            let rep_t = o.start + k as f64 * s.span_dur;
            let appear = if k == 1 { o.start - pre } else { rep_t - s.span_dur * 2.0 };
            if t < appear || t > rep_t + HIT_FADE_OUT { continue; }
            let at_tail = k % 2 == 1;
            let prog = if at_tail { if k == 1 { p1 } else { 1.0 } } else { 0.0 };
            let a_pos = self.pf.pos(s.pos_at_progress(prog));
            let dir = self.slider_tangent(s, total, prog, at_tail);
            let (alpha, scale) = if t >= rep_t {
                let f = ((t - rep_t) / HIT_FADE_OUT) as f32;
                if f >= 1.0 { continue; }
                let end_s = if self.skin.is_some_and(|sk| sk.version < 2.0) { 1.8 } else { 1.4 };
                ((1.0 - f) * body_alpha.max(if self.hd { 0.0 } else { 1.0 }), 1.0 + (end_s - 1.0) * ease_out_quad(f))
            } else {
                let fi = ((t - appear) / 150.0).clamp(0.0, 1.0) as f32;
                let a = if self.hd { fi * body_alpha } else { fi };
                let loop_k = ((t - appear).rem_euclid(300.0) / 300.0) as f32;
                let sc = 1.3 - 0.3 * ease_out_quad(loop_k);
                (a, sc)
            };
            if alpha <= 0.001 { continue; }
            if let Some(sp) = rs {
                self.draw_sprite(sp, a_pos, sp.size * (self.r / 64.0) * scale, dir.angle(), Color32::WHITE.gamma_multiply(alpha));
            } else {
                let (tip, w) = (a_pos + dir * self.r * 0.45 * scale, self.r * 0.4 * scale);
                let side = dir.rot90() * w;
                let back = tip - dir * w;
                self.p.line(vec![back + side, tip, back - side], Stroke::new(self.r * 0.14, Color32::WHITE.gamma_multiply(alpha)));
            }
        }
    }

    fn slider_ball(&self, o: &crate::data::HitObject, s: &crate::data::Slider, col: Color32) {
        let t = self.t;
        let el = ((t - o.start) / s.span_dur).clamp(0.0, s.spans as f64);
        let span = (el.floor() as u32).min(s.spans - 1);
        let reversed = span % 2 == 1;
        let mut p = (el - span as f64) as f32;
        if el >= s.spans as f64 { p = 1.0; }
        if reversed { p = 1.0 - p; }
        let b = self.pf.pos(s.pos_at_progress(p));
        let total = *s.cum_len.last().unwrap_or(&0.0);
        let dir = self.slider_tangent(s, total, p, reversed);
        if let Some(frames) = self.frames("sliderb") {
            let vel = (total as f64 / s.span_dur.max(1.0)).max(0.05);
            let delay = (150.0 / (vel * 1000.0) * (1000.0 / 60.0)).max(1000.0 / 60.0);
            let fidx = (((t - o.start).max(0.0) / delay) as usize) % frames.len();
            let sb = &frames[fidx];
            if let Some(nd) = self.visible_sprite("sliderb-nd") {
                self.circle_sprite(nd, b, 1.0, Color32::from_gray(26));
            }
            let tint = match self.skin {
                Some(sk) if sk.allow_slider_ball_tint => col,
                Some(sk) if sk.slider_ball.is_some() => rgb(sk.slider_ball.unwrap()),
                _ => Color32::WHITE,
            };
            let sz = sb.size * (self.r / 64.0);
            let hflip = reversed && self.skin.is_some_and(|sk| sk.slider_ball_flip);
            let uv = if hflip { Rect::from_min_max(pos2(1.0, 0.0), pos2(0.0, 1.0)) } else { Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)) };
            self.draw_sprite_uv(sb, Rect::from_center_size(b, sz), uv, dir.angle(), tint);
            if let Some(spec) = self.visible_sprite("sliderb-spec") {
                self.circle_sprite(spec, b, 1.0, Color32::WHITE);
            }
        } else {
            self.p.circle_filled(b, self.r * 0.8, col);
            self.p.circle_stroke(b, self.r * 0.8, Stroke::new(self.r * 0.1, Color32::WHITE));
        }
    }

    fn slider_follow_circle(&self, i: usize, o: &crate::data::HitObject, s: &crate::data::Slider) {
        let t = self.t;
        if !self.objs.slider_follow_circle || t < o.start || t > o.end + 210.0 { return; }
        let Some(st) = self.state(i) else { return };
        // Latest tracking interval that started on or before `t`.
        let Some(&(a, z)) = st.tracking.iter().rev().find(|&&(a, _)| t >= a) else { return };
        let (alpha, scale) = if t <= z {
            let fi = ((t - a) / 60.0).clamp(0.0, 1.0) as f32;
            let sc = 0.5 + 0.5 * ease_out_quad(((t - a) / 180.0).clamp(0.0, 1.0) as f32);
            (fi, sc)
        } else if z >= o.end - 5.0 {
            let k = ((t - z) / 200.0) as f32;
            if k >= 1.0 { return; }
            (1.0 - ease_in_quad(k), 1.0 - 0.2 * ease_out_quad(k))
        } else {
            let k = ((t - z) / 150.0) as f32;
            if k >= 1.0 { return; }
            (1.0 - k, 1.0 - 0.5 * ease_out_quad(k))
        };
        if alpha <= 0.001 { return; }
        let b = self.pf.pos(s.ball_at(o.start, t.min(o.end)));
        if let Some(frames) = self.frames("sliderfollowcircle") {
            let delay = self.skin.map_or(1000.0 / frames.len().max(1) as f64, |sk| sk.frame_ms(frames.len()));
            let fidx = (((t - a).max(0.0) / delay) as usize) % frames.len();
            self.circle_sprite(&frames[fidx], b, scale, Color32::WHITE.gamma_multiply(alpha));
        } else {
            self.p.circle_stroke(b, self.r * 2.4 * scale, Stroke::new(self.r * 0.1, Color32::WHITE.gamma_multiply(0.8 * alpha)));
        }
    }

    /// Screen-space unit tangent along `s` at progress `p` (`toward_start = true` points toward `p = 0`).
    fn slider_tangent(&self, s: &crate::data::Slider, total: f32, p: f32, toward_start: bool) -> Vec2 {
        let dp = if total > 1.0 { (4.0 / total).clamp(0.002, 0.15) } else { 0.05 };
        let p2 = if toward_start { (p - dp).max(0.0) } else { (p + dp).min(1.0) };
        let (a, b) = (self.pf.pos(s.pos_at_progress(p)), self.pf.pos(s.pos_at_progress(p2)));
        let v = b - a;
        if v.length_sq() > 1e-4 { v.normalized() } else { vec2(1.0, 0.0) }
    }

    /// Cached union-SDF texture for the slider body in osu!px space (no self-overlap darkening, true 0.70 alpha track).
    fn slider_body_texture(
        &self, i: usize, o: &crate::data::HitObject, s: &crate::data::Slider,
        p0: f32, p1: f32, border: [u8; 3], track: [u8; 3],
    ) -> (Rect, egui::TextureHandle) {
        use std::hash::{Hash, Hasher};
        use std::sync::{Arc, Mutex};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        self.map.title.hash(&mut h);
        self.map.version.hash(&mut h);
        self.map.objects.len().hash(&mut h);
        self.map.cs.to_bits().hash(&mut h);
        o.start.to_bits().hash(&mut h);
        i.hash(&mut h);
        let key = h.finish();
        let r_osu = self.map.radius();
        let sig = ((p0 * 1024.0).round() as u16, (p1 * 1024.0).round() as u16, border, track, r_osu.to_bits());
        let cache_id = egui::Id::new("slider_body_sdf_cache");
        let cache = self.p.ctx().data_mut(|d| {
            d.get_temp_mut_or_insert_with::<Arc<Mutex<SliderCache>>>(cache_id, || Arc::new(Mutex::new(SliderCache::default()))).clone()
        });
        {
            let mut g = cache.lock().unwrap();
            g.seq += 1;
            let seq = g.seq;
            if let Some(slot) = g.slots.get_mut(&key) {
                if slot.sig == sig {
                    slot.last_used = seq;
                    return (slot.osu_rect, slot.tex.clone());
                }
            }
        }
        let (osu_rect, img) = rasterize_slider_body(s, p0, p1, r_osu, border, track);
        let tex = self.p.ctx().load_texture(format!("slider/{key:x}"), img, egui::TextureOptions::LINEAR);
        let mut g = cache.lock().unwrap();
        let seq = g.seq;
        g.slots.insert(key, SliderSlot { sig, osu_rect, tex: tex.clone(), last_used: seq });
        if g.slots.len() > 64 {
            if let Some((&old_k, _)) = g.slots.iter().min_by_key(|(_, v)| v.last_used) {
                g.slots.remove(&old_k);
            }
        }
        (osu_rect, tex)
    }

    /// Visible part of the body as span progress `(from, to)`: grows head -> tail over the first
    /// third of the preempt (lazer's snaking), optionally shrinks behind the ball on the last span.
    fn snake(&self, o: &crate::data::HitObject, s: &crate::data::Slider) -> (f32, f32) {
        let pre = self.map.preempt();
        let p1 = if self.objs.snaking_in { ((self.t - (o.start - pre)) / (pre / 3.0)).clamp(0.0, 1.0) as f32 } else { 1.0 };
        let last = (s.spans - 1) as f64 * s.span_dur + o.start;
        if !self.objs.snaking_out || self.t <= last { return (0.0, p1); }
        let q = ((self.t - last) / s.span_dur).clamp(0.0, 1.0) as f32;
        // odd span count ends at the tail (body eaten from the head), even ends at the head
        if s.spans % 2 == 1 { (q.min(p1), p1) } else { (0.0, 1.0 - q) }
    }

    fn spinner(&self, start: f64, end: f64) {
        let t = self.t;
        let fi = self.fade_in();
        let a = (((t - (start - fi)) / fi).min(1.0 - (t - end) / HIT_FADE_OUT)).clamp(0.0, 1.0) as f32;
        if a <= 0.001 { return; }
        let c = self.pf.pos(pos2(256.0, 192.0));
        let dur = (end - start).max(1.0);
        let od = self.map.od as f64;
        let rps = if od < 5.0 { 1.5 + (2.5 - 1.5) * od / 5.0 } else { 2.5 + (3.75 - 2.5) * (od - 5.0) / 5.0 };
        let needed = (dur / 1000.0 * rps).ceil().max(1.0) as f32;
        let sp = self.replay.map(|r| spin_state(r, start, end, t, needed)).unwrap_or_default();
        let prog = (sp.spins / needed).min(1.0);
        let clear = prog >= 1.0;
        let big = self.pf.len(170.0);
        let gold = Color32::from_rgb(255, 210, 90);
        let fill = if clear { gold } else { Color32::from_rgb(120, 200, 255) };
        let k = self.pf.scale * UI_TO_OSU;
        let old_style = self.visible_sprite("spinner-background").is_some()
            || (self.visible_sprite("spinner-circle").is_some() && self.visible_sprite("spinner-top").is_none());
        let new_style = !old_style && (self.visible_sprite("spinner-top").is_some()
            || self.visible_sprite("spinner-bottom").is_some()
            || self.visible_sprite("spinner-middle").is_some()
            || self.visible_sprite("spinner-middle2").is_some());
        if old_style {
            if let Some(bg) = self.visible_sprite("spinner-background") {
                self.draw_sprite(bg, c, bg.size * k, 0.0, Color32::WHITE.gamma_multiply(a));
            }
            if let Some(circ) = self.visible_sprite("spinner-circle") {
                self.draw_sprite(circ, c, circ.size * k, sp.angle, Color32::WHITE.gamma_multiply(a));
            }
            if let Some(metre) = self.visible_sprite("spinner-metre") {
                if prog > 0.001 {
                    let full = metre.size * k;
                    let bars = ((prog.min(0.999) * 10.0).floor() + 1.0).min(10.0) / 10.0;
                    let top_uv = 1.0 - bars;
                    let rect = Rect::from_min_max(
                        pos2(c.x - full.x * 0.5, c.y + full.y * (0.5 - bars)),
                        pos2(c.x + full.x * 0.5, c.y + full.y * 0.5),
                    );
                    self.draw_sprite_uv(metre, rect, Rect::from_min_max(pos2(0.0, top_uv), pos2(1.0, 1.0)), 0.0, Color32::WHITE.gamma_multiply(a));
                }
            }
        } else if new_style {
            let grow = 0.8 + 0.2 * prog;
            let ks = k * grow;
            if let Some(glow) = self.visible_sprite("spinner-glow") {
                let gcol = Color32::from_rgb(13, 128, 255).gamma_multiply(a * prog);
                self.draw_sprite(glow, c, glow.size * ks, 0.0, gcol);
            }
            if let Some(bot) = self.visible_sprite("spinner-bottom") {
                self.draw_sprite(bot, c, bot.size * ks, sp.angle / 3.0, Color32::WHITE.gamma_multiply(a));
            }
            if let Some(top) = self.visible_sprite("spinner-top") {
                self.draw_sprite(top, c, top.size * ks, sp.angle * 0.5, Color32::WHITE.gamma_multiply(a));
            }
            if let Some(m2) = self.visible_sprite("spinner-middle2") {
                self.draw_sprite(m2, c, m2.size * ks, sp.angle, Color32::WHITE.gamma_multiply(a));
            }
            if let Some(mid) = self.visible_sprite("spinner-middle") {
                let f = ((t - start) / dur).clamp(0.0, 1.0) as f32;
                let mc = lerp_color(Color32::WHITE, Color32::from_rgb(255, 0, 0), f);
                self.draw_sprite(mid, c, mid.size * ks, 0.0, mc.gamma_multiply(a));
            }
        } else {
            let ring = Stroke::new(self.pf.len(5.0), Color32::from_gray(90).gamma_multiply(a));
            self.p.circle_stroke(c, big, ring);
            let n = 96;
            let arc: Vec<Pos2> = (0..=((n as f32 * prog) as usize)).map(|idx| {
                let ang = -TAU / 4.0 + TAU * idx as f32 / n as f32;
                c + vec2(ang.cos(), ang.sin()) * big
            }).collect();
            if arc.len() > 1 { self.p.line(arc, Stroke::new(ring.width * 1.8, fill.gamma_multiply(a))); }
            for idx in 0..3 {
                let ang = sp.angle + TAU * idx as f32 / 3.0;
                let dir = vec2(ang.cos(), ang.sin());
                self.p.line_segment([c + dir * big * 0.2, c + dir * big * 0.75], Stroke::new(self.u * 8.0, Color32::WHITE.gamma_multiply(a * 0.8)));
            }
            self.p.circle_filled(c, big * 0.12, fill.gamma_multiply(a));
        }
        if !self.hd && t < end {
            let frac = (((end - t) / dur) as f32).clamp(0.0, 1.0);
            if let Some(ac) = self.sprite("spinner-approachcircle") {
                // Respect 1x1 blank spinner-approachcircle: draw nothing if blank.
                let ac_col = self.skin.and_then(|sk| sk.spinner_approach_circle).map_or(Color32::WHITE, rgb);
                let sc = 0.1 + 1.8 * frac;
                self.draw_sprite(ac, c, ac.size * k * sc, 0.0, ac_col.gamma_multiply(a));
            } else if !old_style && !new_style {
                self.p.circle_stroke(c, big * 1.05 * frac, Stroke::new(self.u * 4.0, Color32::WHITE.gamma_multiply(a * 0.7)));
            }
        }
        if t >= start {
            if clear {
                let since = ((t - sp.cleared_at) / fi.max(1.0)).clamp(0.0, 1.0) as f32;
                if let Some(cl) = self.visible_sprite("spinner-clear") {
                    let sc = 2.0 - ease_out_quad(since);
                    self.draw_sprite(cl, c - vec2(0.0, self.pf.len(64.0)), cl.size * k * sc, 0.0, Color32::WHITE.gamma_multiply(a * since));
                } else if !old_style && !new_style {
                    let size = self.pf.len(40.0) * (1.4 - 0.4 * since);
                    shadow_text(self.p, c - vec2(0.0, big * 0.45), Align2::CENTER_CENTER, "CLEAR", font(size), gold.gamma_multiply(a));
                }
                let bonus = (sp.spins - needed - 1.0).floor().max(0.0);
                if bonus > 0.0 && !old_style && !new_style {
                    shadow_text(self.p, c + vec2(0.0, big * 0.45), Align2::CENTER_CENTER, &format!("+{bonus:.0}"), font(self.pf.len(22.0)), Color32::WHITE.gamma_multiply(a));
                }
            } else if sp.spins <= 0.05 {
                if let Some(spin_sp) = self.visible_sprite("spinner-spin") {
                    self.draw_sprite(spin_sp, c + vec2(0.0, self.pf.len(110.0)), spin_sp.size * k, 0.0, Color32::WHITE.gamma_multiply(a));
                }
            }
            if !old_style && !new_style {
                let f = font(self.pf.len(22.0));
                shadow_text(self.p, c + vec2(0.0, big * 1.12), Align2::CENTER_TOP, &format!("{:.0} rpm", sp.rpm), f, Color32::WHITE.gamma_multiply(a));
            }
        }
    }

    fn judgements(&self) {
        let ev = &self.sim.events;
        // Stable judgement timing: fade in 0..120ms, hold 120..500ms, fade out 500..1100ms.
        let (fade_in, post_empt, fade_out) = (120.0, 500.0, 600.0);
        let js = self.objs.judgement_scale;
        let life = post_empt + fade_out;
        let from = ev.partition_point(|e| e.t < self.t - life);
        let to = ev.partition_point(|e| e.t <= self.t);
        for e in &ev[from..to] {
            let (txt, col, key, is_miss) = match e.kind {
                EventKind::Object(Judgement::Great) if self.objs.show_300 => ("300", Color32::from_rgb(110, 190, 255), "hit300", false),
                EventKind::Object(Judgement::Ok) => ("100", Color32::from_rgb(120, 230, 110), "hit100", false),
                EventKind::Object(Judgement::Meh) => ("50", Color32::from_rgb(255, 190, 80), "hit50", false),
                EventKind::Object(Judgement::Miss) => ("✖", Color32::from_rgb(255, 70, 70), "hit0", true),
                _ => continue,
            };
            let dt = self.t - e.t;
            if dt < 0.0 || dt >= life { continue; }
            let a = if dt < fade_in {
                (dt / fade_in) as f32
            } else if dt < post_empt {
                1.0
            } else {
                (1.0 - (dt - post_empt) / fade_out) as f32
            }
            .clamp(0.0, 1.0);
            if a <= 0.001 { continue; }
            let pop_scale = || {
                if dt < fade_in * 0.8 { 0.6 + 0.5 * (dt / (fade_in * 0.8)) as f32 }
                else if dt < fade_in * 1.2 { 1.1 - 0.2 * ((dt - fade_in * 0.8) / (fade_in * 0.4)) as f32 }
                else if dt < fade_in * 1.4 { 0.9 + 0.1 * ((dt - fade_in * 1.2) / (fade_in * 0.2)) as f32 }
                else { 1.0 }
            };
            let miss_motion = || -> (Pos2, f32) {
                let k = (dt / life) as f32;
                let dy = self.pf.len(-5.0 + 45.0 * k);
                // Deterministic per-object tilt in -0.15..+0.15 rad.
                let seed = ((e.obj.wrapping_mul(2654435761) >> 16) & 0xff) as f32 / 255.0;
                let base_rot = seed * 0.3 - 0.15;
                let rot = if dt < fade_in { base_rot * (dt / fade_in) as f32 } else { base_rot * (1.0 + ((dt - fade_in) / (life - fade_in)) as f32) };
                (self.pf.pos(e.pos) + vec2(0.0, dy), rot)
            };
            if let Some(frames) = self.frames(key) {
                if frames.len() > 1 {
                    let fidx = ((dt / (1000.0 / 60.0)).floor() as usize).min(frames.len() - 1);
                    let sp = &frames[fidx];
                    self.circle_sprite(sp, self.pf.pos(e.pos), js, Color32::WHITE.gamma_multiply(a));
                } else {
                    let sp = &frames[0];
                    let sc = pop_scale() * js;
                    let (pos, rot) = if is_miss { miss_motion() } else { (self.pf.pos(e.pos), 0.0) };
                    self.draw_sprite(sp, pos, sp.size * (self.r / 64.0) * sc, rot, Color32::WHITE.gamma_multiply(a));
                }
                continue;
            }
            let sc = pop_scale() * js;
            let (pos, _) = if is_miss { miss_motion() } else { (self.pf.pos(e.pos), 0.0) };
            shadow_text(self.p, pos, Align2::CENTER_CENTER, txt, font(self.r * 0.85 * sc), col.gamma_multiply(a));
        }
    }

    /// FL mod: darkness everywhere except a soft hole around the cursor (lazer sizes: 180 osu!px,
    /// x0.9 from 100 combo, x0.8 from 200; the hole dims while a slider is held).
    /// ponytail: solo only, no break expansion; add both when someone records FL 1v1s.
    fn flashlight(&self, rect: Rect, pl: &PlayerView) {
        let combo = self.sim.stat_at(self.t).combo;
        let r = self.pf.len(180.0) * if combo >= 200 { 0.8 } else if combo >= 100 { 0.9 } else { 1.0 };
        let f = pl.replay.cursor_at(self.t);
        let c = self.pf.pos(pos2(f.x, f.y));
        let hole = Rect::from_center_size(c, egui::vec2(r * 2.0, r * 2.0));
        let black = Color32::BLACK;
        // Outside the hole's square: solid black (4 bands).
        for b in [
            Rect::from_min_max(rect.min, pos2(rect.max.x, hole.min.y)),
            Rect::from_min_max(pos2(rect.min.x, hole.max.y), rect.max),
            Rect::from_min_max(pos2(rect.min.x, hole.min.y), pos2(hole.min.x, hole.max.y)),
            Rect::from_min_max(pos2(hole.max.x, hole.min.y), pos2(rect.max.x, hole.max.y)),
        ] { if b.is_positive() { self.p.rect_filled(b, 0.0, black); } }
        self.p.image(flashlight_tex(self.p.ctx()).id(), hole, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
        let holding = self.map.objects.iter().zip(&self.sim.objects).any(|(o, st)| {
            matches!(o.kind, Kind::Slider(_)) && self.t >= o.start && self.t <= o.end
                && st.tracking.iter().any(|&(a, b)| self.t >= a && self.t <= b)
        });
        if holding { self.p.circle_filled(c, r, Color32::from_black_alpha(204)); }
    }

    fn cursor(&self, pl: &PlayerView, versus: bool, idx: usize) {
        let cs_set = crate::settings::current().cursor;
        if !cs_set.show { return; }
        // CS4 radius (36.48 osu px) = 1.0
        let user_scale = cs_set.scale * if cs_set.scale_with_cs { self.r / self.pf.len(36.48) } else { 1.0 };
        let (tl, dens, tsc) = (cs_set.trail_ms as f64 / 150.0, cs_set.trail_density, cs_set.trail_scale);
        let pcol = if versus { let [r, g, b] = cs_set.colors[idx.min(1)]; Color32::from_rgb(r, g, b) } else { pl.color };
        let cur_scale = self.pf.scale * UI_TO_OSU * user_scale;
        let expand = if self.skin.map_or(true, |s| s.cursor_expand) {
            cursor_expand_factor(pl.replay, self.t)
        } else {
            1.0
        };
        let cur_tint = if versus { pcol } else { Color32::WHITE };
        let has_middle = self.visible_sprite("cursormiddle").is_some();
        let skin_cur = crate::settings::current().skin.skin_cursor; // off = plain built-in cursor
        let trail_opt = self.sprite("cursortrail").filter(|_| skin_cur);
        let cur_opt = self.sprite("cursor").filter(|_| skin_cur);
        let cr = self.pf.len(9.0) * user_scale;

        if !cs_set.show_trail {
        } else if let Some(ts) = trail_opt {
            if !ts.blank {
                let sz = ts.size * cur_scale * expand * tsc;
                if has_middle {
                    // Long/smooth trail: arc-length spaced stamps over last 180 ms.
                    let step_osu = (ts.size.x * UI_TO_OSU / 2.5 / dens).max(2.0);
                    let cap = (48.0 * dens * tl as f32).round().max(1.0) as usize;
                    let mut stamps: Vec<(Pos2, f32)> = Vec::with_capacity(cap);
                    let span = 180.0 * tl;
                    let sub = (36.0 * dens * tl as f32).round().max(1.0) as usize;
                    let mut last_osu = {
                        let f = pl.replay.cursor_at(self.t - span);
                        pos2(f.x, f.y)
                    };
                    for k in 1..=sub {
                        let frac = k as f32 / sub as f32;
                        let f = pl.replay.cursor_at(self.t - span * (1.0 - frac as f64));
                        let p = pos2(f.x, f.y);
                        let d = p.distance(last_osu);
                        if d >= step_osu {
                            let steps = (d / step_osu).floor().min(8.0) as usize;
                            for j in 1..=steps {
                                let q = last_osu + (p - last_osu) * (j as f32 / steps as f32);
                                stamps.push((self.pf.pos(q), frac));
                            }
                            last_osu = p;
                        }
                    }
                    let keep = stamps.len().saturating_sub(cap);
                    for &(pos, a) in &stamps[keep..] {
                        self.draw_sprite(ts, pos, sz, 0.0, cur_tint.gamma_multiply(a * 0.75));
                    }
                } else {
                    // Standard stable trail: 60 Hz stamps over 150 ms.
                    let n = (9.0 * dens * tl as f32).round().max(1.0) as usize;
                    for k in 1..=n {
                        let frac = k as f32 / n as f32;
                        let f = pl.replay.cursor_at(self.t - 150.0 * tl * (1.0 - frac as f64));
                        let pos = self.pf.pos(pos2(f.x, f.y));
                        self.draw_sprite(ts, pos, sz, 0.0, cur_tint.gamma_multiply(frac * 0.75));
                    }
                }
            }
        } else if cur_opt.is_none() {
            let samples = (14.0 * dens * tl as f32).round().max(1.0) as usize;
            let trail: Vec<Pos2> = (0..=samples).map(|k| {
                let f = pl.replay.cursor_at(self.t - 100.0 * tl * (samples - k) as f64 / samples as f64);
                self.pf.pos(pos2(f.x, f.y))
            }).collect();
            for (k, w) in trail.windows(2).enumerate() {
                let a = (k + 1) as f32 / samples as f32;
                self.p.line_segment([w[0], w[1]], Stroke::new(cr * 1.2 * a * tsc, pcol.gamma_multiply(a * 0.6)));
            }
        }

        let cf = pl.replay.cursor_at(self.t);
        let c = self.pf.pos(pos2(cf.x, cf.y));
        if let Some(cs) = cur_opt {
            let centre = self.skin.map_or(true, |s| s.cursor_centre);
            let rot = if self.skin.map_or(true, |s| s.cursor_rotate) { ((self.t / 10_000.0) as f32) * TAU } else { 0.0 };
            let sz = cs.size * cur_scale * expand;
            let pos = if centre { c } else { c + sz * 0.5 };
            self.draw_sprite(cs, pos, sz, rot, cur_tint);
            if let Some(mid) = self.visible_sprite("cursormiddle") {
                let msz = mid.size * cur_scale;
                let mpos = if centre { c } else { c + msz * 0.5 };
                self.draw_sprite(mid, mpos, msz, 0.0, cur_tint);
            }
        } else {
            self.p.circle_filled(c, cr * expand, pcol);
            self.p.circle_stroke(c, cr * expand, Stroke::new(cr * 0.3, Color32::WHITE));
        }
        if versus {
            let off = if idx == 0 { vec2(cr * 1.6, -cr * 1.6) } else { vec2(cr * 1.6, cr * 1.6) };
            let align = if idx == 0 { Align2::LEFT_BOTTOM } else { Align2::LEFT_TOP };
            shadow_text(self.p, c + off, align, &pl.name, font(26.0 * self.u), pl.color);
        }
    }

    /// Text in the skin's score/combo font (`set` = "score" | "combo"), `None` if the skin lacks a glyph.
    fn skin_text(&self, set: &str, text: &str, pos: Pos2, align: Align2, height: f32, tint: Color32) -> Option<Rect> {
        // missing (or 1x1-blanked) punctuation is skipped like the game does; a missing digit = no font
        let mut sp: Vec<&Sprite> = vec![];
        for ch in text.chars() {
            let suffix = match ch { ',' => "comma".into(), '.' => "dot".into(), '%' => "percent".into(), 'x' => "x".into(), d => d.to_string() };
            match self.sprite(&format!("{set}-{suffix}")) {
                Some(s) if !s.blank => sp.push(s),
                _ if ch.is_ascii_digit() => return None,
                _ => {}
            }
        }
        let k = height / self.visible_sprite(&format!("{set}-0"))?.size.y.max(1.0);
        let overlap = self.skin.map_or(0.0, |s| if set == "combo" { s.combo_overlap } else { s.score_overlap }) * k;
        let w = sp.iter().map(|s| s.size.x * k).sum::<f32>() - overlap * (sp.len() as f32 - 1.0);
        let r = align.anchor_size(pos, vec2(w, height));
        let mut x = r.left();
        for s in sp {
            let sz = s.size * k;
            self.draw_sprite(s, pos2(x + sz.x / 2.0, r.bottom() - sz.y / 2.0), sz, 0.0, tint);
            x += sz.x - overlap;
        }
        Some(r)
    }

    /// Skin font if available, else shadowed text at a similar size.
    fn hud_text(&self, set: &str, text: &str, pos: Pos2, align: Align2, height: f32, col: Color32) -> Rect {
        self.skin_text(set, text, pos, align, height, col).unwrap_or_else(|| shadow_text(self.p, pos, align, text, font(height), col))
    }

    /// Runs `f` with Settings → HUD element `e` applied: faded painter, HUD unit `u` scaled.
    fn hud_el<R>(&self, e: crate::settings::hud::Element, f: impl FnOnce(&D) -> R) -> R {
        let mut p = self.p.clone();
        p.multiply_opacity(e.opacity);
        f(&D { p: &p, u: self.u * e.scale, colors: self.colors.clone(), ..*self })
    }

    fn hud(&self, rect: Rect, scene: &Scene) {
        let Some(pl) = scene.players.first() else { return };
        let cur_set = crate::settings::current();
        let (u, h, hs, vfx) = (self.u, &scene.hud, cur_set.hud, cur_set.effects.active());
        let m = 28.0 * u;
        // vertical frames: the score column starts below the top ~12% (of a 9:16 frame this wide),
        // clear of the cards' stage overlay stacked top-left. 1v1: the score bar sits at the very
        // top and cards stack below it (cards::draw_stage_overlay expects that).
        let band = if rect.aspect_ratio() < 1.2 { 0.12 * rect.width() * 16.0 / 9.0 } else { 0.0 };
        let st = pl.sim.stat_at(self.t);
        let (roll_score, roll_acc, roll_pp) = pl.sim.rolling(self.t);
        let versus_bar = h.score_bar && scene.players.len() > 1;
        if h.combo {
            self.vfx_combo_hud(rect, h.combo_top_right, m, hs.combo, pl, st.combo, vfx);
        }
        let mut y = rect.top() + m + band;
        if versus_bar {
            self.hud_el(hs.score_bar, |d| d.score_bar(rect, scene, rect.top() + m));
        }
        let right = rect.right() - m;
        if h.score && !versus_bar {
            y = self.hud_el(hs.score, |d| d.hud_text("score", &format!("{:08}", roll_score.round() as u64), pos2(right, y), Align2::RIGHT_TOP, 60.0 * d.u, Color32::WHITE)).bottom() + 4.0 * u;
        }
        if h.accuracy && !versus_bar {
            y = self.hud_el(hs.accuracy, |d| d.hud_text("score", &format!("{:.2}%", roll_acc * 100.0), pos2(right, y), Align2::RIGHT_TOP, 40.0 * d.u, Color32::WHITE)).bottom() + 4.0 * u;
        }
        if h.pp && !versus_bar {
            y = self.hud_el(hs.pp, |d| shadow_text(d.p, pos2(right, y), Align2::RIGHT_TOP, &format!("{:.0}pp", roll_pp), font(36.0 * d.u), Color32::from_rgb(255, 200, 120))).bottom();
        }
        if h.key_overlay { self.hud_el(hs.key_overlay, |d| d.key_overlay(rect, y, pl, hs.lazer_presses_as_keys)); }
        if h.hit_errors { self.hud_el(hs.hit_error_meter, |d| d.hit_error_bar(rect, pl)); }
    }

    fn key_overlay(&self, rect: Rect, y_min: f32, pl: &PlayerView, lazer_as_keys: bool) {
        let (u, p) = (self.u, self.p);
        let on = pl.replay.overlay_keys_at(self.t, lazer_as_keys);
        let counts = key_counts(pl.replay, self.t, lazer_as_keys);
        let (w, s, gap) = (60.0 * u, 54.0 * u, 6.0 * u);
        let x = rect.right() - 16.0 * u - w;
        // centred on the right edge, but below the score column in short frames (split halves)
        let y0 = (rect.center().y - 2.0 * (s + gap)).max(y_min + 16.0 * u);
        // osu! style: K1/K2 warm yellow, M1/M2 pink/magenta
        let accents = [
            Color32::from_rgb(248, 194, 48),
            Color32::from_rgb(248, 194, 48),
            Color32::from_rgb(240, 102, 172),
            Color32::from_rgb(240, 102, 172),
        ];
        for (k, (&lbl, down)) in ["K1", "K2", "M1", "M2"].iter().zip(on).enumerate() {
            let base = Rect::from_min_size(pos2(x, y0 + k as f32 * (s + gap)), vec2(w, s));
            let r = if down { base.shrink(2.0 * u) } else { base };
            let accent = accents[k];
            let fill = if down { accent } else { Color32::from_rgba_unmultiplied(16, 16, 22, 165) };
            let border = if down { Color32::from_white_alpha(220) } else { accent.gamma_multiply(0.6) };
            p.rect(r, 7.0 * u, fill, Stroke::new(2.0 * u, border), egui::StrokeKind::Inside);
            let fg = if down { Color32::from_rgb(20, 20, 26) } else { Color32::WHITE };
            p.text(r.center_top() + vec2(0.0, 5.0 * u), Align2::CENTER_TOP, lbl, font(15.0 * u), fg.gamma_multiply(0.8));
            let cnt_col = if down || counts[k] > 0 { fg } else { fg.gamma_multiply(0.45) };
            p.text(r.center_bottom() - vec2(0.0, 5.0 * u), Align2::CENTER_BOTTOM, counts[k].to_string(), font(21.0 * u), cnt_col);
        }
    }

    fn hit_error_bar(&self, rect: Rect, pl: &PlayerView) {
        let (u, p, od) = (self.u, self.p, self.map.od as f64);
        let w = [80.0 - 6.0 * od, 140.0 - 8.0 * od, 200.0 - 10.0 * od];
        let half = 220.0 * u;
        let c = pos2(rect.center().x, rect.bottom() - 30.0 * u);
        let px = |ms: f64| (ms / w[2]) as f32 * half;
        for (win, col) in w.iter().zip([Color32::from_rgb(90, 180, 255), Color32::from_rgb(120, 230, 110), Color32::from_rgb(255, 190, 80)]).rev() {
            p.rect_filled(Rect::from_center_size(c, vec2(2.0 * px(*win), 8.0 * u)), 0.0, col.gamma_multiply(0.7));
        }
        p.line_segment([c - vec2(0.0, 18.0 * u), c + vec2(0.0, 18.0 * u)], Stroke::new(3.0 * u, Color32::WHITE));
        let ev = &pl.sim.events;
        let from = ev.partition_point(|e| e.t < self.t - 4000.0);
        let to = ev.partition_point(|e| e.t <= self.t);
        for e in &ev[from..to] {
            if !matches!(e.kind, EventKind::Object(_) | EventKind::SliderHead(true)) { continue; }
            let (Some(st), Some(o)) = (pl.sim.objects.get(e.obj), self.map.objects.get(e.obj)) else { continue };
            let Some(ht) = st.hit_time else { continue };
            if matches!(o.kind, Kind::Spinner) { continue; }
            let a = 1.0 - ((self.t - e.t) / 4000.0) as f32;
            let x = c.x + px((ht - o.start).clamp(-w[2], w[2]));
            p.line_segment([pos2(x, c.y - 14.0 * u), pos2(x, c.y + 14.0 * u)], Stroke::new(3.0 * u, Color32::WHITE.gamma_multiply(a)));
        }
    }

    /// Split 1v1 HUD centred on the divider: P1's score just above it, P2's just below (leader big,
    /// other small), name and acc/pp outward, the score gap in a pill on the centre of a thin bar
    /// that grows toward the leader. Combos stay in the corners. All numbers roll.
    fn split_hud(&self, rect: Rect, mid: f32, scene: &Scene) {
        let (u, p) = (self.u, self.p);
        let (a, b) = (&scene.players[0], &scene.players[1]);
        let (ra, rb) = (a.sim.rolling(self.t), b.sim.rolling(self.t));
        let num = |x: f64| format!("{}", x.round().max(0.0) as u64);
        let diff = ra.0 - rb.0;
        let (cx, th) = (rect.center().x, 6.0 * u);
        let track = Rect::from_min_max(pos2(rect.left(), mid - th / 2.0), pos2(rect.right(), mid + th / 2.0));
        p.rect_filled(track, 0.0, Color32::from_black_alpha(190));
        let frac = ((diff.abs() / ra.0.max(rb.0).max(1.0) * 4.0) as f32).min(1.0);
        let half = track.width() / 2.0;
        let lead_col = if diff >= 0.0 { a.color } else { b.color };
        if frac > 0.001 {
            let (x0, x1) = if diff >= 0.0 { (cx - half * frac, cx) } else { (cx, cx + half * frac) };
            p.rect_filled(Rect::from_min_max(pos2(x0, track.top()), pos2(x1, track.bottom())), 0.0, lead_col);
        }
        // gap pill on the centre of the bar
        let label = num(diff.abs());
        let f = font(24.0 * u);
        let lw = p.layout_no_wrap(label.clone(), f.clone(), lead_col).size().x;
        let pill = Rect::from_center_size(pos2(cx, mid), vec2(lw + 26.0 * u, 34.0 * u));
        p.rect_filled(pill, 17.0 * u, Color32::from_rgba_unmultiplied(14, 12, 16, 235));
        p.rect_stroke(pill, 17.0 * u, Stroke::new(2.0 * u, lead_col), egui::StrokeKind::Inside);
        p.text(pill.center(), Align2::CENTER_CENTER, label, f, lead_col);
        // centred stacks, outward from the pill: score, acc/pp, name
        let stack = |pv: &PlayerView, r: (f64, f64, f64), lead: bool, above: bool| {
            let dir = if above { -1.0 } else { 1.0 };
            let al = Align2([egui::Align::Center, if above { egui::Align::BOTTOM } else { egui::Align::TOP }]);
            let mut y = mid + dir * (pill.height() / 2.0 + 8.0 * u);
            let mut put = |text: &str, size: f32, col: Color32, score: bool| {
                let r = if score { self.hud_text("score", text, pos2(cx, y), al, size, col) } else { shadow_text(p, pos2(cx, y), al, text, font(size), col) };
                y += dir * (r.height() + 4.0 * u);
            };
            put(&num(r.0), if lead { 54.0 * u } else { 34.0 * u }, if lead { Color32::WHITE } else { Color32::from_white_alpha(200) }, true);
            put(&format!("{:.2}%  ·  {:.0}pp", r.1 * 100.0, r.2), 22.0 * u, Color32::from_white_alpha(200), false);
            put(&pv.name, 26.0 * u, pv.color, false);
        };
        stack(a, ra, diff >= 0.0, true);
        stack(b, rb, diff < 0.0, false);
    }

    /// Tournament-style bar: scores on both sides, difference in the middle, bar grows toward the leader.
    fn score_bar(&self, rect: Rect, scene: &Scene, top: f32) {
        let (u, p) = (self.u, self.p);
        let (a, b) = (&scene.players[0], &scene.players[1]);
        let (sa, sb) = (a.sim.rolling(self.t), b.sim.rolling(self.t));
        let sa = crate::sim::Stat { score: sa.0.round() as u64, accuracy: sa.1, pp: sa.2, ..Default::default() };
        let sb = crate::sim::Stat { score: sb.0.round() as u64, accuracy: sb.1, pp: sb.2, ..Default::default() };
        let m = 28.0 * u;
        let cx = rect.center().x;
        let bar_y = top + 44.0 * u; // whole bar ends ~170u down: cards stack 1v1 overlays below 9% of a 9:16 frame
        let half = rect.width() / 2.0 - m;
        p.rect_filled(Rect::from_min_max(pos2(rect.left() + m, bar_y), pos2(rect.right() - m, bar_y + 14.0 * u)), 7.0 * u, Color32::from_black_alpha(160));
        let diff = sa.score as i64 - sb.score as i64;
        let lead = sa.score.max(sb.score).max(1) as f32;
        let frac = (diff.unsigned_abs() as f32 / lead * 4.0).min(1.0);
        let (x0, x1, col) = if diff >= 0 { (cx - half * frac, cx, a.color) } else { (cx, cx + half * frac, b.color) };
        if frac > 0.0 {
            p.rect_filled(Rect::from_min_max(pos2(x0, bar_y), pos2(x1, bar_y + 14.0 * u)), 7.0 * u, col);
        }
        shadow_text(p, pos2(rect.left() + m, top), Align2::LEFT_TOP, &a.name, font(28.0 * u), a.color);
        shadow_text(p, pos2(rect.right() - m, top), Align2::RIGHT_TOP, &b.name, font(28.0 * u), b.color);
        self.hud_text("score", &sa.score.to_string(), pos2(rect.left() + m, bar_y + 20.0 * u), Align2::LEFT_TOP, 40.0 * u, Color32::WHITE);
        self.hud_text("score", &sb.score.to_string(), pos2(rect.right() - m, bar_y + 20.0 * u), Align2::RIGHT_TOP, 40.0 * u, Color32::WHITE);
        p.text(pos2(rect.left() + m, bar_y + 64.0 * u), Align2::LEFT_TOP, format!("{:.2}%  {:.0}pp", sa.accuracy * 100.0, sa.pp), font(24.0 * u), Color32::LIGHT_GRAY);
        p.text(pos2(rect.right() - m, bar_y + 64.0 * u), Align2::RIGHT_TOP, format!("{:.2}%  {:.0}pp", sb.accuracy * 100.0, sb.pp), font(24.0 * u), Color32::LIGHT_GRAY);
        shadow_text(p, pos2(cx, top + 18.0 * u), Align2::CENTER_CENTER, &format!("{}", diff.unsigned_abs()), font(34.0 * u), if diff >= 0 { a.color } else { b.color });
    }

    // ---------------------------------------------------------------- visual effects (stateless)

    /// Active combo accent colour blended toward warm kiai gold.
    fn vfx_kiai_accent(&self) -> Color32 {
        let base = if self.colors.is_empty() || self.map.objects.is_empty() {
            Color32::from_rgb(255, 200, 120)
        } else {
            let idx = self.map.objects.partition_point(|o| o.start <= self.t).saturating_sub(1);
            self.color(self.map.objects[idx].color)
        };
        lerp_color(base, Color32::from_rgb(255, 224, 150), 0.55)
    }

    /// Soft additive combo-coloured glow on hit circle and slider head hits (~600 ms fade).
    fn vfx_hit_lighting(&self, vfx: crate::settings::effects::Effects) {
        if !vfx.hit_lighting || vfx.hit_lighting_intensity <= 0.0 || self.colors.is_empty() { return; }
        const DUR: f64 = 600.0;
        let intensity = vfx.hit_lighting_intensity.clamp(0.0, 2.0);
        let ev = &self.sim.events;
        let from = ev.partition_point(|e| e.t < self.t - DUR);
        let to = ev.partition_point(|e| e.t <= self.t);
        if from >= to { return; }
        let from = from.max(to.saturating_sub(3));
        let skin_light = self.visible_sprite("lighting");
        let fallback = if skin_light.is_none() { Some(vfx_glow_tex(self.p.ctx())) } else { None };
        for e in &ev[from..to] {
            let Some(obj) = self.map.objects.get(e.obj) else { continue };
            let trigger = match e.kind {
                EventKind::Object(Judgement::Great | Judgement::Ok | Judgement::Meh) => matches!(obj.kind, Kind::Circle),
                EventKind::SliderHead(true) => matches!(obj.kind, Kind::Slider(_)),
                _ => false,
            };
            if !trigger { continue; }
            let dt = self.t - e.t;
            if dt < 0.0 || dt >= DUR { continue; }
            let k = (dt / DUR) as f32;
            let attack = ((dt / 55.0) as f32).clamp(0.0, 1.0);
            let env = attack * (1.0 - k) * (1.0 - k);
            let scale = 0.85 + 0.55 * ease_out_quad(k);
            let col = self.color(obj.color);
            let center = self.pf.pos(e.pos);
            if let Some(sp) = skin_light {
                let a = (env * 0.30 * intensity).clamp(0.0, 1.0);
                let sz = sp.size * (self.r / 64.0) * scale;
                vfx_draw_additive_tex(self.p, sp.tex.id(), Rect::from_center_size(center, sz), vfx_additive_tint(col, a));
            } else if let Some(tex) = &fallback {
                let a = (env * 0.28 * intensity).clamp(0.0, 1.0);
                let sz = Vec2::splat(self.r * 3.0 * scale);
                vfx_draw_additive_tex(self.p, tex.id(), Rect::from_center_size(center, sz), vfx_additive_tint(col, a));
            }
        }
    }

    /// Small deterministic spark burst flying out from 300/100 hits (~400 ms fade).
    fn vfx_hit_particles(&self, vfx: crate::settings::effects::Effects) {
        if !vfx.hit_particles || vfx.hit_particles_intensity <= 0.0 || self.colors.is_empty() { return; }
        const MAX_DUR: f64 = 400.0;
        let intensity = vfx.hit_particles_intensity.clamp(0.0, 2.0);
        let ev = &self.sim.events;
        let from = ev.partition_point(|e| e.t < self.t - MAX_DUR);
        let to = ev.partition_point(|e| e.t <= self.t);
        if from >= to { return; }
        let glow = vfx_glow_tex(self.p.ctx());
        for e in &ev[from..to] {
            let (count, is_great) = match e.kind {
                EventKind::Object(Judgement::Great) => (10usize, true),
                EventKind::Object(Judgement::Ok) => (6usize, false),
                _ => continue,
            };
            let Some(obj) = self.map.objects.get(e.obj) else { continue };
            if matches!(obj.kind, Kind::Spinner) { continue; }
            let dt = self.t - e.t;
            if dt < 0.0 || dt >= MAX_DUR { continue; }
            let center = self.pf.pos(e.pos);
            let base = self.color(obj.color);
            let spark_col = if is_great {
                lerp_color(base, Color32::WHITE, 0.42)
            } else {
                lerp_color(base, Color32::from_rgb(130, 235, 120), 0.45)
            };
            let speed_mult = 0.72 + 0.28 * intensity;
            for idx in 0..count {
                let seed = (e.obj as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15)
                    ^ (idx as u64).wrapping_mul(0xBF58_476D_1CE4_E5B9)
                    ^ 0x94D0_49BB_1331_11EB;
                let h_ang = vfx_hash(seed);
                let h_spd = vfx_hash(seed.wrapping_add(1));
                let h_life = vfx_hash(seed.wrapping_add(2));
                let h_sz = vfx_hash(seed.wrapping_add(3));
                let h_r0 = vfx_hash(seed.wrapping_add(4));
                let life = 270.0 + 130.0 * h_life as f64;
                if dt >= life { continue; }
                let p = (dt / life) as f32;
                let ang = (idx as f32 + 0.15 + 0.70 * h_ang) * (TAU / count as f32);
                let dir = vec2(ang.cos(), ang.sin());
                let start_d = self.r * (0.45 + 0.30 * h_r0);
                let travel = self.r * (0.95 + 1.10 * h_spd) * speed_mult;
                let ease = 1.0 - (1.0 - p).powi(3);
                let pos = center + dir * (start_d + travel * ease) + vec2(0.0, self.r * 0.16 * p * p);
                let prev_p = (p - 0.055).max(0.0);
                let prev_ease = 1.0 - (1.0 - prev_p).powi(3);
                let tail = center + dir * (start_d + travel * prev_ease) + vec2(0.0, self.r * 0.16 * prev_p * prev_p);
                let alpha = (1.0 - p) * (1.0 - p) * (0.6 * intensity).clamp(0.0, 0.8);
                if alpha <= 0.008 { continue; }
                let rad = (self.r * (0.032 + 0.024 * h_sz) * (1.0 - 0.55 * p)).max(1.0 * self.u);
                // Soft additive halo + short luminous streak + tiny hot core.
                vfx_draw_additive_tex(self.p, glow.id(), Rect::from_center_size(pos, Vec2::splat(rad * 6.0)), vfx_additive_tint(spark_col, alpha * 0.52));
                self.p.line_segment([tail, pos], Stroke::new((rad * 1.15).max(0.9), vfx_additive_tint(spark_col, alpha * 0.68)));
                self.p.circle_filled(pos, rad * 0.72, vfx_additive_tint(Color32::WHITE, alpha * 0.90));
            }
        }
    }

    /// Expanding rings spawned at the cursor position on each key press.
    fn vfx_cursor_ripples(&self, pl: &PlayerView, versus: bool, idx: usize, vfx: crate::settings::effects::Effects) {
        if !vfx.cursor_ripples || vfx.cursor_ripples_intensity <= 0.0 { return; }
        let cs_set = crate::settings::current().cursor;
        if !cs_set.show { return; }
        const DUR: f64 = 420.0;
        let intensity = vfx.cursor_ripples_intensity.clamp(0.0, 2.0);
        let frames = &pl.replay.frames;
        let i0 = frames.partition_point(|f| f.t < self.t - DUR);
        let i1 = frames.partition_point(|f| f.t <= self.t);
        if i0 >= i1 { return; }
        let mut prev = if i0 > 0 { frames[i0 - 1].keys } else { 0 };
        let mut presses: Vec<(f64, Pos2)> = Vec::new();
        for f in &frames[i0..i1] {
            let l_edge = (f.keys & 5 != 0) && (prev & 5 == 0);
            let r_edge = (f.keys & 10 != 0) && (prev & 10 == 0);
            if l_edge || r_edge {
                presses.push((f.t, pos2(f.x, f.y)));
            }
            prev = f.keys;
        }
        if presses.is_empty() { return; }
        let user_scale = cs_set.scale * if cs_set.scale_with_cs { self.r / self.pf.len(36.48) } else { 1.0 };
        let pcol = if versus {
            let [r, g, b] = cs_set.colors[idx.min(1)];
            Color32::from_rgb(r, g, b)
        } else {
            Color32::WHITE
        };
        let skin_ripple = if crate::settings::current().skin.skin_cursor { self.visible_sprite("cursor-ripple") } else { None };
        let cur_scale = self.pf.scale * UI_TO_OSU * user_scale;
        let keep = presses.len().saturating_sub(16);
        for &(pt, osu) in &presses[keep..] {
            let dt = self.t - pt;
            if dt < 0.0 || dt >= DUR { continue; }
            let k = (dt / DUR) as f32;
            let ease = ease_out_quad(k);
            let alpha = (1.0 - k) * (1.0 - k) * (0.22 * intensity).clamp(0.0, 0.6);
            if alpha <= 0.005 { continue; }
            let c = self.pf.pos(osu);
            if let Some(sp) = skin_ripple {
                let sc = 0.12 + 0.45 * ease;
                self.draw_sprite(sp, c, sp.size * cur_scale * sc, 0.0, pcol.gamma_multiply(alpha));
            } else {
                let rad = self.pf.len(8.0 + 16.0 * ease) * user_scale;
                let w_halo = (self.pf.len(1.6) * (1.0 - 0.50 * k)).max(1.0);
                let w_core = (self.pf.len(0.9) * (1.0 - 0.45 * k)).max(0.7);
                self.p.circle_stroke(c, rad, Stroke::new(w_halo, vfx_additive_tint(pcol, alpha * 0.35)));
                self.p.circle_stroke(c, rad, Stroke::new(w_core, pcol.gamma_multiply(alpha)));
            }
        }
    }

    /// Combo counter with brief accent flash and scale pop at every 100-combo milestone.
    fn vfx_combo_hud(&self, rect: Rect, combo_top_right: bool, m: f32, elem: crate::settings::hud::Element, pl: &PlayerView, combo: u32, vfx: crate::settings::effects::Effects) {
        let top_right = combo_top_right;
        let (pos, align, (sx, sy)) = if top_right { (rect.right_top() + vec2(-m, m), Align2::RIGHT_TOP, (-1.0, 1.0)) } else { (rect.left_bottom() + vec2(m, -m), Align2::LEFT_BOTTOM, (1.0, -1.0)) };
        let text = format!("{combo}x");
        const DUR: f64 = 550.0;
        let milestone_k = if vfx.combo_milestone && vfx.combo_milestone_intensity > 0.0 && combo >= 100 {
            let n = pl.sim.events.len().min(pl.sim.stats.len());
            let ev = &pl.sim.events[..n];
            let st = &pl.sim.stats[..n];
            let from = ev.partition_point(|e| e.t < self.t - DUR);
            let to = ev.partition_point(|e| e.t <= self.t);
            let mut found = None;
            for i in (from..to).rev() {
                let c = st[i].combo;
                let prev_c = if i > 0 { st[i - 1].combo } else { 0 };
                if c >= 100 && c / 100 > prev_c / 100 && combo >= (c / 100) * 100 {
                    let dt = self.t - ev[i].t;
                    if (0.0..DUR).contains(&dt) { found = Some((dt / DUR) as f32); }
                    break;
                }
            }
            found
        } else {
            None
        };
        self.hud_el(elem, |d| {
            let base_h = 84.0 * d.u;
            if let Some(k) = milestone_k {
                let intensity = vfx.combo_milestone_intensity.clamp(0.0, 2.0);
                let pop = if k < 0.16 {
                    ease_out_quad(k / 0.16)
                } else {
                    (1.0 - (k - 0.16) / 0.84).powi(2)
                };
                let gold = Color32::from_rgb(255, 218, 120);
                // Soft additive gold burst behind the combo digits.
                let glow_a = (pop * 0.48 * intensity).clamp(0.0, 0.85);
                if glow_a > 0.005 {
                    let glow = vfx_glow_tex(d.p.ctx());
                    let g_center = pos + vec2(sx * base_h * 0.85, sy * base_h * 0.45);
                    let g_sz = Vec2::splat(base_h * (2.6 + 1.2 * ease_out_quad(k)));
                    vfx_draw_additive_tex(d.p, glow.id(), Rect::from_center_size(g_center, g_sz), vfx_additive_tint(gold, glow_a));
                }
                let scale = 1.0 + 0.26 * pop * intensity.min(1.5);
                let tint = lerp_color(Color32::WHITE, gold, (pop * 0.85 * intensity.min(1.5)).clamp(0.0, 1.0));
                let main_rect = d.hud_text("combo", &text, pos, align, base_h * scale, tint);
                // Symmetrical expanding ghost echo centred on the combo digits.
                let echo_a = ((1.0 - k) * (1.0 - k) * 0.38 * intensity).clamp(0.0, 0.70);
                if echo_a > 0.005 {
                    let echo_h = base_h * (1.0 + 0.36 * ease_out_quad(k) * intensity.min(1.5));
                    d.hud_text("combo", &text, main_rect.center(), Align2::CENTER_CENTER, echo_h, gold.gamma_multiply(echo_a));
                }
            } else {
                d.hud_text("combo", &text, pos, align, base_h, Color32::WHITE);
            }
        });
    }

    /// Short red elliptical edge vignette pulse on a miss.
    fn vfx_miss_vignette(&self, rect: Rect, vfx: crate::settings::effects::Effects) {
        if !vfx.miss_vignette || vfx.miss_vignette_intensity <= 0.0 { return; }
        const DUR: f64 = 420.0;
        let ev = &self.sim.events;
        let from = ev.partition_point(|e| e.t < self.t - DUR);
        let to = ev.partition_point(|e| e.t <= self.t);
        let Some(miss) = ev[from..to].iter().rev().find(|e| matches!(e.kind, EventKind::Object(Judgement::Miss))) else { return };
        let dt = self.t - miss.t;
        if dt < 0.0 || dt >= DUR { return; }
        let k = (dt / DUR) as f32;
        let attack = ((dt / 35.0) as f32).clamp(0.0, 1.0);
        let env = attack * (1.0 - k) * (1.0 - k);
        let alpha = (env * 0.42 * vfx.miss_vignette_intensity.clamp(0.0, 2.0)).clamp(0.0, 0.80);
        if alpha <= 0.004 { return; }
        let tex = vfx_vignette_tex(self.p.ctx());
        self.p.image(tex.id(), rect, Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)), Color32::from_rgb(225, 28, 38).gamma_multiply(alpha));
    }
}

/// Rasterizes a slider body's exact union distance field in osu!px into an RGBA texture with
/// osu!stable/danser radial shading: outer shadow, ~1/8-radius border, 0.70-alpha gradient track.
fn rasterize_slider_body(
    s: &crate::data::Slider, p0: f32, p1: f32, r_osu: f32, border: [u8; 3], track: [u8; 3],
) -> (Rect, egui::ColorImage) {
    let total = *s.cum_len.last().unwrap_or(&0.0);
    let mut pts = Vec::new();
    let start_p = s.pos_at_progress(p0);
    pts.push(start_p);
    if total > 1e-3 && p1 > p0 {
        let (d0, d1) = (p0 * total, p1 * total);
        let mut last = start_p;
        for (&pt, &cl) in s.path.iter().zip(&s.cum_len) {
            if cl > d0 && cl < d1 && pt.distance_sq(last) >= 6.25 {
                pts.push(pt);
                last = pt;
            }
        }
        let end_p = s.pos_at_progress(p1);
        if end_p.distance_sq(last) > 1e-4 { pts.push(end_p); }
    }
    let (mut min_x, mut min_y, mut max_x, mut max_y) = (f32::INFINITY, f32::INFINITY, f32::NEG_INFINITY, f32::NEG_INFINITY);
    for &p in &pts {
        min_x = min_x.min(p.x); min_y = min_y.min(p.y);
        max_x = max_x.max(p.x); max_y = max_y.max(p.y);
    }
    let pad = r_osu + 2.0;
    min_x -= pad; min_y -= pad; max_x += pad; max_y += pad;
    let (w_osu, h_osu) = ((max_x - min_x).max(1.0), (max_y - min_y).max(1.0));
    let ppu = (640.0 / w_osu.max(h_osu)).min(2.0).max(0.5);
    let w = (w_osu * ppu).ceil().max(2.0) as usize;
    let h = (h_osu * ppu).ceil().max(2.0) as usize;
    let osu_rect = Rect::from_min_size(pos2(min_x, min_y), vec2(w as f32 / ppu, h as f32 / ppu));

    let mut dist_sq = vec![f32::INFINITY; w * h];
    let inv_ppu = 1.0 / ppu;
    let r_bound = r_osu + inv_ppu * 1.5;
    let splat_seg = |a: Pos2, b: Pos2, dist_sq: &mut [f32]| {
        let x0 = ((a.x.min(b.x) - r_bound - min_x) * ppu).floor().max(0.0) as usize;
        let x1 = (((a.x.max(b.x) + r_bound - min_x) * ppu).ceil() as usize).min(w - 1);
        let y0 = ((a.y.min(b.y) - r_bound - min_y) * ppu).floor().max(0.0) as usize;
        let y1 = (((a.y.max(b.y) + r_bound - min_y) * ppu).ceil() as usize).min(h - 1);
        let (abx, aby) = (b.x - a.x, b.y - a.y);
        let ab2 = abx * abx + aby * aby;
        let inv_ab2 = if ab2 > 1e-6 { 1.0 / ab2 } else { 0.0 };
        for py in y0..=y1 {
            let wy = min_y + (py as f32 + 0.5) * inv_ppu;
            let row = py * w;
            let dy_a = wy - a.y;
            for px in x0..=x1 {
                let wx = min_x + (px as f32 + 0.5) * inv_ppu;
                let dx_a = wx - a.x;
                let t = ((dx_a * abx + dy_a * aby) * inv_ab2).clamp(0.0, 1.0);
                let (dx, dy) = (dx_a - abx * t, dy_a - aby * t);
                let d2 = dx * dx + dy * dy;
                let slot = &mut dist_sq[row + px];
                if d2 < *slot { *slot = d2; }
            }
        }
    };
    if pts.len() == 1 {
        splat_seg(pts[0], pts[0], &mut dist_sq);
    } else {
        for seg in pts.windows(2) { splat_seg(seg[0], seg[1], &mut dist_sq); }
    }

    // Stable/lazer/danser radial profile: outer shadow -> ~1/8 border -> 0.70-alpha gradient track.
    let br = [border[0] as f32 / 255.0, border[1] as f32 / 255.0, border[2] as f32 / 255.0];
    let tr = [track[0] as f32 / 255.0, track[1] as f32 / 255.0, track[2] as f32 / 255.0];
    // Darken 0.1 at edge, stable/lazer lighten(0.5) toward centre.
    let outer = [tr[0] / 1.1, tr[1] / 1.1, tr[2] / 1.1];
    let inner = [(tr[0] * 1.125 + 0.25).min(1.0), (tr[1] * 1.125 + 0.25).min(1.0), (tr[2] * 1.125 + 0.25).min(1.0)];
    let track_alpha = 0.70f32;
    let shadow_end = 0.0664f32; // 34/512
    let border_end = 0.1934f32; // 34/512 + 65/512 (border width = 0.127 ~= 1/8 radius)
    let aa = (inv_ppu / r_osu).clamp(0.008, 0.03);
    let r_cut_sq = (r_osu * (1.0 + aa)).powi(2);
    let mut bytes = vec![0u8; w * h * 4];
    for (idx, &d2) in dist_sq.iter().enumerate() {
        if d2 >= r_cut_sq { continue; }
        let pos = 1.0 - d2.sqrt() / r_osu;
        let edge_a = smoothstep(-aa, aa, pos);
        let sa = 0.30 * (pos / shadow_end).clamp(0.0, 1.0) * edge_a;
        let shadow_p = [0.0f32, 0.0, 0.0, sa];
        let border_p = [br[0], br[1], br[2], 1.0];
        let u = ((pos - border_end) / (1.0 - border_end)).clamp(0.0, 1.0);
        let track_p = [
            (outer[0] + (inner[0] - outer[0]) * u) * track_alpha,
            (outer[1] + (inner[1] - outer[1]) * u) * track_alpha,
            (outer[2] + (inner[2] - outer[2]) * u) * track_alpha,
            track_alpha,
        ];
        let tb = smoothstep(shadow_end - aa, shadow_end + aa, pos);
        let tt = smoothstep(border_end - aa, border_end + aa, pos);
        let lerp4 = |a: [f32; 4], b: [f32; 4], k: f32| [
            a[0] + (b[0] - a[0]) * k,
            a[1] + (b[1] - a[1]) * k,
            a[2] + (b[2] - a[2]) * k,
            a[3] + (b[3] - a[3]) * k,
        ];
        let c = lerp4(lerp4(shadow_p, border_p, tb), track_p, tt);
        let o = idx * 4;
        bytes[o] = (c[0].clamp(0.0, 1.0) * 255.0).round() as u8;
        bytes[o + 1] = (c[1].clamp(0.0, 1.0) * 255.0).round() as u8;
        bytes[o + 2] = (c[2].clamp(0.0, 1.0) * 255.0).round() as u8;
        bytes[o + 3] = (c[3].clamp(0.0, 1.0) * 255.0).round() as u8;
    }
    (osu_rect, egui::ColorImage::from_rgba_premultiplied([w, h], &bytes))
}

/// Smooth cursor expand scale (1.0 -> 1.3 over 100ms on key press, 1.3 -> 1.0 on release).
fn cursor_expand_factor(r: &Replay, t: f64) -> f32 {
    let cur_down = r.cursor_at(t).keys != 0;
    let i1 = r.frames.partition_point(|f| f.t <= t);
    let i0 = r.frames.partition_point(|f| f.t < t - 100.0);
    let mut edge_t = None;
    let mut prev = if i0 > 0 { r.frames[i0 - 1].keys != 0 } else { false };
    for f in &r.frames[i0..i1] {
        let down = f.keys != 0;
        if down != prev { edge_t = Some((f.t, down)); }
        prev = down;
    }
    if let Some((et, down)) = edge_t {
        let k = ease_out_quad(((t - et) / 100.0) as f32);
        if down { 1.0 + 0.3 * k } else { 1.3 - 0.3 * k }
    } else if cur_down {
        1.3
    } else {
        1.0
    }
}

/// Presses (key-down edges) of K1, K2, M1, M2 up to `t`.
/// Stable K1/K2 also set M1/M2 bits and count as K; lazer button 1/2 count as K1/K2 when `lazer_as_keys` is true.
fn key_counts(r: &Replay, t: f64, lazer_as_keys: bool) -> [u32; 4] {
    let mut n = [0; 4];
    let mut was = [false; 4];
    for f in r.frames.iter().take_while(|f| f.t <= t) {
        let k = crate::data::replay::overlay_keys(f.keys, r.lazer, lazer_as_keys);
        for i in 0..4 { if k[i] && !was[i] { n[i] += 1; } }
        was = k;
    }
    n
}

#[derive(Default)]
struct Spin {
    /// Counted rotations (key held, capped rate, both directions).
    spins: f32,
    /// Signed total angle (rad), drives the visual rotation.
    angle: f32,
    /// Over the last 500 ms.
    rpm: f32,
    cleared_at: f64,
}

/// Spinner state at `t` from the cursor angle around the playfield centre. Counts only while a
/// key is held and caps the rate like the game (0.05 rad per map ms, ~477 rpm).
// ponytail: recomputed from the spinner start every frame (a few hundred frames); cache if long spinners get slow.
fn spin_state(r: &Replay, start: f64, end: f64, t: f64, needed: f32) -> Spin {
    let until = end.min(t);
    let mut s = Spin { cleared_at: f64::INFINITY, ..Default::default() };
    let ang = |f: &crate::data::replay::Frame| (f.y - 192.0).atan2(f.x - 256.0);
    let i0 = r.frames.partition_point(|f| f.t < start);
    let mut prev = r.cursor_at(start);
    let mut recent = 0.0f32;
    for f in r.frames[i0..].iter().take_while(|f| f.t <= until).copied().chain(std::iter::once(r.cursor_at(until))) {
        let dt = (f.t - prev.t).max(0.0) as f32;
        let mut d = ang(&f) - ang(&prev);
        if d > PI { d -= TAU } else if d < -PI { d += TAU }
        let d = if prev.keys != 0 { d.clamp(-0.05 * dt, 0.05 * dt) } else { 0.0 };
        s.angle += d;
        s.spins += d.abs() / TAU;
        if s.spins >= needed && s.cleared_at.is_infinite() { s.cleared_at = f.t; }
        if f.t > until - 500.0 { recent += d.abs(); }
        prev = f;
    }
    let window = (until - start).clamp(1.0, 500.0) as f32;
    s.rpm = recent / TAU * 60_000.0 / window;
    s
}

fn shadow_text(p: &Painter, pos: Pos2, align: Align2, s: &str, f: FontId, col: Color32) -> Rect {
    let off = (f.size * 0.06).max(1.0);
    p.text(pos + vec2(off, off), align, s, f.clone(), Color32::from_black_alpha((col.a() as f32 * 0.7) as u8));
    p.text(pos, align, s, f, col)
}

/// Returns `(kiai_envelope, beat_pulse)` in `0..=1` for the current map time.
fn vfx_kiai_state(map: &Map, t: f64, vfx: crate::settings::effects::Effects) -> (f32, f32) {
    if !vfx.kiai_pulse || vfx.kiai_pulse_intensity <= 0.0 { return (0.0, 0.0); }
    let env = map.kiai_envelope(t);
    if env <= 0.001 { return (0.0, 0.0); }
    let (off, beat_len) = map.beat_at(t);
    let beat_len = beat_len.max(1.0);
    let phase = ((t - off).rem_euclid(beat_len) / beat_len) as f32;
    // Soft cosine breathing, not a per-beat flash (a sharp beat flash strobes at 3+ Hz on fast maps).
    let beat = 0.5 + 0.5 * (phase * std::f32::consts::TAU).cos();
    (env, env * beat)
}

/// Slightly reduces `bg_dim` on each beat during kiai so the background breathes with the music.
fn vfx_kiai_bg_dim(bg_dim: f32, kiai_pulse: f32, vfx: crate::settings::effects::Effects) -> f32 {
    if !vfx.kiai_pulse || kiai_pulse <= 0.001 || bg_dim >= 0.995 { return bg_dim; }
    let boost = kiai_pulse * 0.07 * vfx.kiai_pulse_intensity.clamp(0.0, 2.0);
    (bg_dim - boost).clamp(0.0, 1.0)
}

/// Premultiplied colour with alpha = 0 so egui's `(One, OneMinusSrcAlpha)` blend adds `rgb` directly.
fn vfx_additive_tint(col: Color32, alpha: f32) -> Color32 {
    let a = alpha.clamp(0.0, 1.0);
    Color32::from_rgba_premultiplied(
        (col.r() as f32 * a).round() as u8,
        (col.g() as f32 * a).round() as u8,
        (col.b() as f32 * a).round() as u8,
        0,
    )
}

/// Draws a textured quad using additive premultiplied tint (skips only when RGB are all zero).
fn vfx_draw_additive_tex(p: &Painter, tex: egui::TextureId, rect: Rect, tint: Color32) {
    if rect.width() <= 0.0 || rect.height() <= 0.0 || (tint.r() == 0 && tint.g() == 0 && tint.b() == 0) { return; }
    let mut m = egui::Mesh::with_texture(tex);
    m.add_rect_with_uv(rect, Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)), tint);
    p.add(Shape::mesh(m));
}

/// Cached 128x128 smooth radial glow texture (white, Gaussian falloff reaching 0 cleanly before edge).
fn vfx_glow_tex(ctx: &egui::Context) -> egui::TextureHandle {
    let id = egui::Id::new("vfx_radial_glow_tex");
    if let Some(t) = ctx.data(|d| d.get_temp::<egui::TextureHandle>(id)) { return t; }
    const N: usize = 128;
    let mut bytes = vec![0u8; N * N * 4];
    for y in 0..N {
        let ny = (y as f32 + 0.5) / (N as f32 * 0.5) - 1.0;
        for x in 0..N {
            let nx = (x as f32 + 0.5) / (N as f32 * 0.5) - 1.0;
            let r2 = nx * nx + ny * ny;
            let v = if r2 >= 1.0 {
                0.0
            } else {
                let edge = 1.0 - r2;
                edge * edge * (-2.6 * r2).exp()
            };
            let b = (v.clamp(0.0, 1.0) * 255.0).round() as u8;
            let o = (y * N + x) * 4;
            bytes[o] = b; bytes[o + 1] = b; bytes[o + 2] = b; bytes[o + 3] = b;
        }
    }
    let tex = ctx.load_texture("vfx/radial_glow", egui::ColorImage::from_rgba_premultiplied([N, N], &bytes), egui::TextureOptions::LINEAR);
    ctx.data_mut(|d| d.insert_temp(id, tex.clone()));
    tex
}

/// Cached 128x128 smooth elliptical edge vignette texture (clear centre, soft edge/corner falloff).
/// Flashlight mask: clear centre, smooth falloff from 55% of the radius, black at and beyond it.
fn flashlight_tex(ctx: &egui::Context) -> egui::TextureHandle {
    let id = egui::Id::new("flashlight_mask_tex");
    if let Some(t) = ctx.data(|d| d.get_temp::<egui::TextureHandle>(id)) { return t; }
    const N: usize = 256;
    let mut bytes = vec![0u8; N * N * 4];
    for y in 0..N {
        for x in 0..N {
            let (nx, ny) = ((x as f32 + 0.5) / (N as f32 * 0.5) - 1.0, (y as f32 + 0.5) / (N as f32 * 0.5) - 1.0);
            let a = smoothstep(0.55, 1.0, (nx * nx + ny * ny).sqrt());
            bytes[(y * N + x) * 4 + 3] = (a * 255.0).round() as u8; // premultiplied black: rgb stays 0
        }
    }
    let tex = ctx.load_texture("flashlight_mask", egui::ColorImage::from_rgba_premultiplied([N, N], &bytes), egui::TextureOptions::LINEAR);
    ctx.data_mut(|d| d.insert_temp(id, tex.clone()));
    tex
}

fn vfx_vignette_tex(ctx: &egui::Context) -> egui::TextureHandle {
    let id = egui::Id::new("vfx_edge_vignette_tex");
    if let Some(t) = ctx.data(|d| d.get_temp::<egui::TextureHandle>(id)) { return t; }
    const N: usize = 128;
    let mut bytes = vec![0u8; N * N * 4];
    for y in 0..N {
        let ny = (y as f32 + 0.5) / (N as f32 * 0.5) - 1.0;
        for x in 0..N {
            let nx = (x as f32 + 0.5) / (N as f32 * 0.5) - 1.0;
            let d = (nx * nx + ny * ny).sqrt();
            let v = smoothstep(0.58, 1.38, d).powf(1.55);
            let b = (v.clamp(0.0, 1.0) * 255.0).round() as u8;
            let o = (y * N + x) * 4;
            bytes[o] = b; bytes[o + 1] = b; bytes[o + 2] = b; bytes[o + 3] = b;
        }
    }
    let tex = ctx.load_texture("vfx/edge_vignette", egui::ColorImage::from_rgba_premultiplied([N, N], &bytes), egui::TextureOptions::LINEAR);
    ctx.data_mut(|d| d.insert_temp(id, tex.clone()));
    tex
}

/// Stateless deterministic hash in `[0.0, 1.0)` (splitmix64 finalizer).
fn vfx_hash(mut x: u64) -> f32 {
    x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^= x >> 31;
    ((x >> 40) as u32) as f32 / (1u32 << 24) as f32
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::data::{HitObject, Hitsound, Mods, Slider, SliderTick};
    use crate::data::replay::Frame;
    use crate::sim::{HitEvent, Stat};

    pub fn synthetic_map() -> Map {
        let path: Vec<Pos2> = (0..=40).map(|k| pos2(150.0 + k as f32 * 5.0, 250.0 - (k as f32 * 0.15).sin() * 60.0)).collect();
        let mut cum = vec![0.0];
        for w in path.windows(2) { cum.push(cum.last().unwrap() + (w[1] - w[0]).length()); }
        let slider = Slider {
            ticks: vec![SliderTick { t: 1250.0, pos: path[20], kind: TickKind::Tick }, SliderTick { t: 1500.0, pos: path[40], kind: TickKind::Repeat }, SliderTick { t: 1964.0, pos: path[0], kind: TickKind::Tail }],
            path, cum_len: cum, spans: 2, span_dur: 500.0, edge_sounds: vec![],
        };
        let obj = |start: f64, end: f64, pos: Pos2, n: u32, color: usize, kind: Kind| HitObject { start, end, pos, new_combo: n == 1, combo_num: n, color, sound: Hitsound::default(), kind };
        Map {
            files: Default::default(), artist: "a".into(), title: "t".into(), version: "v".into(), creator: "c".into(), beatmap_id: 0, set_id: 0,
            cs: 4.0, ar: 9.0, od: 8.0, hp: 5.0, rate: 1.0,
            objects: vec![
                obj(600.0, 600.0, pos2(100.0, 100.0), 1, 0, Kind::Circle),
                obj(800.0, 800.0, pos2(200.0, 120.0), 2, 0, Kind::Circle),
                obj(1000.0, 2000.0, pos2(150.0, 250.0), 1, 1, Kind::Slider(slider)),
                obj(1300.0, 1300.0, pos2(400.0, 300.0), 2, 1, Kind::Circle),
                obj(2300.0, 4300.0, pos2(256.0, 192.0), 1, 2, Kind::Spinner),
            ],
            timing: vec![], breaks: vec![], combo_colors: vec![], stars: 5.0, max_combo: 10, stack_leniency: 0.7,
            audio_lead_in: 0.0, preview_time: 0.0, raw: Default::default(),
        }
    }

    pub fn synthetic_replay() -> Replay {
        Replay {
            path: Default::default(), player: "tester".into(), map_md5: String::new(),
            mods: Mods { bits: 0, acronyms: vec![], rate: 1.0 }, counts: Default::default(), score: 0, max_combo: 0, perfect: false, timestamp: 0,
            frames: (0..500).map(|k| { let t = k as f64 * 10.0; Frame { t, x: 256.0 + (t as f32 / 300.0).cos() * 150.0, y: 192.0 + (t as f32 / 200.0).sin() * 120.0, keys: if k % 20 < 5 { 5 } else { 0 } } }).collect(),
            lazer: false, mode: 0,
        }
    }

    fn synthetic_sim() -> SimResult {
        let ev = |t: f64, obj: usize, kind: EventKind, pos: Pos2| HitEvent { t, obj, kind, pos };
        let events = vec![ev(590.0, 0, EventKind::Object(Judgement::Great), pos2(100.0, 100.0)), ev(830.0, 1, EventKind::Object(Judgement::Ok), pos2(200.0, 120.0)), ev(1380.0, 3, EventKind::Object(Judgement::Miss), pos2(400.0, 300.0))];
        let stats = (1..=3).map(|k| Stat { combo: if k == 3 { 0 } else { k }, max_combo: 2, accuracy: 0.9, score: 1234 * k as u64, pp: 42.0, ..Default::default() }).collect();
        let mut objects = vec![ObjState::default(); 5];
        objects[0].hit_time = Some(590.0);
        objects[1].hit_time = Some(830.0);
        objects[2].hit_time = Some(1005.0);
        objects[2].tracking = vec![(1005.0, 2000.0)];
        objects[4].spins = 12.0;
        SimResult { events, objects, stats, ..Default::default() }
    }

    /// Renders the synthetic map at a few times; checks the frame isn't blank, writes PNGs if RENDER_OUT is set.
    #[test]
    fn draws_synthetic_frames() {
        let (map, rep, sim) = (synthetic_map(), synthetic_replay(), synthetic_sim());
        let empty = SimResult::default();
        let rep2 = { let mut r = synthetic_replay(); r.frames.iter_mut().for_each(|f| f.x = 512.0 - f.x); r };
        let mut off = crate::offscreen::Offscreen::new(540, 960).unwrap();
        let skin = crate::skin::current_stable_skin().and_then(|d| crate::skin::Skin::load(&d).ok());
        for (name, t, zoom, versus, s) in [("a", 900.0, 1.0, false, &sim), ("b", 1400.0, 1.6, false, &sim), ("c", 3000.0, 1.0, true, &sim), ("d", 1400.0, 1.0, false, &empty), ("e", 900.0, 1.0, false, &sim)] {
            let mut players = vec![PlayerView { replay: &rep, sim: s, name: "alice".into(), color: Color32::from_rgb(255, 120, 180) }];
            if versus { players.push(PlayerView { replay: &rep2, sim: s, name: "bob".into(), color: Color32::from_rgb(100, 200, 255) }); }
            let scene = Scene { clear: true,
                map: &map, players, time: t, camera: Camera { center: if zoom > 1.0 { pos2(200.0, 230.0) } else { pos2(256.0, 192.0) }, zoom },
                hud: HudOptions { hit_errors: true, ..Default::default() }, bg: None, bg_dim: 0.8, skin: if name == "e" { skin.as_ref() } else { None },
            };
            let px = off.render(|ctx| draw(&ctx.layer_painter(egui::LayerId::background()), ctx.content_rect(), &scene)).unwrap();
            assert!(px.chunks_exact(4).any(|c| c[..3] != px[..3]), "frame {name} is blank");
            if let Ok(dir) = std::env::var("RENDER_OUT") {
                image::save_buffer(format!("{dir}/synthetic_{name}.png"), &px, 540, 960, image::ColorType::Rgba8).unwrap();
            }
        }
    }

    #[test]
    fn keys_spins_snake() {
        // synthetic replay: K1 (keys=5) held for 5 of every 20 frames -> one press per 200 ms
        let rep = synthetic_replay();
        assert_eq!(key_counts(&rep, 1999.0, true), [10, 0, 0, 0]);
        // cursor circling the centre once per second, key held: ~3 spins after 3 s, ~60 rpm
        let mut r = synthetic_replay();
        r.frames = (0..=400).map(|k| { let t = k as f64 * 10.0; let a = (t / 1000.0) as f32 * TAU; Frame { t, x: 256.0 + 100.0 * a.cos(), y: 192.0 + 100.0 * a.sin(), keys: 1 } }).collect();
        let sp = spin_state(&r, 0.0, 4000.0, 3000.0, 2.0);
        assert!((sp.spins - 3.0).abs() < 0.05 && (sp.rpm - 60.0).abs() < 3.0, "{} spins {} rpm", sp.spins, sp.rpm);
        assert!((sp.cleared_at - 2000.0).abs() <= 10.0);
        // snaking: half grown at preempt/6 after appearing; shrink-out on the last span
        let map = synthetic_map();
        let (o, Kind::Slider(sl)) = (&map.objects[2], &map.objects[2].kind) else { unreachable!() };
        let sim = SimResult::default();
        let ctx = egui::Context::default();
        let p = Painter::new(ctx, egui::LayerId::background(), Rect::ZERO);
        let mk = |t: f64, snake_out: bool| D { p: &p, pf: Playfield::new(Rect::ZERO, Camera::default()), map: &map, sim: &sim, t, hd: false, replay: None, objs: crate::settings::objects::Objects { snaking_out: snake_out, ..Default::default() }, sk: None, skin: None, colors: vec![], r: 1.0, u: 1.0 };
        let pre = map.preempt();
        assert_eq!(mk(o.start - pre + pre / 6.0, false).snake(o, sl), (0.0, 0.5));
        assert_eq!(mk(1750.0, false).snake(o, sl), (0.0, 1.0));
        assert_eq!(mk(1750.0, true).snake(o, sl), (0.0, 0.5)); // 2 spans: ends at the head, tail side eaten
        // lazer fade-in: 400 ms * min(1, preempt / 450)
        assert!((mk(0.0, false).fade_in() - 400.0).abs() < 1e-6);
    }

    #[test]
    fn slider_sdf_no_overlap_double_darken() {
        // Self-crossing figure-8 / loopback slider: centre pixel alpha must stay ~0.70, not compound to 1.0.
        let path = vec![pos2(100.0, 100.0), pos2(200.0, 100.0), pos2(150.0, 100.0)];
        let cum_len = vec![0.0, 100.0, 150.0];
        let sl = Slider { path, cum_len, spans: 1, span_dur: 500.0, ticks: vec![], edge_sounds: vec![] };
        let (_rect, img) = rasterize_slider_body(&sl, 0.0, 1.0, 36.0, [255, 255, 255], [40, 120, 220]);
        let mid = img.pixels[(img.size[1] / 2) * img.size[0] + (img.size[0] / 2)];
        // Track alpha is 0.70 (~179); border alpha is 255. Centre must be around 179 (within +/-5).
        assert!((mid.a() as i32 - 179).abs() <= 5, "expected ~179 track alpha, got {}", mid.a());
        // Border pixel must exist with alpha ~255.
        assert!(img.pixels.iter().any(|c| c.a() >= 250 && c.r() >= 250));
    }

    #[test]
    fn lazer_and_stable_key_overlay_mapping() {
        let mk = |lazer: bool, seq: &[(f64, u8)]| Replay {
            lazer,
            frames: seq.iter().map(|&(t, keys)| Frame { t, x: 256.0, y: 192.0, keys }).collect(),
            ..synthetic_replay()
        };

        // Lazer replay: legacy encoder only writes bit 1 / bit 2 (never K1=4 / K2=8).
        let lz = mk(true, &[(0.0, 0), (10.0, 1), (20.0, 0), (30.0, 2), (40.0, 3), (50.0, 0)]);
        assert_eq!(lz.overlay_keys_at(10.0, true), [true, false, false, false]);  // bit 1 -> K1
        assert_eq!(lz.overlay_keys_at(30.0, true), [false, true, false, false]);  // bit 2 -> K2
        assert_eq!(lz.overlay_keys_at(40.0, true), [true, true, false, false]);   // bits 1|2 -> K1+K2
        assert_eq!(key_counts(&lz, 100.0, true), [2, 1, 0, 0]);
        // Opting out treats lazer presses as M1/M2.
        assert_eq!(lz.overlay_keys_at(10.0, false), [false, false, true, false]);
        assert_eq!(key_counts(&lz, 100.0, false), [0, 0, 2, 1]);

        // Stable replay: K1=1|4 (5), K2=2|8 (10), M1=1, M2=2, M1+K2=1|2|8 (11).
        let st = mk(false, &[(0.0, 0), (10.0, 5), (20.0, 0), (30.0, 1), (40.0, 0), (50.0, 10), (60.0, 0), (70.0, 2), (80.0, 0), (90.0, 11), (100.0, 0)]);
        assert_eq!(st.overlay_keys_at(10.0, true), [true, false, false, false]);  // 1|4 -> K1
        assert_eq!(st.overlay_keys_at(30.0, true), [false, false, true, false]);  // 1 -> M1
        assert_eq!(st.overlay_keys_at(50.0, true), [false, true, false, false]);  // 2|8 -> K2
        assert_eq!(st.overlay_keys_at(70.0, true), [false, false, false, true]);  // 2 -> M2
        assert_eq!(st.overlay_keys_at(90.0, true), [false, true, true, false]);   // 1|2|8 -> K2+M1
        assert_eq!(key_counts(&st, 120.0, true), [1, 2, 2, 1]);
    }

    #[test]
    fn vfx_additive_and_deterministic() {
        // Verify premultiplied alpha=0 additive glow brightens an existing background pixel in wgpu.
        let mut off = crate::offscreen::Offscreen::new(128, 128).unwrap();
        let px1 = off.render(|ctx| {
            let p = ctx.layer_painter(egui::LayerId::background());
            let r = ctx.content_rect();
            p.rect_filled(r, 0.0, Color32::from_rgb(20, 30, 50));
            let glow = vfx_glow_tex(ctx);
            vfx_draw_additive_tex(&p, glow.id(), r, vfx_additive_tint(Color32::from_rgb(200, 100, 50), 0.8));
        }).unwrap();
        let mid = &px1[(64 * 128 + 64) * 4..][..4];
        assert!(mid[0] > 100 && mid[1] > 60 && mid[2] >= 50, "additive glow did not brighten centre: {mid:?}");

        // Verify full frame draw with kiai + hit lighting + particles + ripples + miss + 100-combo milestone is deterministic.
        let mut map = synthetic_map();
        map.timing = vec![
            crate::data::map::TimingPoint { time: 0.0, beat_len: 500.0, meter: 4, sample_set: 1, sample_index: 0, volume: 100, uninherited: true, kiai: false },
            crate::data::map::TimingPoint { time: 500.0, beat_len: -100.0, meter: 4, sample_set: 1, sample_index: 0, volume: 100, uninherited: false, kiai: true },
        ];
        let rep = synthetic_replay();
        let mut sim = synthetic_sim();
        sim.stats[0].combo = 99;
        sim.stats[1].combo = 100; // milestone at t = 830ms
        let mut off2 = crate::offscreen::Offscreen::new(360, 640).unwrap();
        let render_once = |off: &mut crate::offscreen::Offscreen, t: f64| {
            let scene = Scene { clear: true,
                map: &map,
                players: vec![PlayerView { replay: &rep, sim: &sim, name: "a".into(), color: Color32::from_rgb(255, 120, 180) }],
                time: t, camera: Camera::default(),
                hud: HudOptions::default(), bg: None, bg_dim: 0.8, skin: None,
            };
            off.render(|ctx| draw(&ctx.layer_painter(egui::LayerId::background()), ctx.content_rect(), &scene)).unwrap()
        };
        // t = 880ms: hit lighting + particles (from t=830), cursor ripple, kiai pulse, and 100-combo milestone active.
        let a = render_once(&mut off2, 880.0);
        let b = render_once(&mut off2, 880.0);
        assert_eq!(a, b, "VFX rendering must be strictly deterministic");
        // t = 1430ms: miss vignette active (miss at t=1380).
        let m_frame = render_once(&mut off2, 1430.0);
        let corner = &m_frame[0..4];
        assert!(corner[0] > corner[1] && corner[0] > corner[2], "expected red miss vignette at frame corner, got {corner:?}");
    }

    /// `cargo test --release -- --ignored bench_1080x1920 --nocapture`
    #[test]
    #[ignore]
    fn bench_1080x1920() {
        let (map, rep, sim) = (synthetic_map(), synthetic_replay(), synthetic_sim());
        let mut off = crate::offscreen::Offscreen::new(1080, 1920).unwrap();
        let mut buf = vec![0u8; 1080 * 1920 * 4];
        let n = 240;
        let t0 = std::time::Instant::now();
        for k in 0..n {
            let scene = Scene { clear: true,
                map: &map, players: vec![PlayerView { replay: &rep, sim: &sim, name: "a".into(), color: Color32::WHITE }],
                time: 500.0 + k as f64 * 16.0, camera: Camera { center: pos2(256.0, 192.0), zoom: 1.6 },
                hud: HudOptions::default(), bg: None, bg_dim: 0.8, skin: None,
            };
            off.render_into(&mut buf, |ctx| draw(&ctx.layer_painter(egui::LayerId::background()), ctx.content_rect(), &scene)).unwrap();
        }
        let fps = n as f64 / t0.elapsed().as_secs_f64();
        eprintln!("1080x1920: {fps:.1} fps");
    }

    /// Real replay -> PNGs. `REPLAY=/path.osr RENDER_OUT=dir cargo test -- --ignored golden_real_replay --nocapture`
    #[test]
    #[ignore]
    fn golden_real_replay() {
        let path = std::env::var("REPLAY").map(std::path::PathBuf::from).unwrap_or_else(|_| {
            std::env::home_dir().unwrap().join("replay/-Chandler- - xi - Blue Zenith [FOUR DIMENSIONS] (2020-04-01 00.51.02) [osu!].osr")
        });
        let out = std::env::var("RENDER_OUT").unwrap_or_else(|_| "/tmp".into());
        let rep = Replay::load(&path).unwrap();
        let files = if let Ok(mp) = std::env::var("MAP") {
            let osu = std::path::PathBuf::from(mp);
            crate::data::MapFiles { dir: osu.parent().map(|p| p.to_path_buf()), osu, ..Default::default() }
        } else {
            crate::data::find_map(&rep.map_md5).expect("map not found (set MAP=/path/to/map.osu if osu!.db drive is unmounted)")
        };
        let map = Map::load(files, &rep.mods).unwrap();
        let sim = crate::sim::simulate(&map, &rep);
        eprintln!("{} objects, sim {} events, mods {}", map.objects.len(), sim.events.len(), rep.mods.label());
        let w: u32 = std::env::var("WIDTH").ok().and_then(|v| v.parse().ok()).unwrap_or(1080);
        let h: u32 = std::env::var("HEIGHT").ok().and_then(|v| v.parse().ok()).unwrap_or(1920);
        let mut off = crate::offscreen::Offscreen::new(w, h).unwrap();
        let bg = map.files.bg.as_ref().and_then(|p| load_image_texture(off.ctx(), p));
        eprintln!("bg {:?} loaded={}", map.files.bg, bg.is_some());
        let skin_override = std::env::var("SKIN").ok().map(std::path::PathBuf::from);
        let use_skin_all = skin_override.is_some();
        let skin = skin_override.or_else(crate::skin::current_stable_skin).and_then(|d| crate::skin::Skin::load(&d).ok());
        eprintln!("skin loaded={:?}", skin.as_ref().map(|s| &s.name));
        let rep2 = std::env::var("REPLAY2").ok().map(|p| Replay::load(std::path::Path::new(&p)).unwrap());
        let sim2 = rep2.as_ref().map(|r| crate::sim::simulate(&map, r));
        let first = map.objects.first().map_or(0.0, |o| o.start);
        let mut worst = std::time::Duration::ZERO;
        // TIMES=ms,ms,... (map time) overrides the 6 evenly spaced frames
        let times: Vec<f64> = std::env::var("TIMES").map(|v| v.split(',').filter_map(|x| x.trim().parse().ok()).collect())
            .unwrap_or_else(|_| (0..6).map(|k| first + (map.end_time() - first) * k as f64 / 6.0 + 3000.0).collect());
        for (k, &t) in times.iter().enumerate() {
            let cur = rep.cursor_at(t);
            let zoom = if w < h && k % 2 == 1 { 1.6 } else { 1.0 };
            let mut players = vec![PlayerView { replay: &rep, sim: &sim, name: rep.player.clone(), color: Color32::from_rgb(255, 120, 180) }];
            if let (Some(r2), Some(s2)) = (&rep2, &sim2) {
                players.push(PlayerView { replay: r2, sim: s2, name: format!("{} (2)", r2.player), color: Color32::from_rgb(100, 200, 255) });
            }
            let scene = Scene { clear: true,
                map: &map, players,
                time: t, camera: Camera { center: if zoom > 1.0 { pos2(cur.x, cur.y) } else { pos2(256.0, 192.0) }, zoom },
                hud: HudOptions { hit_errors: true, ..Default::default() }, bg: bg.as_ref().map(|b| b.id()), bg_dim: 0.75,
                skin: if use_skin_all || k >= 3 { skin.as_ref() } else { None },
            };
            let t0 = std::time::Instant::now();
            let px = off.render(|ctx| draw(&ctx.layer_painter(egui::LayerId::background()), ctx.content_rect(), &scene)).unwrap();
            worst = worst.max(t0.elapsed());
            image::save_buffer(format!("{out}/real_{k}.png"), &px, w, h, image::ColorType::Rgba8).unwrap();
        }
        eprintln!("worst frame {worst:?}");
    }
}
