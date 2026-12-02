use egui::Pos2;
use std::path::PathBuf;

#[derive(Clone, Debug, Default)]
pub struct MapFiles {
    pub osu: PathBuf,
    pub audio: Option<PathBuf>,
    pub bg: Option<PathBuf>,
    /// Folder for map-specific hitsound samples (stable Songs folder). None for lazer.
    pub dir: Option<PathBuf>,
    /// Lazer only: sample filename -> hashed file path.
    pub lazer_samples: Vec<(String, PathBuf)>,
}

/// Hitsound of one object or slider edge. Sets: 0 auto, 1 normal, 2 soft, 3 drum.
#[derive(Clone, Copy, Debug, Default)]
pub struct Hitsound {
    /// Bits: 1 normal, 2 whistle, 4 finish, 8 clap.
    pub additions: u8,
    pub sample_set: u8,
    pub addition_set: u8,
    /// Custom sample index (0 = default).
    pub index: u32,
    /// 0..=100
    pub volume: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TickKind { Tick, Repeat, Tail }

#[derive(Clone, Copy, Debug)]
pub struct SliderTick {
    pub t: f64,
    pub pos: Pos2,
    pub kind: TickKind,
}

#[derive(Clone, Debug)]
pub struct Slider {
    /// Sampled curve in osu!px (stack offset + HR flip applied), from head to the end of one span.
    pub path: Vec<Pos2>,
    /// Cumulative length at each `path` point (same len as `path`).
    pub cum_len: Vec<f32>,
    /// Number of spans (repeats + 1).
    pub spans: u32,
    pub span_dur: f64,
    /// Ticks, repeats and the tail (tail time = lazer's legacy "last tick", end - 36ms clamp), sorted.
    pub ticks: Vec<SliderTick>,
    /// Hitsound per edge (head, each repeat, tail).
    pub edge_sounds: Vec<Hitsound>,
}

impl Slider {
    /// Ball position for progress 0..=1 along one span.
    pub fn pos_at_progress(&self, p: f32) -> Pos2 {
        let total = *self.cum_len.last().unwrap_or(&0.0);
        let d = p.clamp(0.0, 1.0) * total;
        let i = self.cum_len.partition_point(|&l| l < d);
        if i == 0 { return self.path[0]; }
        if i >= self.path.len() { return *self.path.last().unwrap(); }
        let (l0, l1) = (self.cum_len[i - 1], self.cum_len[i]);
        let k = if l1 > l0 { (d - l0) / (l1 - l0) } else { 0.0 };
        self.path[i - 1] + (self.path[i] - self.path[i - 1]) * k
    }

