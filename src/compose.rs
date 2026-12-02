//! Video composition: video time -> intro card / gameplay segment / outro, transitions,
//! captions, 1v1 layout, vertical framing. Also the headless export loop. Owner: lead.
use crate::audio::{self, Track};
use crate::data::{self, Map, Replay};
use crate::project::{Mode, Orientation, Project, Transition, VersusView};
use crate::render::{self, Camera, PlayerView, Scene};
use crate::sim::{self, SimResult};
use egui::{Color32, Painter, Rect};
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Everything loaded for a project (heavy; built on a worker thread).
pub struct Session {
    pub map: Map,
    pub replay: Replay,
    pub sim: SimResult,
    pub opp: Option<(Replay, SimResult)>,
    /// Split view: opponent's own replay (unflipped) + own map when its HR/EZ differ (else None = use `map`).
    pub opp_split: Option<(Replay, Option<Map>)>,
    /// Map audio + hitsounds, in "track time" = map ms / rate.
    pub track: Arc<Track>,
    /// osu! API profiles (player, opponent); None offline / without credentials.
    pub profiles: [Option<crate::osu_api::Profile>; 2],
}

pub fn load_session(p: &Project) -> anyhow::Result<Session> {
    let replay = Replay::load(&p.replay)?;
    anyhow::ensure!(replay.mode == 0, "only osu!standard replays are supported");
    let files = match &p.map_override {
        Some(osu) => data::MapFiles { osu: osu.clone(), dir: osu.parent().map(Path::to_path_buf), ..Default::default() },
        None => data::find_map(&replay.map_md5).ok_or_else(|| anyhow::anyhow!("map not found (md5 {}); pick the .osu by hand", replay.map_md5))?,
    };
    let map = Map::load(files, &replay.mods)?;
    let mut sim = sim::simulate(&map, &replay);
    let mut opp_split = None;
    let opp = match (&p.opponent, p.mode) {
        (Some(path), Mode::Versus) => {
            let mut r = Replay::load(path)?;
            anyhow::ensure!(r.map_md5.eq_ignore_ascii_case(&replay.map_md5), "opponent replay is for a different map");
            // Different difficulty mods → simulate against its own version of the map.
            let same = r.mods.has("HR") == replay.mods.has("HR") && r.mods.has("EZ") == replay.mods.has("EZ");
            let own = if same { None } else { Some(Map::load(map.files.clone(), &r.mods)?) };
            // Mixed play types (stable vs lazer, V1 vs V2) are compared on one scale: lazer
            // standardised if either is lazer (as lazer does with imported scores), else ScoreV2.
            use sim::scoring::ScoreKind;
            let (ka, kb) = (ScoreKind::of(&replay), ScoreKind::of(&r));
            let common = if ka == kb { None } else if ka == ScoreKind::Lazer || kb == ScoreKind::Lazer { Some(ScoreKind::Lazer) } else { Some(ScoreKind::V2) };
            if let Some(k) = common.filter(|&k| k != ka) { sim = sim::simulate_as(&map, &replay, k); }
            let s = match common { Some(k) => sim::simulate_as(own.as_ref().unwrap_or(&map), &r, k), None => sim::simulate(own.as_ref().unwrap_or(&map), &r) };
            opp_split = Some((r.clone(), own));
            // Overlay shows it on player 1's playfield: undo an HR flip difference.
            if r.mods.has("HR") != replay.mods.has("HR") { for f in &mut r.frames { f.y = 384.0 - f.y; } }
            Some((r, s))
        }
        _ => None,
    };
    let pitch = replay.mods.has("NC") || replay.mods.has("DC");
    let mut sims = vec![&sim];
    if let Some((_, s)) = &opp { sims.push(s); }
    let hs = if p.audio.hitsounds_on { p.audio.hitsounds } else { 0.0 };
    let skin_dir = skin_dir(p).filter(|_| crate::settings::current().skin.skin_hitsounds);
    let track = audio::build_track_with_options(&map, &sims, p.audio.music, hs, pitch, skin_dir.as_deref())
        .unwrap_or_else(|e| { eprintln!("audio: {e:#}"); Track::default() });
    // profiles (network, cached a day) in parallel with nothing else to wait on
    let names = [replay.player.clone(), opp.as_ref().map(|(r, _)| r.player.clone()).unwrap_or_default()];
    let profiles = std::thread::scope(|sc| {
        let h: Vec<_> = names.iter().map(|n| sc.spawn(move || crate::osu_api::profile(n))).collect();
        let mut it = h.into_iter().map(|h| h.join().ok().flatten());
        [it.next().flatten(), it.next().flatten()]
    });
    Ok(Session { map, replay, sim, opp, opp_split, track: Arc::new(track), profiles })
}

