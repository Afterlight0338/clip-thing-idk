//! Intro/outro cards, stage overlays, captions, cut transitions, and thumbnails.
//! Painted with an `egui::Painter` so preview and offscreen export share one code path.
//! Look follows osu!lazer: the song-select wedge for the intro, the results screen for the outro.
use crate::data::Counts;
use crate::project::{ElementOverride, Mode, Orientation, Transition};
use crate::sim::Stat;
use egui::epaint::{Mesh, Vertex};
use egui::{Align2, Color32, CornerRadius, FontFamily, FontId, Painter, Pos2, Rect, Shape, Stroke, TextureId, Vec2, pos2, vec2};
use std::f32::consts::PI;

#[derive(Clone, Debug, Default)]
pub struct CardInfo {
    pub player: String,
    pub opponent: Option<String>,
    pub artist: String,
    pub title: String,
    pub version: String,
    pub creator: String,
    pub stars: f64,
    pub mods: String,
    pub bpm: f64,
    pub length_s: f64,
    pub stat: Stat,
    pub opp_stat: Option<Stat>,
    /// Map max combo (FC = no misses and combo near this, i.e. no slider breaks).
    pub map_max_combo: u32,
    pub bg: Option<TextureId>,
    pub bg_size: Vec2,
    /// Player pictures (player 1, opponent); initials are drawn when missing.
    pub avatar: Option<TextureId>,
    pub opp_avatar: Option<TextureId>,
    /// Song-select style map details (mod- and rate-adjusted).
    pub stats: MapStats,
    /// osu! rank line per player ("#1,234 · JP #56"), from the API.
    pub ranks: [Option<String>; 2],
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct MapStats { pub cs: f32, pub hp: f32, pub od: f32, pub ar: f32, pub circles: u32, pub sliders: u32 }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TemplateKind { SoloRanked, VersusRanked, Plain }

#[derive(Clone, Debug)]
pub struct Template {
    pub id: String,
    pub name: String,
    pub kind: TemplateKind,
    pub accent: Color32,
    pub intro_ms: f64,
    pub outro_ms: f64,
    pub show_bg: bool,
    pub show_stage_overlay: bool,
}

pub fn builtin_templates() -> Vec<Template> {
    let t = |id: &str, name: &str, kind, accent, intro_ms, outro_ms| Template {
        id: id.into(), name: name.into(), kind, accent, intro_ms, outro_ms, show_bg: true, show_stage_overlay: true,
    };
    vec![
        t("solo_ranked", "Solo Ranked", TemplateKind::SoloRanked, PINK, 2400.0, 3500.0),
        t("versus_ranked", "1v1 Versus Ranked", TemplateKind::VersusRanked, PINK, 3200.0, 4800.0),
        t("plain", "Plain Minimal", TemplateKind::Plain, WHITE, 1500.0, 2400.0),
    ]
}

pub fn find_template(id: &str) -> Template {
    builtin_templates().into_iter().find(|t| t.id == id).unwrap_or_else(|| builtin_templates().remove(0))
}

pub fn auto_template(mode: Mode, _orientation: Orientation) -> &'static str {
    match mode { Mode::Solo => "solo_ranked", Mode::Versus => "versus_ranked" }
}

pub fn element_ids(t: &Template) -> Vec<&'static str> {
    match t.kind {
        TemplateKind::SoloRanked => vec!["player", "badge", "map_card", "title", "grade", "stats", "stage_map", "stage_player", "stage_stars"],
        TemplateKind::VersusRanked => vec!["player", "opponent", "vs_badge", "map_card", "title", "winner", "grade", "stats", "stage_map", "stage_player", "stage_stars"],
        TemplateKind::Plain => vec!["title", "player", "grade", "stats", "stage_map"],
    }
}

pub fn card_durations(t: &Template) -> (f64, f64) { (t.intro_ms, t.outro_ms) }

// ---------------------------------------------------------------------------
// osu! palette
// ---------------------------------------------------------------------------

const PINK: Color32 = Color32::from_rgb(255, 102, 171);
const WHITE: Color32 = Color32::WHITE;
const MUTED: Color32 = Color32::from_rgb(178, 182, 196);
const BACK: Color32 = Color32::from_rgb(24, 21, 28);

const fn hex(h: u32) -> Color32 { Color32::from_rgb((h >> 16) as u8, (h >> 8) as u8, h as u8) }

/// osu!lazer's star-rating spectrum.
fn star_color(stars: f64) -> Color32 {
    const STOPS: [(f32, u32); 11] = [(0.1, 0x4290FB), (1.25, 0x4FC0FF), (2.0, 0x4FFFD5), (2.5, 0x7CFF4F), (3.3, 0xF6F05C), (4.2, 0xFF8068),
        (4.9, 0xFF4E6F), (5.8, 0xC645B8), (6.7, 0x6563DE), (7.7, 0x18158E), (9.0, 0x000000)];
    let s = stars as f32;
    if s < 0.1 { return hex(0xAAAAAA); }
    STOPS.windows(2).find(|w| s < w[1].0)
        .map(|w| hex(w[0].1).lerp_to_gamma(hex(w[1].1), (s - w[0].0) / (w[1].0 - w[0].0)))
        .unwrap_or(hex(0))
}

/// Star colour readable as text on dark gameplay (the spectrum goes to black past 7*).
fn star_text_color(stars: f64) -> Color32 { if stars >= 6.5 { hex(0xFFD966) } else { star_color(stars) } }

/// lazer mod-type colours: reduction / increase / automation / conversion / fun.
fn mod_color(m: &str) -> Color32 {
    hex(match m {
        "EZ" | "NF" | "HT" | "DC" => 0xB2FF66,
        "HR" | "SD" | "PF" | "DT" | "NC" | "HD" | "FL" | "BL" | "ST" | "AC" | "FI" => 0xFF6666,
        "RX" | "AP" | "SO" | "AT" | "CN" => 0x66CCFF,
        "TP" | "DA" | "CL" | "MR" | "AL" | "SG" | "RD" => 0xB266FF,
        "SV2" | "TD" => 0xFFD966,
        _ => 0xFF66AA,
    })
}

/// lazer rank colours (OsuColour.ForRank).
fn rank_color(label: &str) -> Color32 {
    hex(match label { "SS" => 0xDE31AE, "S" => 0x02B5C3, "A" => 0x88DA20, "B" => 0xE3B130, "C" => 0xFF8E5D, _ => 0xFF5A5A })
}

// ---------------------------------------------------------------------------
// Overrides & helpers
// ---------------------------------------------------------------------------

struct Ov<'a> { hidden: bool, pos: Option<[f32; 2]>, scale: f32, color: Option<Color32>, text: Option<&'a str> }

fn get_ov<'a>(ovs: &'a [ElementOverride], id: &str) -> Ov<'a> {
    match ovs.iter().find(|o| o.id == id) {
        Some(o) => Ov {
            hidden: o.hidden, pos: o.pos, scale: o.scale.unwrap_or(1.0).clamp(0.2, 4.0),
            color: o.color.map(|[r, g, b, a]| Color32::from_rgba_unmultiplied(r, g, b, a)),
            text: o.text.as_deref().filter(|s| !s.is_empty()),
        },
        None => Ov { hidden: false, pos: None, scale: 1.0, color: None, text: None },
    }
}

fn ov_pos(frame: Rect, default: Pos2, ov: &Ov<'_>) -> Pos2 {
    match ov.pos { Some([nx, ny]) => pos2(frame.left() + nx * frame.width(), frame.top() + ny * frame.height()), None => default }
}

fn clamp01(x: f32) -> f32 { x.clamp(0.0, 1.0) }
fn sub_progress(p: f32, start: f32, end: f32) -> f32 { if end <= start { if p >= end { 1.0 } else { 0.0 } } else { clamp01((p - start) / (end - start)) } }
fn ease_out(t: f32) -> f32 { 1.0 - (1.0 - clamp01(t)).powi(3) }
fn ease_in(t: f32) -> f32 { clamp01(t).powi(3) }

fn with_alpha(c: Color32, alpha: f32) -> Color32 {
    Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), ((c.a() as f32) * clamp01(alpha)).round().clamp(0.0, 255.0) as u8)
}

fn acc_percent(acc: f64) -> f64 { if acc <= 1.0 { acc * 100.0 } else { acc } }
fn fmt_acc(acc: f64) -> String { format!("{:.2}%", acc_percent(acc)) }
fn fmt_duration(secs: f64) -> String { let t = secs.max(0.0).round() as u64; format!("{}:{:02}", t / 60, t % 60) }

fn fmt_score(score: u64) -> String {
    let s = score.to_string();
    let mut out = String::with_capacity(s.len() + s.len() / 3);
    for (i, ch) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) { out.push(','); }
        out.push(ch);
    }
    out
}

