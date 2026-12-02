//! Frame-driven judgement engine. Stable rules (notelock, slider key/tracking quirks, spinner
//! velocity model, ScoreV1) and lazer rules (start-time hit policy, tracking, non-classic sliders).
//! Behaviour reference: lazer source (MIT) and observed stable behaviour; no code ported.
use super::*;
use crate::data::{Kind, TickKind};
use egui::pos2;
use rosu_pp::osu::{OsuGradualPerformance, OsuScoreState};

const FRAME_TIME: f64 = 1000.0 / 60.0;
const CENTER: Pos2 = Pos2 { x: 256.0, y: 192.0 };

#[derive(Clone, Copy, PartialEq)]
enum Combo { Inc, Reset, Hold }

/// osu! difficulty range: value at 0 / 5 / 10.
fn range(d: f64, lo: f64, mid: f64, hi: f64) -> f64 {
    if d > 5.0 { mid + (hi - mid) * (d - 5.0) / 5.0 } else if d < 5.0 { mid - (mid - lo) * (5.0 - d) / 5.0 } else { mid }
}

#[derive(Default, Clone)]
struct Spin {
    // stable
    last_angle: f64,
    started: bool,
    theo: f64,
    vel: f64,
    zero: u32,
    fv: f64,
    rot_f: f32,
    last_rot: i64,
    scoring: i64,
    req: i64,
    // lazer
    total: f32,
    cur_max: f32,
    at_last: f32,
    count: i64,
}

#[derive(Default, Clone)]
struct St {
    done: bool,
    head_done: bool,
    head_ok: bool,
    /// stable: slider key that is being held; lazer: head hit action.
    down: u8,
    /// stable: sliding; lazer: Tracking.
    sliding: bool,
    slide_start: f64,
    next_tick: usize,
    scored: u32,
    accept_any_after: Option<f64>,
    prev_ok: bool,
    last_pressed: u8,
    sp: Spin,
}

struct Sim<'a> {
    map: &'a Map,
    lz: bool,
    classic: bool,
    r: f32,
    w: [f64; 3],
    rate: f64,
    spun_out: bool,
    /// Stable Relax: the game presses for you (alternating buttons each frame an object is due).
    relax: bool,
    relax_left: bool,
    st: Vec<St>,
    /// Stable slider (end, tail) times: whole ms, end accumulated span by span like stable does
    /// (so 3 x 83.33 can land on .999 and floor one ms early).
    st_end: Vec<(f64, f64)>,
    lo: usize,
    hi: usize,
    // player
    pos: Pos2,
    prev_pos: Pos2,
    buttons: u8,
    cur: u8,
    lcond: bool,
    rcond: bool,
    lcond_e: bool,
    rcond_e: bool,
    game_down: bool,
    mouse_down: u8,
    last_btn: u8,
    last_btn2: u8,
    last_frame_t: Option<f64>,
    // output
    res: SimResult,
    combo: u32,
    max_combo: u32,
    score: u64,
    score_mult: f64,
    acc: (f64, f64),
    large_ticks: u32,
    ends: u32,
    /// Score state after each counted judgement; pp is computed from these after the run.
    pp_states: Vec<OsuScoreState>,
}