pub fn skin_dir(p: &Project) -> Option<PathBuf> {
    match &p.skin {
        Some(s) if s.as_os_str().is_empty() => None,
        Some(s) => Some(s.clone()),
        None => crate::skin::current_stable_skin(),
    }
}

/// The opponent's skin folder, when it differs from player 1's (`p.opp_skin` is Some).
pub fn opp_skin_dir(p: &Project) -> Option<PathBuf> {
    p.opp_skin.as_ref().filter(|d| !d.as_os_str().is_empty()).cloned()
}

pub fn load_image(path: &Path) -> anyhow::Result<egui::ColorImage> {
    let img = image::open(path)?.to_rgba8();
    // Backgrounds are only shown dimmed and scaled; cap the size to keep uploads cheap.
    let img = if img.width() > 1920 { image::imageops::resize(&img, 1920, 1920 * img.height() / img.width(), image::imageops::FilterType::Triangle) } else { img };
    Ok(egui::ColorImage::from_rgba_unmultiplied([img.width() as usize, img.height() as usize], img.as_raw()))
}

const TRANSITION_MS: f64 = 400.0;

/// What is on screen at a video time.
#[derive(Clone, Copy, Debug)]
pub enum Part {
    Intro { progress: f32 },
    Gameplay { seg: usize, map_t: f64 },
    Outro { progress: f32 },
}

/// Video-time layout: [intro][segments back to back][outro]. All times in video ms.
/// Lead-ins longer than this (map ms) before the first circle are covered by the intro card.
const LEAD_IN_SKIP_MS: f64 = 1000.0;

#[derive(Clone, Debug)]
pub struct Timeline {
    pub intro_ms: f64,
    pub outro_ms: f64,
    /// (video start, map start, map end, transition into it)
    pub segs: Vec<(f64, f64, f64, Transition)>,
    pub rate: f64,
    pub total_ms: f64,
}

impl Timeline {
    pub fn new(p: &Project, map: &Map) -> Timeline {
        let (intro, outro) = card_durations(p);
        let rate = map.rate;
        let mut t = intro;
        let mut segs = vec![];
        for (i, s) in p.segments.iter().enumerate() {
            let tr = if i == 0 { Transition::None } else { p.default_transition.unwrap_or(s.transition) };
            let mut start = s.start;
            if i == 0 && intro > 0.0 {
                // A long wait before the first circle: the intro card plays over it (its music) and
                // ends right as the first circle fades in. Short lead-ins play as usual.
                if let Some(o) = map.objects.iter().find(|o| o.start >= s.start) {
                    let appear = o.start - map.preempt();
                    if appear - s.start > LEAD_IN_SKIP_MS && appear < s.end { start = appear; }
                }
            }
            segs.push((t, start, s.end, tr));
            t += (s.end - start).max(0.0) / rate;
        }
        Timeline { intro_ms: intro, outro_ms: outro, segs, rate, total_ms: t + outro }
    }

    pub fn gameplay_end(&self) -> f64 { self.total_ms - self.outro_ms }

    pub fn at(&self, vt: f64) -> Part {
        if vt < self.intro_ms || self.segs.is_empty() {
            return Part::Intro { progress: (vt / self.intro_ms.max(1.0)) as f32 };
        }
        if vt >= self.gameplay_end() {
            return Part::Outro { progress: ((vt - self.gameplay_end()) / self.outro_ms.max(1.0)) as f32 };
        }
        let i = self.segs.partition_point(|s| s.0 <= vt).saturating_sub(1);
        let (v0, m0, _, _) = self.segs[i];
        Part::Gameplay { seg: i, map_t: m0 + (vt - v0) * self.rate }
    }

