//! Text templates for title / description / captions / thumbnail. Owner: library agent.
//! Fields: {player} {artist} {title} {diff} {creator} {mods} {pp} {acc} {combo} {max_combo}
//! {stars} {misses} {rank} {opponent} {fc}
use crate::data::Counts;

#[derive(Clone, Debug, Default)]
pub struct Fields {
    pub beatmap_id: i32,
    pub player: String,
    pub opponent: String,
    pub artist: String,
    pub title: String,
    pub diff: String,
    pub creator: String,
    pub mods: String,
    pub pp: f64,
    pub acc: f64,
    pub combo: u32,
    pub max_combo: u32,
    pub stars: f64,
    pub misses: u32,
    pub fc: bool,
    pub counts: Counts,
}

fn acc_percent(acc: f64) -> f64 {
    if acc <= 1.0 { acc * 100.0 } else { acc }
}

fn format_mods(mods: &str) -> String {
    let m = mods.trim();
    if m.is_empty() || m.eq_ignore_ascii_case("NM") {
        String::new()
    } else if m.starts_with('+') {
        m.to_string()
    } else {
        format!("+{}", m)
    }
}

/// osu!standard grade from hit counts, falling back to accuracy/misses when counts are zero.
pub fn rank_grade(f: &Fields) -> &'static str {
    let total = f.counts.n300 + f.counts.n100 + f.counts.n50 + f.counts.miss;
    if total > 0 {
        let r300 = f.counts.n300 as f64 / total as f64;
        let r50 = f.counts.n50 as f64 / total as f64;
        let miss = f.counts.miss;
        if f.counts.n100 == 0 && f.counts.n50 == 0 && miss == 0 {
            "SS"
        } else if r300 > 0.90 && r50 <= 0.01 && miss == 0 {
            "S"
        } else if (r300 > 0.80 && miss == 0) || r300 > 0.90 {
            "A"
        } else if (r300 > 0.70 && miss == 0) || r300 > 0.80 {
            "B"
        } else if r300 > 0.60 {
            "C"
        } else {
            "D"
        }
    } else {
        let pct = acc_percent(f.acc);
        if (pct - 100.0).abs() < 1e-4 && f.misses == 0 {
            "SS"
        } else if pct >= 93.5 && f.misses == 0 {
            "S"
        } else if pct >= 85.0 {
            "A"
        } else if pct >= 75.0 {
            "B"
        } else if pct >= 65.0 {
            "C"
        } else {
            "D"
        }
    }
}

