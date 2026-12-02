//! Stable lookup through osu!.db. Owner: lead.
//! osu!.db is ~200 MB, so the md5 -> (folder, .osu, audio) index is cached as TSV, keyed by osu!.db mtime.
use super::MapFiles;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// The osu!stable install: Settings > General override, then `CLIP_STABLE_DIR`, else the first of the known installs that exists.
pub fn stable_dir() -> PathBuf {
    if let Some(d) = crate::settings::current().general.stable_dir { return d; }
    if let Some(d) = std::env::var_os("CLIP_STABLE_DIR") { return PathBuf::from(d); }
    ["/mnt/useless/osu!", "/mnt/useful/osu! 2015"].iter().map(PathBuf::from)
        .find(|d| d.join("osu!.db").exists()).unwrap_or_else(|| PathBuf::from("/mnt/useless/osu!"))
}

#[derive(Clone, Debug)]
pub struct Entry {
    pub folder: String,
    pub file: String,
    pub audio: String,
    pub label: String,
}

fn cache_path() -> PathBuf {
    PathBuf::from(std::env::var("HOME").unwrap_or_default()).join(".cache/clip-thing-idk/stable-index.tsv")
}

fn build() -> HashMap<String, Entry> {
    let db = stable_dir().join("osu!.db");
    let Ok(meta) = std::fs::metadata(&db) else { return HashMap::new() };
    let stamp_t = meta.modified().ok().and_then(|m| m.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs()).unwrap_or(0);
    let stamp = format!("{stamp_t} {}", db.display());
    let cache = cache_path();
    if let Ok(text) = std::fs::read_to_string(&cache) {
        let mut lines = text.lines();
        if lines.next() == Some(&stamp.to_string()) {
            return lines.filter_map(|l| {
                let mut it = l.split('\t');
                let md5 = it.next()?.to_string();
                Some((md5, Entry { folder: it.next()?.into(), file: it.next()?.into(), audio: it.next()?.into(), label: it.next()?.into() }))
            }).collect();
        }
    }
    // osu-db 0.3 can't read 2025+ osu!.db (f32 star ratings); library has a parser that can.
    let Ok(list) = crate::library::parse_osu_db(&db) else { return HashMap::new() };
    let mut out = HashMap::new();
    let mut text = format!("{stamp}\n");
    let clean = |s: &str| s.replace(['\t', '\n'], " ");
    for b in list {
        let md5 = b.md5;
        let e = Entry { folder: clean(&b.folder_name), file: clean(&b.file_name), audio: String::new(), label: clean(&b.label) };
        text += &format!("{md5}\t{}\t{}\t{}\t{}\n", e.folder, e.file, e.audio, e.label);
        out.insert(md5, e);
    }
    let _ = std::fs::create_dir_all(cache.parent().unwrap());
    let _ = std::fs::write(&cache, text);
    out
}

pub fn index() -> &'static HashMap<String, Entry> {
    static IDX: OnceLock<HashMap<String, Entry>> = OnceLock::new();
    IDX.get_or_init(build)
}

pub fn find(md5: &str) -> Option<MapFiles> {
    let e = index().get(md5)?;
    let dir = stable_dir().join("Songs").join(&e.folder);
    let osu = dir.join(&e.file);
    if !osu.exists() { return None; }
    // audio + bg are filled from the .osu by Map::load (dir is set).
    Some(MapFiles { osu, audio: None, bg: None, dir: Some(dir), lazer_samples: vec![] })
}

