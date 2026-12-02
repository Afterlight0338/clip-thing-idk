//! Lazer support. Owner: lazer agent.
//! - `find`: MD5 -> map files via the realm index dumped by tools/realm-index (cached JSON).
//! - `index`: cached beatmaps + scores from lazer's `client.realm` (for replay library / labels).
//! - `read_score_info`: the lazer score info appended to lazer-exported .osr files (mods with settings, rate).

use super::{Counts, MapFiles, Mods};
use serde::Deserialize;
use std::collections::HashMap;
use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::OnceLock;
use std::time::SystemTime;

/// First `.osr` version in osu!lazer that appends `LegacyReplaySoloScoreInfo`.
const FIRST_SCORE_INFO_VERSION: i32 = 30_000_001;

#[derive(Clone, Debug, Deserialize)]
pub struct BeatmapEntry {
    pub md5: String,
    pub osu: String,
    #[serde(default)]
    pub audio: Option<String>,
    #[serde(default)]
    pub bg: Option<String>,
    #[serde(default)]
    pub set: Option<usize>,
    #[serde(default)]
    pub artist: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub version: String,
    #[serde(default)]
    pub creator: String,
    #[serde(default)]
    pub ruleset: i32,
}

impl BeatmapEntry {
    /// "Artist - Title [Version]" label.
    pub fn label(&self) -> String {
        format!("{} - {} [{}]", self.artist, self.title, self.version)
    }
}

#[derive(Clone, Debug, Deserialize)]
pub struct ScoreEntry {
    pub beatmap_md5: String,
    #[serde(default)]
    pub user: String,
    #[serde(default)]
    pub mods: String,
    #[serde(default)]
    pub statistics: String,
    #[serde(default)]
    pub total_score: i64,
    #[serde(default)]
    pub accuracy: f64,
    #[serde(default)]
    pub max_combo: i32,
    #[serde(default)]
    pub date: i64,
    #[serde(default)]
    pub replay_hash: Option<String>,
    #[serde(default)]
    pub ruleset: i32,
}

impl ScoreEntry {
    /// Path to the hashed `.osr` replay file under `~/.local/share/osu/files/`, if present on disk.
    pub fn replay_path(&self) -> Option<PathBuf> {
        let hash = self.replay_hash.as_deref()?;
        let path = hashed_file(hash)?;
        path.exists().then_some(path)
    }

    /// Parse `mods` JSON (`APIMod[]`) into `Mods`.
    pub fn parsed_mods(&self) -> Mods {
        parse_api_mods_json(&self.mods, 0)
    }

    /// Parse `statistics` JSON (`Dictionary<HitResult, int>`) into `Counts`.
    pub fn counts(&self) -> Counts {
        parse_statistics_json(&self.statistics)
    }
}

#[derive(Debug, Deserialize)]
struct RawIndex {
    #[serde(default)]
    beatmaps: Vec<BeatmapEntry>,
    #[serde(default)]
    set_samples: Vec<Vec<[String; 2]>>,
    #[serde(default)]
    scores: Vec<ScoreEntry>,
}

#[derive(Debug)]
pub struct Index {
    pub beatmaps: Vec<BeatmapEntry>,
    pub set_samples: Vec<Vec<[String; 2]>>,
    pub scores: Vec<ScoreEntry>,
    by_md5: HashMap<String, usize>,
}

impl Index {
    fn from_raw(raw: RawIndex) -> Self {
        let mut by_md5 = HashMap::with_capacity(raw.beatmaps.len());
        for (i, b) in raw.beatmaps.iter().enumerate() {
            by_md5.entry(b.md5.to_ascii_lowercase()).or_insert(i);
        }
        Self {
            beatmaps: raw.beatmaps,
            set_samples: raw.set_samples,
            scores: raw.scores,
            by_md5,
        }
    }

    pub fn beatmap(&self, md5: &str) -> Option<&BeatmapEntry> {
        let idx = *self.by_md5.get(&md5.to_ascii_lowercase())?;
        self.beatmaps.get(idx)
    }

