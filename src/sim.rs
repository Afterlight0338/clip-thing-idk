//! Re-plays a replay against a map: judgments, combo, score, accuracy, live pp. Owner: sim agent.
use crate::data::{Counts, Map, Replay};

use egui::Pos2;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Judgement { Great, Ok, Meh, Miss }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EventKind {
    /// Final judgement of an object (circle hit, slider result, spinner result).
    Object(Judgement),
    /// Slider head hit/miss (lazer/stable: head counts toward combo).
    SliderHead(bool),
    SliderTick(bool),
    SliderRepeat(bool),
    SliderTail(bool),
    SpinnerBonus,
}

#[derive(Clone, Copy, Debug)]
pub struct HitEvent {
    /// Map time ms.
    pub t: f64,
    pub obj: usize,
    pub kind: EventKind,
    /// Where to draw the judgement (object position or ball position).
    pub pos: Pos2,
}

/// Running totals after some time.
#[derive(Clone, Copy, Debug, Default)]
pub struct Stat {
    pub t: f64,
    pub combo: u32,
    pub max_combo: u32,
    pub counts: Counts,
    pub accuracy: f64,
    pub score: u64,
    pub pp: f64,
}

#[derive(Clone, Debug, Default)]
pub struct ObjState {
    /// When the head/circle was clicked (map ms), None if missed.
    pub hit_time: Option<f64>,
    pub result: Option<Judgement>,
    /// Slider: per-tick hit (same order as Slider::ticks).
    pub ticks_hit: Vec<bool>,
    /// Slider: intervals (map ms) where the ball was being followed.
    pub tracking: Vec<(f64, f64)>,
    /// Spinner: total rotations (for drawing RPM/progress).
    pub spins: f32,
}

#[derive(Clone, Debug, Default)]
pub struct SimResult {
    pub events: Vec<HitEvent>,
    pub objects: Vec<ObjState>,
    /// One entry per event, `stats[i]` = totals right after `events[i]`.
    pub stats: Vec<Stat>,
    pub counts: Counts,
    pub max_combo: u32,
}

impl SimResult {
    /// Score / accuracy / pp eased toward each new value over 400 ms, so counters roll
    /// smoothly instead of jumping per hit. Stateless: continuous in `t`.
    pub fn rolling(&self, t: f64) -> (f64, f64, f64) {
        const D: f64 = 400.0;
        let i0 = self.events.partition_point(|e| e.t <= t - D);
        let i1 = self.events.partition_point(|e| e.t <= t);
        let mut prev = if i0 == 0 { Stat { accuracy: 1.0, ..Default::default() } } else { self.stats[i0 - 1] };
        let (mut s, mut a, mut p) = (prev.score as f64, prev.accuracy, prev.pp);
        for i in i0..i1 {
            let x = ((t - self.events[i].t) / D).clamp(0.0, 1.0);
            let k = 1.0 - (1.0 - x).powi(3);
            let cur = self.stats[i];
            s += (cur.score as f64 - prev.score as f64) * k;
            a += (cur.accuracy - prev.accuracy) * k;
            p += (cur.pp - prev.pp) * k;
            prev = cur;
        }
        (s, a, p)
    }

    /// Totals at map time `t`.
    pub fn stat_at(&self, t: f64) -> Stat {
        let i = self.events.partition_point(|e| e.t <= t);
        if i == 0 { Stat { t, accuracy: 1.0, ..Default::default() } } else { self.stats[i - 1] }
    }
    /// Does it match what the replay file says?
    pub fn matches(&self, r: &Replay) -> bool {
        let (a, b) = (self.counts, r.counts);
        a.n300 == b.n300 && a.n100 == b.n100 && a.n50 == b.n50 && a.miss == b.miss
    }
}

/// Judgements + the play's official score curve (ScoreV1 / ScoreV2 / lazer standardised,
/// ending on the replay's stored score).
pub fn simulate(map: &Map, replay: &Replay) -> SimResult {
    simulate_as(map, replay, scoring::ScoreKind::of(replay))
}