    /// Active transition overlay at `vt`: (kind, 0..1 through it).
    pub fn transition_at(&self, vt: f64) -> Option<(Transition, f32)> {
        for (v0, _, _, tr) in self.segs.iter().skip(1) {
            if matches!(tr, Transition::Cut | Transition::None) { continue; }
            let d = vt - (v0 - TRANSITION_MS / 2.0);
            if (0.0..TRANSITION_MS).contains(&d) { return Some((*tr, (d / TRANSITION_MS) as f32)); }
        }
        None
    }

    /// Map time -> video time (first segment containing it).
    pub fn map_to_video(&self, map_t: f64) -> Option<f64> {
        self.segs.iter().find(|s| map_t >= s.1 && map_t < s.2).map(|s| s.0 + (map_t - s.1) / self.rate)
    }

    /// Map time shown at a video time, also for intro/outro (lead-in / run-out of the play).
    pub fn map_time_at(&self, vt: f64) -> f64 {
        match self.at(vt) {
            Part::Gameplay { map_t, .. } => map_t,
            Part::Intro { .. } => self.segs.first().map(|s| s.1 - (self.intro_ms - vt) * self.rate).unwrap_or(0.0),
            Part::Outro { .. } => self.segs.last().map(|s| s.2 + (vt - self.gameplay_end()) * self.rate).unwrap_or(0.0),
        }
    }

    /// The video's audio: lead-in, each segment's slice with short crossfades, run-out.
    pub fn audio(&self, track: &Track, fade_ms: f64) -> Track {
        let mut out = Track::default();
        let tt = |m: f64| m / self.rate; // map ms -> track ms
        let n = self.segs.len();
        for (i, &(_, m0, m1, _)) in self.segs.iter().enumerate() {
            let from = if i == 0 { tt(m0) - self.intro_ms } else { tt(m0) };
            let to = if i + 1 == n { tt(m1) + self.outro_ms } else { tt(m1) };
            let mut part = track.slice(from, to);
            let xf = if n > 1 { 30.0 } else { 0.0 };
            part.apply_fade(if i == 0 { fade_ms } else { xf }, if i + 1 == n { fade_ms * 2.0 } else { xf });
            out.samples.extend_from_slice(&part.samples);
        }
        if n == 0 { out = track.slice(0.0, self.total_ms); }
        out
    }
}

pub fn card_durations(p: &Project) -> (f64, f64) {
    let (i, o) = crate::cards::card_durations(&template(p));
    let s = crate::settings::current().cards;
    let pick = |set: f64, tmpl: f64| if set > 0.0 { set } else { tmpl };
    (if p.intro { pick(s.intro_ms, i) } else { 0.0 }, if p.outro { pick(s.outro_ms, o) } else { 0.0 })
}

pub fn template(p: &Project) -> crate::cards::Template {
    let id = p.template.clone().unwrap_or_else(|| crate::cards::auto_template(p.mode, p.orientation).to_string());
    let all = crate::cards::builtin_templates();
    all.iter().find(|t| t.id == id).cloned().unwrap_or_else(|| all[0].clone())
}