    pub fn map_files(&self, md5: &str) -> Option<MapFiles> {
        let b = self.beatmap(md5)?;
        let osu = hashed_file(&b.osu).filter(|p| p.exists())?;
        let audio = b
            .audio
            .as_deref()
            .and_then(hashed_file)
            .filter(|p| p.exists());
        let bg = b
            .bg
            .as_deref()
            .and_then(hashed_file)
            .filter(|p| p.exists());
        let lazer_samples = b
            .set
            .and_then(|idx| self.set_samples.get(idx))
            .map(|list| {
                list.iter()
                    .filter_map(|[name, hash]| {
                        let p = hashed_file(hash)?;
                        p.exists().then(|| (name.clone(), p))
                    })
                    .collect()
            })
            .unwrap_or_default();

        Some(MapFiles {
            osu,
            audio,
            bg,
            dir: None,
            lazer_samples,
        })
    }
}

static INDEX: OnceLock<Option<Index>> = OnceLock::new();

/// Lazer data directory (`~/.local/share/osu`).
pub fn lazer_dir() -> Option<PathBuf> {
    if let Some(d) = crate::settings::current().general.lazer_dir { return Some(d); }
    let home = std::env::var_os("HOME")?;
    Some(PathBuf::from(home).join(".local/share/osu"))
}

/// Resolve a lazer SHA-256 file hash to `~/.local/share/osu/files/<h[0]>/<h[0..2]>/<hash>`.
pub fn hashed_file(hash: &str) -> Option<PathBuf> {
    if hash.len() < 2 || !hash.is_ascii() {
        return None;
    }
    Some(
        lazer_dir()?
            .join("files")
            .join(&hash[0..1])
            .join(&hash[0..2])
            .join(hash),
    )
}

fn cache_path() -> Option<PathBuf> {
    let base = std::env::var_os("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".cache")))?;
    Some(base.join("clip-thing-idk").join("lazer-index.json"))
}

fn mtime(path: &Path) -> Option<SystemTime> {
    fs::metadata(path).ok()?.modified().ok()
}

fn tool_dir() -> Option<PathBuf> {
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR")).join("tools/realm-index");
    if manifest.join("realm-index.csproj").exists() {
        return Some(manifest);
    }
    let cwd = PathBuf::from("tools/realm-index");
    if cwd.join("realm-index.csproj").exists() {
        return Some(cwd);
    }
    None
}

fn dotnet_bin() -> &'static str {
    if Path::new("/run/current-system/sw/bin/dotnet").exists() {
        "/run/current-system/sw/bin/dotnet"
    } else {
        "dotnet"
    }
}

fn ensure_helper_dll(dir: &Path) -> Option<PathBuf> {
    let dll = dir.join("bin/Release/net8.0/realm-index.dll");
    let program_cs = dir.join("Program.cs");
    let csproj = dir.join("realm-index.csproj");

    let needs_build = match mtime(&dll) {
        None => true,
        Some(dll_t) => {
            mtime(&program_cs).is_some_and(|t| t > dll_t)
                || mtime(&csproj).is_some_and(|t| t > dll_t)
        }
    };

    if needs_build {
        let status = Command::new(dotnet_bin())
            .arg("build")
            .arg(dir)
            .args(["-c", "Release", "--nologo", "-v", "quiet"])
            .stdout(Stdio::null())
            .status()
            .ok()?;
        if !status.success() {
            return None;
        }
    }

    dll.exists().then_some(dll)
}

fn regenerate_cache(realm_path: &Path, cache: &Path) -> Option<()> {
    let dir = tool_dir()?;
    let dll = ensure_helper_dll(&dir)?;

    if let Some(parent) = cache.parent() {
        fs::create_dir_all(parent).ok()?;
    }

    let tmp = cache.with_extension(format!("json.tmp.{}", std::process::id()));
    let tmp_file = File::create(&tmp).ok()?;

    let status = Command::new(dotnet_bin())
        .arg(&dll)
        .arg(realm_path)
        .stdout(Stdio::from(tmp_file))
        .status();

    match status {
        Ok(s) if s.success() => {
            if fs::rename(&tmp, cache).is_ok() {
                Some(())
            } else {
                let _ = fs::remove_file(&tmp);
                None
            }
        }
        _ => {
            let _ = fs::remove_file(&tmp);
            None
        }
    }
}

fn load_index_file(path: &Path) -> Option<Index> {
    let bytes = fs::read(path).ok()?;
    let raw: RawIndex = serde_json::from_slice(&bytes).ok()?;
    Some(Index::from_raw(raw))
}

fn load_or_build_index() -> Option<Index> {
    let realm_path = lazer_dir()?.join("client.realm");
    if !realm_path.exists() {
        return None;
    }
    let cache = cache_path()?;

    let fresh = match (mtime(&cache), mtime(&realm_path)) {
        (Some(c), Some(r)) => c >= r,
        _ => false,
    };

    if fresh {
        if let Some(idx) = load_index_file(&cache) {
            return Some(idx);
        }
    }

    regenerate_cache(&realm_path, &cache)?;
    load_index_file(&cache)
}