/// Same, scored as `kind` (mixed 1v1: both plays on one scale).
pub fn simulate_as(map: &Map, replay: &Replay, kind: scoring::ScoreKind) -> SimResult {
    let mut res = engine::run(map, replay);
    scoring::apply(&mut res, map, replay, kind);
    res
}

mod engine;
pub mod scoring;

#[cfg(test)]
mod check {
    use super::*;

    /// Test-only: md5 -> .osu through the cached lazer realm index (until data::find_map covers it).
    fn lazer_fallback(md5: &str) -> Option<crate::data::MapFiles> {
        use std::sync::OnceLock;
        static IDX: OnceLock<std::collections::HashMap<String, String>> = OnceLock::new();
        let home = std::env::var("HOME").ok()?;
        let idx = IDX.get_or_init(|| {
            let text = std::fs::read_to_string(format!("{home}/.cache/clip-thing-idk/lazer-index.json")).unwrap_or_default();
            let v: serde_json::Value = serde_json::from_str(&text).unwrap_or_default();
            v["beatmaps"].as_array().into_iter().flatten()
                .filter_map(|b| Some((b["md5"].as_str()?.to_string(), b["osu"].as_str()?.to_string())))
                .collect()
        });
        let h = idx.get(md5)?;
        let osu = std::path::PathBuf::from(format!("{home}/.local/share/osu/files/{}/{}/{h}", &h[..1], &h[..2]));
        osu.exists().then(|| crate::data::MapFiles { osu, ..Default::default() })
    }