pub fn card_info(s: &Session, p: &Project, bg: Option<(egui::TextureId, egui::Vec2)>, avatars: [Option<egui::TextureId>; 2]) -> crate::cards::CardInfo {
    let m = &s.map;
    let (bpm_t, beat) = m.beat_at(m.objects.first().map(|o| o.start).unwrap_or(0.0));
    let _ = bpm_t;
    crate::cards::CardInfo {
        player: s.replay.player.clone(),
        opponent: s.opp.as_ref().map(|(r, _)| if r.mods.acronyms.is_empty() { r.player.clone() } else { format!("{} +{}", r.player, r.mods.label()) }),
        artist: m.artist.clone(), title: m.title.clone(), version: m.version.clone(), creator: m.creator.clone(),
        stars: m.stars, mods: s.replay.mods.label(), bpm: 60000.0 / beat * m.rate,
        length_s: (m.end_time() - m.objects.first().map(|o| o.start).unwrap_or(0.0)) / m.rate / 1000.0,
        stat: final_stat(&s.map, &s.replay, Some(&s.sim)),
        opp_stat: s.opp.as_ref().map(|(r, sm)| final_stat(&s.map, r, Some(sm))),
        map_max_combo: m.max_combo,
        avatar: avatars[0], opp_avatar: avatars[1],
        ranks: [s.profiles[0].as_ref().map(|p| p.rank_line()), s.profiles[1].as_ref().map(|p| p.rank_line())],
        stats: {
            // rate-adjusted AR/OD like song select with DT/HT
            let pre = m.preempt() / m.rate;
            let ar = if pre > 1200.0 { (1800.0 - pre) / 120.0 } else { 5.0 + (1200.0 - pre) / 150.0 };
            let w300 = (80.0 - 6.0 * m.od as f64) / m.rate;
            let (mut circles, mut sliders) = (0, 0);
            for o in &m.objects { match o.kind { crate::data::map::Kind::Circle => circles += 1, crate::data::map::Kind::Slider(_) => sliders += 1, _ => {} } }
            crate::cards::MapStats { cs: m.cs, hp: m.hp, od: ((80.0 - w300) / 6.0) as f32, ar: ar as f32, circles, sliders }
        },
        bg: bg.map(|b| b.0), bg_size: bg.map(|b| b.1).unwrap_or_default(),
    }
}

/// The play's final result: counts/combo from the replay file, score from the sim's curve (which
/// ends on the replay's official score, or on the common scale in a mixed 1v1).
pub fn final_stat(map: &Map, r: &Replay, sim: Option<&SimResult>) -> sim::Stat {
    let c = r.counts;
    // the sim's curve ends on the official score (or on the common scale in a mixed 1v1)
    let score = match sim { Some(sm) if !sm.stats.is_empty() => sm.stat_at(f64::MAX).score, _ => r.score };
    sim::Stat { t: f64::MAX, combo: r.max_combo, max_combo: r.max_combo, counts: c, accuracy: c.accuracy(), score, pp: replay_pp(map, r) }
}

/// FC = no misses and no slider breaks (combo reaches ~the map's max).
pub fn is_fc(map: &Map, r: &Replay) -> bool {
    r.counts.miss == 0 && r.max_combo as f64 >= map.max_combo as f64 * 0.99
}

pub fn replay_pp(map: &Map, r: &Replay) -> f64 {
    let c = r.counts;
    rosu_pp::Performance::new(&*map.raw).mods(r.mods.bits).clock_rate(map.rate).lazer(r.lazer)
        .n300(c.n300).n100(c.n100).n50(c.n50).misses(c.miss).combo(r.max_combo)
        // failed/partial plays: only the objects actually played count
        .passed_objects((c.n300 + c.n100 + c.n50 + c.miss).min(map.objects.len() as u32))
        .calculate().pp()
}

/// Fields for text templates (title/description/captions).
pub fn text_fields(s: &Session) -> crate::text::Fields {
    let st = final_stat(&s.map, &s.replay, Some(&s.sim));
    let c = s.replay.counts;
    crate::text::Fields {
        player: s.replay.player.clone(),
        opponent: s.opp.as_ref().map(|(r, _)| r.player.clone()).unwrap_or_default(),
        artist: s.map.artist.clone(), title: s.map.title.clone(), diff: s.map.version.clone(), creator: s.map.creator.clone(),
        mods: if s.replay.mods.acronyms.is_empty() { String::new() } else { s.replay.mods.label() },
        pp: st.pp, acc: c.accuracy() * 100.0, combo: s.replay.max_combo, max_combo: s.map.max_combo,
        stars: s.map.stars, misses: c.miss, fc: is_fc(&s.map, &s.replay), beatmap_id: s.map.beatmap_id,
        counts: c,
    }
}

/// Textures registered in whichever egui context paints.
pub struct Tex {
    pub bg: Option<egui::TextureHandle>,
    /// Player pictures (player 1, opponent), from `avatar_path`.
    pub avatars: [Option<egui::TextureHandle>; 2],
}

