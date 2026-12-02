//! Replay library: scans stable Replays/ (+ scores.db), ~/replay, lazer exports, and lazer realm scores. Owner: library agent.
use crate::data::Counts;
use std::collections::HashMap;
use std::fs::File;
use std::io::{ErrorKind, Read};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

const WINDOWS_EPOCH_TICKS: i64 = 621_355_968_000_000_000;
const TICKS_PER_SEC: i64 = 10_000_000;

static OSU_DB_LABELS: OnceLock<HashMap<String, String>> = OnceLock::new();

#[derive(Clone, Debug)]
pub struct Entry {
    pub path: PathBuf,
    pub player: String,
    pub map_md5: String,
    /// "Artist - Title [Diff]" when known (from osu!.db / lazer index), else from filename.
    pub map_label: String,
    pub mods: String,
    pub timestamp: i64,
    pub counts: Counts,
    pub max_combo: u32,
    pub score: u64,
    pub lazer: bool,
}

/// Scan all default locations (including lazer realm scores), newest first.
pub fn scan() -> Vec<Entry> {
    let mut dirs: Vec<(PathBuf, bool)> = vec![(PathBuf::from(crate::data::stable::stable_dir().join("Replays")), false)];
    if let Some(home) = std::env::var_os("HOME") {
        let home = PathBuf::from(home);
        dirs.push((home.join("replay"), false));
    }
    if let Some(d) = crate::data::lazer::lazer_dir() { dirs.push((d.join("exports"), true)); }
    dirs.extend(crate::settings::current().general.replay_dirs.into_iter().map(|d| (d, false)));
    let mut entries = scan_dirs(&dirs);
    if let Some(idx) = crate::data::lazer::index() {
        let realm_entries = lazer_realm_entries(idx, osu_db_labels());
        merge_lazer_entries(&mut entries, realm_entries);
        entries.sort_by(|a, b| b.timestamp.cmp(&a.timestamp));
    }
    entries
}

/// Convert osu!standard lazer realm scores with an existing hashed replay file into `Entry`s.
fn lazer_realm_entries(
    idx: &crate::data::lazer::Index,
    fallback_labels: &HashMap<String, String>,
) -> Vec<Entry> {
    let mut out = Vec::new();
    for sc in &idx.scores {
        if sc.ruleset != 0 {
            continue;
        }
        let Some(path) = sc.replay_path() else {
            continue;
        };
        let map_md5 = sc.beatmap_md5.to_ascii_lowercase();
        let map_label = idx
            .beatmap(&map_md5)
            .map(|b| b.label())
            .or_else(|| fallback_labels.get(&map_md5).cloned())
            .unwrap_or_else(|| map_md5.clone());

        out.push(Entry {
            path,
            player: sc.user.clone(),
            map_md5,
            map_label,
            mods: sc.parsed_mods().label(),
            timestamp: sc.date,
            counts: sc.counts(),
            max_combo: sc.max_combo.max(0) as u32,
            score: sc.total_score.max(0) as u64,
            lazer: true,
        });
    }
    out
}

fn is_same_lazer_play(export: &Entry, realm: &Entry) -> bool {
    export.lazer
        && export.map_md5.eq_ignore_ascii_case(&realm.map_md5)
        && export.player == realm.player
        && ((export.timestamp as i128 - realm.timestamp as i128).abs() <= 2
            || export.score == realm.score)
}

/// Merge lazer realm scores into `entries`, dropping duplicate lazer exports.
fn merge_lazer_entries(entries: &mut Vec<Entry>, realm_entries: Vec<Entry>) {
    if realm_entries.is_empty() {
        return;
    }

    let mut export_by_md5: HashMap<String, Vec<usize>> = HashMap::new();
    for (i, e) in entries.iter().enumerate() {
        if e.lazer {
            export_by_md5
                .entry(e.map_md5.to_ascii_lowercase())
                .or_default()
                .push(i);
        }
    }

    if !export_by_md5.is_empty() {
        let mut drop = vec![false; entries.len()];
        for realm in &realm_entries {
            let md5_lower = realm.map_md5.to_ascii_lowercase();
            if let Some(indices) = export_by_md5.get(&md5_lower) {
                for &idx in indices {
                    if !drop[idx] && is_same_lazer_play(&entries[idx], realm) {
                        drop[idx] = true;
                    }
                }
            }
        }
        let mut i = 0;
        entries.retain(|_| {
            let keep = !drop[i];
            i += 1;
            keep
        });
    }

    entries.extend(realm_entries);
}