    /// Loads every replay in the test folders, re-simulates it and compares hit counts.
    /// `cargo test sim_check -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn sim_check() {
        let home = std::env::var("HOME").unwrap();
        let dirs = [format!("{home}/replay"), "/mnt/useless/osu!/Replays".into(), format!("{home}/.local/share/osu/exports")];
        let only = std::env::var("SIM_ONLY").ok();
        let (mut tot, mut ok) = ([0u32; 2], [0u32; 2]);
        for d in &dirs {
            let Ok(rd) = std::fs::read_dir(d) else { continue };
            let mut paths: Vec<_> = rd.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "osr")).collect();
            paths.sort();
            let limit: usize = std::env::var("SIM_LIMIT").ok().and_then(|v| v.parse().ok()).unwrap_or(100);
            let step = paths.len().div_ceil(limit.max(1)).max(1);
            for p in paths.into_iter().step_by(if only.is_some() { 1 } else { step }) {
                let name = p.file_name().unwrap().to_string_lossy().to_string();
                if only.as_ref().is_some_and(|o| !name.contains(o.as_str())) { continue; }
                if std::env::var("SIM_TRACE").is_ok() { eprintln!("> {name}"); }
                let Ok(r) = Replay::load(&p) else { println!("{name}: replay load failed"); continue };
                if r.mode != 0 { continue; }
                let Some(files) = crate::data::find_map(&r.map_md5).or_else(|| lazer_fallback(&r.map_md5)) else { continue };
                let tl = std::time::Instant::now();
                let map = match Map::load(files, &r.mods) { Ok(m) => m, Err(e) => { println!("{name}: map load failed: {e}"); continue } };
                if std::env::var("SIM_TRACE").is_ok() { eprintln!("  load {:?} objs {} frames {} last {:?} end {}", tl.elapsed(), map.objects.len(), r.frames.len(), r.frames.last().map(|f| f.t), map.end_time()); }
                let t0 = std::time::Instant::now();
                let s = simulate(&map, &r);
                let ms = t0.elapsed().as_millis();
                if std::env::var("SIM_DEBUG").is_ok() {
                    println!("== {}", p.display());
                    let last = r.frames.last().map(|f| f.t).unwrap_or(0.0);
                    println!("last frame {last} map end {} frames {}", map.end_time(), r.frames.len());
                    if let Some(k) = std::env::var("SIM_OBJ").ok().and_then(|v| v.parse::<usize>().ok()) {
                        let o = &map.objects[k];
                        println!("obj {k} start {} pos {:?} raw {:?} file {} r {} od {} prev end {:?}", o.start, o.pos, map.raw.hit_objects[k].pos, map.files.osu.display(), map.radius(), map.od, k.checked_sub(1).map(|j| (map.objects[j].end, map.objects[j].pos)));
                        for f in r.frames.iter().filter(|f| f.t > o.start - 250.0 && f.t < o.end + 100.0) {
                            let ball = match &o.kind { crate::data::Kind::Slider(sl) => sl.ball_at(o.start, f.t), _ => o.pos };
                            println!("   t {} ({:+}) keys {} d {:.1} ball {:.1}", f.t, f.t - o.start, f.keys, o.pos.distance(egui::pos2(f.x, f.y)), ball.distance(egui::pos2(f.x, f.y)));
                        }
                        if let crate::data::Kind::Slider(sl) = &o.kind { println!("   ticks {:?} hit {:?}", sl.ticks.iter().map(|k| (k.t, k.kind)).collect::<Vec<_>>(), s.objects[k].ticks_hit); }
                    }
                    if std::env::var("SIM_DEBUG").unwrap() == "tail" {
                        for (i, o) in map.objects.iter().enumerate() {
                            let th = &s.objects[i].ticks_hit;
                            if let crate::data::Kind::Slider(sl) = &o.kind {
                                if th.last() == Some(&false) && th[..th.len() - 1].iter().all(|&x| x) {
                                    println!("  tail-only miss #{i} {}-{} tail {:?} spans {} tracking {:?}", o.start, o.end, sl.ticks.last().map(|k| k.t), sl.spans, s.objects[i].tracking);
                                }
                            }
                        }
                    }
                    if std::env::var("SIM_DEBUG").unwrap() == "odd" {
                        for (i, o) in map.objects.iter().enumerate() {
                            let prev_end = if i > 0 { map.objects[i - 1].end } else { -1e9 };
                            if let crate::data::Kind::Slider(sl) = &o.kind {
                                if o.end - o.start < 100.0 || sl.spans > 1 && sl.span_dur < 80.0 {
                                    println!("  short slider #{i} {}-{} spans {} ticks {:?} res {:?} {:?}", o.start, o.end, sl.spans, sl.ticks.iter().map(|k| (k.t, k.kind)).collect::<Vec<_>>(), s.objects[i].result, s.objects[i].ticks_hit);
                                }
                            }
                            if o.start - prev_end < 10.0 { println!("  2B #{i} start {} prev end {prev_end} res {:?}", o.start, s.objects[i].result); }
                        }
                    }
                    for (i, o) in map.objects.iter().enumerate() {
                        let st = &s.objects[i];
                        if (o.start - last).abs() < 2000.0 || std::env::var("SIM_DEBUG").unwrap() == "all" {
                            println!("  #{i} {:.0}-{:.0} {:?} hit {:?} res {:?} ticks {:?}", o.start, o.end, std::mem::discriminant(&o.kind), st.hit_time, st.result, st.ticks_hit);
                        }
                    }
                }
                let m = s.matches(&r);
                let k = r.lazer as usize;
                tot[k] += 1;
                ok[k] += m as u32;
                let (a, b) = (r.counts, s.counts);
                let pp = s.stats.last().map(|x| x.pp).unwrap_or(0.0);
                println!(
                    "{} {:<6} {:<8} replay {:>4}/{:>3}/{:>3}/{:>3} x{:<5} sim {:>4}/{:>3}/{:>3}/{:>3} x{:<5} score {} {} {:.0}pp {}ms  {}",
                    if m { "OK  " } else { "FAIL" }, if r.lazer { "lazer" } else { "stable" }, r.mods.label(),
                    a.n300, a.n100, a.n50, a.miss, r.max_combo, b.n300, b.n100, b.n50, b.miss, s.max_combo,
                    r.score, s.stats.last().map(|x| x.score).unwrap_or(0), pp, ms, name
                );
            }
        }
        println!("stable {}/{}  lazer {}/{}", ok[0], tot[0], ok[1], tot[1]);
    }
}