fn parse_mods(mods: &str) -> Vec<String> {
    let raw = mods.trim().trim_start_matches('+').trim();
    if raw.is_empty() || raw.eq_ignore_ascii_case("NM") { return vec![]; }
    if raw.contains(',') || raw.contains(' ') {
        return raw.split(|c: char| c == ',' || c.is_whitespace() || c == '+')
            .map(|s| s.trim().to_uppercase()).filter(|s| !s.is_empty() && s != "NM").collect();
    }
    let up = raw.to_uppercase();
    if up.len() >= 4 && up.len().is_multiple_of(2) && up.is_ascii() {
        up.as_bytes().chunks(2).map(|c| String::from_utf8_lossy(c).into_owned()).collect()
    } else { vec![up] }
}

fn fmt_mods(mods: &str) -> String {
    let list = parse_mods(mods);
    if list.is_empty() { String::new() } else { format!("+{}", list.join("")) }
}

/// compose passes the opponent as "name +MODS".
fn split_mods(s: &str) -> (&str, &str) { s.rsplit_once(" +").unwrap_or((s, "")) }

fn is_fc(info: &CardInfo) -> bool {
    info.stat.counts.miss == 0 && info.map_max_combo > 0
        && info.stat.max_combo.max(info.stat.combo) as f64 >= info.map_max_combo as f64 * 0.99
}

