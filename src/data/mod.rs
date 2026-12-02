//! Replay + map loading. Owner: lead (Opus). `lazer.rs` owner: lazer agent.
pub mod lazer;
pub mod map;
pub mod replay;
pub mod stable;

pub use map::{HitObject, Kind, Map, MapFiles, Slider, SliderTick, TickKind, Hitsound};
pub use replay::{Counts, Frame, Mods, Replay};

/// Find the map files for a replay's map MD5: stable osu!.db first, then the lazer index.
pub fn find_map(md5: &str) -> Option<MapFiles> {
    stable::find(md5).or_else(|| lazer::find(md5))
}

#[cfg(test)]
mod tests {
    /// Load replays from ~/replay, find + load their maps. Run: cargo test load_real -- --ignored --nocapture
    #[test]
    #[ignore]
    fn load_real() {
        let dir = std::path::PathBuf::from(std::env::var("HOME").unwrap()).join("replay");
        let (mut ok, mut nomap, mut fail) = (0, 0, 0);
        for e in std::fs::read_dir(dir).unwrap().flatten().take(60) {
            let r = match super::Replay::load(&e.path()) { Ok(r) => r, Err(err) => { println!("REPLAY FAIL {err}"); fail += 1; continue } };
            if r.mode != 0 { continue; }
            let Some(files) = super::find_map(&r.map_md5) else { nomap += 1; continue };
            match super::Map::load(files, &r.mods) {
                Ok(m) => { ok += 1; println!("{} {} [{}] {} {} objs {:.2}* frames {} audio {:?}", r.player, m.title, m.version, r.mods.label(), m.objects.len(), m.stars, r.frames.len(), m.files.audio.as_ref().map(|a| a.exists())); }
                Err(err) => { fail += 1; println!("MAP FAIL {err}"); }
            }
        }
        println!("ok {ok} nomap {nomap} fail {fail}");
        assert!(ok > 0);
    }
}
