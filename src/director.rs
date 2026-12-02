//! Highlight pick (one clip or the whole play) and the vertical camera path.
use crate::data::{Map, Replay};
use crate::project::{CamKey, CameraSettings, Length, Project, Segment, Transition};
use crate::render::Camera;
use crate::sim::{Judgement, SimResult};
use egui::Pos2;
use rosu_pp::any::Strains;
use rosu_pp::osu::OsuStrains;
use std::sync::{Arc, Mutex, OnceLock, Weak};

fn map_rate(map: &Map) -> f64 {
    if map.rate > 0.01 && map.rate.is_finite() { map.rate } else { 1.0 }
}

fn snap(map: &Map, t: f64) -> f64 {
    let (_, len) = map.beat_at(t);
    if len > 1.0 && len.is_finite() { map.snap_to_beat(t) } else { t }
}

/// Where a failed/partial replay stops: the last object actually hit, when a long unhit tail
/// follows it (>= 10 objects and >= 3 s). None = played to the end (or no sim data).
// ponytail: heuristic from sim results; pass the replay's last frame time if it misfires.
pub fn played_end(map: &Map, sim: &SimResult) -> Option<f64> {
    if sim.objects.len() != map.objects.len() || map.objects.is_empty() { return None; }
    let last_hit = sim.objects.iter().rposition(|o| o.hit_time.is_some() || matches!(o.result, Some(r) if r != Judgement::Miss))?;
    let tail = map.objects.len() - 1 - last_hit;
    let end = map.objects[last_hit].end;
    (tail >= 10 && map.end_time() - end >= 3000.0 * map_rate(map)).then(|| end + 1000.0 * map_rate(map))
}

fn seg(start: f64, end: f64, label: impl Into<String>) -> Segment {
    Segment { start, end, transition: Transition::None, locked: false, label: label.into() }
}

/// Whole play: first object - 1 s .. where the replay stops (or last object) + 1 s.
pub fn full_play(map: &Map, sim: &SimResult) -> Segment {
    let pad = 1000.0 * map_rate(map);
    let first = map.objects.first().map_or(0.0, |o| o.start);
    let start = if first >= 0.0 { (first - pad).max(0.0) } else { first - pad };
    let end = played_end(map, sim).unwrap_or(map.end_time().max(first) + pad);
    seg(start, end, "full")
}

/// No misses, no combo drops, and the play reaches the map's end.
fn is_fc(map: &Map, sim: &SimResult) -> bool {
    sim.counts.miss == 0
        && !sim.stats.is_empty()
        && sim.stats.windows(2).all(|w| w[1].combo >= w[0].combo)
        && played_end(map, sim).is_none()
        && sim.stats.last().unwrap().t + 5000.0 * map_rate(map) >= map.objects.last().map_or(0.0, |o| o.start)
}

fn is_combo_milestone(prev: u32, cur: u32) -> Option<u32> {
    if cur < 100 || cur <= prev { return None; }
    if prev < 100 { return Some(100); }
    (cur / 500 > prev / 500).then(|| cur / 500 * 500)
}