pub fn run(map: &Map, replay: &Replay) -> SimResult {
    let lz = replay.lazer;
    let n = map.objects.len();
    let od = map.od as f64;
    let rate = if replay.mods.rate > 0.0 { replay.mods.rate } else { 1.0 };
    let mut s = Sim {
        map,
        lz,
        classic: !lz || replay.mods.has("CL"),
        // stable has a tiny allowance on the circle radius
        r: if lz { map.radius() } else { map.radius() * 1.00041 * knob("SIM_R", 1.0) as f32 },
        w: [range(od, 80.0, 50.0, 20.0).floor() + knob("SIM_W", 0.0), range(od, 140.0, 100.0, 60.0).floor() + knob("SIM_W", 0.0), range(od, 200.0, 150.0, 100.0).floor()],
        rate,
        spun_out: replay.mods.has("SO"),
        relax: !lz && replay.mods.has("RX"),
        relax_left: false,
        st: vec![St::default(); n],
        st_end: map.objects.iter().map(|o| match &o.kind {
            Kind::Slider(sl) => {
                let mut e = o.start;
                for _ in 0..sl.spans { e += sl.span_dur; }
                let e = e.floor();
                (e, (o.start + (e - o.start) / 2.0).max(e - 36.0).floor())
            }
            _ => (o.end, o.end),
        }).collect(),
        lo: 0,
        hi: 0,
        pos: Pos2::ZERO,
        prev_pos: Pos2::ZERO,
        buttons: 0,
        cur: 0,
        lcond: false,
        rcond: false,
        lcond_e: false,
        rcond_e: false,
        game_down: false,
        mouse_down: 0,
        last_btn: 0,
        last_btn2: 0,
        last_frame_t: None,
        res: SimResult { objects: vec![ObjState::default(); n], ..Default::default() },
        combo: 0,
        max_combo: 0,
        score: 0,
        score_mult: score_multiplier(map, replay),
        acc: (0.0, 0.0),
        large_ticks: 0,
        ends: 0,
        pp_states: Vec::new(),
    };
    for (i, o) in map.objects.iter().enumerate() {
        if let Kind::Slider(sl) = &o.kind {
            s.res.objects[i].ticks_hit = vec![false; sl.ticks.len()];
        }
        if matches!(o.kind, Kind::Spinner) {
            let dur = (o.end as i64 - o.start as i64) as f64;
            s.st[i].sp.req = if lz {
                (range(od, 90.0, 150.0, 225.0) / 60.0 * dur / 1000.0 + 0.0001) as i64
            } else {
                (dur / 1000.0 * range(od, 3.0, 5.0, 7.5)) as i64
            };
            s.st[i].sp.fv = FRAME_TIME;
        }
    }
    for f in &replay.frames {
        s.pos = pos2(f.x, f.y);
        s.step(f.t, f.keys & 3);
    }
    // Replay ran to the end: keep the clock going with keys up so trailing objects get judged.
    // Replay stopped early (fail/quit): whatever is unjudged was never played.
    let last = replay.frames.last().map(|f| f.t).unwrap_or(0.0);
    if last >= map.end_time() - 1.0 {
        let end = map.end_time() + 1000.0;
        for k in 0..4 {
            s.step(end + k as f64, 0);
        }
    } else {
        let tail: f64 = std::env::var("SIM_TAIL").ok().and_then(|v| v.parse().ok()).unwrap_or(1000.0);
        let mut t = last + 1.0;
        while t <= last + tail {
            s.step(t, 0);
            t += 1.0;
        }
    }

    let mut r = s.res;
    // ponytail: stats were accumulated in judgement order; sorting by display time can leave a
    // few-ms reordering of ticks vs clicks. Fine for HUD.
    let mut idx: Vec<usize> = (0..r.events.len()).collect();
    idx.sort_by(|&a, &b| r.events[a].t.total_cmp(&r.events[b].t));
    r.events = idx.iter().map(|&i| r.events[i]).collect();
    r.stats = idx.iter().map(|&i| r.stats[i]).collect();
    for t in &mut r.objects {
        if let Some(last) = t.tracking.last_mut() {
            if last.1 == f64::MAX { last.1 = last.0; }
        }
    }
    let pp = live_pp(map, replay, rate, std::mem::take(&mut s.pp_states));
    for st in &mut r.stats {
        let k = st.pp as usize;
        st.pp = if k == 0 { 0.0 } else { pp.get(k - 1).copied().unwrap_or(0.0) };
    }
    r.max_combo = s.max_combo;
    r
}

/// Live pp after each judged object (rosu-pp gradual performance).
/// ponytail: rosu-pp 4.0.1 can hang inside gradual difficulty on some maps (seen on an Aspire map),
/// so it runs on a worker thread with a deadline; on timeout pp stays 0 and the stuck thread is
/// abandoned. Drop the thread once rosu-pp is fixed.
fn live_pp(map: &Map, replay: &Replay, rate: f64, states: Vec<OsuScoreState>) -> Vec<f64> {
    if states.is_empty() || knob("SIM_NOPP", 0.0) > 0.0 { return vec![]; }
    let raw = map.raw.clone();
    let diff = rosu_pp::Difficulty::new().mods(replay.mods.bits).clock_rate(rate).lazer(replay.lazer);
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let Ok(mut g) = OsuGradualPerformance::new(diff, &raw) else { return };
        let mut last = 0.0;
        let out: Vec<f64> = states.into_iter().map(|s| { if let Some(a) = g.next(s) { last = a.pp; } last }).collect();
        let _ = tx.send(out);
    });
    rx.recv_timeout(std::time::Duration::from_secs(3)).unwrap_or_default()
}

fn slider_of(map: &Map, i: usize) -> &crate::data::Slider {
    match &map.objects[i].kind { Kind::Slider(s) => s, _ => unreachable!() }
}