/// Cached lazer realm index (beatmap labels/files + local scores).
pub fn index() -> Option<&'static Index> {
    INDEX.get_or_init(load_or_build_index).as_ref()
}

/// Look up a beatmap's hashed files in osu!lazer by MD5 hash.
pub fn find(md5: &str) -> Option<MapFiles> {
    index()?.map_files(md5)
}

// --- Lazer .osr score info parsing ---

#[derive(Debug, Deserialize)]
struct LegacyReplaySoloScoreInfo {
    #[serde(default)]
    mods: Vec<ApiMod>,
}

#[derive(Debug, Deserialize)]
struct ApiMod {
    acronym: String,
    #[serde(default)]
    settings: HashMap<String, serde_json::Value>,
}

/// Given the full `.osr` bytes, return lazer mods if the file carries lazer score info, else `None`.
pub fn read_score_info(osr: &[u8]) -> Option<Mods> {
    let mut pos = 0usize;

    // 1. Gamemode (u8) + version (i32)
    let _mode = read_u8(osr, &mut pos)?;
    let version = read_i32(osr, &mut pos)?;
    if version < FIRST_SCORE_INFO_VERSION {
        return None;
    }

    // 2. Beatmap MD5, player name, replay MD5
    skip_osu_string(osr, &mut pos)?;
    skip_osu_string(osr, &mut pos)?;
    skip_osu_string(osr, &mut pos)?;

    // 3. Hit counts (6 * u16 = 12), total score (i32 = 4), max combo (u16 = 2), perfect (u8 = 1)
    skip_bytes(osr, &mut pos, 12 + 4 + 2 + 1)?;

    // 4. Legacy mod bitflags (u32)
    let legacy_bits = read_u32(osr, &mut pos)?;

    // 5. Life bar string + DateTime ticks (i64 = 8)
    skip_osu_string(osr, &mut pos)?;
    skip_bytes(osr, &mut pos, 8)?;

    // 6. Compressed replay frames (i32 length + bytes)
    let _replay_data = read_byte_array(osr, &mut pos)?;

    // 7. Online score ID (i64 for version >= 20140721, which holds since version >= 30000001)
    skip_bytes(osr, &mut pos, 8)?;

    // 8. Compressed LegacyReplaySoloScoreInfo JSON (i32 length + LZMA bytes)
    let compressed_info = read_byte_array(osr, &mut pos)?;
    if compressed_info.is_empty() {
        return None;
    }

    let json_bytes = decompress_lzma(compressed_info)?;
    let info: LegacyReplaySoloScoreInfo = serde_json::from_slice(&json_bytes).ok()?;
    Some(api_mods_to_mods(&info.mods, legacy_bits))
}

fn decompress_lzma(data: &[u8]) -> Option<Vec<u8>> {
    // 13-byte LZMA Alone header (5-byte props + 8-byte uncompressed size)
    if data.len() < 13 {
        return None;
    }
    let stream = xz2::stream::Stream::new_lzma_decoder(u64::MAX).ok()?;
    let mut decoder = xz2::read::XzDecoder::new_stream(data, stream);
    let mut out = Vec::new();
    decoder.read_to_end(&mut out).ok()?;
    Some(out)
}

fn parse_api_mods_json(json: &str, legacy_bits: u32) -> Mods {
    if json.trim().is_empty() {
        return Mods {
            bits: legacy_bits,
            acronyms: Vec::new(),
            rate: 1.0,
        };
    }
    let mods: Vec<ApiMod> = serde_json::from_str(json).unwrap_or_default();
    api_mods_to_mods(&mods, legacy_bits)
}