/// The picture the user set for a player: ~/.config/clip-thing-idk/avatars/<player>.png
pub fn avatar_path(player: &str) -> PathBuf {
    let safe: String = player.chars().map(|c| if c.is_alphanumeric() || "-_ ".contains(c) { c } else { '_' }).collect();
    PathBuf::from(std::env::var("HOME").unwrap_or_default()).join(".config/clip-thing-idk/avatars").join(format!("{safe}.png"))
}

/// Copy any image as the player's picture (stored as PNG).
pub fn set_avatar(player: &str, image: &Path) -> anyhow::Result<()> {
    let dst = avatar_path(player);
    std::fs::create_dir_all(dst.parent().unwrap())?;
    image::open(image)?.save(&dst)?;
    Ok(())
}

impl Tex {
    pub fn new(ctx: &egui::Context, s: &Session) -> Tex {
        // the picture the user set, else the one downloaded from their osu! profile
        let av = |name: &str| {
            let p = avatar_path(name);
            let p = if p.exists() { p } else { crate::osu_api::avatar_file(name) };
            p.exists().then(|| render::load_image_texture(ctx, &p)).flatten()
        };
        Tex {
            bg: s.map.files.bg.as_ref().and_then(|p| render::load_image_texture(ctx, p)),
            avatars: [av(&s.replay.player), s.opp.as_ref().and_then(|(r, _)| av(&r.player))],
        }
    }
    fn avatar_ids(&self) -> [Option<egui::TextureId>; 2] {
        [self.avatars[0].as_ref().map(|t| t.id()), self.avatars[1].as_ref().map(|t| t.id())]
    }
    fn bg_pair(&self) -> Option<(egui::TextureId, egui::Vec2)> {
        self.bg.as_ref().map(|t| (t.id(), t.size_vec2()))
    }
}

/// Camera for the current frame (vertical follows the cursor; horizontal shows the playfield).
fn camera(s: &Session, p: &Project, map_t: f64, zoom_bump: f32) -> Camera {
    // Whole playfield, no movement, unless the user turned on follow or set keyframes.
    let mut cam = if p.camera.follow || !p.camera.keys.is_empty() {
        crate::director::camera_at(&p.camera, &s.replay, &s.map, Some(&s.sim), map_t)
    } else {
        Camera::default()
    };
    cam.zoom *= 1.0 + zoom_bump;
    cam
}

