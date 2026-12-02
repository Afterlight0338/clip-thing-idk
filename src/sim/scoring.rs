//! Official score per play type. The engine computes stable ScoreV1; this turns the judgement
//! stream into the curve the play's own client shows, then scales it so the final value is the
//! official score stored in the replay (exact end, right shape on the way):
//! - stable: ScoreV1 (engine),
//! - stable + ScoreV2 mod: 700k combo + 300k acc^10 portion,
//! - lazer: standardised score, osu!lazer `ScoreProcessor`: 500k * acc * comboProgress
//!   + 500k * acc^5 * accuracyProgress + bonus, combo portion = max base * combo^0.5.
use super::{EventKind, Judgement, SimResult};
use crate::data::{Kind, Map, Replay};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScoreKind { V1, V2, Lazer }

impl ScoreKind {
    pub fn of(r: &Replay) -> ScoreKind {
        if r.lazer { ScoreKind::Lazer } else if r.mods.has("V2") { ScoreKind::V2 } else { ScoreKind::V1 }
    }
}

fn base(j: Judgement) -> f64 { match j { Judgement::Great => 300.0, Judgement::Ok => 100.0, Judgement::Meh => 50.0, Judgement::Miss => 0.0 } }

/// One event as a lazer HitResult: (base, max base, increases combo when hit, bonus).
fn classify(res: &SimResult, map: &Map, i: usize, lazer_rules: bool) -> (f64, f64, bool, bool) {
    let e = &res.events[i];
    let slider = matches!(map.objects.get(e.obj).map(|o| &o.kind), Some(Kind::Slider(_)));
    let tick = |hit: bool, v: f64| (if hit { v } else { 0.0 }, v, true, false);
    match e.kind {
        // stable slider end judgement holds combo; circles, spinners and lazer-classic sliders add one
        EventKind::Object(j) => (base(j), 300.0, !(slider && !lazer_rules), false),
        EventKind::SliderHead(ok) => {
            if lazer_rules {
                let j = res.objects.get(e.obj).and_then(|o| o.result).unwrap_or(if ok { Judgement::Great } else { Judgement::Miss });
                (base(j), 300.0, true, false)
            } else { tick(ok, 30.0) }
        }
        EventKind::SliderTick(h) | EventKind::SliderRepeat(h) => tick(h, 30.0),
        EventKind::SliderTail(h) => tick(h, if lazer_rules { 150.0 } else { 30.0 }),
        EventKind::SpinnerBonus => (50.0, 0.0, false, true),
    }
}

/// Per-event score without mod multiplier (lazer: standardised; V2: ScoreV2 shape).
fn standardised(res: &SimResult, map: &Map, lazer_rules: bool, v2: bool) -> Vec<f64> {
    let n = res.events.len();
    let cls: Vec<_> = (0..n).map(|i| classify(res, map, i, lazer_rules)).collect();
    // maximum combo portion / accuracy judgement count from a perfect run over the same events
    let (mut pc, mut max_combo_portion, mut max_count) = (0u32, 0.0, 0u32);
    for &(_, max, inc, bonus) in &cls {
        if bonus { continue; }
        if inc { pc += 1; }
        max_combo_portion += max * (pc as f64).sqrt();
        max_count += 1;
    }
    let (mut cur, mut cur_max, mut combo_portion, mut count, mut bonus_portion) = (0.0, 0.0, 0.0, 0u32, 0.0);
    let mut out = Vec::with_capacity(n);
    for (i, &(b, max, _, bonus)) in cls.iter().enumerate() {
        if bonus { bonus_portion += b; } else {
            cur += b;
            cur_max += max;
            count += 1;
            combo_portion += max * (res.stats[i].combo as f64).sqrt() * if b > 0.0 { 1.0 } else { 0.0 };
        }
        let acc = if cur_max > 0.0 { cur / cur_max } else { 1.0 };
        let combo_p = if max_combo_portion > 0.0 { combo_portion / max_combo_portion } else { 1.0 };
        let acc_p = if max_count > 0 { count as f64 / max_count as f64 } else { 1.0 };
        out.push(if v2 {
            700_000.0 * combo_p + 300_000.0 * acc.powi(10) * acc_p + bonus_portion
        } else {
            500_000.0 * acc * combo_p + 500_000.0 * acc.powi(5) * acc_p + bonus_portion
        });
    }
    out
}

/// ponytail: rough lazer mod multipliers, only for a play converted to another kind (mixed 1v1);
/// a play scored as its own kind is scaled to its official score instead.
fn mod_multiplier(r: &Replay) -> f64 {
    let mut m = 1.0;
    for (a, v) in [("NF", 0.5), ("EZ", 0.5), ("HT", 0.3), ("HD", 1.06), ("HR", 1.06), ("FL", 1.12), ("DT", 1.12), ("NC", 1.12), ("SO", 0.9), ("RX", 0.1), ("AP", 0.1)] {
        if r.mods.has(a) { m *= v; }
    }
    m
}

/// Rewrite `res.stats[..].score` as `kind`'s score. The engine's ScoreV1 must still be in there.
pub fn apply(res: &mut SimResult, map: &Map, r: &Replay, kind: ScoreKind) {
    if res.stats.is_empty() { return; }
    let raw: Vec<f64> = match kind {
        ScoreKind::V1 => res.stats.iter().map(|s| s.score as f64).collect(),
        ScoreKind::V2 => standardised(res, map, r.lazer && !r.mods.has("CL"), true),
        ScoreKind::Lazer => standardised(res, map, r.lazer && !r.mods.has("CL"), false),
    };
    let last = *raw.last().unwrap();
    let factor = if kind == ScoreKind::of(r) && r.score > 0 && last > 0.0 { r.score as f64 / last }
        else if kind == ScoreKind::V1 { 1.0 } else { mod_multiplier(r) };
    if std::env::var_os("CLIP_SCORE_DEBUG").is_some() {
        eprintln!("score {kind:?} {} raw_final {last:.0} official {} factor {factor:.4}", r.player, r.score);
    }
    for (s, v) in res.stats.iter_mut().zip(raw) { s.score = (v * factor).round() as u64; }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sim::{HitEvent, ObjState, Stat};

    /// A perfect play is exactly 1,000,000 in both lazer standardised and ScoreV2.
    #[test]
    fn perfect_play_is_one_million() {
        let map = crate::render::tests::synthetic_map();
        let mut res = SimResult::default();
        let kinds = [EventKind::Object(Judgement::Great), EventKind::Object(Judgement::Great), EventKind::SliderHead(true), EventKind::SliderTick(true), EventKind::SliderTail(true), EventKind::Object(Judgement::Great)];
        let objs = [0, 1, 2, 2, 2, 3];
        for (k, (&kind, &obj)) in kinds.iter().zip(&objs).enumerate() {
            res.events.push(HitEvent { t: k as f64, obj, kind, pos: Default::default() });
            res.stats.push(Stat { combo: k as u32 + 1, ..Default::default() });
        }
        res.objects = vec![ObjState { result: Some(Judgement::Great), ..Default::default() }; 5];
        for v2 in [false, true] {
            let s = standardised(&res, &map, true, v2);
            assert!((s.last().unwrap() - 1_000_000.0).abs() < 1e-6, "{s:?}");
            assert!(s.windows(2).all(|w| w[1] >= w[0]));
        }
        // a miss in the middle costs combo and accuracy
        res.events[3].kind = EventKind::SliderTick(false);
        for k in 3..6 { res.stats[k].combo = (k - 3) as u32; }
        assert!(*standardised(&res, &map, true, false).last().unwrap() < 950_000.0);
    }
}