/// ONE contiguous window of `target_s` video seconds: the best-scoring stretch of the play
/// (strain, density, pp gain, combo milestones, FC ending; misses cost). Beat-snapped, clamped
/// to the played part.
// ponytail: hand-tuned weights over 0.5 s bins; tune here if picks look off.
pub fn best_highlight(map: &Map, sim: &SimResult, target_s: f64) -> Segment {
    let full = full_play(map, sim);
    let rate = map_rate(map);
    let bin = 500.0 * rate;
    let n = ((full.end - full.start) / bin).ceil().max(1.0) as usize;
    let w = ((target_s * 1000.0 * rate / bin).round() as usize).max(1);
    if w >= n { return full; }
    let idx = |t: f64| (((t - full.start) / bin).floor().max(0.0) as usize).min(n - 1);

    // Strain and density, each normalised to its own max.
    let mut strain = vec![0.0; n];
    for s in compute_strains(map) {
        if (full.start..full.end).contains(&s.t) { let i = idx(s.t); strain[i] = f64::max(strain[i], s.total); }
    }
    let mut dens = vec![0.0; n];
    for o in map.objects.iter().filter(|o| o.start < full.end) { dens[idx(o.start)] += 1.0; }
    let norm = |v: &mut Vec<f64>| { let m = v.iter().copied().fold(0.0, f64::max); if m > 0.0 { v.iter_mut().for_each(|x| *x /= m) } };
    norm(&mut strain);
    norm(&mut dens);
    let mut score: Vec<f64> = (0..n).map(|i| 1.5 * strain[i] + 0.5 * dens[i]).collect();

    // pp gain (share of the whole play's pp), misses, combo milestones.
    let total_pp = sim.stats.last().map_or(0.0, |s| s.pp).max(1e-6);
    let mut prev = (0u32, 0.0f64, 0u32);
    let mut best_milestone: Option<(u32, usize)> = None;
    for s in sim.stats.iter().filter(|s| s.t < full.end) {
        let i = idx(s.t);
        score[i] += 20.0 * ((s.pp - prev.1).max(0.0) / total_pp) - 1.0 * s.counts.miss.saturating_sub(prev.2) as f64;
        if let Some(m) = is_combo_milestone(prev.0, s.combo) {
            score[i] += m as f64 / 250.0;
            if best_milestone.map_or(true, |(b, _)| m > b) { best_milestone = Some((m, i)); }
        }
        prev = (s.combo, s.pp, s.counts.miss);
    }
    let fc = is_fc(map, sim);
    let last_obj = map.objects.last().map_or(n - 1, |o| idx(o.end));
    if fc { score[last_obj] += 0.25 * w as f64; }

    // Best window by prefix sums.
    let mut pre = vec![0.0; n + 1];
    for i in 0..n { pre[i + 1] = pre[i] + score[i]; }
    let a = (0..=n - w).max_by(|&x, &y| (pre[x + w] - pre[x]).total_cmp(&(pre[y + w] - pre[y]))).unwrap_or(0);
    let has = |i: usize| (a..a + w).contains(&i);
    let label = if fc && has(last_obj) { "FC ending".to_string() }
        else if let Some((m, _)) = best_milestone.filter(|&(m, i)| m >= 500 && has(i)) { format!("{m}x combo") }
        else { "hardest section".to_string() };

    // Snap to beats, keep inside the play and ~target length.
    let len = w as f64 * bin;
    let mut start = snap(map, full.start + a as f64 * bin).max(full.start);
    let mut end = snap(map, start + len).min(full.end);
    if fc && has(last_obj) { end = full.end; start = snap(map, end - len).max(full.start); }
    if end - start < 0.5 * len { start = (end - len).max(full.start); }
    seg(start, end, label)
}

/// Manual by default: only fills an EMPTY segment list with the whole play.
pub fn apply_auto(p: &mut Project, map: &Map, sim: &SimResult) {
    if p.segments.is_empty() { p.segments = vec![full_play(map, sim)]; }
}

/// Suggest a default video length preset for this map and play.
pub fn suggest_length(map: &Map, sim: &SimResult) -> Length {
    let f = full_play(map, sim);
    let dur_s = (f.end - f.start) / (1000.0 * map_rate(map));
    let fc = is_fc(map, sim);
    if dur_s <= 70.0 { Length::Full }
    else if fc && dur_s >= 150.0 { Length::S60 }
    else if !fc && dur_s <= 130.0 && sim.counts.miss >= 5 { Length::S15 }
    else { Length::S30 }
}

struct StrainSample {
    t: f64,
    total: f64,
    aim: f64,
    speed: f64,
}

fn compute_strains(map: &Map) -> Vec<StrainSample> {
    if map.raw.hit_objects.len() < 2 {
        return Vec::new();
    }
    let rate = map_rate(map);
    let Strains::Osu(OsuStrains { aim, speed, .. }) = rosu_pp::Difficulty::new()
        .cs(map.cs, false)
        .ar(map.ar, false)
        .od(map.od, false)
        .clock_rate(rate)
        .strains(&map.raw)
    else {
        return Vec::new();
    };
    let n = aim.len().min(speed.len());
    if n == 0 {
        return Vec::new();
    }
    // rosu-pp starts section 0 end at ceil((hit_objects[1].start_time / rate) / 400) * 400.
    let first_scaled = map.raw.hit_objects[1].start_time / rate;
    let sec0_end = (first_scaled / OsuStrains::SECTION_LEN).ceil() * OsuStrains::SECTION_LEN;
    (0..n)
        .map(|i| {
            let t_scaled_center = sec0_end + (i as f64 - 0.5) * OsuStrains::SECTION_LEN;
            let a = aim[i].max(0.0);
            let s = speed[i].max(0.0);
            StrainSample { t: t_scaled_center * rate, total: a + s, aim: a, speed: s }
        })
        .collect()
}