#[cfg(test)]
mod unit {
    use super::*;
    use crate::data::{Frame, HitObject, Kind, Mods};

    fn circle(t: f64, x: f32) -> HitObject {
        HitObject { start: t, end: t, pos: egui::pos2(x, 100.0), new_combo: false, combo_num: 1, color: 0, sound: Default::default(), kind: Kind::Circle }
    }

    fn map(objects: Vec<HitObject>) -> Map {
        Map {
            files: Default::default(), artist: String::new(), title: String::new(), version: String::new(), creator: String::new(),
            beatmap_id: 0, set_id: 0, cs: 4.0, ar: 9.0, od: 8.0, hp: 5.0, rate: 1.0, objects, timing: vec![], breaks: vec![],
            combo_colors: vec![], stars: 0.0, max_combo: 0, stack_leniency: 0.7, audio_lead_in: 0.0, preview_time: 0.0,
            raw: Default::default(),
        }
    }

    fn replay(frames: Vec<Frame>, lazer: bool) -> Replay {
        Replay {
            path: Default::default(), player: String::new(), map_md5: String::new(), mods: Mods { rate: 1.0, ..Default::default() },
            counts: Default::default(), score: 0, max_combo: 0, perfect: false, timestamp: 0, frames, lazer, mode: 0,
        }
    }

    fn f(t: f64, x: f32, keys: u8) -> Frame { Frame { t, x, y: 100.0, keys } }

    #[test]
    fn windows_and_notelock() {
        // OD8: 300 < 32ms, 100 < 76ms, 50 < 120ms.
        let m = map(vec![circle(1000.0, 100.0), circle(1200.0, 300.0), circle(1400.0, 100.0)]);
        for lazer in [false, true] {
            // circle 1 hit 31ms late (300); circle 2 clicked 50ms early (100);
            // circle 3: clicking at 1290 while... it's free, 110ms early -> 50.
            let fr = vec![f(0.0, 100.0, 0), f(1031.0, 100.0, 5), f(1100.0, 300.0, 0), f(1150.0, 300.0, 10), f(1200.0, 100.0, 0), f(1290.0, 100.0, 5), f(1400.0, 100.0, 0)];
            let s = simulate(&m, &replay(fr, lazer));
            let c = s.counts;
            assert_eq!((c.n300, c.n100, c.n50, c.miss), (1, 1, 1, 0), "lazer={lazer}");
            assert_eq!(s.max_combo, 3);
        }
        // Notelock (stable): circle 1 never clicked and still alive (until 1120), so clicking
        // circle 2 at 1100 does nothing.
        let fr = vec![f(0.0, 300.0, 0), f(1100.0, 300.0, 5), f(1500.0, 300.0, 0)];
        let s = simulate(&m, &replay(fr.clone(), false));
        assert_eq!(s.counts.miss, 3);
        // Lazer: circle 1 has started, so the same click hits circle 2 (-100ms = 50) and force-misses circle 1.
        let s = simulate(&m, &replay(fr, true));
        assert_eq!((s.counts.n50, s.counts.miss), (1, 2));
        // Stable: once circle 1 has timed out (game time, no frame needed) circle 2 is free.
        let fr = vec![f(0.0, 300.0, 0), f(1121.0, 300.0, 5), f(1500.0, 300.0, 0)];
        let s = simulate(&m, &replay(fr, false));
        assert_eq!((s.counts.n50, s.counts.miss), (1, 2));
    }
}