/// Scan the given `(directory, is_lazer)` pairs, returning osu!standard replays sorted newest first.
pub fn scan_dirs(dirs: &[(PathBuf, bool)]) -> Vec<Entry> {
    let labels = osu_db_labels();
    let mut entries = Vec::new();
    let mut buf = Vec::with_capacity(4096);

    for (dir, lazer) in dirs {
        let Ok(rd) = std::fs::read_dir(dir) else { continue };
        for item in rd.flatten() {
            let path = item.path();
            let is_osr = path
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("osr"));
            if !is_osr {
                continue;
            }
            if let Some(entry) = parse_osr_file(&path, *lazer, labels, &mut buf) {
                entries.push(entry);
            }
        }
    }

    entries.sort_by(|a, b| b.timestamp.cmp(&a.timestamp));
    entries
}

/// Other replays of the same map (for 1v1), excluding `path`.
pub fn same_map<'a>(all: &'a [Entry], md5: &str, path: &Path) -> Vec<&'a Entry> {
    all.iter()
        .filter(|e| e.map_md5.eq_ignore_ascii_case(md5) && e.path != path)
        .collect()
}

/// Case-insensitive substring search over player, map_label, and mods.
pub fn search<'a>(all: &'a [Entry], query: &str) -> Vec<&'a Entry> {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return all.iter().collect();
    }
    all.iter()
        .filter(|e| {
            e.player.to_lowercase().contains(&q)
                || e.map_label.to_lowercase().contains(&q)
                || e.mods.to_lowercase().contains(&q)
        })
        .collect()
}

fn osu_db_labels() -> &'static HashMap<String, String> {
    // Shares the one osu!.db parse (cached on disk) with map lookup.
    OSU_DB_LABELS.get_or_init(|| crate::data::stable::index().iter().map(|(k, e)| (k.clone(), e.label.clone())).collect())
}

fn load_osu_db_labels(path: &Path) -> HashMap<String, String> {
    let Ok(entries) = parse_osu_db(path) else {
        return HashMap::new();
    };
    let mut map = HashMap::with_capacity(entries.len());
    for bm in entries {
        map.insert(bm.md5, bm.label);
    }
    map
}

pub(crate) struct DbBeatmap {
    pub md5: String,
    pub label: String,
    pub folder_name: String,
    pub file_name: String,
    pub slider_count: u16,
    pub hitcircle_count: u16,
}