fn api_mods_to_mods(api_mods: &[ApiMod], legacy_bits: u32) -> Mods {
    let mut bits = legacy_bits;
    let mut acronyms = Vec::with_capacity(api_mods.len());
    let mut rate = 1.0_f64;

    for m in api_mods {
        let acr = m.acronym.trim();
        if acr.is_empty() {
            continue;
        }
        acronyms.push(acr.to_string());

        let upper = acr.to_ascii_uppercase();
        bits |= acronym_to_legacy_bit(&upper);

        let speed_setting = m.settings.get("speed_change").and_then(|v| v.as_f64());

        match upper.as_str() {
            "DT" | "NC" => {
                rate *= speed_setting.unwrap_or(1.5);
            }
            "HT" | "DC" => {
                rate *= speed_setting.unwrap_or(0.75);
            }
            "WU" => {
                if let Some(s) = speed_setting {
                    rate *= s;
                } else {
                    let init = m
                        .settings
                        .get("initial_rate")
                        .and_then(|v| v.as_f64())
                        .unwrap_or(1.0);
                    let fin = m
                        .settings
                        .get("final_rate")
                        .and_then(|v| v.as_f64())
                        .unwrap_or(1.5);
                    rate *= 0.5 * (init + fin);
                }
            }
            "WD" => {
                if let Some(s) = speed_setting {
                    rate *= s;
                } else {
                    let init = m
                        .settings
                        .get("initial_rate")
                        .and_then(|v| v.as_f64())
                        .unwrap_or(1.0);
                    let fin = m
                        .settings
                        .get("final_rate")
                        .and_then(|v| v.as_f64())
                        .unwrap_or(0.75);
                    rate *= 0.5 * (init + fin);
                }
            }
            _ => {
                if let Some(s) = speed_setting {
                    if s.is_finite() && s > 0.0 {
                        rate *= s;
                    }
                }
            }
        }
    }

    if !rate.is_finite() || rate <= 0.0 {
        rate = 1.0;
    }

    Mods {
        bits,
        acronyms,
        rate,
    }
}

fn acronym_to_legacy_bit(upper: &str) -> u32 {
    match upper {
        "NF" => 1 << 0,
        "EZ" => 1 << 1,
        "TD" => 1 << 2,
        "HD" => 1 << 3,
        "HR" => 1 << 4,
        "SD" => 1 << 5,
        "DT" => 1 << 6,
        "RX" => 1 << 7,
        "HT" => 1 << 8,
        "NC" => (1 << 9) | (1 << 6),
        "FL" => 1 << 10,
        "AT" => 1 << 11,
        "SO" => 1 << 12,
        "AP" => 1 << 13,
        "PF" => (1 << 14) | (1 << 5),
        "MR" => 1 << 30,
        _ => 0,
    }
}

fn parse_statistics_json(json: &str) -> Counts {
    let map: HashMap<String, u32> = serde_json::from_str(json).unwrap_or_default();
    Counts {
        n300: *map.get("great").unwrap_or(&0),
        n100: *map.get("ok").unwrap_or(&0),
        n50: *map.get("meh").unwrap_or(&0),
        geki: *map.get("perfect").unwrap_or(&0),
        katu: *map.get("good").unwrap_or(&0),
        miss: *map.get("miss").unwrap_or(&0),
    }
}

// --- Minimal binary reader helpers for .osr ---

fn read_u8(buf: &[u8], pos: &mut usize) -> Option<u8> {
    let b = *buf.get(*pos)?;
    *pos += 1;
    Some(b)
}

fn read_i32(buf: &[u8], pos: &mut usize) -> Option<i32> {
    let bytes: [u8; 4] = buf.get(*pos..pos.checked_add(4)?)?.try_into().ok()?;
    *pos += 4;
    Some(i32::from_le_bytes(bytes))
}

fn read_u32(buf: &[u8], pos: &mut usize) -> Option<u32> {
    let bytes: [u8; 4] = buf.get(*pos..pos.checked_add(4)?)?.try_into().ok()?;
    *pos += 4;
    Some(u32::from_le_bytes(bytes))
}

fn skip_bytes(buf: &[u8], pos: &mut usize, n: usize) -> Option<()> {
    let end = pos.checked_add(n)?;
    if end > buf.len() {
        return None;
    }
    *pos = end;
    Some(())
}

fn read_uleb128(buf: &[u8], pos: &mut usize) -> Option<usize> {
    let mut result = 0usize;
    let mut shift = 0u32;
    loop {
        let b = read_u8(buf, pos)?;
        result |= ((b & 0x7f) as usize).checked_shl(shift)?;
        if (b & 0x80) == 0 {
            return Some(result);
        }
        shift += 7;
        if shift >= 35 {
            return None;
        }
    }
}

fn skip_osu_string(buf: &[u8], pos: &mut usize) -> Option<()> {
    match read_u8(buf, pos)? {
        0x00 => Some(()),
        0x0b => {
            let len = read_uleb128(buf, pos)?;
            skip_bytes(buf, pos, len)
        }
        _ => None,
    }
}