// ---------------------------------------------------------------------------
// Grade calculation
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Grade { pub label: &'static str, pub silver: bool, pub color: Color32 }

pub fn compute_grade(counts: Counts, accuracy: f64, mods: &str) -> Grade {
    let silver_mod = parse_mods(mods).iter().any(|m| m == "HD" || m == "FL");
    let total = counts.n300 + counts.n100 + counts.n50 + counts.miss;
    let label = if total > 0 {
        let (r300, r50) = (counts.n300 as f64 / total as f64, counts.n50 as f64 / total as f64);
        if counts.n100 == 0 && counts.n50 == 0 && counts.miss == 0 { "SS" }
        else if r300 > 0.90 && r50 <= 0.01 && counts.miss == 0 { "S" }
        else if (r300 > 0.80 && counts.miss == 0) || r300 > 0.90 { "A" }
        else if (r300 > 0.70 && counts.miss == 0) || r300 > 0.80 { "B" }
        else if r300 > 0.60 { "C" } else { "D" }
    } else {
        let pct = acc_percent(accuracy);
        if (pct - 100.0).abs() < 1e-4 { "SS" } else if pct >= 93.5 { "S" }
        else if pct >= 85.0 { "A" } else if pct >= 75.0 { "B" } else if pct >= 65.0 { "C" } else { "D" }
    };
    let silver = silver_mod && (label == "SS" || label == "S");
    let color = if silver { rank_color(label).lerp_to_gamma(hex(0xDDE6F0), 0.7) } else { rank_color(label) };
    Grade { label, silver, color }
}

// ---------------------------------------------------------------------------
// Drawing primitives
// ---------------------------------------------------------------------------

fn cover_uv(dst: Rect, src_size: Vec2) -> Rect {
    if src_size.x <= 0.0 || src_size.y <= 0.0 || dst.width() <= 0.0 || dst.height() <= 0.0 {
        return Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
    }
    let (dst_ar, src_ar) = (dst.width() / dst.height(), src_size.x / src_size.y);
    if src_ar > dst_ar {
        let pad = (1.0 - (dst_ar / src_ar).clamp(0.01, 1.0)) * 0.5;
        Rect::from_min_max(pos2(pad, 0.0), pos2(1.0 - pad, 1.0))
    } else {
        let pad = (1.0 - (src_ar / dst_ar).clamp(0.01, 1.0)) * 0.5;
        Rect::from_min_max(pos2(0.0, pad), pos2(1.0, 1.0 - pad))
    }
}

fn paint_scrim_v(p: &Painter, rect: Rect, top: Color32, bottom: Color32) {
    let mut mesh = Mesh::default();
    let uv = pos2(0.0, 0.0);
    for (pos, color) in [(rect.left_top(), top), (rect.right_top(), top), (rect.right_bottom(), bottom), (rect.left_bottom(), bottom)] {
        mesh.vertices.push(Vertex { pos, uv, color });
    }
    mesh.indices.extend_from_slice(&[0, 1, 2, 0, 2, 3]);
    p.add(Shape::mesh(mesh));
}

fn paint_radial_vignette(p: &Painter, rect: Rect, inner: Color32, outer: Color32, inner_scale: f32) {
    let segs = 28usize;
    let c = rect.center();
    let (rx_out, ry_out) = (rect.width() * 0.78, rect.height() * 0.78);
    let s = 0.5 * inner_scale.clamp(0.05, 0.95);
    let (rx_in, ry_in) = (rect.width() * s, rect.height() * s);
    let mut mesh = Mesh::default();
    let uv = pos2(0.0, 0.0);
    for i in 0..segs {
        let a = (i as f32 / segs as f32) * 2.0 * PI;
        let (ca, sa) = (a.cos(), a.sin());
        mesh.vertices.push(Vertex { pos: pos2(c.x + rx_in * ca, c.y + ry_in * sa), uv, color: inner });
        mesh.vertices.push(Vertex { pos: pos2(c.x + rx_out * ca, c.y + ry_out * sa), uv, color: outer });
    }
    for i in 0..segs {
        let (i0, j0) = ((i * 2) as u32, (((i + 1) % segs) * 2) as u32);
        mesh.indices.extend_from_slice(&[i0, i0 + 1, j0 + 1, i0, j0 + 1, j0]);
    }
    p.add(Shape::mesh(mesh));
}

/// Map background dimmed to `bright`, darkening towards the bottom.
fn draw_backdrop(p: &Painter, rect: Rect, info: &CardInfo, t: &Template, a: f32, bright: f32) {
    p.rect_filled(rect, 0.0, with_alpha(BACK, a));
    if let (true, Some(tex)) = (t.show_bg, info.bg) {
        p.image(tex, rect, cover_uv(rect, info.bg_size), with_alpha(Color32::from_gray((255.0 * bright) as u8), a));
    }
    let [r, g, b, _] = BACK.to_array();
    paint_scrim_v(p, rect, with_alpha(Color32::from_rgba_unmultiplied(r, g, b, 40), a), with_alpha(Color32::from_rgba_unmultiplied(r, g, b, 235), a));
}

/// Bold when the app registered a "bold" family (user font), else the regular one.
fn font(p: &Painter, size: f32, bold: bool) -> FontId {
    let fam = FontFamily::Name("bold".into());
    if bold && p.ctx().fonts(|f| f.definitions().families.contains_key(&fam)) { FontId::new(size.max(6.0), fam) }
    else { FontId::proportional(size.max(6.0)) }
}

fn txt(p: &Painter, pos: Pos2, align: Align2, text: &str, f: &FontId, color: Color32) {
    if !text.is_empty() && color.a() > 0 { p.text(pos, align, text, f.clone(), color); }
}

fn width(p: &Painter, text: &str, f: &FontId) -> f32 {
    if text.is_empty() { 0.0 } else { p.layout_no_wrap(text.to_string(), f.clone(), WHITE).size().x }
}

fn fit(p: &Painter, text: &str, f: &FontId, max_width: f32) -> String {
    if text.is_empty() || max_width <= 8.0 { return String::new(); }
    if width(p, text, f) <= max_width { return text.to_string(); }
    let chars: Vec<char> = text.chars().collect();
    let (mut lo, mut hi) = (0usize, chars.len());
    while lo < hi {
        let mid = (lo + hi).div_ceil(2);
        let cand: String = chars[..mid].iter().collect::<String>() + "...";
        if width(p, &cand, f) <= max_width { lo = mid; } else { hi = mid - 1; }
    }
    if lo == 0 { "...".into() } else { chars[..lo].iter().collect::<String>() + "..." }
}

fn wrap(p: &Painter, text: &str, f: &FontId, max_width: f32, max_lines: usize) -> Vec<String> {
    let (mut lines, mut cur) = (Vec::new(), String::new());
    for word in text.split_whitespace() {
        let cand = if cur.is_empty() { word.to_string() } else { format!("{cur} {word}") };
        if width(p, &cand, f) <= max_width || cur.is_empty() {
            cur = cand;
        } else {
            lines.push(cur);
            if lines.len() >= max_lines {
                let last = lines.last_mut().unwrap();
                *last = fit(p, &format!("{last} {word}"), f, max_width);
                return lines;
            }
            cur = word.to_string();
        }
    }
    if !cur.is_empty() { lines.push(fit(p, &cur, f, max_width)); }
    lines
}

// size-based shorthands (regular weight) for the overlay / caption / thumbnail code
fn paint_text(p: &Painter, pos: Pos2, align: Align2, text: &str, size: f32, color: Color32) { txt(p, pos, align, text, &FontId::proportional(size.max(6.0)), color) }
fn measure_text(p: &Painter, text: &str, size: f32) -> f32 { width(p, text, &FontId::proportional(size.max(6.0))) }
fn truncate_text(p: &Painter, text: &str, size: f32, max_width: f32) -> String { fit(p, text, &FontId::proportional(size.max(6.0)), max_width) }

fn paint_inline_runs(p: &Painter, origin: Pos2, size: f32, runs: &[(&str, Color32)], max_right: f32) {
    let mut x = origin.x;
    for &(txt, col) in runs {
        if txt.is_empty() { continue; }
        let avail = max_right - x;
        if avail <= 12.0 { break; }
        let fit = truncate_text(p, txt, size, avail);
        paint_text(p, pos2(x, origin.y), Align2::LEFT_CENTER, &fit, size, col);
        x += measure_text(p, &fit, size);
    }
}

/// Ring segment from fraction `t0` to `t1` (clockwise from 12 o'clock), coloured per position.
fn arc(p: &Painter, c: Pos2, r: f32, w: f32, t0: f32, t1: f32, col: impl Fn(f32) -> Color32) {
    if t1 <= t0 { return; }
    let n = ((t1 - t0) * 160.0).ceil().max(2.0) as u32;
    let mut m = Mesh::default();
    for i in 0..=n {
        let t = t0 + (t1 - t0) * i as f32 / n as f32;
        let d = Vec2::angled(t * 2.0 * PI - PI / 2.0);
        m.colored_vertex(c + d * (r - w / 2.0), col(t));
        m.colored_vertex(c + d * (r + w / 2.0), col(t));
        if i > 0 { let k = i * 2; m.add_triangle(k - 2, k - 1, k); m.add_triangle(k - 1, k + 1, k); }
    }
    p.add(Shape::mesh(m));
}

fn star_shape(p: &Painter, c: Pos2, r: f32, col: Color32) {
    let mut m = Mesh::default();
    m.colored_vertex(c, col);
    for i in 0..=10u32 {
        m.colored_vertex(c + Vec2::angled(-PI / 2.0 + i as f32 * PI / 5.0) * if i % 2 == 0 { r } else { r * 0.45 }, col);
        if i > 0 { m.add_triangle(0, i, i + 1); }
    }
    p.add(Shape::mesh(m));
}

/// osu!-style badge: a pill (optionally with a star icon) or a squashed hexagon (mods).
/// Returns its width; `a == 0` only measures.
fn badge(p: &Painter, left_mid: Pos2, h: f32, text: &str, fill: Color32, ink: Color32, hexagon: bool, star: bool, a: f32) -> f32 {
    let f = font(p, h * 0.6, true);
    let icon = if star { h * 0.6 } else { 0.0 };
    let w = width(p, text, &f) + icon + h * if hexagon { 1.0 } else { 0.8 };
    if a <= 0.0 { return w; }
    let (x, y, k) = (left_mid.x, left_mid.y, h * 0.3);
    if hexagon {
        let pts = vec![pos2(x, y), pos2(x + k, y - h / 2.0), pos2(x + w - k, y - h / 2.0), pos2(x + w, y), pos2(x + w - k, y + h / 2.0), pos2(x + k, y + h / 2.0)];
        p.add(Shape::convex_polygon(pts, with_alpha(fill, a), Stroke::NONE));
    } else {
        p.rect_filled(Rect::from_min_size(pos2(x, y - h / 2.0), vec2(w, h)), CornerRadius::same((h / 2.0).min(255.0) as u8), with_alpha(fill, a));
    }
    if star { star_shape(p, pos2(x + h * 0.4 + icon * 0.4, y), h * 0.3, with_alpha(ink, a)); }
    txt(p, pos2(x + (w + icon) / 2.0, y), Align2::CENTER_CENTER, text, &f, with_alpha(ink, a));
    w
}

fn star_badge(p: &Painter, left_mid: Pos2, h: f32, stars: f64, a: f32) -> f32 {
    let ink = if stars >= 6.5 { hex(0xFFD966) } else { Color32::from_black_alpha(190) };
    badge(p, left_mid, h, &format!("{stars:.2}"), star_color(stars), ink, false, true, a)
}

fn mod_badge(p: &Painter, left_mid: Pos2, h: f32, m: &str, a: f32) -> f32 {
    let c = mod_color(m);
    badge(p, left_mid, h, m, c, Color32::from_rgb(c.r() / 4, c.g() / 4, c.b() / 4), true, false, a)
}

/// Player picture as a rounded square (lazer style), or initials when none is set.
fn draw_avatar(p: &Painter, c: Pos2, side: f32, tex: Option<TextureId>, name: &str, a: f32) {
    let rect = Rect::from_center_size(c, Vec2::splat(side));
    let cr = CornerRadius::same((side * 0.2).min(255.0) as u8);
    match tex {
        Some(id) => {
            // square crop of the image's centre
            let [w, h] = p.ctx().tex_manager().read().meta(id).map(|m| m.size).unwrap_or([1, 1]);
            let (w, h) = (w as f32, h.max(1) as f32);
            let uv = if w > h { let k = h / w; Rect::from_min_max(pos2(0.5 - k / 2.0, 0.0), pos2(0.5 + k / 2.0, 1.0)) }
                     else { let k = w / h; Rect::from_min_max(pos2(0.0, 0.5 - k / 2.0), pos2(1.0, 0.5 + k / 2.0)) };
            p.add(egui::epaint::RectShape::filled(rect, cr, with_alpha(WHITE, a)).with_texture(id, uv));
        }
        None => {
            p.rect_filled(rect, cr, with_alpha(Color32::from_gray(56), a));
            let initials: String = name.split([' ', '_', '-']).filter(|w| !w.is_empty()).take(2).filter_map(|w| w.chars().next()).collect::<String>().to_uppercase();
            txt(p, c, Align2::CENTER_CENTER, &initials, &font(p, side * 0.42, true), with_alpha(WHITE, a));
        }
    }
}

/// Avatar + name + mod badges in one row of height `h`; `x` is the left edge, or the centre.
#[allow(clippy::too_many_arguments)]
fn player_tag(p: &Painter, x: f32, y: f32, h: f32, center: bool, avatar: Option<TextureId>, name: &str, mods: &str, rank: Option<&str>, color: Color32, a: f32) {
    let show_av = crate::settings::current().cards.show_avatar;
    let (f, gap, bh) = (font(p, h * 0.46, true), h * 0.24, h * 0.4);
    let mods = parse_mods(mods);
    let mods_w: f32 = mods.iter().map(|m| mod_badge(p, Pos2::ZERO, bh, m, 0.0) + bh * 0.15).sum();
    let name_w = width(p, name, &f);
    let rf = font(p, h * 0.3, false);
    let rank_w = rank.map_or(0.0, |r| width(p, r, &rf));
    let total = if show_av { h + gap } else { 0.0 } + name_w.max(rank_w) + if mods.is_empty() { 0.0 } else { gap + mods_w };
    let mut x = if center { x - total / 2.0 } else { x };
    if show_av { draw_avatar(p, pos2(x + h / 2.0, y), h, avatar, name, a); x += h + gap; }
    if let Some(r) = rank {
        // name above, rank line below it
        txt(p, pos2(x, y - h * 0.02), Align2::LEFT_BOTTOM, name, &f, with_alpha(color, a));
        txt(p, pos2(x, y + h * 0.04), Align2::LEFT_TOP, r, &rf, with_alpha(MUTED, a));
    } else {
        txt(p, pos2(x, y), Align2::LEFT_CENTER, name, &f, with_alpha(color, a));
    }
    x += name_w.max(rank_w) + gap;
    for m in &mods { x += mod_badge(p, pos2(x, y), bh, m, a) + bh * 0.15; }
}

/// lazer song-select wedge text: title, artist, [★ pill] difficulty (+ mods), optional mapper line.
/// Returns the bottom y.
#[allow(clippy::too_many_arguments)]
fn map_block(p: &Painter, x: f32, mut y: f32, max_w: f32, s: f32, info: &CardInfo, ov_title: &Ov<'_>, ov_badge: &Ov<'_>, mods: bool, mapper: bool, a: f32) -> f32 {
    if !ov_title.hidden {
        let f = font(p, s * 0.082, true);
        for line in wrap(p, ov_title.text.unwrap_or(&info.title), &f, max_w, 2) {
            txt(p, pos2(x, y), Align2::LEFT_TOP, &line, &f, with_alpha(ov_title.color.unwrap_or(WHITE), a));
            y += s * 0.092;
        }
        let f = font(p, s * 0.04, false);
        txt(p, pos2(x, y), Align2::LEFT_TOP, &fit(p, &info.artist, &f, max_w), &f, with_alpha(MUTED, a));
        y += s * 0.08;
    }
    if !ov_badge.hidden {
        let h = s * 0.052;
        let (mid, mut cx) = (y + h / 2.0, x);
        if info.stars > 0.0 { cx += star_badge(p, pos2(cx, mid), h, info.stars, a) + h * 0.35; }
        let f = font(p, s * 0.038, true);
        let diff = fit(p, &info.version, &f, x + max_w - cx);
        txt(p, pos2(cx, mid), Align2::LEFT_CENTER, &diff, &f, with_alpha(WHITE, a));
        cx += width(p, &diff, &f) + h * 0.4;
        if mods { for m in parse_mods(&info.mods) { cx += mod_badge(p, pos2(cx, mid), h * 0.85, &m, a) + h * 0.12; } }
        y += h * 1.45;
        if mapper {
            let line = ov_badge.text.map(str::to_string).unwrap_or_else(|| {
                let mut parts = Vec::new();
                if !info.creator.is_empty() { parts.push(format!("mapped by {}", info.creator)); }
                parts.join("   ·   ")
            });
            let f = font(p, s * 0.032, false);
            txt(p, pos2(x, y), Align2::LEFT_TOP, &fit(p, &line, &f, max_w), &f, with_alpha(ov_badge.color.unwrap_or(MUTED), a));
            y += s * 0.05;
        }
    }
    y
}

/// osu!lazer song-select details: length / BPM / circles / sliders with icons, then CS, HP,
/// Accuracy, AR and star-rating bars. Returns the height. `fill` 0..1 grows the bars.
fn stats_panel(p: &Painter, x: f32, y: f32, w: f32, s: f32, info: &CardInfo, a: f32, fill: f32) -> f32 {
    let (yellow, ring, disc) = (hex(0xFFCC22), hex(0x8866EE), hex(0x221A33));
    let r = s * 0.024;
    let row1 = r * 2.0 + s * 0.012;
    let ms = &info.stats;
    if a > 0.005 {
        let items: [(u8, String); 4] = [
            (0, fmt_duration(info.length_s)), (1, format!("{:.0}", info.bpm)),
            (2, ms.circles.to_string()), (3, ms.sliders.to_string()),
        ];
        let f = font(p, s * 0.034, true);
        let iw = w / 4.0;
        for (i, (icon, val)) in items.iter().enumerate() {
            let c = pos2(x + iw * i as f32 + r, y + r);
            p.circle(c, r, with_alpha(disc, a), egui::Stroke::new(r * 0.16, with_alpha(ring, a)));
            let (k, st) = (r * 0.5, egui::Stroke::new(r * 0.13, with_alpha(yellow, a)));
            match icon {
                0 => { p.circle_stroke(c, k, st); p.line_segment([c, c + vec2(0.0, -k * 0.7)], st); p.line_segment([c, c + vec2(k * 0.5, 0.0)], st); }
                1 => { // metronome
                    let (t, bl, br) = (c + vec2(0.0, -k), c + vec2(-k * 0.75, k * 0.8), c + vec2(k * 0.75, k * 0.8));
                    p.line_segment([t, bl], st); p.line_segment([t, br], st); p.line_segment([bl, br], st);
                    p.line_segment([c + vec2(0.0, k * 0.5), c + vec2(k * 0.55, -k * 0.6)], st);
                }
                2 => { p.circle_stroke(c, k, st); p.circle_filled(c, k * 0.35, with_alpha(yellow, a)); }
                _ => { // slider: capsule
                    let rr = Rect::from_center_size(c, vec2(k * 2.1, k * 1.1));
                    p.rect_stroke(rr, k * 0.55, st, egui::StrokeKind::Middle);
                }
            }
            txt(p, pos2(c.x + r * 1.45, c.y), Align2::LEFT_CENTER, val, &f, with_alpha(yellow, a));
        }
    }
    let mut yy = y + row1 + s * 0.022;
    let rows = [("Circle Size", ms.cs, 10.0, WHITE), ("HP Drain", ms.hp, 10.0, WHITE), ("Accuracy", ms.od, 10.0, WHITE), ("Approach Rate", ms.ar, 10.0, WHITE), ("Star Rating", info.stars as f32, 10.0, yellow)];
    let (lf, rh, bh) = (font(p, s * 0.028, false), s * 0.046, s * 0.011);
    let (bx0, bx1) = (x + w * 0.38, x + w * 0.86);
    for (label, v, max, col) in rows {
        if a > 0.005 {
            let mid = yy + rh / 2.0;
            txt(p, pos2(x, mid), Align2::LEFT_CENTER, label, &lf, with_alpha(WHITE, a));
            let track = Rect::from_min_max(pos2(bx0, mid - bh / 2.0), pos2(bx1, mid + bh / 2.0));
            p.rect_filled(track, bh / 2.0, with_alpha(WHITE, 0.12 * a));
            let k = (v / max).clamp(0.0, 1.0) * fill;
            if k > 0.0 { p.rect_filled(Rect::from_min_max(track.min, pos2(bx0 + (bx1 - bx0) * k, track.max.y)), bh / 2.0, with_alpha(col, a)); }
            let shown = (v * fill * 100.0).round() / 100.0;
            txt(p, pos2(x + w, mid), Align2::RIGHT_CENTER, &format!("{}", shown), &lf, with_alpha(WHITE, a));
        }
        yy += rh;
    }
    yy - y
}

// ---------------------------------------------------------------------------
// Intro: map background + song-select wedge (+ the two players for 1v1)
// ---------------------------------------------------------------------------

pub fn draw_intro(p: &Painter, rect: Rect, info: &CardInfo, t: &Template, ov: &[ElementOverride], progress: f32) {
    let p = p.with_clip_rect(rect);
    let progress = clamp01(progress);
    let exit = 1.0 - ease_in(sub_progress(progress, 0.86, 1.0));
    if exit <= 0.005 { return; }
    let (w, h) = (rect.width(), rect.height());
    let (vertical, u) = (h > w, w.min(h));
    let enter = |s: f32| ease_out(sub_progress(progress, s, s + 0.26));
    let slide = |e: f32| (1.0 - e) * u * 0.03;
    draw_backdrop(&p, rect, info, t, exit, 0.55);
    let left = rect.left() + w * if vertical { 0.08 } else { 0.07 };
    let max_w = w * if vertical { 0.84 } else { 0.5 };
    let versus = t.kind == TemplateKind::VersusRanked || info.opponent.is_some();

    if versus {
        let (ov1, ov2, ovv) = (get_ov(ov, "player"), get_ov(ov, "opponent"), get_ov(ov, "vs_badge"));
        let (c, th) = (pos2(rect.center().x, rect.top() + h * if vertical { 0.24 } else { 0.22 }), u * 0.09);
        let (opp, opp_mods) = split_mods(info.opponent.as_deref().unwrap_or("Opponent"));
        let (e1, ev, e2) = (enter(0.04), enter(0.20), enter(0.32)); // P1, then VS, then P2
        if !ov1.hidden {
            let q = ov_pos(rect, pos2(c.x - slide(e1) * 2.0, c.y - th * 1.3), &ov1);
            player_tag(&p, q.x, q.y, th * ov1.scale, true, info.avatar, ov1.text.unwrap_or(&info.player), &info.mods, info.ranks[0].as_deref(), ov1.color.unwrap_or(WHITE), e1 * exit);
        }
        if !ovv.hidden {
            txt(&p, ov_pos(rect, c, &ovv), Align2::CENTER_CENTER, ovv.text.unwrap_or("VS"), &font(&p, u * 0.05 * ovv.scale, true), with_alpha(ovv.color.unwrap_or(t.accent), ev * exit));
        }
        if !ov2.hidden {
            let q = ov_pos(rect, pos2(c.x + slide(e2) * 2.0, c.y + th * 1.3), &ov2);
            player_tag(&p, q.x, q.y, th * ov2.scale, true, info.opp_avatar, ov2.text.unwrap_or(opp), opp_mods, info.ranks[1].as_deref(), ov2.color.unwrap_or(WHITE), e2 * exit);
        }
    }

    let (ov_card, ov_player) = (get_ov(ov, "map_card"), get_ov(ov, "player"));
    let (e, s) = (enter(if versus { 0.44 } else { 0.04 }), u * ov_card.scale);
    let (ov_title, ov_badge) = (get_ov(ov, "title"), get_ov(ov, "badge"));
    let ov_badge = Ov { hidden: ov_badge.hidden || t.kind == TemplateKind::Plain, ..ov_badge };
    // bottom-anchored: measure (alpha 0 draws nothing), then draw
    let tag_h = if versus || ov_player.hidden { 0.0 } else { s * 0.045 + u * 0.085 * ov_player.scale };
    let ov_stats = get_ov(ov, "map_stats");
    let panel_w = if vertical { max_w } else { (w * 0.3).max(s * 0.62) };
    let panel_h = if ov_stats.hidden { 0.0 } else { stats_panel(&p, 0.0, 0.0, panel_w, s, info, 0.0, 0.0) };
    let block_h = map_block(&p, 0.0, 0.0, max_w, s, info, &ov_title, &ov_badge, false, true, 0.0) + tag_h + if vertical && panel_h > 0.0 { panel_h + s * 0.04 } else { 0.0 };
    // 1v1: map stats sit in the middle under the VS block; solo: anchored near the bottom
    let card_y = if versus { rect.top() + h * if vertical { 0.5 } else { 0.56 } } else { rect.bottom() - h * if vertical { 0.14 } else { 0.1 } - block_h };
    let q = ov_pos(rect, pos2(left, card_y + slide(e)), &ov_card);
    let mut y = q.y;
    if !ov_card.hidden { y = map_block(&p, q.x, q.y, max_w, s, info, &ov_title, &ov_badge, false, true, e * exit); }
    if !ov_stats.hidden {
        let es = enter(if versus { 0.5 } else { 0.1 });
        let fill = ease_out(sub_progress(progress, if versus { 0.55 } else { 0.18 }, if versus { 0.8 } else { 0.5 }));
        if vertical {
            let py = y + s * 0.04 + slide(es);
            stats_panel(&p, left, py, panel_w, s, info, es * exit, fill);
            y = py + panel_h;
        } else {
            let px = rect.right() - w * 0.07 - panel_w;
            stats_panel(&p, px, q.y + slide(es), panel_w, s, info, es * exit, fill);
        }
    }
    if !versus && !ov_player.hidden {
        let (e, th) = (enter(0.14), u * 0.085 * ov_player.scale);
        let q = ov_pos(rect, pos2(left, y + s * 0.045 + th / 2.0 + slide(e)), &ov_player);
        player_tag(&p, q.x, q.y, th, false, info.avatar, ov_player.text.unwrap_or(&info.player), &info.mods, info.ranks[0].as_deref(), ov_player.color.unwrap_or(WHITE), e * exit);
    }
}

// ---------------------------------------------------------------------------
// Outro: lazer results screen (accuracy ring + rank, score, statistics)
// ---------------------------------------------------------------------------

/// `reveal` 0..1: the winner badge and the loser's dimming fade in with it (1v1 only; solo = 1).
struct Res<'a> { rank: Option<&'a str>, name: &'a str, avatar: Option<TextureId>, mods: &'a str, show_mods: bool, stat: &'a Stat, winner: Option<&'a str>, dim: bool, reveal: f32 }