pub(crate) fn parse_osu_db(path: &Path) -> Result<Vec<DbBeatmap>, ()> {
    let bytes = std::fs::read(path).map_err(|_| ())?;
    if bytes.len() < 17 {
        return Err(());
    }
    let version = u32::from_le_bytes(bytes[0..4].try_into().unwrap());
    // 20140609..20191106: same layout plus an i32 size before each entry (osu-db 0.3 can't read
    // those either, e.g. a 20160403 db); only pre-2014 dbs (int difficulty values) go to osu-db.
    if version < 20140609 {
        let listing = osu_db::Listing::from_bytes(&bytes).map_err(|_| ())?;
        return Ok(listing
            .beatmaps
            .into_iter()
            .filter_map(|bm| {
                let md5 = bm.hash?.to_ascii_lowercase();
                let artist = bm.artist_ascii.or(bm.artist_unicode).unwrap_or_default();
                let title = bm.title_ascii.or(bm.title_unicode).unwrap_or_default();
                let diff = bm.difficulty_name.unwrap_or_default();
                Some(DbBeatmap {
                    md5,
                    label: format!("{} - {} [{}]", artist, title, diff),
                    folder_name: bm.folder_name.unwrap_or_default(),
                    file_name: bm.file_name.unwrap_or_default(),
                    slider_count: bm.slider_count,
                    hitcircle_count: bm.hitcircle_count,
                })
            })
            .collect());
    }

    let mut cur = Cursor::new(&bytes);
    let _ver = cur.read_i32().map_err(|_| ())?;
    let _folder_count = cur.read_i32().map_err(|_| ())?;
    let _acc_unlocked = cur.read_u8().map_err(|_| ())?;
    let _unlock_date = cur.read_i64().map_err(|_| ())?;
    cur.skip_osu_string().map_err(|_| ())?; // player_name
    let count = cur.read_i32().map_err(|_| ())?.max(0) as usize;

    let mut out = Vec::with_capacity(count);
    for _ in 0..count {
        // Some pre-20191106 dbs (e.g. this 20160403 one) have no size prefix after all: an entry
        // starts with an osu-string (0x00 / 0x0b), a size almost never does.
        let entry_end = if version < 20191106 && !matches!(cur.data.get(cur.pos), Some(0x00 | 0x0b)) {
            let size = cur.read_i32().map_err(|_| ())?.max(0) as usize;
            Some(cur.pos + size)
        } else { None };
        let artist_asc = cur.read_osu_string().map_err(|_| ())?;
        let artist_uni = cur.read_osu_string().map_err(|_| ())?;
        let title_asc = cur.read_osu_string().map_err(|_| ())?;
        let title_uni = cur.read_osu_string().map_err(|_| ())?;
        cur.skip_osu_string().map_err(|_| ())?; // creator
        let diff = cur.read_osu_string().map_err(|_| ())?;
        cur.skip_osu_string().map_err(|_| ())?; // audio
        let md5 = cur.read_osu_string().map_err(|_| ())?.to_ascii_lowercase();
        let file_name = cur.read_osu_string().map_err(|_| ())?;

        cur.skip(1)?; // status
        let hitcircle_count = cur.read_u16().map_err(|_| ())?;
        let slider_count = cur.read_u16().map_err(|_| ())?;
        let _spinner_count = cur.read_u16().map_err(|_| ())?;
        cur.skip(8 + 16 + 8)?; // last_modified + ar/cs/hp/od + sv

        // 4 modes of star ratings (supports both legacy 0x0d f64 and 2025+ 0x0c f32)
        for _ in 0..4 {
            let sr_count = cur.read_i32().map_err(|_| ())?.max(0) as usize;
            for _ in 0..sr_count {
                let tag1 = cur.read_u8().map_err(|_| ())?;
                if tag1 != 0x08 {
                    return Err(());
                }
                cur.skip(4)?; // mods
                let tag2 = cur.read_u8().map_err(|_| ())?;
                match tag2 {
                    0x0c => cur.skip(4)?,
                    0x0d => cur.skip(8)?,
                    _ => return Err(()),
                }
            }
        }

        cur.skip(12)?; // drain, total, preview
        let tp_count = cur.read_i32().map_err(|_| ())?.max(0) as usize;
        cur.skip(tp_count * 17)?;
        cur.skip(12 + 4 + 2 + 4 + 1)?; // beatmap_id, set_id, thread_id, 4 grades, local_offset, stack_leniency, mode
        cur.skip_osu_string().map_err(|_| ())?; // song_source
        cur.skip_osu_string().map_err(|_| ())?; // tags
        cur.skip(2)?; // online_offset
        cur.skip_osu_string().map_err(|_| ())?; // title_font
        cur.skip(1 + 8 + 1)?; // unplayed, last_played, is_osz2
        let folder_name = cur.read_osu_string().map_err(|_| ())?;
        cur.skip(8 + 5 + 4 + 1)?; // last_online_check, 5 bools, mysterious_last_modified, mania_scroll
        if let Some(end) = entry_end { cur.pos = end; }

        if !md5.is_empty() {
            let artist = if artist_asc.is_empty() { artist_uni } else { artist_asc };
            let title = if title_asc.is_empty() { title_uni } else { title_asc };
            out.push(DbBeatmap {
                md5,
                label: format!("{} - {} [{}]", artist, title, diff),
                folder_name,
                file_name,
                slider_count,
                hitcircle_count,
            });
        }
    }
    Ok(out)
}

/// Online leaderboard replays osu!stable cached in `Data/r/<map md5>-<ticks>.osr` (every replay you
/// watched from a leaderboard), best score first. Only files of this map are opened.
pub fn online_replays(md5: &str) -> Vec<Entry> {
    let dir = crate::data::stable::stable_dir().join("Data/r");
    let prefix = format!("{}-", md5.to_ascii_lowercase());
    let Ok(rd) = std::fs::read_dir(&dir) else { return vec![] };
    let mut buf = Vec::with_capacity(4096);
    let mut out: Vec<Entry> = rd.flatten().map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "osr") && p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.to_ascii_lowercase().starts_with(&prefix)))
        .filter_map(|p| parse_osr_file(&p, false, osu_db_labels(), &mut buf))
        .collect();
    out.sort_by(|a, b| b.score.cmp(&a.score));
    out
}