fn gameplay(painter: &Painter, rect: Rect, s: &Session, p: &Project, tex: &Tex, skin: Option<&crate::skin::Skin>, opp_skin: Option<&crate::skin::Skin>, map_t: f64, zoom_bump: f32) {
    let mut players = vec![PlayerView { replay: &s.replay, sim: &s.sim, name: s.replay.player.clone(), color: Color32::from_rgb(255, 102, 170) }];
    if let Some((r, sm)) = &s.opp {
        players.push(PlayerView { replay: r, sim: sm, name: r.player.clone(), color: Color32::from_rgb(90, 200, 255) });
    }
    fn mk<'a>(s: &'a Session, p: &Project, tex: &Tex, skin: Option<&'a crate::skin::Skin>, map_t: f64, players: Vec<PlayerView<'a>>, cam: Camera) -> Scene<'a> {
        Scene { map: &s.map, players, time: map_t, camera: cam, hud: p.hud.clone(), bg: tex.bg.as_ref().map(|t| t.id()), bg_dim: crate::settings::current().playfield.bg_dim, skin, clear: true }
    }
    let split = players.len() == 2 && p.versus_view == VersusView::Split;
    if !split {
        let cam = camera(s, p, map_t, zoom_bump);
        render::draw(painter, rect, &mk(s, p, tex, skin, map_t, players, cam));
        return;
    }
    // Split: stacked (vertical) or side by side; each half follows its own cursor on its own map.
    let (a, b) = if p.orientation == Orientation::Vertical {
        (Rect::from_min_max(rect.min, egui::pos2(rect.max.x, rect.center().y)), Rect::from_min_max(egui::pos2(rect.min.x, rect.center().y), rect.max))
    } else {
        (Rect::from_min_max(rect.min, egui::pos2(rect.center().x, rect.max.y)), Rect::from_min_max(egui::pos2(rect.center().x, rect.min.y), rect.max))
    };
    let both = players;
    let (opp_replay, opp_map) = match &s.opp_split { Some((r, m)) => (r, m.as_ref().unwrap_or(&s.map)), None => (both[1].replay, &s.map) };
    let follow = |replay: &Replay, map: &Map| {
        let mut c = if p.camera.follow || !p.camera.keys.is_empty() {
            crate::director::camera_at(&p.camera, replay, map, None, map_t)
        } else { Camera::default() };
        c.zoom *= 1.0 + zoom_bump;
        c
    };
    let me = PlayerView { replay: both[0].replay, sim: both[0].sim, name: both[0].name.clone(), color: both[0].color };
    let op = PlayerView { replay: opp_replay, sim: both[1].sim, name: both[1].name.clone(), color: both[1].color };
    // the full-width score bar already shows score/acc/pp for both
    let bar = p.hud.score_bar;
    let hud_one = crate::render::HudOptions { score_bar: false, score: p.hud.score && !bar, accuracy: p.hud.accuracy && !bar, pp: p.hud.pp && !bar, ..p.hud.clone() };
    // Background: one picture across both halves (default) or a copy per half.
    let pf_set = crate::settings::current().playfield;
    let extend = pf_set.split_bg == crate::settings::playfield::SplitBg::Extend;
    let bg = tex.bg.as_ref().map(|t| t.id());
    if extend {
        painter.rect_filled(rect, 0.0, Color32::BLACK);
        if let Some(bg) = bg { render::draw_bg(painter, rect, bg, pf_set.bg_dim); }
    }
    let half = |pv: PlayerView<'_>, map: &Map, r: Rect, cam: Camera, combo_top_right: bool, skin: Option<&crate::skin::Skin>| {
        let sc = Scene { map, players: vec![pv], time: map_t, camera: cam, hud: crate::render::HudOptions { combo_top_right, ..hud_one.clone() }, bg: if extend { None } else { bg }, bg_dim: pf_set.bg_dim, skin, clear: !extend };
        render::draw(&painter.with_clip_rect(r), r, &sc);
    };
    half(me, &s.map, a, follow(&s.replay, &s.map), false, skin);
    // stacked: P2's combo goes top-right so both halves' HUD hugs the divider
    half(op, opp_map, b, follow(opp_replay, opp_map), a.width() >= rect.width(), opp_skin);
    let hud_scene = Scene { map: &s.map, players: both, time: map_t, camera: Camera::default(), hud: p.hud.clone(), bg: None, bg_dim: 0.0, skin, clear: false };
    if a.width() < rect.width() {
        // side by side (horizontal): divider line + the top score bar
        painter.line_segment([a.right_top(), a.right_bottom()], (2.0, Color32::from_white_alpha(180)));
        render::draw_score_bar(painter, rect, &hud_scene);
    } else {
        // stacked (vertical): P1 info top, P2 info bottom, meter on the divider
        render::draw_split_hud(painter, rect, a.bottom(), &hud_scene);
    }
}