/// One player's results; `stacked` puts the ring above the numbers, else beside them.
fn result_block(p: &Painter, area: Rect, stacked: bool, s: f32, r: &Res<'_>, t: &Template, ov: &[ElementOverride], progress: f32) {
    let (ov_grade, ov_stats, ov_player) = (get_ov(ov, "grade"), get_ov(ov, "stats"), get_ov(ov, "player"));
    let k = if r.dim { 1.0 - 0.4 * r.reveal } else { 1.0 };
    let fill = ease_out(sub_progress(progress, 0.10, 0.45));
    let pop = ease_out(sub_progress(progress, 0.42, 0.52));
    let e_tag = k * ease_out(sub_progress(progress, 0.06, 0.30));
    let e_stats = k * ease_out(sub_progress(progress, 0.40, 0.62));
    let ring_a = k * ease_out(sub_progress(progress, 0.04, 0.2));

    let s = if stacked { s.min(area.height() / 1.08).min(area.width() / 0.78) } else { s.min(area.height() / 0.46) };
    let (tag_h, score_sz, lbl, val, gap) = (s * 0.075, s * 0.085 * ov_stats.scale, s * 0.022 * ov_stats.scale, s * 0.044 * ov_stats.scale, s * 0.04);
    let row_h = lbl * 1.6 + val * 1.15;
    let col_h = tag_h + gap + score_sz * 1.1 + gap + row_h * 2.0 + gap * 0.5;
    let rad = (if stacked { s * 0.3 } else { (area.height() * 0.42).min(area.width() * 0.17) }) * ov_grade.scale;
    let band = rad * 0.11;

    let (ring_c, x, cw, mut y) = if stacked {
        let top = area.center().y - (col_h + rad * 2.0 + band * 2.0 + gap) / 2.0;
        let cw = area.width().min(s * 0.8);
        (pos2(area.center().x, top + tag_h + gap + band + rad), area.center().x - cw / 2.0, cw, top)
    } else {
        let c = pos2(area.left() + rad + band * 1.5, area.center().y);
        let x = c.x + rad + band * 1.5 + s * 0.07;
        (c, x, area.right() - x, area.center().y - col_h / 2.0)
    };

    if !ov_grade.hidden {
        let c = ov_pos(area, ring_c, &ov_grade);
        let acc = acc_percent(r.stat.accuracy) as f32 / 100.0;
        let w = rad * 0.11;
        arc(p, c, rad, w, 0.0, 1.0, |_| with_alpha(WHITE, 0.08 * ring_a));
        arc(p, c, rad, w, 0.0, acc * fill, |t| with_alpha(hex(0x7CF6FF).lerp_to_gamma(hex(0xBAFFA9), t), ring_a));
        for (t0, t1, l) in [(0.0, 0.7, "D"), (0.7, 0.8, "C"), (0.8, 0.9, "B"), (0.9, 0.95, "A"), (0.95, 1.0, "S")] {
            arc(p, c, rad + w, w * 0.25, t0 + 0.002, t1 - 0.002, |_| with_alpha(rank_color(l), 0.6 * ring_a));
        }
        let g = compute_grade(r.stat.counts, r.stat.accuracy, r.mods);
        let f = font(p, rad * 0.95 * (1.25 - 0.25 * pop), true);
        txt(p, c, Align2::CENTER_CENTER, g.label, &f, with_alpha(ov_grade.color.unwrap_or(g.color), pop * k));
    }

    let center = stacked;
    let (cx, al) = if center { (x + cw / 2.0, Align2::CENTER_CENTER) } else { (x, Align2::LEFT_CENTER) };
    if !ov_player.hidden {
        player_tag(p, cx, y + tag_h / 2.0, tag_h, center, r.avatar, r.name, if r.show_mods { r.mods } else { "" }, r.rank, WHITE, e_tag);
    }
    y += tag_h + gap;
    if stacked { y += rad * 2.0 + band * 2.0 + gap; }
    if ov_stats.hidden { return; }
    let f = font(p, score_sz, true);
    let score = fmt_score((r.stat.score as f64 * fill as f64) as u64);
    txt(p, pos2(cx, y + score_sz * 0.55), al, &score, &f, with_alpha(ov_stats.color.unwrap_or(WHITE), ring_a));
    if let Some(w) = r.winner {
        let sw = width(p, &score, &f);
        badge(p, pos2(if center { cx + sw / 2.0 } else { cx + sw } + gap * 0.6, y + score_sz * 0.6), score_sz * 0.42, w, t.accent, WHITE, false, false, r.reveal);
    }
    y += score_sz * 1.1 + gap;
    let c = r.stat.counts;
    let rows: [&[(&str, String, Color32)]; 2] = [
        &[("ACCURACY", fmt_acc(r.stat.accuracy), MUTED), ("MAX COMBO", format!("{}x", fmt_score(r.stat.max_combo.max(r.stat.combo) as u64)), MUTED),
          ("PP", format!("{:.0}", r.stat.pp.round()), t.accent)],
        &[("300", fmt_score(c.n300 as u64), hex(0x66CCFF)), ("100", fmt_score(c.n100 as u64), hex(0xB3D944)),
          ("50", fmt_score(c.n50 as u64), hex(0xFFCC22)), ("MISS", c.miss.to_string(), hex(0xED1121))],
    ];
    let (lf, vf) = (font(p, lbl, true), font(p, val, false));
    for items in rows {
        let iw = cw / items.len() as f32;
        for (i, (l, v, col)) in items.iter().enumerate() {
            let (ix, al) = if center { (x + iw * (i as f32 + 0.5), Align2::CENTER_TOP) } else { (x + iw * i as f32, Align2::LEFT_TOP) };
            txt(p, pos2(ix, y), al, l, &lf, with_alpha(*col, e_stats));
            txt(p, pos2(ix, y + lbl * 1.6), al, &fit(p, v, &vf, iw - 6.0), &vf, with_alpha(WHITE, e_stats));
        }
        y += row_h + gap * 0.5;
    }
}