fn parse_osr_file(
    path: &Path,
    lazer: bool,
    labels: &HashMap<String, String>,
    buf: &mut Vec<u8>,
) -> Option<Entry> {
    let mut file = File::open(path).ok()?;
    buf.clear();
    buf.resize(4096, 0);
    let mut read_len = 0usize;
    while read_len < buf.len() {
        match file.read(&mut buf[read_len..]) {
            Ok(0) => break,
            Ok(n) => read_len += n,
            Err(e) if e.kind() == ErrorKind::Interrupted => continue,
            Err(_) => return None,
        }
    }
    if read_len == 0 {
        return None;
    }

    let hdr = match parse_header(&buf[..read_len]) {
        Ok(h) => h,
        Err(ParseErr::NeedMore) if read_len == buf.len() => {
            buf.truncate(read_len);
            file.read_to_end(buf).ok()?;
            parse_header(buf).ok()?
        }
        Err(_) => return None,
    };

    let map_label = labels
        .get(&hdr.map_md5)
        .cloned()
        .unwrap_or_else(|| label_from_filename(path, &hdr.player));

    Some(Entry {
        path: path.to_path_buf(),
        player: hdr.player,
        map_md5: hdr.map_md5,
        map_label,
        mods: mods_to_string(hdr.mods_bits),
        timestamp: hdr.timestamp,
        counts: hdr.counts,
        max_combo: hdr.max_combo,
        score: hdr.score,
        lazer,
    })
}

struct ParsedHeader {
    map_md5: String,
    player: String,
    counts: Counts,
    score: u64,
    max_combo: u32,
    mods_bits: u32,
    timestamp: i64,
}

enum ParseErr {
    NeedMore,
    Invalid,
    NotStandard,
}

struct Cursor<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> Cursor<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0 }
    }

    fn skip(&mut self, n: usize) -> Result<(), ()> {
        if self.pos + n > self.data.len() {
            return Err(());
        }
        self.pos += n;
        Ok(())
    }

    fn read_u8(&mut self) -> Result<u8, ParseErr> {
        if self.pos >= self.data.len() {
            return Err(ParseErr::NeedMore);
        }
        let b = self.data[self.pos];
        self.pos += 1;
        Ok(b)
    }

    fn read_exact<const N: usize>(&mut self) -> Result<[u8; N], ParseErr> {
        if self.pos + N > self.data.len() {
            return Err(ParseErr::NeedMore);
        }
        let mut out = [0u8; N];
        out.copy_from_slice(&self.data[self.pos..self.pos + N]);
        self.pos += N;
        Ok(out)
    }

    fn read_u16(&mut self) -> Result<u16, ParseErr> {
        Ok(u16::from_le_bytes(self.read_exact::<2>()?))
    }

    fn read_i32(&mut self) -> Result<i32, ParseErr> {
        Ok(i32::from_le_bytes(self.read_exact::<4>()?))
    }

    fn read_i64(&mut self) -> Result<i64, ParseErr> {
        Ok(i64::from_le_bytes(self.read_exact::<8>()?))
    }

    fn read_uleb128(&mut self) -> Result<usize, ParseErr> {
        let mut val: usize = 0;
        let mut shift = 0u32;
        loop {
            let b = self.read_u8()?;
            if shift >= usize::BITS {
                return Err(ParseErr::Invalid);
            }
            val |= ((b & 0x7f) as usize) << shift;
            if (b & 0x80) == 0 {
                return Ok(val);
            }
            shift += 7;
        }
    }

    fn read_osu_string(&mut self) -> Result<String, ParseErr> {
        match self.read_u8()? {
            0x00 => Ok(String::new()),
            0x0b => {
                let len = self.read_uleb128()?;
                if self.pos + len > self.data.len() {
                    return Err(ParseErr::NeedMore);
                }
                let s = String::from_utf8_lossy(&self.data[self.pos..self.pos + len]).into_owned();
                self.pos += len;
                Ok(s)
            }
            _ => Err(ParseErr::Invalid),
        }
    }

    fn skip_osu_string(&mut self) -> Result<(), ParseErr> {
        match self.read_u8()? {
            0x00 => Ok(()),
            0x0b => {
                let len = self.read_uleb128()?;
                if self.pos + len > self.data.len() {
                    return Err(ParseErr::NeedMore);
                }
                self.pos += len;
                Ok(())
            }
            _ => Err(ParseErr::Invalid),
        }
    }
}

fn parse_header(bytes: &[u8]) -> Result<ParsedHeader, ParseErr> {
    let mut cur = Cursor::new(bytes);
    let mode = cur.read_u8()?;
    if mode != 0 {
        return Err(ParseErr::NotStandard);
    }
    let _version = cur.read_i32()?;
    let map_md5 = cur.read_osu_string()?.to_ascii_lowercase();
    let player = cur.read_osu_string()?;
    cur.skip_osu_string()?; // replay_md5

    let n300 = cur.read_u16()? as u32;
    let n100 = cur.read_u16()? as u32;
    let n50 = cur.read_u16()? as u32;
    let geki = cur.read_u16()? as u32;
    let katu = cur.read_u16()? as u32;
    let miss = cur.read_u16()? as u32;
    let score = cur.read_i32()?.max(0) as u64;
    let max_combo = cur.read_u16()? as u32;
    let _perfect = cur.read_u8()?;
    let mods_bits = cur.read_i32()? as u32;
    cur.skip_osu_string()?; // life_bar
    let ticks = cur.read_i64()?;

    Ok(ParsedHeader {
        map_md5,
        player,
        counts: Counts { n300, n100, n50, geki, katu, miss },
        score,
        max_combo,
        mods_bits,
        timestamp: ticks_to_unix(ticks),
    })
}