/// Paint the full video frame at video time `vt` into `rect` (the whole frame).
/// `opp_skin`: the opponent's skin for split 1v1 (pass player 1's when the project has none).
pub fn draw_video(painter: &Painter, rect: Rect, s: &Session, p: &Project, tl: &Timeline, tex: &Tex, skin: Option<&crate::skin::Skin>, opp_skin: Option<&crate::skin::Skin>, vt: f64) {
    let t = template(p);
    let info = card_info(s, p, tex.bg_pair(), tex.avatar_ids());
    let zoom_bump = match tl.transition_at(vt) {
        Some((Transition::Zoom, k)) => (1.0 - (k * 2.0 - 1.0).abs()) * 0.25,
        _ => 0.0,
    };
    match tl.at(vt) {
        Part::Intro { progress } => {
            // gameplay lead-in underneath, card on top
            gameplay(painter, rect, s, p, tex, skin, opp_skin, tl.map_time_at(vt), 0.0);
            crate::cards::draw_intro(painter, rect, &info, &t, &p.overrides, progress);
        }
        Part::Outro { progress } => {
            gameplay(painter, rect, s, p, tex, skin, opp_skin, tl.map_time_at(vt), 0.0);
            crate::cards::draw_outro(painter, rect, &info, &t, &p.overrides, progress);
        }
        Part::Gameplay { map_t, .. } => {
            gameplay(painter, rect, s, p, tex, skin, opp_skin, map_t, zoom_bump);
            // split 1v1: the player pill would sit on a half's combo counter; the score bar names both
            let split = s.opp.is_some() && p.versus_view == VersusView::Split;
            let mut ov = p.overrides.clone();
            if split { ov.insert(0, crate::project::ElementOverride { id: "stage_player".into(), hidden: true, ..Default::default() }); }
            if crate::settings::current().hud.map_info { crate::cards::draw_stage_overlay(painter, rect, &info, &t, &ov, vt); }
            for c in captions(s, p, tl) {
                if vt >= c.t && vt < c.t + c.dur {
                    crate::cards::draw_caption(painter, rect, &c.text, &t, ((vt - c.t) / c.dur) as f32);
                }
            }
        }
    }
    if let Some((kind, k)) = tl.transition_at(vt) {
        crate::cards::draw_transition(painter, rect, kind, k);
    }
}

/// Manual captions if set, else auto: one caption per segment label + the final stat.
/// Only captions the user added (no auto captions: they read as filler).
pub fn captions(_s: &Session, p: &Project, _tl: &Timeline) -> Vec<crate::project::Caption> {
    p.texts.captions.clone().unwrap_or_default()
}

/// Auto variants + the user's saved templates, all filled in.
pub fn title_variants(s: &Session) -> Vec<String> {
    let f = text_fields(s);
    let mut v = crate::text::title_variants(&f);
    v.extend(user_templates().iter().map(|t| crate::text::fill(t, &f)));
    v
}

/// Manual text may itself use {fields}; they're filled in.
pub fn title(s: &Session, p: &Project) -> String {
    match &p.texts.title {
        Some(t) => crate::text::fill(t, &text_fields(s)),
        None => { let v = title_variants(s); v.get(p.texts.variant).or(v.first()).cloned().unwrap_or_default() }
    }
}

pub fn description(s: &Session, p: &Project) -> String {
    match &p.texts.description {
        Some(t) => crate::text::fill(t, &text_fields(s)),
        None => crate::text::description(&text_fields(s)),
    }
}

fn templates_path() -> PathBuf {
    PathBuf::from(std::env::var("HOME").unwrap_or_default()).join(".config/clip-thing-idk/title-templates.json")
}

/// User-saved title templates (raw, with {fields}).
pub fn user_templates() -> Vec<String> {
    std::fs::read_to_string(templates_path()).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
}

pub fn save_user_template(t: &str) -> anyhow::Result<()> {
    let mut v = user_templates();
    if !v.iter().any(|x| x == t) { v.push(t.to_string()); }
    let path = templates_path();
    std::fs::create_dir_all(path.parent().unwrap())?;
    std::fs::write(path, serde_json::to_string_pretty(&v)?)?;
    Ok(())
}

/// Shared progress for an export running on another thread.
#[derive(Default)]
pub struct Progress {
    pub done: std::sync::atomic::AtomicU32,
    pub total: std::sync::atomic::AtomicU32,
    pub cancel: std::sync::atomic::AtomicBool,
}

fn file_stem(s: &Session) -> String {
    let raw = format!("{} - {} [{}] {}", s.replay.player, s.map.title, s.map.version, s.replay.mods.label());
    raw.chars().map(|c| if c.is_alphanumeric() || " -_[]().+".contains(c) { c } else { '_' }).collect()
}