pub fn draw_outro(p: &Painter, rect: Rect, info: &CardInfo, t: &Template, ov: &[ElementOverride], progress: f32) {
    let p = p.with_clip_rect(rect);
    let progress = clamp01(progress);
    let bg_a = ease_out(sub_progress(progress, 0.0, 0.15));
    if bg_a <= 0.005 { return; }
    let (w, h) = (rect.width(), rect.height());
    let (vertical, u) = (h > w, w.min(h));
    draw_backdrop(&p, rect, info, t, bg_a, 0.28);
    let mx = w * if vertical { 0.08 } else { 0.06 };
    let (left, right) = (rect.left() + mx, rect.right() - mx);
    let versus = t.kind == TemplateKind::VersusRanked || info.opponent.is_some();

    let e = ease_out(sub_progress(progress, 0.03, 0.28));
    let ov_title = get_ov(ov, "title");
    let q = ov_pos(rect, pos2(left, rect.top() + h * 0.07 + (1.0 - e) * u * 0.02), &ov_title);
    let no_badge = Ov { hidden: t.kind == TemplateKind::Plain, pos: None, scale: 1.0, color: None, text: None };
    let top = map_block(&p, q.x, q.y, right - left, u * 0.7, info, &ov_title, &no_badge, !versus, false, e);
    let area = Rect::from_min_max(pos2(left, top + u * 0.03), pos2(right, rect.bottom() - h * 0.06));

    let mut me = Res { rank: info.ranks[0].as_deref(), name: &info.player, avatar: info.avatar, mods: &info.mods, show_mods: versus, stat: &info.stat, winner: None, dim: false, reveal: 1.0 };
    if !versus { return result_block(&p, area, vertical, u, &me, t, ov, progress); }
    let opp_stat = info.opp_stat.unwrap_or_default();
    let (opp, opp_mods) = split_mods(info.opponent.as_deref().unwrap_or("Opponent"));
    let ov_win = get_ov(ov, "winner");
    let (s1, s2) = (info.stat.score, opp_stat.score);
    let win = (!ov_win.hidden).then(|| ov_win.text.unwrap_or("WINNER"));
    me.winner = win.filter(|_| s1 > s2);
    me.dim = s2 > s1;
    let them = Res { rank: info.ranks[1].as_deref(), name: opp, avatar: info.opp_avatar, mods: opp_mods, show_mods: true, stat: &opp_stat, winner: win.filter(|_| s2 > s1), dim: s1 > s2, reveal: 0.0 };
    let (a1, a2) = if vertical { area.split_top_bottom_at_fraction(0.5) } else { area.split_left_right_at_fraction(0.5) };
    // Both results play out together; the winner is only revealed after (no early spoiler).
    let reveal = ease_out(sub_progress(progress, 0.7, 0.8));
    let (me, them) = (Res { reveal, ..me }, Res { reveal, ..them });
    result_block(&p, a1.shrink(u * 0.01), !vertical, u * 0.8, &me, t, ov, sub_progress(progress, 0.0, 0.75));
    result_block(&p, a2.shrink(u * 0.01), !vertical, u * 0.8, &them, t, ov, sub_progress(progress, 0.0, 0.75));
}