/// Replace {field} placeholders.
pub fn fill(template: &str, f: &Fields) -> String {
    let mods = format_mods(&f.mods);
    let pp = format!("{:.0}", f.pp.round());
    let acc = format!("{:.2}%", acc_percent(f.acc));
    let stars = format!("{:.2}", f.stars);
    let fc = if f.fc { "FC".to_string() } else { format!("{}x", f.misses) };
    let rank = rank_grade(f);

    let mut out = template.to_string();
    // Support "+{mods}" in user templates without creating "++" or a trailing "+".
    if out.contains("+{mods}") {
        out = out.replace("+{mods}", &mods);
    }
    let pairs = [
        ("{player}", f.player.as_str()),
        ("{opponent}", f.opponent.as_str()),
        ("{artist}", f.artist.as_str()),
        ("{title}", f.title.as_str()),
        ("{diff}", f.diff.as_str()),
        ("{creator}", f.creator.as_str()),
        ("{mods}", mods.as_str()),
        ("{pp}", pp.as_str()),
        ("{acc}", acc.as_str()),
        ("{combo}", &f.combo.to_string()),
        ("{max_combo}", &f.max_combo.to_string()),
        ("{stars}", stars.as_str()),
        ("{misses}", &f.misses.to_string()),
        ("{rank}", rank),
        ("{fc}", fc.as_str()),
    ];
    for (k, v) in pairs {
        out = out.replace(k, v);
    }

    // Collapse double spaces left behind when an optional field like {mods} expands to "".
    out.split('\n')
        .map(|line| {
            let mut collapsed = String::with_capacity(line.len());
            let mut prev_space = false;
            for ch in line.trim().chars() {
                if ch == ' ' {
                    if !prev_space {
                        collapsed.push(' ');
                    }
                    prev_space = true;
                } else {
                    prev_space = false;
                    collapsed.push(ch);
                }
            }
            collapsed
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// Auto title variants (best first).
pub fn title_variants(f: &Fields) -> Vec<String> {
    if !f.opponent.trim().is_empty() {
        vec![
            fill("{player} vs {opponent} | {artist} - {title} [{diff}] {mods}", f),
            fill("{player} vs {opponent} on {title} [{diff}] ({stars}*)", f),
            fill("1v1: {player} ({acc}) vs {opponent} | {artist} - {title}", f),
            fill("{player} vs {opponent} | {pp}pp {fc} on {title} [{diff}] {mods}", f),
            fill("Who wins? {player} vs {opponent} - {title} [{diff}]", f),
        ]
    } else if f.fc {
        vec![
            fill("{player} | {artist} - {title} [{diff}] {mods} {acc} {pp}pp", f),
            fill("{player} FCs {artist} - {title} [{diff}] {mods} for {pp}pp! ({acc})", f),
            fill("{pp}pp FC | {player} on {title} [{diff}] {mods}", f),
            fill("{artist} - {title} [{diff}] {mods} {acc} ({combo}x/{max_combo}x) | {player}", f),
            fill("{stars}* FC! {player} - {title} [{diff}] {mods} ({pp}pp)", f),
        ]
    } else {
        vec![
            fill("{player} | {artist} - {title} [{diff}] {mods} {acc} {pp}pp", f),
            fill("{player} chokes {artist} - {title} [{diff}] {mods} ({fc}, {pp}pp)", f),
            fill("{pp}pp {fc} | {player} on {title} [{diff}] {mods}", f),
            fill("{artist} - {title} [{diff}] {mods} {acc} ({combo}x/{max_combo}x) | {player}", f),
            fill("So close, {player} {fc} choke on {title} [{diff}] {mods} ({pp}pp)", f),
        ]
    }
}

pub fn description(f: &Fields) -> String {
    let mut lines = vec![
        fill("{artist} - {title} [{diff}] ({stars}*)", f),
        fill("Mapped by {creator}", f),
        if f.beatmap_id > 0 { format!("Beatmap: https://osu.ppy.sh/b/{}", f.beatmap_id) } else { String::new() },
        String::new(),
    ];
    if !f.opponent.trim().is_empty() {
        lines.push(fill("Match: {player} vs {opponent}", f));
    } else {
        lines.push(fill("Player: {player}", f));
    }
    let mods_display = if f.mods.trim().is_empty() { "NM" } else { f.mods.trim() };
    lines.push(format!("Mods: {}", mods_display));
    lines.push(fill("Score: {pp}pp | {acc} | {combo}x/{max_combo}x | {fc} | Rank {rank}", f));
    lines.join("\n")
}


#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Fields {
        Fields {
            beatmap_id: 0,
            player: "Afterlight_1441".into(),
            opponent: String::new(),
            artist: "Ata".into(),
            title: "Euphoria".into(),
            diff: "Ultimate Power".into(),
            creator: "HS_Yui".into(),
            mods: "HDDT".into(),
            pp: 612.4,
            acc: 0.9876,
            combo: 1748,
            max_combo: 3167,
            stars: 8.436,
            misses: 2,
            fc: false,
            counts: Counts { n300: 2356, n100: 13, n50: 0, geki: 289, katu: 11, miss: 2 },
        }
    }

    #[test]
    fn fill_formats_all_fields() {
        let f = sample();
        assert_eq!(
            fill("{player} | {artist} - {title} [{diff}] {mods} {acc} {pp}pp {stars}* {fc} {rank}", &f),
            "Afterlight_1441 | Ata - Euphoria [Ultimate Power] +HDDT 98.76% 612pp 8.44* 2x A"
        );
        // +{mods} in template should not double the '+'
        assert_eq!(
            fill("{player} +{mods} {pp}pp", &f),
            "Afterlight_1441 +HDDT 612pp"
        );

        let mut nm_fc = sample();
        nm_fc.mods = "NM".into();
        nm_fc.fc = true;
        nm_fc.misses = 0;
        nm_fc.counts = Counts { n300: 1000, n100: 0, n50: 0, geki: 200, katu: 0, miss: 0 };
        nm_fc.acc = 100.0; // also test 0..=100 input
        assert_eq!(
            fill("{player} | {artist} - {title} [{diff}] {mods} {acc} {pp}pp {fc} {rank}", &nm_fc),
            "Afterlight_1441 | Ata - Euphoria [Ultimate Power] 100.00% 612pp FC SS"
        );
        assert_eq!(fill("{player} +{mods}", &nm_fc), "Afterlight_1441");
    }

    #[test]
    fn variants_description_and_captions() {
        let mut f = sample();
        let solo_choke = title_variants(&f);
        assert!((4..=6).contains(&solo_choke.len()));
        assert!(solo_choke.iter().any(|t| t.contains("chokes")));

        f.fc = true;
        f.misses = 0;
        let solo_fc = title_variants(&f);
        assert!((4..=6).contains(&solo_fc.len()));
        assert!(solo_fc.iter().any(|t| t.contains("FCs")));

        f.opponent = "RyoYamada".into();
        let vs = title_variants(&f);
        assert!((4..=6).contains(&vs.len()));
        assert!(vs.iter().all(|t| t.contains("Afterlight_1441") && t.contains("RyoYamada")));

        let desc = description(&f);
        assert!(desc.contains("Mapped by HS_Yui"));
        assert!(desc.contains("Mods: HDDT"));
    }
}
