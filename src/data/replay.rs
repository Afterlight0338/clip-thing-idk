use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// Key bits in `Frame::keys`: M1=1, M2=2, K1=4, K2=8 (stable sets M1|K1=5 for K1, M2|K2=10 for K2;
/// osu!lazer's legacy replay encoder only writes M1=1 / M2=2, never K1/K2).
#[derive(Clone, Copy, Debug, Default)]
pub struct Frame {
    /// Map time in ms (absolute, not delta).
    pub t: f64,
    pub x: f32,
    pub y: f32,
    pub keys: u8,
}

/// Resolve raw `.osr` button bits into `[K1, K2, M1, M2]` for key overlay display and counting.
///
/// In stable, K1 sets `M1|K1` (5) and K2 sets `M2|K2` (10); pure mouse clicks set only M1 (1) or M2 (2).
/// In lazer, `LegacyScoreEncoder` only writes `LeftButton`/`RightButton` (bits 1/2, never 4/8), so when
/// `lazer && lazer_as_keys` is true, bits 1/2 map to K1/K2 instead of M1/M2.
pub fn overlay_keys(keys: u8, lazer: bool, lazer_as_keys: bool) -> [bool; 4] {
    if lazer && lazer_as_keys {
        [keys & (1 | 4) != 0, keys & (2 | 8) != 0, false, false]
    } else {
        [keys & 4 != 0, keys & 8 != 0, keys & 5 == 1, keys & 10 == 2]
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Counts {
    pub n300: u32,
    pub n100: u32,
    pub n50: u32,
    pub geki: u32,
    pub katu: u32,
    pub miss: u32,
}

impl Counts {
    /// osu!standard accuracy 0..=1.
    pub fn accuracy(&self) -> f64 {
        let total = (self.n300 + self.n100 + self.n50 + self.miss) as f64;
        if total == 0.0 { return 1.0; }
        (300.0 * self.n300 as f64 + 100.0 * self.n100 as f64 + 50.0 * self.n50 as f64) / (300.0 * total)
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Mods {
    /// Stable mod bitflags (also filled for lazer replays from the legacy field).
    pub bits: u32,
    /// Mod acronyms ("HD", "DT", ...). For lazer replays read from the lazer score info.
    pub acronyms: Vec<String>,
    /// Playback rate: 1.5 for DT/NC, 0.75 for HT, custom for lazer rate-adjust mods.
    pub rate: f64,
}

/// Stable mod bit -> acronym, in display order.
const MOD_BITS: [(u32, &str); 15] = [
    (1 << 0, "NF"), (1 << 1, "EZ"), (1 << 2, "TD"), (1 << 3, "HD"), (1 << 4, "HR"), (1 << 5, "SD"),
    (1 << 6, "DT"), (1 << 7, "RX"), (1 << 8, "HT"), (1 << 9, "NC"), (1 << 10, "FL"), (1 << 12, "SO"),
    (1 << 13, "AP"), (1 << 14, "PF"), (1 << 29, "V2"),
];

impl Mods {
    pub fn from_bits(bits: u32) -> Mods {
        let mut acronyms: Vec<String> = MOD_BITS.iter().filter(|(b, _)| bits & b != 0).map(|(_, a)| a.to_string()).collect();
        // NC implies DT, PF implies SD: show only the stronger one.
        if bits & (1 << 9) != 0 { acronyms.retain(|a| a != "DT"); }
        if bits & (1 << 14) != 0 { acronyms.retain(|a| a != "SD"); }
        let rate = if bits & (1 << 6) != 0 || bits & (1 << 9) != 0 { 1.5 } else if bits & (1 << 8) != 0 { 0.75 } else { 1.0 };
        Mods { bits, acronyms, rate }
    }

    pub fn has(&self, acronym: &str) -> bool {
        self.acronyms.iter().any(|a| a.eq_ignore_ascii_case(acronym))
    }
    /// "HDDT" style, "NM" when empty.
    pub fn label(&self) -> String {
        if self.acronyms.is_empty() { "NM".into() } else { self.acronyms.concat() }
    }
}

#[derive(Clone, Debug)]
pub struct Replay {
    pub path: PathBuf,
    pub player: String,
    pub map_md5: String,
    pub mods: Mods,
    pub counts: Counts,
    pub score: u64,
    pub max_combo: u32,
    pub perfect: bool,
    /// Unix seconds.
    pub timestamp: i64,
    /// Cursor/key frames sorted by time, seed/garbage frames removed.
    pub frames: Vec<Frame>,
    /// True when the file came from lazer (has lazer score info appended).
    pub lazer: bool,
    /// 0 = osu!standard. Others are rejected by the app for now.
    pub mode: u8,
}

impl Replay {
    pub fn load(path: &Path) -> anyhow::Result<Replay> {
        let bytes = std::fs::read(path)?;
        let r = osu_db::Replay::from_bytes(&bytes).map_err(|e| anyhow::anyhow!("parse {}: {e:?}", path.display()))?;
        let lazer_mods = super::lazer::read_score_info(&bytes);
        let lazer = lazer_mods.is_some() || r.version >= 30_000_000;
        let mods = lazer_mods.unwrap_or_else(|| Mods::from_bits(r.mods.bits()));
        // Frames: our own parse of the LZMA text (osu-db stops silently at lazer's "3.0517578E-05"
        // style floats, which cut koseki1's 3-minute replay at 60 s). Deltas -> absolute time; drop
        // the trailing RNG seed frame (delta -12345).
        let mut frames = Vec::new();
        let mut t = 0i64;
        let text = r.raw_replay_data.as_deref().and_then(decompress_lzma).unwrap_or_default();
        for (delta, x, y, keys) in parse_frames(&text) {
            if delta == -12345 { continue; }
            t += delta;
            frames.push(Frame { t: t as f64, x, y, keys });
        }
        // Stable writes two leading junk frames (0,0 at t=0 and a skip frame); time can go backwards there.
        frames.sort_by(|a, b| a.t.total_cmp(&b.t));
        Ok(Replay {
            path: path.to_path_buf(),
            player: r.player_name.unwrap_or_default(),
            map_md5: r.beatmap_hash.unwrap_or_default(),
            mods,
            counts: Counts { n300: r.count_300 as u32, n100: r.count_100 as u32, n50: r.count_50 as u32, geki: r.count_geki as u32, katu: r.count_katsu as u32, miss: r.count_miss as u32 },
            score: r.score as u64,
            max_combo: r.max_combo as u32,
            perfect: r.perfect_combo,
            timestamp: r.timestamp.timestamp(),
            frames,
            lazer,
            mode: r.mode as u8,
        })
    }

    /// Interpolated cursor position + keys at map time `t`.
    pub fn cursor_at(&self, t: f64) -> Frame {
        let f = &self.frames;
        if f.is_empty() { return Frame::default(); }
        let i = f.partition_point(|fr| fr.t <= t);
        if i == 0 { return f[0]; }
        if i >= f.len() { return f[f.len() - 1]; }
        let (a, b) = (f[i - 1], f[i]);
        let k = if b.t > a.t { ((t - a.t) / (b.t - a.t)) as f32 } else { 0.0 };
        Frame { t, x: a.x + (b.x - a.x) * k, y: a.y + (b.y - a.y) * k, keys: a.keys }
    }

    /// Key overlay `[K1, K2, M1, M2]` pressed state at map time `t`.
    pub fn overlay_keys_at(&self, t: f64, lazer_as_keys: bool) -> [bool; 4] {
        overlay_keys(self.cursor_at(t).keys, self.lazer, lazer_as_keys)
    }
}

fn decompress_lzma(raw: &[u8]) -> Option<String> {
    use std::io::Read;
    let stream = xz2::stream::Stream::new_lzma_decoder(u64::MAX).ok()?;
    let mut out = String::new();
    xz2::read::XzDecoder::new_stream(raw, stream).read_to_string(&mut out).ok()?;
    Some(out)
}

/// `w|x|y|z,` frames. Floats may use exponents (lazer writes "3.0517578E-05"); a broken frame is
/// skipped, not the end of the replay.
fn parse_frames(text: &str) -> impl Iterator<Item = (i64, f32, f32, u8)> + '_ {
    text.split(',').filter_map(|f| {
        let mut p = f.split('|');
        let w = p.next()?.trim().parse::<f64>().ok()? as i64;
        let x = p.next()?.trim().parse::<f32>().ok()?;
        let y = p.next()?.trim().parse::<f32>().ok()?;
        let z = p.next()?.trim().parse::<f64>().ok()? as u32;
        Some((w, x, y, (z & 0xF) as u8))
    })
}

#[cfg(test)]
mod frame_parse_tests {
    #[test]
    fn exponent_floats_dont_end_the_replay() {
        let f: Vec<_> = super::parse_frames("0|1|2|0,18|3.0517578E-05|178.2|1,20|5|6|5,garbage,-12345|0|0|7,").collect();
        assert_eq!(f.len(), 4);
        assert_eq!(f[1], (18, 3.0517578e-5, 178.2, 1));
        assert_eq!(f[2].3, 5);
        assert_eq!(f[3].0, -12345);
    }
}