// ---------------------------------------------------------------------------
// Stage Overlay (minimal single-line tag during gameplay)
// ---------------------------------------------------------------------------

pub fn draw_stage_overlay(p: &Painter, rect: Rect, info: &CardInfo, t: &Template, ov: &[ElementOverride], video_t_ms: f64) {
    if !t.show_stage_overlay { return; }
    let p = p.with_clip_rect(rect);
    let fade = ease_out((video_t_ms as f32 / 350.0).clamp(0.0, 1.0));
    if fade <= 0.01 { return; }

    let vertical = rect.height() > rect.width();
    let u = rect.width().min(rect.height());
    let pad = u * 0.028;
    let (ov_map, ov_player, ov_stars) = (get_ov(ov, "stage_map"), get_ov(ov, "stage_player"), get_ov(ov, "stage_stars"));
    let sz = (u * 0.022).clamp(10.0, 24.0);
    let (map_sz, player_sz, star_sz) = (sz * ov_map.scale, sz * ov_player.scale, sz * ov_stars.scale);

    let map_txt = ov_map.text.unwrap_or(&info.title);
    let player_txt = if t.kind == TemplateKind::Plain || ov_player.hidden { String::new() }
        else if let Some(txt) = ov_player.text { txt.to_string() }
        else if let Some(opp) = &info.opponent { format!("{} vs {}", info.player, opp) }
        else { info.player.clone() };
    let star_txt = if t.kind == TemplateKind::Plain || ov_stars.hidden { String::new() }
        else if let Some(txt) = ov_stars.text { txt.to_string() }
        else {
            let mods_s = fmt_mods(&info.mods);
            match (info.stars > 0.0, !mods_s.is_empty()) {
                (true, true) => format!("★ {:.2} {mods_s}", info.stars),
                (true, false) => format!("★ {:.2}", info.stars),
                (false, true) => mods_s,
                (false, false) => String::new(),
            }
        };

    // Keep clear of gameplay HUD & 1v1 score bar (horizontal 1v1 anchors bottom-right)
    let horiz_vs = !vertical && info.opponent.is_some();
    let base_y = if vertical {
        rect.top() + pad + if info.opponent.is_some() { rect.height() * 0.095 } else { 0.0 } + sz * 0.6
    } else if horiz_vs {
        rect.bottom() - pad - sz * 0.6
    } else {
        rect.top() + pad + sz * 0.6
    };

    if ov_map.pos.is_none() && ov_player.pos.is_none() && ov_stars.pos.is_none() {
        let max_line_w = if vertical { rect.width() - pad * 2.0 } else { rect.width() * 0.52 };
        let mut runs: Vec<(String, f32, Color32)> = Vec::new();
        if !ov_map.hidden && !map_txt.is_empty() {
            let max_title = if player_txt.is_empty() && star_txt.is_empty() { max_line_w } else { max_line_w * 0.46 };
            runs.push((truncate_text(&p, map_txt, map_sz, max_title), map_sz, with_alpha(ov_map.color.unwrap_or(WHITE), 0.90 * fade)));
        }
        if !player_txt.is_empty() {
            if !runs.is_empty() { runs.push(("  ·  ".into(), sz, with_alpha(MUTED, 0.55 * fade))); }
            runs.push((truncate_text(&p, &player_txt, player_sz, max_line_w * 0.44), player_sz, with_alpha(ov_player.color.unwrap_or(MUTED), 0.90 * fade)));
        }
        if !star_txt.is_empty() {
            if !runs.is_empty() { runs.push(("  ·  ".into(), sz, with_alpha(MUTED, 0.55 * fade))); }
            runs.push((star_txt, star_sz, with_alpha(ov_stars.color.unwrap_or_else(|| star_text_color(info.stars)), 0.92 * fade)));
        }
        let total_w: f32 = runs.iter().map(|(s, fz, _)| measure_text(&p, s, *fz)).sum();
        let mut x = if horiz_vs { rect.right() - pad - total_w } else { rect.left() + pad };
        let right_lim = rect.right() - pad;
        for (s, fz, col) in runs {
            if x >= right_lim - 8.0 { break; }
            let fit = truncate_text(&p, &s, fz, right_lim - x);
            paint_text(&p, pos2(x, base_y), Align2::LEFT_CENTER, &fit, fz, col);
            x += measure_text(&p, &fit, fz);
        }
        return;
    }

    let max_w = rect.width() * 0.55;
    if !ov_map.hidden && !map_txt.is_empty() {
        paint_text(&p, ov_pos(rect, pos2(rect.left() + pad, base_y), &ov_map), Align2::LEFT_CENTER, &truncate_text(&p, map_txt, map_sz, max_w), map_sz, with_alpha(ov_map.color.unwrap_or(WHITE), 0.90 * fade));
    }
    if !player_txt.is_empty() {
        paint_text(&p, ov_pos(rect, pos2(rect.left() + pad, base_y + sz * 1.45), &ov_player), Align2::LEFT_CENTER, &truncate_text(&p, &player_txt, player_sz, max_w), player_sz, with_alpha(ov_player.color.unwrap_or(MUTED), 0.90 * fade));
    }
    if !star_txt.is_empty() {
        paint_text(&p, ov_pos(rect, pos2(rect.left() + pad, base_y + sz * 2.9), &ov_stars), Align2::LEFT_CENTER, &star_txt, star_sz, with_alpha(ov_stars.color.unwrap_or_else(|| star_text_color(info.stars)), 0.92 * fade));
    }
}

// ---------------------------------------------------------------------------
// Captions & Cut Transitions
// ---------------------------------------------------------------------------

pub fn draw_caption(p: &Painter, rect: Rect, text: &str, t: &Template, progress: f32) {
    let text = text.trim();
    if text.is_empty() || progress <= 0.0 || progress >= 1.0 { return; }
    let p = p.with_clip_rect(rect);
    let (u, vertical) = (rect.width().min(rect.height()), rect.height() > rect.width());
    let (enter, exit) = (ease_out(sub_progress(progress, 0.0, 0.16)), ease_in(sub_progress(progress, 0.84, 1.0)));
    let alpha = (enter * (1.0 - exit)).clamp(0.0, 1.0);
    if alpha <= 0.01 { return; }

    let font_sz = (u * if vertical { 0.040 } else { 0.036 }).clamp(12.0, 48.0);
    let lines = wrap(&p, text, &FontId::proportional(font_sz), rect.width() * 0.80, 2);
    if lines.is_empty() { return; }
    let max_line_w = lines.iter().map(|l| measure_text(&p, l, font_sz)).fold(0.0_f32, f32::max);
    let (line_h, pad_x, pad_y) = (font_sz * 1.24, font_sz * 0.65, font_sz * 0.34);
    let slide_y = (1.0 - enter) * u * 0.016 - exit * u * 0.010;
    let center = pos2(rect.center().x, rect.top() + rect.height() * if vertical { 0.78 } else { 0.85 } + slide_y);
    let box_r = Rect::from_center_size(center, vec2(max_line_w + pad_x * 2.0, line_h * lines.len() as f32 + pad_y * 2.0));

    p.rect_filled(box_r, CornerRadius::same(4), with_alpha(Color32::from_rgba_unmultiplied(10, 11, 15, 185), alpha));
    p.rect_filled(Rect::from_min_max(pos2(box_r.left(), box_r.top() + 4.0), pos2(box_r.left() + 3.0, box_r.bottom() - 4.0)), 0.0, with_alpha(t.accent, alpha));
    let start_y = box_r.top() + pad_y + line_h * 0.5;
    for (i, line) in lines.iter().enumerate() {
        paint_text(&p, pos2(box_r.center().x, start_y + i as f32 * line_h), Align2::CENTER_CENTER, line, font_sz, with_alpha(WHITE, alpha));
    }
}