/// Find top separated local maxima indices in `vals`, separated by at least `min_sep` indices.
fn top_peaks(vals: &[f64], min_sep: usize, min_ratio: f64, max_count: usize) -> Vec<usize> {
    let max_v = vals.iter().copied().fold(0.0f64, f64::max);
    if max_v <= 0.0 || vals.is_empty() {
        return Vec::new();
    }
    let thresh = max_v * min_ratio;
    let mut order: Vec<usize> = (0..vals.len())
        .filter(|&i| {
            let v = vals[i];
            if v < thresh {
                return false;
            }
            let left = i == 0 || v >= vals[i - 1];
            let right = i + 1 == vals.len() || v >= vals[i + 1];
            left && right
        })
        .collect();
    order.sort_by(|&a, &b| vals[b].total_cmp(&vals[a]).then(a.cmp(&b)));

    let mut picked = Vec::new();
    for idx in order {
        if picked.iter().all(|&p: &usize| p.abs_diff(idx) >= min_sep) {
            picked.push(idx);
            if picked.len() >= max_count {
                break;
            }
        }
    }
    picked
}

// --- Vertical camera path ---

struct CachedPeaks {
    raw: Weak<rosu_pp::Beatmap>,
    cs_bits: u32,
    ar_bits: u32,
    od_bits: u32,
    rate_bits: u64,
    /// Map times (ms) of strain peaks, sorted.
    peaks: Vec<f64>,
}

fn strain_peak_times(map: &Map) -> Vec<f64> {
    if map.raw.hit_objects.len() < 2 {
        return Vec::new();
    }
    static CACHE: OnceLock<Mutex<Vec<CachedPeaks>>> = OnceLock::new();
    let cache = CACHE.get_or_init(|| Mutex::new(Vec::new()));
    let key = (
        map.cs.to_bits(),
        map.ar.to_bits(),
        map.od.to_bits(),
        map_rate(map).to_bits(),
    );

    if let Ok(mut guard) = cache.lock() {
        guard.retain(|e| e.raw.strong_count() > 0);
        if let Some(hit) = guard.iter().find(|e| {
            e.raw.ptr_eq(&Arc::downgrade(&map.raw))
                && (e.cs_bits, e.ar_bits, e.od_bits, e.rate_bits) == key
        }) {
            return hit.peaks.clone();
        }
    }

    let strains = compute_strains(map);
    let peaks = if strains.is_empty() {
        Vec::new()
    } else {
        let totals: Vec<f64> = strains.iter().map(|s| s.total).collect();
        let idxs = top_peaks(&totals, 12, 0.72, 12);
        let mut ts: Vec<f64> = idxs.into_iter().map(|i| strains[i].t).collect();
        ts.sort_by(f64::total_cmp);
        ts
    };

    if let Ok(mut guard) = cache.lock() {
        if guard.len() >= 8 {
            guard.remove(0);
        }
        guard.push(CachedPeaks {
            raw: Arc::downgrade(&map.raw),
            cs_bits: key.0,
            ar_bits: key.1,
            od_bits: key.2,
            rate_bits: key.3,
            peaks: peaks.clone(),
        });
    }
    peaks
}