fn read_byte_array<'a>(buf: &'a [u8], pos: &mut usize) -> Option<&'a [u8]> {
    let len = read_i32(buf, pos)?;
    if len < 0 {
        return Some(&[]);
    }
    let len = len as usize;
    let end = pos.checked_add(len)?;
    let slice = buf.get(*pos..end)?;
    *pos = end;
    Some(slice)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn write_osu_string(out: &mut Vec<u8>, s: &str) {
        if s.is_empty() {
            out.push(0x00);
            return;
        }
        out.push(0x0b);
        let mut n = s.len();
        loop {
            let mut b = (n & 0x7f) as u8;
            n >>= 7;
            if n != 0 {
                b |= 0x80;
            }
            out.push(b);
            if n == 0 {
                break;
            }
        }
        out.extend_from_slice(s.as_bytes());
    }

    fn compress_lzma_alone(data: &[u8]) -> Vec<u8> {
        let opts = xz2::stream::LzmaOptions::new_preset(6).unwrap();
        let stream = xz2::stream::Stream::new_lzma_encoder(&opts).unwrap();
        let mut enc = xz2::write::XzEncoder::new_stream(Vec::new(), stream);
        enc.write_all(data).unwrap();
        enc.finish().unwrap()
    }

    fn make_fake_osr(version: i32, legacy_bits: u32, score_info_json: Option<&str>) -> Vec<u8> {
        let mut out = Vec::new();
        out.push(0u8); // mode = osu!standard
        out.extend_from_slice(&version.to_le_bytes());
        write_osu_string(&mut out, "0123456789abcdef0123456789abcdef");
        write_osu_string(&mut out, "Tester");
        write_osu_string(&mut out, "fedcba9876543210fedcba9876543210");
        out.extend_from_slice(&[0u8; 12 + 4 + 2 + 1]); // counts, score, combo, perfect
        out.extend_from_slice(&legacy_bits.to_le_bytes());
        write_osu_string(&mut out, ""); // life bar
        out.extend_from_slice(&0i64.to_le_bytes()); // ticks
        out.extend_from_slice(&0i32.to_le_bytes()); // empty replay data
        out.extend_from_slice(&(-1i64).to_le_bytes()); // online score id
        if let Some(json) = score_info_json {
            let lzma = compress_lzma_alone(json.as_bytes());
            out.extend_from_slice(&(lzma.len() as i32).to_le_bytes());
            out.extend_from_slice(&lzma);
        }
        out
    }

    #[test]
    fn read_score_info_binary_roundtrip() {
        // Stable version returns None even if trailing bytes exist
        let stable = make_fake_osr(20210203, 64, Some(r#"{"mods":[{"acronym":"DT"}]}"#));
        assert!(read_score_info(&stable).is_none());

        // Lazer with custom DT speed_change + HD
        let lazer = make_fake_osr(
            30_000_019,
            8 | 64,
            Some(r#"{"online_id":1,"mods":[{"acronym":"HD"},{"acronym":"DT","settings":{"speed_change":1.35}}]}"#),
        );
        let mods = read_score_info(&lazer).expect("lazer score info parsed");
        assert_eq!(mods.acronyms, vec!["HD", "DT"]);
        assert!((mods.rate - 1.35).abs() < 1e-9);
        assert_eq!(mods.bits, 8 | 64);

        // Lazer NoMod still returns Some with rate 1.0
        let nomod = make_fake_osr(30_000_019, 0, Some(r#"{"mods":[]}"#));
        let mods = read_score_info(&nomod).expect("lazer nomod parsed");
        assert!(mods.acronyms.is_empty());
        assert!((mods.rate - 1.0).abs() < 1e-9);
    }

    #[test]
    fn api_mods_rate_and_acronyms() {
        let m = parse_api_mods_json(
            r#"[{"acronym":"HD"},{"acronym":"DT","settings":{"speed_change":1.25}}]"#,
            0,
        );
        assert_eq!(m.acronyms, vec!["HD", "DT"]);
        assert!((m.rate - 1.25).abs() < 1e-9);
        assert!(m.bits & (1 << 3) != 0); // HD
        assert!(m.bits & (1 << 6) != 0); // DT

        let default_dt = parse_api_mods_json(r#"[{"acronym":"DT"}]"#, 0);
        assert!((default_dt.rate - 1.5).abs() < 1e-9);

        let default_ht = parse_api_mods_json(r#"[{"acronym":"DC"}]"#, 0);
        assert!((default_ht.rate - 0.75).abs() < 1e-9);

        let custom_ht = parse_api_mods_json(
            r#"[{"acronym":"HT","settings":{"speed_change":0.85}}]"#,
            0,
        );
        assert!((custom_ht.rate - 0.85).abs() < 1e-9);

        let wu = parse_api_mods_json(
            r#"[{"acronym":"WU","settings":{"initial_rate":1.0,"final_rate":1.4}}]"#,
            0,
        );
        assert!((wu.rate - 1.2).abs() < 1e-9);

        let nomod = parse_api_mods_json("[]", 0);
        assert!(nomod.acronyms.is_empty());
        assert!((nomod.rate - 1.0).abs() < 1e-9);
    }

    #[test]
    fn stable_replay_returns_none() {
        let home = std::env::var("HOME").unwrap();
        let dir = PathBuf::from(home).join("replay");
        let osr_path = fs::read_dir(&dir)
            .ok()
            .and_then(|mut rd| {
                rd.find_map(|e| {
                    let p = e.ok()?.path();
                    (p.extension().and_then(|s| s.to_str()) == Some("osr")).then_some(p)
                })
            });
        let Some(osr_path) = osr_path else {
            return;
        };
        let bytes = fs::read(&osr_path).expect("read stable replay");
        assert!(
            read_score_info(&bytes).is_none(),
            "stable replay {} should return None",
            osr_path.display()
        );
    }

    #[test]
    #[ignore = "requires local ~/.local/share/osu/client.realm and exported lazer .osr"]
    fn real_lazer_export_and_realm_lookup() {
        let exports = lazer_dir().expect("HOME").join("exports");
        let osr_path = fs::read_dir(&exports)
            .expect("read exports dir")
            .filter_map(|e| e.ok().map(|e| e.path()))
            .find(|p| p.extension().and_then(|s| s.to_str()) == Some("osr"))
            .expect("at least one .osr in ~/.local/share/osu/exports/");

        let bytes = fs::read(&osr_path).expect("read lazer .osr");
        let mods = read_score_info(&bytes).expect("lazer export should have score info");
        eprintln!("lazer export: {} -> mods={:?}", osr_path.display(), mods);
        assert!(mods.rate > 0.0);

        // Extract beatmap MD5 from the .osr header
        let mut pos = 5; // skip mode (1) + version (4)
        assert_eq!(bytes[pos], 0x0b);
        pos += 1;
        let len = read_uleb128(&bytes, &mut pos).unwrap();
        let md5 = std::str::from_utf8(&bytes[pos..pos + len]).unwrap();
        eprintln!("beatmap md5={md5}");

        let files = find(md5).expect("beatmap should be found in lazer realm index");
        eprintln!(
            "found osu={} audio={:?} bg={:?} samples={}",
            files.osu.display(),
            files.audio,
            files.bg,
            files.lazer_samples.len()
        );
        assert!(files.osu.exists(), ".osu file should exist on disk");
        assert!(files.dir.is_none());
        let osu_head = fs::read_to_string(&files.osu).expect("read .osu");
        assert!(osu_head.contains("osu file format"), ".osu header valid");

        let idx = index().expect("lazer index loaded");
        assert!(!idx.beatmaps.is_empty());
        assert!(!idx.scores.is_empty());

        // Check a beatmap that has hitsound samples
        if let Some(b_with_samples) = idx.beatmaps.iter().find(|b| b.set.is_some()) {
            let mf = find(&b_with_samples.md5).expect("map with samples found");
            assert!(!mf.lazer_samples.is_empty());
            assert!(mf.lazer_samples.iter().all(|(_, p)| p.exists()));
            eprintln!(
                "sample map: {} -> {} hitsound samples",
                b_with_samples.label(),
                mf.lazer_samples.len()
            );
        }

        // Check a lazer score with custom rate-adjust mod in its stored .osr file
        if let Some(sc) = idx
            .scores
            .iter()
            .find(|s| s.mods.contains("speed_change") && s.replay_path().is_some())
        {
            let rp = sc.replay_path().unwrap();
            let rbytes = fs::read(&rp).expect("read stored lazer .osr");
            let from_osr = read_score_info(&rbytes).expect("stored lazer .osr score info");
            let from_realm = sc.parsed_mods();
            eprintln!(
                "rate-mod score: user={} from_osr={:?} from_realm={:?}",
                sc.user, from_osr, from_realm
            );
            assert!((from_osr.rate - from_realm.rate).abs() < 1e-6);
            assert_eq!(from_osr.acronyms, from_realm.acronyms);
        }
    }
}