pub fn draw_transition(p: &Painter, rect: Rect, kind: Transition, progress: f32) {
    let progress = clamp01(progress);
    if progress <= 0.0 || progress >= 1.0 { return; }
    let p = p.with_clip_rect(rect);
    match kind {
        Transition::Cut | Transition::None => {}
        Transition::Fade => { p.rect_filled(rect, 0.0, with_alpha(Color32::BLACK, (PI * progress).sin().powf(1.35).clamp(0.0, 1.0))); }
        Transition::Flash => {
            let k = if progress < 0.22 { ease_out(progress / 0.22) } else { (1.0 - (progress - 0.22) / 0.78).powf(2.0) };
            p.rect_filled(rect, 0.0, with_alpha(Color32::WHITE, (k * 0.85).clamp(0.0, 1.0)));
        }
        Transition::Zoom => {
            let k = (PI * progress).sin().powf(1.25).clamp(0.0, 1.0);
            paint_radial_vignette(&p, rect, Color32::TRANSPARENT, with_alpha(Color32::from_rgb(8, 9, 12), 0.62 * k), 0.56 - 0.12 * k);
        }
    }
}

// ---------------------------------------------------------------------------
// Thumbnail (big readable title over gameplay frame + one stats line)
// ---------------------------------------------------------------------------

pub fn draw_thumbnail(p: &Painter, rect: Rect, info: &CardInfo, text: &str, t: &Template) {
    let p = p.with_clip_rect(rect);
    let (vertical, u) = (rect.height() > rect.width(), rect.width().min(rect.height()));
    let mx = rect.width() * if vertical { 0.075 } else { 0.065 };
    let my = rect.height() * if vertical { 0.075 } else { 0.085 };

    paint_scrim_v(
        &p,
        Rect::from_min_max(pos2(rect.left(), rect.top() + rect.height() * 0.36), rect.right_bottom()),
        Color32::TRANSPARENT,
        Color32::from_rgba_unmultiplied(8, 9, 12, 240),
    );

    let (left, right) = (rect.left() + mx, rect.right() - mx);
    let max_w = right - left;
    let stats_sz = (u * if vertical { 0.029 } else { 0.034 }).clamp(11.0, 38.0);
    let stats_y = rect.bottom() - my - stats_sz * 0.5;

    let pp_s = if info.stat.pp > 0.5 { format!("{:.0}pp", info.stat.pp.round()) } else { String::new() };
    let mut mid_parts = Vec::new();
    if info.stat.accuracy > 0.0 { mid_parts.push(fmt_acc(info.stat.accuracy)); }
    let combo = info.stat.max_combo.max(info.stat.combo);
    if is_fc(info) { mid_parts.push("FC".into()); }
    else if info.stat.counts.miss > 0 { mid_parts.push(format!("{}x miss", info.stat.counts.miss)); }
    else if combo > 0 { mid_parts.push(format!("{}x", fmt_score(combo as u64))); }
    let mods_s = fmt_mods(&info.mods);
    if !mods_s.is_empty() { mid_parts.push(mods_s); }

    let mid_s = if mid_parts.is_empty() { String::new() }
        else if pp_s.is_empty() { mid_parts.join("  ·  ") }
        else { format!("  ·  {}", mid_parts.join("  ·  ")) };
    let star_s = if info.stars > 0.0 {
        if pp_s.is_empty() && mid_s.is_empty() { format!("★ {:.2}", info.stars) }
        else { format!("  ·  ★ {:.2}", info.stars) }
    } else { String::new() };
    let player_s = if !info.player.is_empty() {
        let who = match &info.opponent { Some(opp) => format!("{} vs {}", info.player, opp), None => info.player.clone() };
        let cand = if pp_s.is_empty() && mid_s.is_empty() && star_s.is_empty() { who } else { format!("  ·  {who}") };
        let used = measure_text(&p, &pp_s, stats_sz) + measure_text(&p, &mid_s, stats_sz) + measure_text(&p, &star_s, stats_sz);
        if used + measure_text(&p, &cand, stats_sz) <= max_w { cand } else { String::new() }
    } else { String::new() };

    paint_inline_runs(&p, pos2(left, stats_y), stats_sz, &[
        (&pp_s, t.accent),
        (&mid_s, with_alpha(WHITE, 0.86)),
        (&star_s, star_text_color(info.stars)),
        (&player_s, with_alpha(MUTED, 0.90)),
    ], right);

    let hero_text = if !text.trim().is_empty() { text.trim().to_string() }
        else if info.version.is_empty() { info.title.clone() }
        else { format!("{} [{}]", info.title, info.version) };
    let title_sz = (u * if vertical { 0.088 } else { 0.094 }).clamp(18.0, 108.0);
    let lines = wrap(&p, &hero_text, &FontId::proportional(title_sz), max_w, 3);
    let line_h = title_sz * 1.08;
    let block_top = stats_y - stats_sz * 1.55 - line_h * lines.len() as f32;
    for (i, line) in lines.iter().enumerate() {
        paint_text(&p, pos2(left, block_top + i as f32 * line_h), Align2::LEFT_TOP, line, title_sz, WHITE);
    }
}