fn smoothstep(u: f32) -> f32 {
    let x = u.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

/// Asymmetric eased pulse around `t_event` (0..=1).
fn punch_pulse(t: f64, t_event: f64, rate: f64) -> f32 {
    let dt = t - t_event;
    let in_ms = 650.0 * rate;
    let out_ms = 1350.0 * rate;
    if dt >= -in_ms && dt <= 0.0 {
        smoothstep((1.0 + dt / in_ms) as f32)
    } else if dt > 0.0 && dt <= out_ms {
        smoothstep((1.0 - dt / out_ms) as f32)
    } else {
        0.0
    }
}

fn punch_in_multiplier(map: &Map, sim: Option<&SimResult>, t: f64) -> f32 {
    let rate = map_rate(map);
    let win = 1400.0 * rate;
    let mut intensity = 0.0f32;

    // 1. Strain peaks from rosu-pp (cached per Arc<Beatmap>).
    let peaks = strain_peak_times(map);
    if !peaks.is_empty() {
        let i0 = peaks.partition_point(|&pt| pt < t - win);
        let i1 = peaks.partition_point(|&pt| pt <= t + win);
        for &pt in &peaks[i0..i1] {
            intensity = intensity.max(punch_pulse(t, pt, rate));
        }
    }

    // 2. Combo milestones from sim (O(log N) lookup around t).
    if let Some(sim) = sim {
        if !sim.stats.is_empty() {
            let i0 = sim.stats.partition_point(|s| s.t < t - win);
            let i1 = sim.stats.partition_point(|s| s.t <= t + win);
            for i in i0..i1 {
                let prev = if i > 0 { sim.stats[i - 1].combo } else { 0 };
                let cur = sim.stats[i].combo;
                if is_combo_milestone(prev, cur).is_some() {
                    intensity = intensity.max(punch_pulse(t, sim.stats[i].t, rate));
                }
            }
        }
    }

    // +13% peak zoom boost (within the +10..15% target).
    1.0 + 0.13 * intensity
}

/// Clamp camera centre for a 9:16 view of the 4:3 osu! playfield (matching `render::Playfield`,
/// where zoom 1.0 fits the 640x480 playfield + margin box `[-64, 576] x [-48, 432]`).
fn clamp_center_vertical(center: Pos2, zoom: f32) -> Pos2 {
    let z = zoom.max(0.1);
    let vis_w = 640.0 / z;
    let vis_h = vis_w * (16.0 / 9.0);

    let min_x = -64.0 + vis_w * 0.5;
    let max_x = 576.0 - vis_w * 0.5;
    let cx = if min_x >= max_x { 256.0 } else { center.x.clamp(min_x, max_x) };

    let min_y = -48.0 + vis_h * 0.5;
    let max_y = 432.0 - vis_h * 0.5;
    let cy = if min_y >= max_y { 192.0 } else { center.y.clamp(min_y, max_y) };

    Pos2::new(cx, cy)
}

fn eval_keyframes(keys: &[CamKey], t: f64) -> Camera {
    let mut sorted: Vec<&CamKey> = keys.iter().collect();
    sorted.sort_by(|a, b| a.t.total_cmp(&b.t));

    if t <= sorted[0].t {
        let k = sorted[0];
        return Camera { center: Pos2::new(k.center[0], k.center[1]), zoom: k.zoom.max(0.1) };
    }
    let last = sorted[sorted.len() - 1];
    if t >= last.t {
        return Camera { center: Pos2::new(last.center[0], last.center[1]), zoom: last.zoom.max(0.1) };
    }

    let i = sorted.partition_point(|k| k.t <= t);
    let k0 = sorted[i - 1];
    let k1 = sorted[i];
    let u = if k1.t > k0.t { ((t - k0.t) / (k1.t - k0.t)) as f32 } else { 0.0 };
    let s = smoothstep(u);
    let cx = k0.center[0] + (k1.center[0] - k0.center[0]) * s;
    let cy = k0.center[1] + (k1.center[1] - k0.center[1]) * s;
    let zoom = (k0.zoom + (k1.zoom - k0.zoom) * s).max(0.1);
    Camera { center: Pos2::new(cx, cy), zoom }
}

fn smoothed_cursor(replay: &Replay, map: &Map, t: f64, smoothing: f32) -> Pos2 {
    if replay.frames.is_empty() {
        return Pos2::new(256.0, 192.0);
    }
    let sm = smoothing.clamp(0.0, 1.0);
    if sm <= 0.001 {
        let f = replay.cursor_at(t);
        return Pos2::new(f.x, f.y);
    }

    let rate = map_rate(map);
    let sigma_ms = 650.0 * (sm as f64).powf(1.5) * rate;
    let half_win = 2.5 * sigma_ms;
    const SAMPLES: usize = 21;
    let step = (2.0 * half_win) / (SAMPLES - 1) as f64;

    let (mut sum_x, mut sum_y, mut sum_w) = (0.0f64, 0.0f64, 0.0f64);
    for i in 0..SAMPLES {
        let dt = -half_win + i as f64 * step;
        let w = (-0.5 * (dt / sigma_ms).powi(2)).exp();
        let f = replay.cursor_at(t + dt);
        // Clamp wild off-screen replay coordinates before averaging.
        let fx = (f.x as f64).clamp(-64.0, 576.0);
        let fy = (f.y as f64).clamp(-48.0, 432.0);
        sum_x += fx * w;
        sum_y += fy * w;
        sum_w += w;
    }
    if sum_w <= 0.0 {
        Pos2::new(256.0, 192.0)
    } else {
        Pos2::new((sum_x / sum_w) as f32, (sum_y / sum_w) as f32)
    }
}

/// Deterministic vertical camera state at map time `t` (ms).
pub fn camera_at(
    p: &CameraSettings,
    replay: &Replay,
    map: &Map,
    sim: Option<&SimResult>,
    t: f64,
) -> Camera {
    if !p.keys.is_empty() {
        return eval_keyframes(&p.keys, t);
    }

    let mut zoom = p.zoom.max(0.1);
    if p.punch_in {
        zoom *= punch_in_multiplier(map, sim, t);
    }

    let raw_center = if p.follow {
        smoothed_cursor(replay, map, t, p.smoothing)
    } else {
        Pos2::new(256.0, 192.0)
    };
    let center = clamp_center_vertical(raw_center, zoom);
    Camera { center, zoom }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::map::{Hitsound, MapFiles, TimingPoint};
    use crate::data::{Counts, Frame, Mods};
    use crate::sim::{EventKind, HitEvent, Stat};
    use crate::data::{HitObject, Kind};

    /// Build a synthetic map with given `(time_ms, x, y)` circles at 120 BPM (500ms beat).
    fn synth_map(objs: &[(f64, f32, f32)], rate: f64) -> Map {
        let objects: Vec<HitObject> = objs
            .iter()
            .enumerate()
            .map(|(i, &(t, x, y))| HitObject {
                start: t,
                end: t,
                pos: Pos2::new(x, y),
                new_combo: i == 0,
                combo_num: (i + 1) as u32,
                color: 0,
                sound: Hitsound::default(),
                kind: Kind::Circle,
            })
            .collect();
        Map {
            files: MapFiles::default(),
            artist: "Test".into(),
            title: "Synth".into(),
            version: "Hard".into(),
            creator: "Mapper".into(),
            beatmap_id: 0,
            set_id: 0,
            cs: 4.0,
            ar: 9.0,
            od: 8.0,
            hp: 6.0,
            rate,
            max_combo: objects.len() as u32,
            objects,
            timing: vec![TimingPoint {
                time: 0.0,
                beat_len: 500.0,
                meter: 4,
                sample_set: 1,
                sample_index: 0,
                volume: 100,
                uninherited: true,
                kiai: false,
            }],
            breaks: vec![],
            combo_colors: vec![[255, 192, 0]],
            stars: 5.5,
            stack_leniency: 0.7,
            audio_lead_in: 0.0,
            preview_time: 0.0,
            raw: Arc::new(rosu_pp::Beatmap::default()),
        }
    }

    /// Build a synthetic 200-second map (120 BPM) with a stream burst at 40s and jump section at 110s.
    fn rich_synth_map(rate: f64) -> Map {
        let mut objs = Vec::new();
        let mut t = 2000.0;
        while t <= 200_000.0 {
            if (40_000.0..48_000.0).contains(&t) {
                // Dense stream: 85ms spacing, 30px distance.
                let k = ((t - 40_000.0) / 85.0) as i32;
                let x = 150.0 + ((k % 8) as f32) * 28.0;
                let y = 192.0 + ((k / 8 % 2) as f32) * 25.0;
                objs.push((t, x, y));
                t += 85.0;
            } else if (110_000.0..118_000.0).contains(&t) {
                // Wide jumps: 200ms spacing, 300px distance.
                let k = ((t - 110_000.0) / 200.0) as i32;
                let x = if k % 2 == 0 { 80.0 } else { 430.0 };
                let y = if k % 4 < 2 { 90.0 } else { 300.0 };
                objs.push((t, x, y));
                t += 200.0;
            } else {
                // Normal pacing: 400ms spacing, mild movement.
                let k = (t / 400.0) as i32;
                let x = 200.0 + ((k % 3) as f32) * 50.0;
                let y = 180.0;
                objs.push((t, x, y));
                t += 400.0;
            }
        }
        synth_map(&objs, rate)
    }

    /// Build a synthetic SimResult from a map with optional miss indices and optional pp spike window.
    fn synth_sim(map: &Map, miss_at: &[usize], pp_spike: Option<(f64, f64)>) -> SimResult {
        let mut events = Vec::with_capacity(map.objects.len());
        let mut stats = Vec::with_capacity(map.objects.len());
        let mut combo = 0u32;
        let mut max_combo = 0u32;
        let mut counts = Counts::default();
        let mut pp = 0.0f64;

        for (i, o) in map.objects.iter().enumerate() {
            let missed = miss_at.contains(&i);
            let kind = if missed {
                counts.miss += 1;
                combo = 0;
                EventKind::Object(Judgement::Miss)
            } else {
                counts.n300 += 1;
                combo += 1;
                max_combo = max_combo.max(combo);
                EventKind::Object(Judgement::Great)
            };
            let dp = if let Some((ps, pe)) = pp_spike {
                if (ps..=pe).contains(&o.start) { 4.5 } else { 0.15 }
            } else {
                0.25
            };
            if !missed {
                pp += dp;
            }
            events.push(HitEvent { t: o.start, obj: i, kind, pos: o.pos });
            stats.push(Stat {
                t: o.start,
                combo,
                max_combo,
                counts,
                accuracy: counts.accuracy(),
                score: (i as u64 + 1) * 300,
                pp,
            });
        }
        SimResult { events, objects: vec![], stats, counts, max_combo }
    }

    fn synth_replay(frames: Vec<Frame>) -> Replay {
        Replay {
            path: std::path::PathBuf::new(),
            player: "TestPlayer".into(),
            map_md5: String::new(),
            mods: Mods::from_bits(0),
            counts: Counts::default(),
            score: 0,
            max_combo: 0,
            perfect: false,
            timestamp: 0,
            frames,
            lazer: false,
            mode: 0,
        }
    }

    #[test]
    fn camera_keyframes_smoothstep_and_bounds() {
        let map = rich_synth_map(1.0);
        let replay = synth_replay(vec![]);
        let settings = CameraSettings {
            keys: vec![
                CamKey { t: 2000.0, center: [350.0, 250.0], zoom: 2.0 },
                CamKey { t: 1000.0, center: [150.0, 150.0], zoom: 1.5 },
            ],
            ..Default::default()
        };

        let c0 = camera_at(&settings, &replay, &map, None, 500.0);
        assert_eq!(c0.center, Pos2::new(150.0, 150.0));
        assert_eq!(c0.zoom, 1.5);

        let cmid = camera_at(&settings, &replay, &map, None, 1500.0);
        assert!((cmid.center.x - 250.0).abs() < 1e-4);
        assert!((cmid.center.y - 200.0).abs() < 1e-4);
        assert!((cmid.zoom - 1.75).abs() < 1e-4);

        // Smoothstep at u=0.25 is 0.25^2 * (3 - 0.5) = 0.15625 (slower than linear 0.25).
        let cq = camera_at(&settings, &replay, &map, None, 1250.0);
        let expected_x = 150.0 + 200.0 * 0.15625;
        assert!((cq.center.x - expected_x).abs() < 1e-3);

        let c1 = camera_at(&settings, &replay, &map, None, 3000.0);
        assert_eq!(c1.center, Pos2::new(350.0, 250.0));
        assert_eq!(c1.zoom, 2.0);
    }

    #[test]
    fn camera_follow_is_deterministic_smoothed_and_clamped() {
        let map = rich_synth_map(1.0);
        let mut frames = Vec::new();
        for i in 0..200 {
            let t = i as f64 * 50.0;
            // Alternate extreme left/right corners to test clamping and smoothing.
            let x = if i < 100 { 0.0 } else { 512.0 };
            let y = if i < 100 { 0.0 } else { 384.0 };
            frames.push(Frame { t, x, y, keys: 0 });
        }
        let replay = synth_replay(frames);
        let settings = CameraSettings {
            follow: true,
            smoothing: 0.85,
            zoom: 1.6,
            punch_in: false,
            keys: vec![],
        };

        // Determinism: calling in forward vs scrambled order gives identical results.
        let a = camera_at(&settings, &replay, &map, None, 4800.0);
        let _ = camera_at(&settings, &replay, &map, None, 9000.0);
        let _ = camera_at(&settings, &replay, &map, None, 100.0);
        let b = camera_at(&settings, &replay, &map, None, 4800.0);
        assert_eq!(a.center, b.center);
        assert_eq!(a.zoom, b.zoom);

        // Clamping at zoom 1.6: vis_w = 640/1.6 = 400 -> center.x in [136, 376], center.y = 192.
        let left = camera_at(&settings, &replay, &map, None, 500.0);
        let right = camera_at(&settings, &replay, &map, None, 9500.0);
        assert!((left.center.x - 136.0).abs() < 1e-3, "left clamp failed: {:?}", left.center);
        assert!((right.center.x - 376.0).abs() < 1e-3, "right clamp failed: {:?}", right.center);
        assert!((left.center.y - 192.0).abs() < 1e-3);
        assert!((right.center.y - 192.0).abs() < 1e-3);

        // Smoothing transition around the jump at t=5000 should be smoothly between left and right.
        let mid = camera_at(&settings, &replay, &map, None, 5000.0);
        assert!(mid.center.x > 160.0 && mid.center.x < 350.0, "expected smoothed mid, got {:?}", mid.center);
    }

    #[test]
    fn camera_punch_in_boosts_zoom_around_milestone() {
        let map = rich_synth_map(1.0);
        let sim = synth_sim(&map, &[], None);
        let milestone_t = sim.stats.iter().find(|s| s.combo == 100).unwrap().t;
        let replay = synth_replay(vec![Frame { t: milestone_t, x: 256.0, y: 192.0, keys: 0 }]);

        let settings = CameraSettings {
            follow: true,
            smoothing: 0.5,
            zoom: 1.5,
            punch_in: true,
            keys: vec![],
        };
        let at_peak = camera_at(&settings, &replay, &map, Some(&sim), milestone_t);
        let far_away = camera_at(&settings, &replay, &map, Some(&sim), 1000.0);

        assert!((far_away.zoom - 1.5).abs() < 1e-3);
        assert!(
            at_peak.zoom > 1.5 * 1.09 && at_peak.zoom <= 1.5 * 1.16,
            "expected +10..15% punch-in at milestone, got {}",
            at_peak.zoom / 1.5
        );
    }

    #[test]
    fn camera_clamp_never_leaves_playfield_across_zooms() {
        let map = rich_synth_map(1.0);
        let corners = [(-500.0, -500.0), (0.0, 0.0), (512.0, 384.0), (1200.0, 900.0)];
        for zoom in [0.8f32, 1.0, 1.6, 2.2, 3.0] {
            let vis_w = 640.0 / zoom.max(0.1);
            let vis_h = vis_w * (16.0 / 9.0);
            for &(x, y) in &corners {
                let replay = synth_replay(vec![Frame { t: 1000.0, x, y, keys: 0 }]);
                let cfg = CameraSettings {
                    follow: true,
                    smoothing: 0.0,
                    zoom,
                    punch_in: false,
                    keys: vec![],
                };
                let cam = camera_at(&cfg, &replay, &map, None, 1000.0);
                if vis_w <= 640.0 {
                    assert!(cam.center.x - vis_w * 0.5 >= -64.0 - 1e-3);
                    assert!(cam.center.x + vis_w * 0.5 <= 576.0 + 1e-3);
                } else {
                    assert!((cam.center.x - 256.0).abs() < 1e-3);
                }
                if vis_h <= 480.0 {
                    assert!(cam.center.y - vis_h * 0.5 >= -48.0 - 1e-3);
                    assert!(cam.center.y + vis_h * 0.5 <= 432.0 + 1e-3);
                } else {
                    assert!((cam.center.y - 192.0).abs() < 1e-3);
                }
            }
        }
    }


    #[test]
    fn best_highlight_is_one_window_of_target_length() {
        for rate in [1.0, 1.5] {
            let map = rich_synth_map(rate);
            let sim = synth_sim(&map, &[], None);
            let full = full_play(&map, &sim);
            assert_eq!(full.label, "full");
            for target in [15.0, 30.0] {
                let s = best_highlight(&map, &sim, target);
                let len_s = (s.end - s.start) / (1000.0 * rate);
                assert!((len_s - target).abs() <= 1.0, "rate {rate} target {target} got {len_s}");
                assert!(s.start >= full.start && s.end <= full.end, "{s:?} outside {full:?}");
            }
            // Longer than the play: the whole play.
            let s = best_highlight(&map, &sim, 10_000.0);
            assert_eq!((s.start, s.end), (full.start, full.end));
        }
        // Not an FC (miss on the last note): the dense 40..48 s stream wins.
        let map = rich_synth_map(1.0);
        let sim = synth_sim(&map, &[map.objects.len() - 1], None);
        let s = best_highlight(&map, &sim, 15.0);
        assert!(s.start <= 40_000.0 && s.end >= 48_000.0, "{s:?}");
    }

    #[test]
    fn apply_auto_only_fills_empty() {
        let map = rich_synth_map(1.0);
        let sim = synth_sim(&map, &[], None);
        let mut p = Project::default();
        apply_auto(&mut p, &map, &sim);
        assert_eq!(p.segments.len(), 1);
        assert_eq!(p.segments[0].label, "full");
        p.segments = vec![best_highlight(&map, &sim, 15.0)];
        let before = p.segments.clone();
        apply_auto(&mut p, &map, &sim);
        assert_eq!(p.segments.len(), 1);
        assert_eq!((p.segments[0].start, p.segments[0].end), (before[0].start, before[0].end));
    }

    /// Run: nix-shell --run "cargo test --release director::tests::real_replay_highlights -- --ignored --nocapture"
    #[test]
    #[ignore]
    fn real_replay_highlights() {
        // (replay, .osu fallback). Testset replays need /mnt/useless; the others have their .osu on disk.
        let t = "/mnt/useless/osu!/Replays/RyoYamada - ";
        let h = "/home/afterlight/the-new-ai-detector/corpus/results/val_2026-11-22/hum_human/";
        for (rpath, mpath) in [
            (format!("{t}ClariS - SHIORI -TV size mix- [Apex] (2025-07-03) Osu.osr"), String::new()),
            (format!("{t}Avenged Sevenfold - Save Me [Nightmare] (2025-08-10) Osu.osr"), String::new()),
            (format!("{t}Rameses B - Children [Nostalgia] (2026-04-11) Osu.osr"), String::new()),
            ("/home/afterlight/replay/kanna_excalibur - Within Temptation - The Unforgiving [Marathon] (2019-11-23 04.13.24) [osu!].osr".into(),
             "/home/afterlight/.cargo/registry/src/index.crates.io-1949cf8c6b5b557f/rosu-map-0.2.1/resources/Within Temptation - The Unforgiving (Armin) [Marathon].osu".into()),
            ("/home/afterlight/replay/kanna_excalibur - The Aloof Potato & Eminem - Fallen Rap God [elix's Dizzy Datenshi] (2020-11-15 03.42.14) [osu!].osr".into(),
             format!("{h}570aedf2830dd6c69a5b3f1ec02a1e31.osu")),
            ("/home/afterlight/replay/kanna_excalibur - The Aloof Potato & Eminem - Fallen Rap God [Birb broke the SR system] (2020-11-15 03.50.29) [osu!].osr".into(),
             format!("{h}f314eb9a2b19cea484af618af33ef3b5.osu")),
        ] {
            let Ok(replay) = Replay::load(std::path::Path::new(&rpath)) else { println!("skip {rpath}"); continue };
            let files = crate::data::find_map(&replay.map_md5).unwrap_or(MapFiles { osu: mpath.into(), ..Default::default() });
            if !files.osu.exists() { println!("no map for {rpath}"); continue }
            let map = Map::load(files, &replay.mods).expect("load map");
            let sim = crate::sim::simulate(&map, &replay);
            let r = 1000.0 * map.rate;
            let f = full_play(&map, &sim);
            println!("\n{} [{}] +{} full {:.1}..{:.1}s video", map.title, map.version, replay.mods.label(), f.start / r, f.end / r);
            for t in [15.0, 30.0, 60.0] {
                let s = best_highlight(&map, &sim, t);
                println!("  {t:>2}s -> {:.1}..{:.1}s video ({:.1}s) {}", s.start / r, s.end / r, (s.end - s.start) / r, s.label);
            }
        }
    }
}