    /// Ball position at map time `t` (clamped to the slider's duration).
    pub fn ball_at(&self, start: f64, t: f64) -> Pos2 {
        let el = ((t - start) / self.span_dur).clamp(0.0, self.spans as f64);
        let span = (el.floor() as u32).min(self.spans - 1);
        let mut p = (el - span as f64) as f32;
        if el >= self.spans as f64 { p = 1.0; }
        if span % 2 == 1 { p = 1.0 - p; }
        self.pos_at_progress(p)
    }
}

#[derive(Clone, Debug)]
pub enum Kind {
    Circle,
    Slider(Slider),
    Spinner,
}

#[derive(Clone, Debug)]
pub struct HitObject {
    /// Map time ms.
    pub start: f64,
    pub end: f64,
    /// Stacked, HR-flipped position (osu!px, 512x384 playfield).
    pub pos: Pos2,
    pub new_combo: bool,
    /// 1-based number shown on the circle.
    pub combo_num: u32,
    /// Index into `Map::combo_colors`.
    pub color: usize,
    pub sound: Hitsound,
    pub kind: Kind,
}

#[derive(Clone, Copy, Debug)]
pub struct TimingPoint {
    pub time: f64,
    /// ms per beat for uninherited; for inherited the raw negative value.
    pub beat_len: f64,
    pub meter: u32,
    pub sample_set: u8,
    pub sample_index: u32,
    pub volume: u8,
    pub uninherited: bool,
    pub kiai: bool,
}

#[derive(Clone, Debug)]
pub struct Map {
    pub files: MapFiles,
    pub artist: String,
    pub title: String,
    pub version: String,
    pub creator: String,
    pub beatmap_id: i32,
    pub set_id: i32,
    /// Difficulty after HR/EZ (rate mods NOT folded in; use `rate`).
    pub cs: f32,
    pub ar: f32,
    pub od: f32,
    pub hp: f32,
    pub rate: f64,
    pub objects: Vec<HitObject>,
    pub timing: Vec<TimingPoint>,
    pub breaks: Vec<(f64, f64)>,
    pub combo_colors: Vec<[u8; 3]>,
    /// Star rating with mods.
    pub stars: f64,
    pub max_combo: u32,
    pub stack_leniency: f32,
    pub audio_lead_in: f64,
    pub preview_time: f64,
    /// Parsed .osu, kept for rosu-pp.
    pub raw: std::sync::Arc<rosu_pp::Beatmap>,
}

impl Map {
    pub fn load(mut files: MapFiles, mods: &super::Mods) -> anyhow::Result<Map> {
        use rosu_map::section::hit_objects::{HitObjectKind, CurveBuffers, SliderEventsIter, SliderEventType};
        let bytes = std::fs::read(&files.osu)?;
        let mut bm = rosu_map::Beatmap::from_bytes(&bytes)?;
        anyhow::ensure!(matches!(bm.mode, rosu_map::section::general::GameMode::Osu), "not an osu!standard map");
        if files.dir.is_some() || files.audio.is_none() {
            let dir = files.osu.parent().map(|d| d.to_path_buf());
            if files.audio.is_none() && !bm.audio_file.is_empty() { files.audio = dir.as_ref().map(|d| d.join(&bm.audio_file)); }
            if files.bg.is_none() && !bm.background_file.is_empty() { files.bg = dir.as_ref().map(|d| d.join(&bm.background_file)); }
        }
        let hr = mods.has("HR");
        let (mut cs, mut ar, mut od, mut hp) = (bm.circle_size, bm.approach_rate, bm.overall_difficulty, bm.hp_drain_rate);
        if hr { cs = (cs * 1.3).min(10.0); ar = (ar * 1.4).min(10.0); od = (od * 1.4).min(10.0); hp = (hp * 1.4).min(10.0); }
        if mods.has("EZ") { cs *= 0.5; ar *= 0.5; od *= 0.5; hp *= 0.5; }

        let mut colors: Vec<[u8; 3]> = bm.custom_combo_colors.iter().map(|c| [c.0[0], c.0[1], c.0[2]]).collect();
        if colors.is_empty() { colors = vec![[255, 192, 0], [0, 202, 0], [18, 124, 255], [242, 24, 57]]; }

        let flip = |p: Pos2| if hr { Pos2::new(p.x, 384.0 - p.y) } else { p };
        let sound_of = |samples: &[rosu_map::section::hit_objects::hit_samples::HitSampleInfo]| hitsound(samples);
        let mut bufs = CurveBuffers::default();
        let mut ticks_buf = Vec::new();
        let mut objects = Vec::with_capacity(bm.hit_objects.len());
        let (mut combo_num, mut color, mut first) = (0u32, 0usize, true);
        let mut prev_spinner = false;
        let tick_rate = bm.slider_tick_rate;
        let format = bm.format_version;
        let cp = bm.control_points.clone();
        for h in bm.hit_objects.iter_mut() {
            let start = h.start_time;
            let end = h.end_time_with_bufs(&mut bufs);
            let sound = sound_of(&h.samples);
            let (pos, nc, offset, kind) = match &mut h.kind {
                HitObjectKind::Circle(c) => (Pos2::new(c.pos.x, c.pos.y), c.new_combo, c.combo_offset, Kind::Circle),
                HitObjectKind::Spinner(sp) => (Pos2::new(sp.pos.x, sp.pos.y), true, 0, Kind::Spinner),
                HitObjectKind::Hold(_) => continue,
                HitObjectKind::Slider(sl) => {
                    let head = Pos2::new(sl.pos.x, sl.pos.y);
                    let velocity = sl.velocity;
                    let spans = sl.span_count().max(1) as u32;
                    let nc = sl.new_combo;
                    let offset = sl.combo_offset;
                    let edge_sounds: Vec<Hitsound> = sl.node_samples.iter().map(|n| hitsound(n)).collect();
                    let curve = sl.path.curve_with_bufs(&mut bufs);
                    let dist = curve.dist();
                    let n = ((dist / 4.0).ceil() as usize).clamp(2, 2000);
                    let path: Vec<Pos2> = (0..=n).map(|i| {
                        let p = curve.position_at(i as f64 / n as f64);
                        flip(head + egui::vec2(p.x, p.y))
                    }).collect();
                    let mut cum_len = vec![0.0f32; path.len()];
                    for i in 1..path.len() { cum_len[i] = cum_len[i - 1] + (path[i] - path[i - 1]).length(); }
                    let span_dur = dist / velocity;
                    // Tick spacing (lazer legacy): scoring distance / tick rate, old maps scale by 1/SV.
                    let beat_len = cp.timing_point_at(start).map(|t| t.beat_len).unwrap_or(500.0);
                    let sv = cp.difficulty_point_at(start).map(|d| d.slider_velocity).unwrap_or(1.0);
                    let generate = cp.difficulty_point_at(start).map(|d| d.generate_ticks).unwrap_or(true);
                    let mut tick_dist = velocity * beat_len / tick_rate;
                    if format < 8 { tick_dist /= sv; }
                    if !generate { tick_dist = f64::INFINITY; }
                    let mut ticks = Vec::new();
                    for ev in SliderEventsIter::new(start, span_dur, velocity, tick_dist, dist, spans as i32, &mut ticks_buf) {
                        let kind = match ev.kind {
                            SliderEventType::Tick => TickKind::Tick,
                            SliderEventType::Repeat => TickKind::Repeat,
                            SliderEventType::LastTick => TickKind::Tail,
                            _ => continue,
                        };
                        let p = curve.position_at(ev.path_progress);
                        ticks.push(SliderTick { t: ev.time, pos: flip(head + egui::vec2(p.x, p.y)), kind });
                    }
                    ticks.sort_by(|a, b| a.t.total_cmp(&b.t));
                    (head, nc, offset, Kind::Slider(Slider { path, cum_len, spans, span_dur, ticks, edge_sounds }))
                }
            };
            if first || nc || prev_spinner {
                if !first { color = (color + 1 + offset.max(0) as usize) % colors.len(); }
                combo_num = 0;
            }
            first = false;
            prev_spinner = matches!(kind, Kind::Spinner);
            combo_num += 1;
            objects.push(HitObject { start, end, pos: flip(pos), new_combo: nc, combo_num, color, sound, kind });
        }

        let mut map = Map {
            files, artist: bm.artist.clone(), title: bm.title.clone(), version: bm.version.clone(), creator: bm.creator.clone(),
            beatmap_id: bm.beatmap_id, set_id: bm.beatmap_set_id, cs, ar, od, hp,
            rate: if mods.rate > 0.0 { mods.rate } else { 1.0 },
            objects, timing: timing_points(&bm), breaks: bm.breaks.iter().map(|b| (b.start_time, b.end_time)).collect(),
            combo_colors: colors, stars: 0.0, max_combo: 0, stack_leniency: bm.stack_leniency,
            audio_lead_in: bm.audio_lead_in, preview_time: bm.preview_time as f64,
            raw: std::sync::Arc::new(rosu_pp::Beatmap::from_bytes(&bytes)?),
        };
        map.apply_stacking();
        let attrs = rosu_pp::Difficulty::new().mods(mods.bits).clock_rate(map.rate).calculate(&map.raw);
        map.stars = attrs.stars();
        map.max_combo = attrs.max_combo();
        Ok(map)
    }