// ---------------------------------------------------------------------------
// Tests (headless layout, overrides, grades, and Offscreen PNG previews)
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_info(versus: bool) -> CardInfo {
        CardInfo {
            avatar: None, opp_avatar: None,
            map_max_combo: 2142, player: "Afterlight_1441".into(),
            opponent: versus.then(|| "RyoYamada".into()),
            artist: "Ata".into(), title: "Euphoria".into(), version: "Ultimate Power".into(), creator: "HS_Yui".into(),
            stars: 8.44, mods: "HDDT".into(), bpm: 285.0, length_s: 231.0,
            stat: Stat {
                t: 231_000.0, combo: 1748, max_combo: 2142,
                counts: Counts { n300: 2356, n100: 13, n50: 0, geki: 289, katu: 11, miss: 2 },
                accuracy: 0.9876, score: 12_480_350, pp: 612.4,
            },
            opp_stat: versus.then(|| Stat {
                t: 231_000.0, combo: 1520, max_combo: 1980,
                counts: Counts { n300: 2310, n100: 51, n50: 4, geki: 260, katu: 32, miss: 6 },
                accuracy: 0.9742, score: 11_120_890, pp: 541.2,
            }),
            bg: None, bg_size: vec2(1920.0, 1080.0),
            stats: MapStats { cs: 4.2, hp: 5.0, od: 9.6, ar: 10.3, circles: 1450, sliders: 690 },
            ranks: [Some("#1,234 · JP #56".into()), None],
        }
    }

    #[test]
    fn grades_and_templates() {
        let ss = compute_grade(Counts { n300: 500, n100: 0, n50: 0, geki: 100, katu: 0, miss: 0 }, 1.0, "NM");
        assert_eq!((ss.label, ss.silver), ("SS", false));
        let ssh = compute_grade(Counts { n300: 500, n100: 0, n50: 0, geki: 100, katu: 0, miss: 0 }, 1.0, "HDDT");
        assert_eq!((ssh.label, ssh.silver), ("SS", true));
        let s = compute_grade(Counts { n300: 950, n100: 45, n50: 5, geki: 0, katu: 0, miss: 0 }, 0.96, "HR");
        assert_eq!((s.label, s.silver), ("S", false));
        assert_eq!(compute_grade(Counts { n300: 950, n100: 40, n50: 0, geki: 0, katu: 0, miss: 1 }, 0.97, "NM").label, "A");
        assert_eq!(compute_grade(Counts { n300: 50, n100: 30, n50: 10, geki: 0, katu: 0, miss: 40 }, 0.55, "NM").label, "D");

        let tmpls = builtin_templates();
        assert_eq!(tmpls.len(), 3);
        assert_eq!(auto_template(Mode::Solo, Orientation::Vertical), "solo_ranked");
        assert_eq!(auto_template(Mode::Versus, Orientation::Horizontal), "versus_ranked");
        for t in &tmpls {
            assert!(!element_ids(t).is_empty());
            let (intro, outro) = card_durations(t);
            assert!(intro > 0.0 && outro > 0.0);
        }
    }

    #[test]
    fn headless_paint_all_cards_and_resolutions() {
        let ctx = egui::Context::default();
        let resolutions = [
            Rect::from_min_size(Pos2::ZERO, vec2(1080.0, 1920.0)),
            Rect::from_min_size(Pos2::ZERO, vec2(1920.0, 1080.0)),
            Rect::from_min_size(Pos2::ZERO, vec2(320.0, 568.0)),
        ];
        let overrides = vec![
            ElementOverride { id: "player".into(), hidden: false, pos: Some([0.5, 0.25]), scale: Some(1.1), color: Some([255, 120, 180, 255]), text: Some("CustomPlayer".into()) },
            ElementOverride { id: "badge".into(), hidden: true, ..Default::default() },
        ];
        for t in builtin_templates() {
            let info = sample_info(t.kind == TemplateKind::VersusRanked);
            for rect in resolutions {
                for &prog in &[0.0_f32, 0.15, 0.5, 0.9, 1.0] {
                    let mut out = ctx.run_ui(egui::RawInput { screen_rect: Some(rect), ..Default::default() }, |ui| {
                        let p = ui.ctx().layer_painter(egui::LayerId::background());
                        draw_intro(&p, rect, &info, &t, &[], prog);
                        draw_intro(&p, rect, &info, &t, &overrides, prog);
                        draw_outro(&p, rect, &info, &t, &[], prog);
                        draw_stage_overlay(&p, rect, &info, &t, &[], 1200.0);
                        draw_caption(&p, rect, "1000x COMBO!", &t, prog);
                        for tr in [Transition::Cut, Transition::Fade, Transition::Flash, Transition::Zoom, Transition::None] {
                            draw_transition(&p, rect, tr, prog);
                        }
                        draw_thumbnail(&p, rect, &info, "612PP INSANE RUN!", &t);
                    });
                    out.textures_delta.clear();
                    if prog > 0.05 && prog < 0.95 { assert!(!out.shapes.is_empty()); }
                    for prim in ctx.tessellate(out.shapes, 1.0) {
                        assert!(prim.clip_rect.min.x >= rect.min.x - 1.0 && prim.clip_rect.max.x <= rect.max.x + 1.0);
                        assert!(prim.clip_rect.min.y >= rect.min.y - 1.0 && prim.clip_rect.max.y <= rect.max.y + 1.0);
                    }
                }
            }
        }
    }

    #[test]
    fn overrides_and_edge_cases() {
        let ctx = egui::Context::default();
        let rect = Rect::from_min_size(Pos2::ZERO, vec2(1080.0, 1920.0));
        let (t, info) = (find_template("solo_ranked"), sample_info(false));

        let mut out_full = ctx.run_ui(egui::RawInput { screen_rect: Some(rect), ..Default::default() }, |ui| {
            draw_intro(&ui.ctx().layer_painter(egui::LayerId::background()), rect, &info, &t, &[], 0.5);
        });
        out_full.textures_delta.clear();
        let hide_all: Vec<_> = element_ids(&t).into_iter().map(|id| ElementOverride { id: id.into(), hidden: true, ..Default::default() }).collect();
        let mut out_hidden = ctx.run_ui(egui::RawInput { screen_rect: Some(rect), ..Default::default() }, |ui| {
            draw_intro(&ui.ctx().layer_painter(egui::LayerId::background()), rect, &info, &t, &hide_all, 0.5);
        });
        out_hidden.textures_delta.clear();
        assert!(out_hidden.shapes.len() < out_full.shapes.len());

        let weird = CardInfo {
            title: "Super Long Title With Many Words That Definitely Exceeds A Single Line Width On Mobile 1080x1920".into(),
            mods: "+HD, DT".into(), bg_size: Vec2::ZERO, ..Default::default()
        };
        let mut out_weird = ctx.run_ui(egui::RawInput { screen_rect: Some(rect), ..Default::default() }, |ui| {
            let p = ui.ctx().layer_painter(egui::LayerId::background());
            draw_intro(&p, rect, &weird, &find_template("versus_ranked"), &[], 0.5);
            draw_outro(&p, rect, &weird, &find_template("versus_ranked"), &[], 0.5);
            draw_thumbnail(&p, rect, &weird, "", &t);
        });
        out_weird.textures_delta.clear();
        assert!(!out_weird.shapes.is_empty());
        assert_eq!(parse_mods("+HD, DT"), vec!["HD", "DT"]);
        assert_eq!(parse_mods("NM"), Vec::<String>::new());
        assert_eq!(fmt_score(12_480_350), "12,480,350");
        assert_eq!(fmt_duration(231.0), "3:51");
    }

    /// Render every card at 1080x1920 and 1920x1080 to PNGs for visual inspection.
    /// Run: CARDS_OUT=/tmp/cards_out cargo test --release cards::tests::render_card_previews -- --ignored --nocapture
    #[test]
    #[ignore]
    fn render_card_previews() {
        let out_dir = std::path::PathBuf::from(std::env::var("CARDS_OUT").unwrap_or_else(|_| "/tmp/cards_preview".into()));
        std::fs::create_dir_all(&out_dir).unwrap();

        let (bw, bh) = (640usize, 360usize);
        let mut bg_pixels = Vec::with_capacity(bw * bh);
        for y in 0..bh {
            let ty = y as f32 / bh as f32;
            for x in 0..bw {
                let tx = x as f32 / bw as f32;
                let g1 = (1.0 - ((tx - 0.28).hypot(ty - 0.36)) * 2.2).max(0.0).powi(2);
                let g2 = (1.0 - ((tx - 0.76).hypot(ty - 0.62)) * 2.0).max(0.0).powi(2);
                bg_pixels.push(Color32::from_rgb(
                    (34.0 + 115.0 * tx + 135.0 * g1).clamp(0.0, 255.0) as u8,
                    (28.0 + 55.0 * (1.0 - ty) + 120.0 * g2).clamp(0.0, 255.0) as u8,
                    (78.0 + 125.0 * (1.0 - tx * 0.5) + 140.0 * g2).clamp(0.0, 255.0) as u8,
                ));
            }
        }
        let bg_img = egui::ColorImage::new([bw, bh], bg_pixels);

        let draw_mock_gameplay = |p: &Painter, rect: Rect| {
            p.rect_filled(rect, 0.0, Color32::from_rgb(14, 16, 22));
            let (c, u) = (rect.center(), rect.width().min(rect.height()));
            for (dx, dy, col, n) in [(-0.22, -0.14, Color32::from_rgb(244, 63, 94), "1"), (0.08, -0.04, Color32::from_rgb(56, 189, 248), "2"), (0.24, 0.14, Color32::from_rgb(250, 204, 21), "3")] {
                let (pos, rad) = (c + vec2(dx * u, dy * u), u * 0.068);
                p.circle_filled(pos, rad, with_alpha(col, 0.85));
                p.circle_stroke(pos, rad, Stroke::new(u * 0.008, Color32::WHITE));
                p.text(pos, Align2::CENTER_CENTER, n, FontId::proportional(rad * 0.9), Color32::WHITE);
            }
            p.circle_filled(c + vec2(0.08 * u, -0.04 * u), u * 0.018, Color32::from_rgb(253, 224, 71));
        };

        for (tag, w, h) in [("vert", 1080u32, 1920u32), ("horiz", 1920u32, 1080u32)] {
            let mut off = crate::offscreen::Offscreen::new(w, h).unwrap();
            let tex = off.ctx().load_texture("bg", bg_img.clone(), egui::TextureOptions::LINEAR);
            let mut solo = sample_info(false);
            solo.bg = Some(tex.id());
            solo.bg_size = vec2(bw as f32, bh as f32);
            let mut vs = sample_info(true);
            vs.bg = Some(tex.id());
            vs.bg_size = vec2(bw as f32, bh as f32);

            let (t_solo, t_vs, t_plain) = (find_template("solo_ranked"), find_template("versus_ranked"), find_template("plain"));
            let rect = Rect::from_min_size(Pos2::ZERO, vec2(w as f32, h as f32));
            let cases: Vec<(&str, Box<dyn Fn(&Painter)>)> = vec![
                ("solo_intro", Box::new(|p| draw_intro(p, rect, &solo, &t_solo, &[], 0.5))),
                ("solo_outro", Box::new(|p| draw_outro(p, rect, &solo, &t_solo, &[], 0.5))),
                ("vs_intro", Box::new(|p| draw_intro(p, rect, &vs, &t_vs, &[], 0.5))),
                ("vs_outro", Box::new(|p| draw_outro(p, rect, &vs, &t_vs, &[], 0.5))),
                ("plain_intro", Box::new(|p| draw_intro(p, rect, &solo, &t_plain, &[], 0.5))),
                ("plain_outro", Box::new(|p| draw_outro(p, rect, &solo, &t_plain, &[], 0.5))),
                ("stage_caption", Box::new(|p| { draw_mock_gameplay(p, rect); draw_stage_overlay(p, rect, &solo, &t_solo, &[], 1200.0); draw_caption(p, rect, "1,748x combo  ·  612pp pace", &t_solo, 0.45); })),
                ("vs_stage", Box::new(|p| { draw_mock_gameplay(p, rect); draw_stage_overlay(p, rect, &vs, &t_vs, &[], 1200.0); })),
                ("thumbnail", Box::new(|p| { draw_mock_gameplay(p, rect); draw_thumbnail(p, rect, &solo, "Euphoria [Ultimate Power]", &t_solo); })),
                ("zoom_trans", Box::new(|p| { draw_mock_gameplay(p, rect); draw_transition(p, rect, Transition::Zoom, 0.5); })),
            ];
            for (name, draw_fn) in cases {
                let rgba = off.render(|ctx| draw_fn(&ctx.layer_painter(egui::LayerId::background()))).unwrap();
                let path = out_dir.join(format!("{tag}_{name}.png"));
                image::save_buffer(&path, &rgba, w, h, image::ColorType::Rgba8).unwrap();
                println!("wrote {}", path.display());
            }
        }
    }
}