pub fn ticks_to_unix(ticks: i64) -> i64 {
    if ticks <= WINDOWS_EPOCH_TICKS {
        0
    } else {
        (ticks - WINDOWS_EPOCH_TICKS) / TICKS_PER_SEC
    }
}

pub fn mods_to_string(bits: u32) -> String {
    const MODS: &[(u32, &str)] = &[
        (1 << 0, "NF"),
        (1 << 1, "EZ"),
        (1 << 2, "TD"),
        (1 << 3, "HD"),
        (1 << 4, "HR"),
        (1 << 14, "PF"),
        (1 << 5, "SD"),
        (1 << 9, "NC"),
        (1 << 6, "DT"),
        (1 << 8, "HT"),
        (1 << 10, "FL"),
        (1 << 12, "SO"),
        (1 << 7, "RX"),
        (1 << 13, "AP"),
        (1 << 11, "AT"),
        (1 << 23, "TP"),
        (1 << 29, "SV2"),
    ];
    if bits == 0 {
        return "NM".to_string();
    }
    let mut out = String::new();
    for &(bit, name) in MODS {
        if bits & bit != 0 {
            if name == "SD" && (bits & (1 << 14) != 0) {
                continue;
            }
            if name == "DT" && (bits & (1 << 9) != 0) {
                continue;
            }
            out.push_str(name);
        }
    }
    if out.is_empty() { "NM".to_string() } else { out }
}