fn score_multiplier(map: &Map, replay: &Replay) -> f64 {
    let raw = &map.raw;
    let objs = &map.objects;
    let breaks: i64 = map.breaks.iter().map(|b| (b.1 - b.0) as i64).sum();
    let drain = match (objs.first(), objs.last()) {
        (Some(a), Some(b)) => ((b.end as i64 - a.start as i64 - breaks) / 1000) as f32,
        _ => 1.0,
    };
    let density = (objs.len() as f32 / drain * 8.0).clamp(0.0, 16.0) as f64;
    let diff = ((raw.hp as f64 + raw.od as f64 + raw.cs as f64 + density) / 38.0 * 5.0).round_ties_even();
    let m = &replay.mods;
    let mut mm = 1.0;
    for (a, v) in [("NF", 0.5), ("EZ", 0.5), ("HT", 0.3), ("HD", 1.06), ("HR", 1.06), ("FL", 1.12), ("SO", 0.9), ("RX", 0.0), ("AP", 0.0)] {
        if m.has(a) { mm *= v; }
    }
    if m.has("DT") || m.has("NC") { mm *= 1.12; }
    diff * mm
}

impl Sim<'_> {
    fn step(&mut self, t: f64, keys: u8) {
        let preempt = self.map.preempt();
        let objs = &self.map.objects;
        while self.hi < objs.len() && objs[self.hi].start - preempt <= t { self.hi += 1; }
        while self.lo < self.hi && self.st[self.lo].done { self.lo += 1; }

        let mut keys = keys;
        if self.relax {
            let due = (self.lo..self.hi).any(|i| {
                !self.st[i].head_done && !matches!(objs[i].kind, Kind::Spinner) && t > objs[i].start - 12.0
            });
            keys = if !due { 0 } else if self.relax_left { 2 } else { 1 };
            if due { self.relax_left = !self.relax_left; }
        }
        self.cur = keys;
        self.lcond = keys & 1 != 0 && self.buttons & 1 == 0;
        self.rcond = keys & 2 != 0 && self.buttons & 2 == 0;
        self.lcond_e = self.lcond;
        self.rcond_e = self.rcond;
        if keys != self.buttons {
            self.game_down = keys != 0;
            self.last_btn2 = self.last_btn;
            self.last_btn = self.mouse_down;
            self.mouse_down = keys;
        }
        if self.lz { self.step_lazer(t) } else { self.step_stable(t) }
        self.buttons = keys;
        self.last_frame_t = Some(t);
        self.prev_pos = self.pos;
    }

    // ---------------------------------------------------------------- output

    #[allow(clippy::too_many_arguments)]
    fn emit(&mut self, t: f64, obj: usize, kind: EventKind, pos: Pos2, combo: Combo, value: u32, counted: Option<Judgement>) {
        let base = matches!(kind, EventKind::Object(_)) || counted.is_some();
        if value > 0 {
            if base {
                let c = self.combo.saturating_sub(1) as f64;
                self.score += value as u64 + (value as f64 * c * self.score_mult / 25.0) as u64;
            } else {
                self.score += value as u64;
            }
        }
        match combo {
            Combo::Inc => self.combo += 1,
            Combo::Reset => self.combo = 0,
            Combo::Hold => {}
        }
        self.max_combo = self.max_combo.max(self.combo);
        let c = &mut self.res.counts;
        if let Some(j) = counted {
            match j {
                Judgement::Great => c.n300 += 1,
                Judgement::Ok => c.n100 += 1,
                Judgement::Meh => c.n50 += 1,
                Judgement::Miss => c.miss += 1,
            }
            self.acc.0 += match j { Judgement::Great => 300.0, Judgement::Ok => 100.0, Judgement::Meh => 50.0, Judgement::Miss => 0.0 };
            self.acc.1 += 300.0;
        }
        if self.lz && !self.classic {
            // lazer accuracy also weighs large ticks (30) and tails (150).
            let (hit, w) = match kind {
                EventKind::SliderTick(h) | EventKind::SliderRepeat(h) => (h, 30.0),
                EventKind::SliderTail(h) => (h, 150.0),
                _ => (false, 0.0),
            };
            if w > 0.0 {
                self.acc.1 += w;
                if hit { self.acc.0 += w; }
            }
        }
        match kind {
            EventKind::SliderTick(true) | EventKind::SliderRepeat(true) => self.large_ticks += 1,
            EventKind::SliderTail(true) => self.ends += 1,
            _ => {}
        }
        if counted.is_some() {
            let mut s = OsuScoreState::new();
            s.max_combo = self.max_combo;
            let h = &mut s.hitresults;
            (h.n300, h.n100, h.n50, h.misses) = (c.n300, c.n100, c.n50, c.miss);
            if self.lz {
                h.large_tick_hits = self.large_ticks;
                h.slider_end_hits = self.ends;
            }
            self.pp_states.push(s);
        }
        self.res.events.push(HitEvent { t, obj, kind, pos });
        self.res.stats.push(Stat {
            t,
            combo: self.combo,
            max_combo: self.max_combo,
            counts: self.res.counts,
            accuracy: if self.acc.1 > 0.0 { self.acc.0 / self.acc.1 } else { 1.0 },
            score: self.score,
            // index into pp_states for now, resolved in `run`
            pp: self.pp_states.len() as f64,
        });
    }

    /// Judgement for a hit offset (ms). None = too early to count at all.
    fn judge(&self, delta: f64) -> Option<Judgement> {
        // stable truncates the offset to whole ms; lazer windows are floor(w) - 0.5 on the exact offset.
        let d = if self.lz { delta.abs() } else { delta.abs().trunc() };
        Some(if d <= self.w[0] - 0.5 {
            Judgement::Great
        } else if d <= self.w[1] - 0.5 {
            Judgement::Ok
        } else if d <= self.w[2] - 0.5 {
            Judgement::Meh
        } else if d < 400.0 || (self.lz && d <= 400.0) {
            Judgement::Miss
        } else {
            return None;
        })
    }

    fn value(j: Judgement) -> u32 {
        match j { Judgement::Great => 300, Judgement::Ok => 100, Judgement::Meh => 50, Judgement::Miss => 0 }
    }


    fn set_tracking(&mut self, i: usize, on: bool, t: f64) {
        if self.st[i].sliding == on { return; }
        self.st[i].sliding = on;
        let tr = &mut self.res.objects[i].tracking;
        if on {
            tr.push((t, f64::MAX));
        } else if let Some(last) = tr.last_mut() {
            last.1 = t;
        }
    }

    /// Circle hit or slider head hit (`j` already decided).
    fn hit_head(&mut self, i: usize, t: f64, j: Judgement) {
        let o = &self.map.objects[i];
        let pos = o.pos;
        let st = &mut self.st[i];
        st.head_done = true;
        st.head_ok = j != Judgement::Miss;
        let os = &mut self.res.objects[i];
        if j != Judgement::Miss { os.hit_time = Some(t); }
        let combo = if j == Judgement::Miss { Combo::Reset } else { Combo::Inc };
        match o.kind {
            Kind::Circle => {
                st.done = true;
                os.result = Some(j);
                self.emit(t, i, EventKind::Object(j), pos, combo, Self::value(j), Some(j));
            }
            _ if self.lz && !self.classic => {
                os.result = Some(j);
                self.emit(t, i, EventKind::SliderHead(j != Judgement::Miss), pos, combo, Self::value(j), Some(j));
            }
            _ => {
                let ok = j != Judgement::Miss;
                self.emit(t, i, EventKind::SliderHead(ok), pos, combo, if ok { 30 } else { 0 }, None);
            }
        }
    }

    fn judge_tick(&mut self, i: usize, k: usize, hit: bool) {
        let o = &self.map.objects[i];
        let sl = slider_of(self.map, i);
        let tick = sl.ticks[k];
        let (kind, value) = match tick.kind {
            TickKind::Tick => (EventKind::SliderTick(hit), 10),
            TickKind::Repeat => (EventKind::SliderRepeat(hit), 30),
            TickKind::Tail => (EventKind::SliderTail(hit), 30),
        };
        let (t, pos) = if tick.kind == TickKind::Tail { (o.end, sl.ball_at(o.start, o.end)) } else { (tick.t, tick.pos) };
        let combo = match (hit, tick.kind) {
            (true, _) => Combo::Inc,
            (false, TickKind::Tail) => Combo::Hold,
            (false, _) => Combo::Reset,
        };
        self.st[i].next_tick = k + 1;
        if hit { self.st[i].scored += 1; }
        self.res.objects[i].ticks_hit[k] = hit;
        self.emit(t, i, kind, pos, combo, if hit { value } else { 0 }, None);
    }

    /// Final slider judgement from the fraction of parts hit (stable / lazer classic).
    fn finish_slider(&mut self, i: usize, t: f64) {
        let o = &self.map.objects[i];
        let st = &mut self.st[i];
        st.done = true;
        let end_pos = slider_of(self.map, i).ball_at(o.start, o.end);
        self.set_tracking(i, false, o.end.min(t));
        if self.lz && !self.classic { return; }
        let st = &self.st[i];
        let total = slider_of(self.map, i).ticks.len() as u32 + 1;
        let scored = st.scored + st.head_ok as u32;
        let j = if scored == total {
            Judgement::Great
        } else if scored * 2 >= total {
            Judgement::Ok
        } else if scored > 0 {
            Judgement::Meh
        } else {
            Judgement::Miss
        };
        self.res.objects[i].result = Some(j);
        let combo = if j == Judgement::Miss { Combo::Reset } else if self.lz { Combo::Inc } else { Combo::Hold };
        self.emit(o.end, i, EventKind::Object(j), end_pos, combo, Self::value(j), Some(j));
    }

    fn finish_spinner(&mut self, i: usize, t: f64) {
        let sp = &self.st[i].sp;
        let j = if self.lz {
            let p = (360.0 * sp.count as f32 + sp.cur_max) / 360.0 / sp.req as f32;
            if sp.req == 0 || p >= 1.0 { Judgement::Great } else if p > 0.9 { Judgement::Ok } else if p > 0.75 { Judgement::Meh } else { Judgement::Miss }
        } else if sp.req == 0 || sp.scoring >= sp.req + 1 {
            Judgement::Great
        } else if sp.scoring >= sp.req - 1 {
            Judgement::Ok
        } else if sp.scoring >= sp.req / 4 {
            Judgement::Meh
        } else {
            Judgement::Miss
        };
        self.st[i].done = true;
        self.res.objects[i].result = Some(j);
        let combo = if j == Judgement::Miss { Combo::Reset } else { Combo::Inc };
        let t = t.min(self.map.objects[i].end);
        self.emit(t, i, EventKind::Object(j), CENTER, combo, Self::value(j), Some(j));
    }

    // ---------------------------------------------------------------- stable

    fn step_stable(&mut self, t: f64) {
        // Circle / head misses run on game time, so they land before this frame's click.
        for i in self.lo..self.hi {
            let o = &self.map.objects[i];
            if self.st[i].done || self.st[i].head_done || t <= o.start.trunc() + self.w[2] { continue; }
            match o.kind {
                Kind::Circle => self.hit_head(i, t, Judgement::Miss),
                Kind::Slider(_) => {
                    self.st[i].down = if self.lcond { 1 } else if self.rcond { 2 } else { self.mouse_down };
                    self.hit_head(i, t, Judgement::Miss);
                }
                Kind::Spinner => {}
            }
        }
        // click
        for i in self.lo..self.hi {
            if !(self.lcond_e || self.rcond_e) { break; }
            let o = &self.map.objects[i];
            let st = &self.st[i];
            if st.done || st.head_done || matches!(o.kind, Kind::Spinner) { continue; }
            let can = self.can_hit_stable(i, t);
            if o.pos.distance(self.pos) > self.r { continue; }
            if !can {
                self.lcond_e = false;
                self.rcond_e = false;
                continue;
            }
            if self.lcond_e { self.lcond_e = false } else { self.rcond_e = false }
            self.st[i].down = if self.lcond { 1 } else if self.rcond { 2 } else { self.mouse_down };
            let j = self.judge(t - o.start).unwrap_or(Judgement::Miss);
            if DEBUG_MARGIN.with(|d| *d) {
                let dm = o.pos.distance(self.pos) - self.r;
                let tm = self.w.iter().map(|w| ((t - o.start).abs().trunc() - w).abs()).fold(9.0, f64::min);
                if dm > -1.5 || tm < 1.5 { println!("    margin click #{i} t {t} dist-r {dm:.2} dt {} {j:?}", t - o.start); }
            }
            self.hit_head(i, t, j);
        }
        // normal: only the first unfinished slider is updated (stable quirk)
        if let Some(i) = (self.lo..self.hi).find(|&i| !self.st[i].done && matches!(self.map.objects[i].kind, Kind::Slider(_))) {
            self.slider_stable(i, t);
        }
        for i in self.lo..self.hi {
            if !self.st[i].done && matches!(self.map.objects[i].kind, Kind::Spinner) { self.spinner_stable(i, t); }
        }
        // post
        for i in self.lo..self.hi {
            if self.st[i].done { continue; }
            let o = &self.map.objects[i];
            if !matches!(o.kind, Kind::Circle) && t >= self.st_end[i].0.trunc() {
                if matches!(o.kind, Kind::Spinner) { self.finish_spinner(i, t) } else { self.finish_slider(i, t) }
            }
        }
    }

    /// Stable notelock: an earlier unfinished object that ends before this one starts blocks it.
    fn can_hit_stable(&self, i: usize, t: f64) -> bool {
        let o = &self.map.objects[i];
        for k in self.lo..i {
            if !self.st[k].done && self.map.objects[k].end + 3.0 < o.start { return false; }
        }
        (t - o.start).abs() < 400.0
    }

    fn slider_stable(&mut self, i: usize, t: f64) {
        let o = &self.map.objects[i];
        if t < o.start.trunc() { return; }
        if TICK_PREV.with(|d| *d) {
            // Ticks run on game time, before this frame's input lands: judge every tick up to now
            // with the cursor/keys of the previous frame, at the tick's own ball position.
            let sl = slider_of(self.map, i);
            while self.st[i].next_tick < sl.ticks.len() && sl.ticks[self.st[i].next_tick].t.trunc() <= t
                && sl.ticks[self.st[i].next_tick].kind == TickKind::Tail
            {
                let k = self.st[i].next_tick;
                let tt = sl.ticks[k].t;
                let st = &self.st[i];
                let rad = if st.sliding { self.r as f64 * 2.4 } else { self.r as f64 };
                let d = sl.ball_at(o.start, tt) - self.prev_pos;
                let hit = st.prev_ok && (st.sliding || knob("SIM_NS", 0.0) > 0.0) && ((d.x as f64).powi(2) + (d.y as f64).powi(2)) < rad * rad && st.slide_start <= tt.trunc();
                if DEBUG_MARGIN.with(|d| *d) { println!("    tickprev #{i}.{k} t {t} prev_ok {} sliding {} d {:.1} rad {rad:.1} ss {}", st.prev_ok, st.sliding, d.length(), st.slide_start); }
                self.judge_tick(i, k, hit);
            }
        }
        // Key logic: which held key keeps the slider alive (handles key swaps).
        let mut ok = false;
        let swap = self.game_down && !(self.last_btn == 3 && self.last_btn2 == self.mouse_down);
        let st = &mut self.st[i];
        if self.game_down {
            if st.down == 0 || (self.mouse_down != 3 && swap) {
                st.down = if self.lcond { 1 } else if self.rcond { 2 } else { self.mouse_down };
                ok = true;
            } else if self.mouse_down & st.down != 0 {
                ok = true;
            }
        } else {
            st.down = 0;
        }
        ok |= swap || self.relax;
        let sl = slider_of(self.map, i);
        let ball = sl.ball_at(o.start, t);
        let rad = if st.sliding { self.r as f64 * 2.4 * knob("SIM_F", 1.0) } else { self.r as f64 * knob("SIM_F1", 1.0) };
        let d = ball - self.pos;
        let allow = ok && ((d.x as f64).powi(2) + (d.y as f64).powi(2)) < rad * rad;
        if allow && !st.sliding {
            st.slide_start = t;
            self.set_tracking(i, true, t);
        }
        self.st[i].prev_ok = ok;
        let st = &self.st[i];
        let tick_t = |k: usize| if sl.ticks[k].kind == TickKind::Tail { self.st_end[i].1 } else { sl.ticks[k].t.trunc() };
        let k = st.next_tick;
        if k < sl.ticks.len() && tick_t(k) <= t {
            let hit = allow && st.slide_start <= tick_t(k);
            if DEBUG_MARGIN.with(|d| *d) {
                let m = ((d.x as f64).powi(2) + (d.y as f64).powi(2)).sqrt() - rad;
                if m.abs() < 1.5 && ok { println!("    margin tick #{i}.{k} t {t} dist-rad {m:.2} sliding {}", st.sliding); }
            }
            self.judge_tick(i, k, hit);
        }
        if !allow && self.st[i].sliding && self.st[i].next_tick < sl.ticks.len() {
            self.set_tracking(i, false, t);
        }
    }

    fn spinner_stable(&mut self, i: usize, t: f64) {
        let o = &self.map.objects[i];
        if !(t > o.start.trunc() && t < o.end.trunc()) { return; }
        let dt = match self.last_frame_t { Some(l) => t - l, None => FRAME_TIME };
        let dur = (o.end as i64 - o.start as i64) as f64;
        let max_accel = 0.00008 + ((5000.0 - dur) / 1000.0 / 2000.0).max(0.0);
        let (rate, down, pos) = (self.rate, self.game_down, self.pos);
        let sp = &mut self.st[i].sp;
        let accel = max_accel * dt / rate;
        if self.spun_out {
            sp.vel = 0.03;
        } else if sp.theo > sp.vel {
            // relax: reversing direction is 4x slower
            sp.vel += (sp.theo - sp.vel).min(if sp.vel < 0.0 && self.relax { accel / 4.0 } else { accel });
        } else {
            sp.vel += (sp.theo - sp.vel).max(if sp.vel > 0.0 && self.relax { -accel / 4.0 } else { -accel });
        }
        sp.vel = sp.vel.clamp(-0.05, 0.05);
        let d = pos - CENTER;
        let angle = (d.y as f64).atan2(d.x as f64);
        if !sp.started {
            sp.last_angle = angle;
            sp.started = true;
        }
        let mut diff = angle - sp.last_angle;
        if angle - sp.last_angle < -std::f64::consts::PI {
            diff = std::f64::consts::TAU + angle - sp.last_angle;
        } else if sp.last_angle - angle < -std::f64::consts::PI {
            diff = -std::f64::consts::TAU - sp.last_angle + angle;
        }
        let decay = 0.999f64.powf(dt);
        sp.fv = decay * sp.fv + (1.0 - decay) * dt;
        if diff == 0.0 {
            sp.zero += 1;
            if sp.zero < 2 { sp.theo /= 3.0 } else { sp.theo = 0.0 }
        } else {
            sp.zero = 0;
            if !down && !self.relax { diff = 0.0; }
            sp.theo = if diff.abs() < std::f64::consts::PI {
                if sp.fv / rate > FRAME_TIME * 1.04 {
                    if dt > 0.0 { diff / (dt / rate) } else { 0.0 }
                } else {
                    diff / FRAME_TIME
                }
            } else {
                0.0
            };
        }
        sp.last_angle = angle;
        let add = sp.vel * dt;
        sp.rot_f += ((add as f32).abs() as f64 / std::f64::consts::PI) as f32;
        let rot = sp.rot_f as i64;
        let mut bonus = None;
        if rot != sp.last_rot {
            sp.scoring += 1;
            let s = sp.scoring;
            if s > sp.req + 3 && (s - (sp.req + 3)) % 2 == 0 {
                bonus = Some((EventKind::SpinnerBonus, 1100));
            } else if s > 1 && s % 2 == 0 {
                bonus = Some((EventKind::SpinnerBonus, 100)); // spin points: score only
            }
            sp.last_rot = rot;
        }
        self.res.objects[i].spins = sp.rot_f / 2.0;
        if let Some((k, v)) = bonus {
            // only real bonus spins (1100) are shown as events; 100-point spins just add score
            if v == 1100 {
                self.emit(t, i, k, CENTER, Combo::Hold, v, None);
            } else {
                self.score += v as u64;
            }
        }
    }

    // ---------------------------------------------------------------- lazer

    fn step_lazer(&mut self, t: f64) {
        for bit in [1u8, 2] {
            if self.cur & bit != 0 && self.buttons & bit == 0 { self.press_lazer(bit, t); }
        }
        for i in self.lo..self.hi {
            if self.st[i].done { continue; }
            let o = &self.map.objects[i];
            match o.kind {
                Kind::Circle => if t - o.start > self.w[2] - 0.5 { self.hit_head(i, t, Judgement::Miss) },
                Kind::Slider(_) => self.slider_lazer(i, t),
                Kind::Spinner => {
                    self.spinner_lazer(i, t);
                    if t >= o.end { self.finish_spinner(i, t); }
                }
            }
        }
    }

    fn press_lazer(&mut self, bit: u8, t: f64) {
        for i in self.lo..self.hi {
            let o = &self.map.objects[i];
            if matches!(o.kind, Kind::Spinner) || self.st[i].head_done { continue; }
            if o.pos.distance(self.pos) > self.r { continue; }
            // hovered: this object takes the press, hit or not
            let Some(j) = self.judge(t - o.start) else { return };
            // start-time hit policy: the latest earlier circle/head must be judged or already started
            let blocker = (self.lo..i).rev().find(|&k| {
                !matches!(self.map.objects[k].kind, Kind::Spinner) && self.map.objects[k].start < o.start
            });
            if let Some(k) = blocker {
                if !self.st[k].head_done && t < self.map.objects[k].start { return; }
            }
            self.st[i].down = bit;
            self.hit_head(i, t, j);
            for k in self.lo..i {
                if !self.st[k].head_done && !matches!(self.map.objects[k].kind, Kind::Spinner) && self.map.objects[k].start < o.start {
                    self.hit_head(k, t, Judgement::Miss);
                }
            }
            if j != Judgement::Miss && matches!(o.kind, Kind::Slider(_)) { self.post_head_lazer(i, t); }
            return;
        }
    }

    /// After a head hit, ticks already passed are judged by whether they were all near the cursor.
    fn post_head_lazer(&mut self, i: usize, t: f64) {
        let o = &self.map.objects[i];
        let sl = slider_of(self.map, i);
        let far = 2.4 * self.r;
        if sl.ball_at(o.start, t).distance(self.pos) > far { return; }
        let from = self.st[i].next_tick;
        let upto = from + sl.ticks[from..].iter().take_while(|k| self.tick_time(i, k) <= t).count();
        let all = (from..upto).all(|k| sl.ticks[k].pos.distance(self.pos) <= far);
        for k in from..upto { self.judge_tick(i, k, all); }
        let near = sl.ball_at(o.start, t).distance(self.pos) <= self.r;
        self.set_tracking(i, all || near, t);
    }

    fn tick_time(&self, i: usize, k: &crate::data::SliderTick) -> f64 {
        if k.kind == TickKind::Tail { self.map.objects[i].end } else { k.t }
    }

    fn slider_lazer(&mut self, i: usize, t: f64) {
        let o = &self.map.objects[i];
        if !self.st[i].head_done && t - o.start > self.w[2] - 0.5 {
            self.hit_head(i, t, Judgement::Miss);
            self.st[i].down = 0;
        }
        // tracking
        let st = &mut self.st[i];
        let act = if st.head_ok { st.down } else { 0 };
        if act == 0 { st.accept_any_after = None; }
        if act != 0 && st.accept_any_after.is_none() && st.last_pressed & (3 ^ act) == 0 {
            st.accept_any_after = Some(t);
        }
        let only_hit_key = act != 0 && st.accept_any_after.is_none_or(|a| t <= a);
        let valid = if only_hit_key { self.cur & act != 0 } else { self.cur != 0 };
        st.last_pressed = self.cur;
        let sl = slider_of(self.map, i);
        let rad = if st.sliding { 2.4 * self.r } else { self.r };
        let in_area = sl.ball_at(o.start, t).distance(self.pos) <= rad;
        let all_judged = st.head_done && st.next_tick >= sl.ticks.len();
        let tracking = (!all_judged || t <= o.end) && in_area && valid;
        self.set_tracking(i, tracking, t);
        // ticks, repeats, tail
        if self.st[i].head_done {
            while self.st[i].next_tick < sl.ticks.len() {
                let k = self.st[i].next_tick;
                let tick = &sl.ticks[k];
                let off = t - self.tick_time(i, tick);
                let early = if tick.kind == TickKind::Tail { -36.0 } else { 0.0 };
                if off < early { break; }
                if tracking {
                    self.judge_tick(i, k, true);
                } else if off >= 0.0 {
                    self.judge_tick(i, k, false);
                } else {
                    break;
                }
            }
        }
        if self.st[i].head_done && self.st[i].next_tick >= sl.ticks.len() && t >= o.end {
            self.finish_slider(i, t);
        }
    }

    fn spinner_lazer(&mut self, i: usize, t: f64) {
        let o = &self.map.objects[i];
        if t < o.start || t > o.end { return; }
        let d = self.pos - CENTER;
        let angle = d.y.atan2(d.x).to_degrees();
        let (held, rate) = (self.cur != 0, self.rate as f32);
        let sp = &mut self.st[i].sp;
        let mut delta = if sp.started { angle - sp.last_angle as f32 } else { 0.0 };
        sp.started = true;
        sp.last_angle = angle as f64;
        if delta > 180.0 { delta -= 360.0 }
        if delta < -180.0 { delta += 360.0 }
        if !held || delta == 0.0 { return; }
        sp.total += delta * rate;
        sp.cur_max = sp.cur_max.max((sp.total - sp.at_last).abs());
        let before = sp.count;
        while sp.cur_max >= 360.0 {
            let dir = (sp.total - sp.at_last).signum();
            sp.count += 1;
            sp.at_last += dir * 360.0;
            sp.cur_max = (sp.total - sp.at_last).abs();
        }
        let (count, req) = (sp.count, sp.req);
        self.res.objects[i].spins = count as f32 + sp.cur_max / 360.0;
        for c in before..count {
            if c >= req + 2 { self.emit(t, i, EventKind::SpinnerBonus, CENTER, Combo::Hold, 0, None); }
        }
    }
}
thread_local! { static TICK_PREV: bool = std::env::var("SIM_TICKPREV").is_ok(); }
thread_local! { static DEBUG_MARGIN: bool = std::env::var("SIM_MARGIN").is_ok(); }

/// Debug knob for accuracy sweeps (`SIM_K1=1.01 cargo test sim_check ...`).
fn knob(name: &str, default: f64) -> f64 {
    std::env::var(name).ok().and_then(|v| v.parse().ok()).unwrap_or(default)
}