/// Export video + thumbnail + title/description text. Returns the mp4 path.
pub fn export(s: &Session, p: &Project, progress: &Progress) -> anyhow::Result<PathBuf> {
    use std::sync::atomic::Ordering::Relaxed;
    let set = p.export_settings();
    std::fs::create_dir_all(&set.out_dir)?;
    let stem = file_stem(s);
    let out = set.out_dir.join(format!("{stem}.mp4"));
    let tl = Timeline::new(p, &s.map);
    let audio = tl.audio(&s.track, p.audio.fade_ms);
    let frames = (tl.total_ms / 1000.0 * set.fps as f64).ceil() as u32;
    progress.total.store(frames, Relaxed);

    let mut off = crate::offscreen::Offscreen::new(set.width, set.height)?;
    let mut enc = crate::export::Encoder::start(&set, &out, &audio)?;
    let mut tex: Option<Tex> = None;
    let skin = skin_dir(p).and_then(|d| crate::skin::Skin::load(&d).ok());
    let own_opp_skin = opp_skin_dir(p).and_then(|d| crate::skin::Skin::load(&d).ok());
    let opp_skin = if p.opp_skin.is_some() { own_opp_skin.as_ref() } else { skin.as_ref() };
    let (w, h) = (set.width as f32, set.height as f32);
    for i in 0..frames {
        if progress.cancel.load(Relaxed) { anyhow::bail!("cancelled"); }
        let vt = i as f64 * 1000.0 / set.fps as f64;
        let rgba = off.render(|ctx| {
            let tex = tex.get_or_insert_with(|| Tex::new(ctx, s));
            let painter = ctx.layer_painter(egui::LayerId::background());
            draw_video(&painter, Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(w, h)), s, p, &tl, tex, skin.as_ref(), opp_skin, vt);
        })?;
        enc.push_frame(&rgba)?;
        progress.done.store(i + 1, Relaxed);
    }
    enc.finish()?;

    // Thumbnail + text.
    let thumb_t = p.thumbnail.time.unwrap_or_else(|| p.segments.first().map(|sg| (sg.start + sg.end) / 2.0).unwrap_or(0.0));
    let ttl = title(s, p);
    let thumb_text = p.thumbnail.text.clone().unwrap_or_else(|| ttl.clone());
    let (tw, th) = if p.orientation == Orientation::Vertical { (1080u32, 1920u32) } else { (1280, 720) };
    let mut toff = crate::offscreen::Offscreen::new(tw, th)?;
    let mut ttex: Option<Tex> = None;
    let rgba = toff.render(|ctx| {
        let tex = ttex.get_or_insert_with(|| Tex::new(ctx, s));

        let painter = ctx.layer_painter(egui::LayerId::background());
        let rect = Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(tw as f32, th as f32));
        let off = crate::render::HudOptions { combo: false, accuracy: false, pp: false, score: false, hit_errors: false, key_overlay: false, score_bar: false, combo_top_right: false };
        gameplay(&painter, rect, s, &Project { hud: off, ..p.clone() }, tex, skin.as_ref(), skin.as_ref(), thumb_t, 0.0);
        crate::cards::draw_thumbnail(&painter, rect, &card_info(s, p, tex.bg_pair(), tex.avatar_ids()), &thumb_text, &template(p));
    })?;
    crate::export::save_png(&set.out_dir.join(format!("{stem}.png")), tw, th, &rgba)?;
    std::fs::write(set.out_dir.join(format!("{stem}.txt")), format!("{ttl}\n\n{}\n", description(s, p)))?;
    Ok(out)
}

#[cfg(test)]
mod timeline_tests {
    use super::*;

    #[test]
    fn long_lead_in_is_covered_by_the_intro() {
        let mut map = crate::render::tests::synthetic_map(); // first circle at 600 ms, AR9 preempt 600 ms
        for o in &mut map.objects { o.start += 8000.0; o.end += 8000.0; }
        let mut p = Project { segments: vec![crate::project::Segment { start: 0.0, end: 12000.0, transition: Transition::Cut, locked: false, label: String::new() }], ..Default::default() };
        let appear = map.objects[0].start - map.preempt();
        let tl = Timeline::new(&p, &map);
        assert_eq!(tl.segs[0].1, appear, "gameplay starts as the first circle fades in");
        // short lead-in: untouched
        p.segments[0].start = appear - 500.0;
        assert_eq!(Timeline::new(&p, &map).segs[0].1, appear - 500.0);
        // no intro card: untouched
        p.segments[0].start = 0.0;
        p.intro = false;
        assert_eq!(Timeline::new(&p, &map).segs[0].1, 0.0);
    }
}