pub fn label_from_filename(path: &Path, player: &str) -> String {
    let mut s = path
        .file_stem()
        .and_then(|n| n.to_str())
        .unwrap_or_default()
        .trim()
        .to_string();

    if !player.is_empty() {
        let dash_prefix = format!("{} - ", player);
        let playing_prefix = format!("{} playing ", player);
        if let Some(rest) = s.strip_prefix(&dash_prefix) {
            s = rest.to_string();
        } else if let Some(rest) = s.strip_prefix(&playing_prefix) {
            s = rest.to_string();
        }
    }

    // Strip trailing replay date/client suffixes such as " (2024-10-02) Osu" or " (2026-11-03_22-01)".
    for prefix in [" (19", " (20"] {
        if let Some(idx) = s.rfind(prefix) {
            s.truncate(idx);
            break;
        }
    }
    s.trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    fn write_osu_str(buf: &mut Vec<u8>, s: &str) {
        if s.is_empty() {
            buf.push(0x00);
        } else {
            buf.push(0x0b);
            let mut len = s.len();
            loop {
                let mut b = (len & 0x7f) as u8;
                len >>= 7;
                if len != 0 {
                    b |= 0x80;
                }
                buf.push(b);
                if len == 0 {
                    break;
                }
            }
            buf.extend_from_slice(s.as_bytes());
        }
    }

    fn build_fake_osr(mode: u8, md5: &str, player: &str, mods: i32, ticks: i64) -> Vec<u8> {
        let mut buf = Vec::new();
        buf.push(mode);
        buf.extend_from_slice(&20241001i32.to_le_bytes());
        write_osu_str(&mut buf, md5);
        write_osu_str(&mut buf, player);
        write_osu_str(&mut buf, "deadbeef");
        for c in [500u16, 10, 2, 100, 5, 1] {
            buf.extend_from_slice(&c.to_le_bytes());
        }
        buf.extend_from_slice(&1234567i32.to_le_bytes());
        buf.extend_from_slice(&600u16.to_le_bytes());
        buf.push(0);
        buf.extend_from_slice(&mods.to_le_bytes());
        write_osu_str(&mut buf, "1000|1.0,2000|0.9");
        buf.extend_from_slice(&ticks.to_le_bytes());
        buf
    }

    #[test]
    fn parse_header_and_mods_and_search() {
        let ticks = WINDOWS_EPOCH_TICKS + 1_700_000_000 * TICKS_PER_SEC;
        let bytes = build_fake_osr(0, "ABCDEF1234", "Mrekk", (1 << 3) | (1 << 6), ticks);
        let hdr = parse_header(&bytes).unwrap_or_else(|_| panic!("header should parse"));
        assert_eq!(hdr.map_md5, "abcdef1234");
        assert_eq!(hdr.player, "Mrekk");
        assert_eq!(hdr.counts, Counts { n300: 500, n100: 10, n50: 2, geki: 100, katu: 5, miss: 1 });
        assert_eq!(hdr.score, 1_234_567);
        assert_eq!(hdr.max_combo, 600);
        assert_eq!(hdr.timestamp, 1_700_000_000);
        assert_eq!(mods_to_string(hdr.mods_bits), "HDDT");
        assert_eq!(mods_to_string((1 << 3) | (1 << 6) | (1 << 9)), "HDNC");
        assert_eq!(mods_to_string(0), "NM");

        let mania = build_fake_osr(3, "abcd", "Player", 0, ticks);
        assert!(matches!(parse_header(&mania), Err(ParseErr::NotStandard)));

        let entries = vec![
            Entry {
                path: PathBuf::from("a.osr"),
                player: "Afterlight_1441".into(),
                map_md5: "aaa".into(),
                map_label: "Ata - Euphoria [Ultimate Power]".into(),
                mods: "HDDT".into(),
                timestamp: 10,
                counts: Counts::default(),
                max_combo: 100,
                score: 1000,
                lazer: false,
            },
            Entry {
                path: PathBuf::from("b.osr"),
                player: "RyoYamada".into(),
                map_md5: "bbb".into(),
                map_label: "rusino - Looping the Rooms [Endless Xtra]".into(),
                mods: "EZ".into(),
                timestamp: 20,
                counts: Counts::default(),
                max_combo: 200,
                score: 2000,
                lazer: true,
            },
        ];
        assert_eq!(search(&entries, "euphoria").len(), 1);
        assert_eq!(search(&entries, "hddt").len(), 1);
        assert_eq!(search(&entries, "ryo").len(), 1);
        assert_eq!(search(&entries, "").len(), 2);

        // same_map across stable + lazer (extensionless hashed path, case-insensitive md5)
        let cross_entries = vec![
            Entry {
                path: PathBuf::from("/mnt/useless/osu!/Replays/p1.osr"),
                player: "P1".into(),
                map_md5: "DeadBeef1234".into(),
                map_label: "Map [Diff]".into(),
                mods: "NM".into(),
                timestamp: 10,
                counts: Counts::default(),
                max_combo: 100,
                score: 1000,
                lazer: false,
            },
            Entry {
                path: PathBuf::from("/home/user/.local/share/osu/files/a/ab/abcdef0123456789"),
                player: "P2".into(),
                map_md5: "deadbeef1234".into(),
                map_label: "Map [Diff]".into(),
                mods: "CL".into(),
                timestamp: 20,
                counts: Counts::default(),
                max_combo: 200,
                score: 2000,
                lazer: true,
            },
            Entry {
                path: PathBuf::from("/home/user/.local/share/osu/files/c/cd/cdef"),
                player: "P3".into(),
                map_md5: "other".into(),
                map_label: "Other [Diff]".into(),
                mods: "NM".into(),
                timestamp: 30,
                counts: Counts::default(),
                max_combo: 300,
                score: 3000,
                lazer: true,
            },
        ];
        let opponents_from_stable = same_map(&cross_entries, "DEADBEEF1234", &cross_entries[0].path);
        assert_eq!(opponents_from_stable.len(), 1);
        assert_eq!(opponents_from_stable[0].player, "P2");
        let opponents_from_lazer = same_map(&cross_entries, "deadbeef1234", &cross_entries[1].path);
        assert_eq!(opponents_from_lazer.len(), 1);
        assert_eq!(opponents_from_lazer[0].player, "P1");
    }

    #[test]
    fn merge_lazer_entries_dedupes_exports() {
        let mk = |path: &str, player: &str, md5: &str, ts: i64, score: u64, lazer: bool| Entry {
            path: PathBuf::from(path),
            player: player.into(),
            map_md5: md5.into(),
            map_label: "Artist - Title [Diff]".into(),
            mods: "NM".into(),
            timestamp: ts,
            counts: Counts::default(),
            max_combo: 100,
            score,
            lazer,
        };

        let mut entries = vec![
            // Stable replay on same map/player/ts/score must NEVER be dropped
            mk("/stable/play.osr", "Alice", "aaaa", 1000, 500_000, false),
            // Export matching by timestamp ±2s (different score) -> dropped
            mk("/exports/ts_match.osr", "Alice", "AAAA", 1002, 490_000, true),
            // Export matching by score (timestamp far apart) -> dropped
            mk("/exports/score_match.osr", "Alice", "aaaa", 2000, 500_000, true),
            // Different play (neither ts±2s nor same score) -> kept
            mk("/exports/distinct.osr", "Alice", "aaaa", 1010, 480_000, true),
            // Export with no realm match -> kept
            mk("/exports/orphan.osr", "Bob", "bbbb", 3000, 100_000, true),
        ];

        let realm = vec![mk(
            "/files/1/12/1234abcd",
            "Alice",
            "aaaa",
            1000,
            500_000,
            true,
        )];

        merge_lazer_entries(&mut entries, realm);
        let paths: Vec<&str> = entries.iter().map(|e| e.path.to_str().unwrap()).collect();
        assert_eq!(
            paths,
            vec![
                "/stable/play.osr",
                "/exports/distinct.osr",
                "/exports/orphan.osr",
                "/files/1/12/1234abcd",
            ]
        );
    }

    #[test]
    fn scan_benchmark_and_testset_candidates() {
        if !&crate::data::stable::stable_dir().join("osu!.db").exists() { eprintln!("skip: stable drive not mounted"); return; }
        let t_db = Instant::now();
        let _ = osu_db_labels();
        let db_ms = t_db.elapsed().as_millis();

        let t_scan = Instant::now();
        let entries = scan();
        let scan_ms = t_scan.elapsed().as_millis();

        let t_warm = Instant::now();
        let warm_entries = scan();
        let warm_ms = t_warm.elapsed().as_millis();
        assert_eq!(entries.len(), warm_entries.len());

        let lazer_realm_count = entries
            .iter()
            .filter(|e| e.lazer && e.path.extension().is_none())
            .count();
        let lazer_export_count = entries
            .iter()
            .filter(|e| e.lazer && e.path.extension().is_some())
            .count();
        let stable_count = entries.iter().filter(|e| !e.lazer).count();
        println!(
            "osu!.db init: {} ms, scan() ({} total: {} stable, {} lazer realm, {} lazer exports): {} ms (warm: {} ms)",
            db_ms,
            entries.len(),
            stable_count,
            lazer_realm_count,
            lazer_export_count,
            scan_ms,
            warm_ms
        );

        // Verify sorted newest first.
        for w in entries.windows(2) {
            assert!(w[0].timestamp >= w[1].timestamp);
        }

        // lazer replay files live on the external drive (files/ symlink); none listed when it is unmounted
        if crate::data::lazer::index().is_some() && lazer_realm_count > 0 {
            // Verify hashed replay files (no .osr extension) exist on disk.
            for e in entries.iter().filter(|e| e.lazer && e.path.extension().is_none()).take(20) {
                assert!(e.path.exists(), "realm replay file missing: {}", e.path.display());
            }
            // Verify known exported score is deduped against realm.
            let dup_count = entries
                .iter()
                .filter(|e| {
                    e.lazer
                        && e.map_md5 == "163feb58aee06ba28aab4053513967aa"
                        && e.player == "RyoYamada"
                        && e.score == 407610
                })
                .count();
            assert!(dup_count <= 1, "exported play should be deduped against realm (got {dup_count})");
        }

        match parse_osu_db(&crate::data::stable::stable_dir().join("osu!.db")) {
            Err(()) => {
                println!("parse_osu_db failed");
            }
            Ok(beatmaps) => {
                let songs_dir = &crate::data::stable::stable_dir().join("Songs");
                let mut db_by_md5: HashMap<String, (PathBuf, u16, u16)> =
                    HashMap::with_capacity(beatmaps.len());
                for bm in beatmaps {
                    let full = songs_dir.join(&bm.folder_name).join(&bm.file_name);
                    db_by_md5.insert(bm.md5, (full, bm.slider_count, bm.hitcircle_count));
                }

                let is_ranked_play = |e: &Entry| {
                    !e.mods.contains("RX") && !e.mods.contains("AP") && !e.mods.contains("AT")
                };

                println!("\n=== Candidate 1: Stable NoMod with lots of sliders (existing in Songs) ===");
                let mut nomod: Vec<_> = entries
                    .iter()
                    .filter(|e| !e.lazer && e.mods == "NM" && e.counts.miss == 0)
                    .filter_map(|e| {
                        let (osu, sliders, circles) = db_by_md5.get(&e.map_md5)?;
                        if osu.exists() && *sliders >= 150 {
                            Some((e, osu, *sliders, *circles))
                        } else {
                            None
                        }
                    })
                    .collect();
                nomod.sort_by(|a, b| b.2.cmp(&a.2));
                for (e, osu, sl, ci) in nomod.iter().take(5) {
                    println!(
                        "  path={} | map={} | sliders={} circles={} combo={} | osu={}",
                        e.path.display(),
                        e.map_label,
                        sl,
                        ci,
                        e.max_combo,
                        osu.display()
                    );
                }

                println!("\n=== Candidate 2: Stable DT or HR (no RX/AP/AT, existing in Songs) ===");
                for (e, osu) in entries
                    .iter()
                    .filter(|e| {
                        !e.lazer
                            && is_ranked_play(e)
                            && (e.mods == "DT" || e.mods == "HR" || e.mods == "HDDT" || e.mods == "HDHR" || e.mods == "NC" || e.mods == "HDNC")
                    })
                    .filter_map(|e| db_by_md5.get(&e.map_md5).filter(|d| d.0.exists()).map(|d| (e, &d.0)))
                    .take(8)
                {
                    println!(
                        "  path={} | mods={} | combo={} | miss={} | map={} | osu={}",
                        e.path.display(),
                        e.mods,
                        e.max_combo,
                        e.counts.miss,
                        e.map_label,
                        osu.display()
                    );
                }

                println!("\n=== Candidate 3: Stable HD (no RX/AP/AT, existing in Songs) ===");
                for (e, osu) in entries
                    .iter()
                    .filter(|e| !e.lazer && is_ranked_play(e) && e.mods == "HD")
                    .filter_map(|e| db_by_md5.get(&e.map_md5).filter(|d| d.0.exists()).map(|d| (e, &d.0)))
                    .take(8)
                {
                    println!(
                        "  path={} | mods={} | combo={} | miss={} | map={} | osu={}",
                        e.path.display(),
                        e.mods,
                        e.max_combo,
                        e.counts.miss,
                        e.map_label,
                        osu.display()
                    );
                }

                println!("\n=== Candidate 4: Play with misses/chokes (no RX/AP/AT, high combo + misses, existing in Songs) ===");
                let mut chokes: Vec<_> = entries
                    .iter()
                    .filter(|e| !e.lazer && is_ranked_play(e) && e.counts.miss > 0 && e.counts.miss <= 5 && e.max_combo >= 200)
                    .filter_map(|e| db_by_md5.get(&e.map_md5).filter(|d| d.0.exists()).map(|d| (e, &d.0)))
                    .collect();
                chokes.sort_by(|a, b| b.0.max_combo.cmp(&a.0.max_combo));
                for (e, osu) in chokes.iter().take(5) {
                    println!(
                        "  path={} | mods={} | combo={} | miss={} | map={} | osu={}",
                        e.path.display(),
                        e.mods,
                        e.max_combo,
                        e.counts.miss,
                        e.map_label,
                        osu.display()
                    );
                }

                println!("\n=== Candidate 5: Lazer replays (first 10) ===");
                for e in entries.iter().filter(|e| e.lazer).take(10) {
                    let osu = db_by_md5.get(&e.map_md5).map(|d| (d.0.display().to_string(), d.0.exists()));
                    println!(
                        "  path={} | md5={} | mods={} | combo={} | miss={} | map={} | db_osu={:?}",
                        e.path.display(),
                        e.map_md5,
                        e.mods,
                        e.max_combo,
                        e.counts.miss,
                        e.map_label,
                        osu
                    );
                }

                println!("\n=== Candidate 6: Two replays of the same map (1v1, distinct players preferred, existing in Songs) ===");
                let mut by_map: HashMap<&str, Vec<&Entry>> = HashMap::new();
                for e in entries.iter().filter(|e| is_ranked_play(e)) {
                    if !e.map_md5.is_empty() {
                        by_map.entry(&e.map_md5).or_default().push(e);
                    }
                }
                let mut pairs: Vec<_> = by_map
                    .into_iter()
                    .filter(|(md5, list)| {
                        let distinct_players = list
                            .iter()
                            .map(|r| r.player.as_str())
                            .collect::<std::collections::HashSet<_>>()
                            .len();
                        distinct_players >= 2 && db_by_md5.get(*md5).is_some_and(|d| d.0.exists())
                    })
                    .collect();
                pairs.sort_by(|a, b| {
                    let max_a = a.1.iter().map(|r| r.max_combo).max().unwrap_or(0);
                    let max_b = b.1.iter().map(|r| r.max_combo).max().unwrap_or(0);
                    max_b.cmp(&max_a)
                });
                for (md5, list) in pairs.iter().take(5) {
                    let osu = &db_by_md5.get(*md5).unwrap().0;
                    println!(
                        "  md5={} ({} replays) | map={} | osu={}",
                        md5,
                        list.len(),
                        list[0].map_label,
                        osu.display()
                    );
                    for r in list.iter().take(4) {
                        println!(
                            "    - {} | player={} | mods={} | combo={} | miss={} | score={}",
                            r.path.display(),
                            r.player,
                            r.mods,
                            r.max_combo,
                            r.counts.miss,
                            r.score
                        );
                    }
                }
            }
        }
    }
}