    /// Lazer/stable stacking for beatmap format >= 6 (applied after HR flip, offsets go up-left).
    // ponytail: format < 6 maps use the old stacking rules; not implemented, they just don't stack.
    fn apply_stacking(&mut self) {
        let n = self.objects.len();
        if n == 0 { return; }
        let threshold = self.preempt() * self.stack_leniency as f64;
        let end_pos = |o: &HitObject| match &o.kind {
            Kind::Slider(s) => if s.spans % 2 == 1 { *s.path.last().unwrap() } else { s.path[0] },
            _ => o.pos,
        };
        let is_spinner = |o: &HitObject| matches!(o.kind, Kind::Spinner);
        let is_slider = |o: &HitObject| matches!(o.kind, Kind::Slider(_));
        let mut h = vec![0i32; n];
        let o = &self.objects;
        for i in (1..n).rev() {
            let mut oi = i;
            if h[oi] != 0 || is_spinner(&o[oi]) { continue; }
            let mut nn = i;
            if !is_slider(&o[oi]) {
                while nn > 0 {
                    nn -= 1;
                    if is_spinner(&o[nn]) { continue; }
                    if o[oi].start - o[nn].end > threshold { break; }
                    if is_slider(&o[nn]) && end_pos(&o[nn]).distance(o[oi].pos) < 3.0 {
                        let offset = h[oi] - h[nn] + 1;
                        for j in nn + 1..=i {
                            if end_pos(&o[nn]).distance(o[j].pos) < 3.0 { h[j] -= offset; }
                        }
                        break;
                    }
                    if o[nn].pos.distance(o[oi].pos) < 3.0 { h[nn] = h[oi] + 1; oi = nn; }
                }
            } else {
                while nn > 0 {
                    nn -= 1;
                    if is_spinner(&o[nn]) { continue; }
                    if o[oi].start - o[nn].start > threshold { break; }
                    if end_pos(&o[nn]).distance(o[oi].pos) < 3.0 { h[nn] = h[oi] + 1; oi = nn; }
                }
            }
        }
        let scale = (1.0 - 0.7 * (self.cs - 5.0) / 5.0) / 2.0;
        for (obj, &hh) in self.objects.iter_mut().zip(&h) {
            if hh == 0 { continue; }
            let d = egui::vec2(-6.4, -6.4) * scale * hh as f32;
            obj.pos += d;
            if let Kind::Slider(s) = &mut obj.kind {
                for p in &mut s.path { *p += d; }
                for t in &mut s.ticks { t.pos += d; }
            }
        }
    }
    pub fn radius(&self) -> f32 { 54.4 - 4.48 * self.cs }
    /// Approach time in map ms.
    pub fn preempt(&self) -> f64 { ar_to_ms(self.ar as f64, 1800.0, 1200.0, 450.0) }
    pub fn fade_in(&self) -> f64 { ar_to_ms(self.ar as f64, 1200.0, 800.0, 300.0) }
    /// Uninherited beat length (ms) active at `t`.
    pub fn beat_at(&self, t: f64) -> (f64, f64) {
        let mut cur = self.timing.iter().find(|p| p.uninherited);
        for p in self.timing.iter().filter(|p| p.uninherited) {
            if p.time <= t { cur = Some(p); } else { break; }
        }
        cur.map(|p| (p.time, p.beat_len)).unwrap_or((0.0, 500.0))
    }
    /// Whether kiai time is active at map time `t`.
    pub fn is_kiai(&self, t: f64) -> bool {
        let idx = self.timing.partition_point(|p| p.time <= t);
        if idx == 0 { false } else { self.timing[idx - 1].kiai }
    }
    /// Smooth 0..=1 kiai envelope at map time `t` (soft fade-in on kiai start, fade-out on end).
    pub fn kiai_envelope(&self, t: f64) -> f32 {
        let idx = self.timing.partition_point(|p| p.time <= t);
        if idx == 0 { return 0.0; }
        let cur = self.timing[idx - 1];
        if cur.kiai {
            // Walk back to the transition where kiai turned on.
            let mut start_t = cur.time;
            for p in self.timing[..idx].iter().rev() {
                if !p.kiai { break; }
                start_t = p.time;
            }
            ((t - start_t) / 120.0).clamp(0.0, 1.0) as f32
        } else {
            // Walk back to see if kiai just turned off.
            let mut end_t = cur.time;
            let mut had_kiai = false;
            for p in self.timing[..idx].iter().rev() {
                if p.kiai { had_kiai = true; break; }
                end_t = p.time;
            }
            if had_kiai { (1.0 - (t - end_t) / 200.0).clamp(0.0, 1.0) as f32 } else { 0.0 }
        }
    }
    /// Nearest beat (1/1) time to `t`.
    pub fn snap_to_beat(&self, t: f64) -> f64 {
        let (off, len) = self.beat_at(t);
        off + ((t - off) / len).round() * len
    }
    pub fn end_time(&self) -> f64 { self.objects.last().map(|o| o.end).unwrap_or(0.0) }
}

fn ar_to_ms(ar: f64, lo: f64, mid: f64, hi: f64) -> f64 {
    if ar < 5.0 { mid + (lo - mid) * (5.0 - ar) / 5.0 } else { mid - (mid - hi) * (ar - 5.0) / 5.0 }
}

fn bank(b: rosu_map::section::hit_objects::hit_samples::SampleBank) -> u8 {
    use rosu_map::section::hit_objects::hit_samples::SampleBank as B;
    match b { B::None => 0, B::Normal => 1, B::Soft => 2, B::Drum => 3 }
}

fn hitsound(samples: &[rosu_map::section::hit_objects::hit_samples::HitSampleInfo]) -> Hitsound {
    use rosu_map::section::hit_objects::hit_samples::{HitSampleInfoName as N, HitSampleDefaultName as D};
    let mut h = Hitsound::default();
    for s in samples {
        let N::Default(name) = s.name else { continue };
        let bit = match name { D::Normal => 1, D::Whistle => 2, D::Finish => 4, D::Clap => 8 };
        h.additions |= bit;
        if bit == 1 { h.sample_set = if s.bank_specified { bank(s.bank) } else { 0 }; } else if s.bank_specified { h.addition_set = bank(s.bank); }
        h.index = s.custom_sample_bank.max(0) as u32;
        h.volume = s.volume.clamp(0, 100) as u8;
    }
    h
}

fn timing_points(bm: &rosu_map::Beatmap) -> Vec<TimingPoint> {
    let cp = &bm.control_points;
    let sample_at = |t: f64| cp.sample_point_at(t).map(|s| (bank(s.sample_bank), s.custom_sample_bank.max(0) as u32, s.sample_volume.clamp(0, 100) as u8)).unwrap_or((1, 0, 100));
    let kiai_at = |t: f64| cp.effect_point_at(t).map(|e| e.kiai).unwrap_or(false);
    let mut v: Vec<TimingPoint> = cp.timing_points.iter().map(|tp| {
        let (sample_set, sample_index, volume) = sample_at(tp.time);
        TimingPoint { time: tp.time, beat_len: tp.beat_len, meter: tp.time_signature.numerator.get(), sample_set, sample_index, volume, uninherited: true, kiai: kiai_at(tp.time) }
    }).collect();
    for sp in &cp.sample_points {
        v.push(TimingPoint { time: sp.time, beat_len: -100.0, meter: 4, sample_set: bank(sp.sample_bank), sample_index: sp.custom_sample_bank.max(0) as u32, volume: sp.sample_volume.clamp(0, 100) as u8, uninherited: false, kiai: kiai_at(sp.time) });
    }
    for ep in &cp.effect_points {
        if v.iter().any(|p| p.time == ep.time) { continue; }
        let (sample_set, sample_index, volume) = sample_at(ep.time);
        v.push(TimingPoint { time: ep.time, beat_len: -100.0, meter: 4, sample_set, sample_index, volume, uninherited: false, kiai: kiai_at(ep.time) });
    }
    v.sort_by(|a, b| a.time.total_cmp(&b.time).then(b.uninherited.cmp(&a.uninherited)));
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preserves_effect_only_kiai_points() {
        // Uninherited point at 0 (no kiai), inherited effect-only kiai on at 2000, off at 5000.
        let osu = "osu file format v14\n\
            [General]\nMode: 0\n\
            [Metadata]\nTitle:KiaiTest\n\
            [Difficulty]\nHPDrainRate:5\nCircleSize:4\nOverallDifficulty:8\nApproachRate:9\nSliderMultiplier:1.4\nSliderTickRate:1\n\
            [TimingPoints]\n\
            0,500,4,1,0,100,1,0\n\
            2000,-100,4,1,0,100,0,1\n\
            5000,-100,4,1,0,100,0,0\n\
            [HitObjects]\n\
            256,192,1000,1,0,0:0:0:0:\n";
        let path = std::env::temp_dir().join(format!("clip_kiai_test_{}.osu", std::process::id()));
        std::fs::write(&path, osu).unwrap();
        let map = Map::load(MapFiles { osu: path.clone(), ..Default::default() }, &crate::data::Mods { rate: 1.0, ..Default::default() }).unwrap();
        let _ = std::fs::remove_file(&path);
        assert!(!map.is_kiai(1000.0));
        assert!(map.is_kiai(2000.0));
        assert!(map.is_kiai(3500.0));
        assert!(!map.is_kiai(5000.0));
        assert!((map.kiai_envelope(2060.0) - 0.5).abs() < 0.02);
        assert!((map.kiai_envelope(3000.0) - 1.0).abs() < 1e-4);
        assert!((map.kiai_envelope(5100.0) - 0.5).abs() < 0.02);
        assert_eq!(map.kiai_envelope(5300.0), 0.0);
    }
}
