//! Audio: decode map audio (ffmpeg), apply rate, mix hitsounds, preview playback (cpal).
//! Owner: audio/export agent.
use crate::data::map::TimingPoint;
use crate::data::{Hitsound, Kind, Map};
use crate::sim::{EventKind, Judgement, SimResult};
use anyhow::{Context, bail};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, OutputCallbackInfo, SampleFormat, SizedSample, Stream, StreamConfig};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

pub const SAMPLE_RATE: u32 = 48000;

/// Interleaved stereo f32 at SAMPLE_RATE, in VIDEO time (rate already applied).
#[derive(Clone, Debug, Default)]
pub struct Track {
    pub samples: Vec<f32>,
}

impl Track {
    pub fn duration_ms(&self) -> f64 {
        self.samples.len() as f64 / 2.0 / SAMPLE_RATE as f64 * 1000.0
    }

    /// Copy of [from_ms, to_ms) in video time (zero-padded outside).
    pub fn slice(&self, from_ms: f64, to_ms: f64) -> Track {
        if to_ms <= from_ms {
            return Track::default();
        }
        let s = |ms: f64| ((ms / 1000.0 * SAMPLE_RATE as f64).round() as i64) * 2;
        let (a, b) = (s(from_ms), s(to_ms));
        let samples = (a..b)
            .map(|i| {
                if i >= 0 && (i as usize) < self.samples.len() {
                    self.samples[i as usize]
                } else {
                    0.0
                }
            })
            .collect();
        Track { samples }
    }

    /// Apply linear fade-in and fade-out (in ms) in place.
    pub fn apply_fade(&mut self, fade_in_ms: f64, fade_out_ms: f64) {
        let total_frames = self.samples.len() / 2;
        if total_frames == 0 {
            return;
        }
        let in_frames = ((fade_in_ms.max(0.0) / 1000.0 * SAMPLE_RATE as f64).round() as usize)
            .min(total_frames);
        for f in 0..in_frames {
            let g = f as f32 / in_frames as f32;
            self.samples[f * 2] *= g;
            self.samples[f * 2 + 1] *= g;
        }
        let out_frames = ((fade_out_ms.max(0.0) / 1000.0 * SAMPLE_RATE as f64).round() as usize)
            .min(total_frames);
        let start = total_frames - out_frames;
        for i in 0..out_frames {
            let g = (out_frames - i) as f32 / out_frames as f32;
            let f = start + i;
            self.samples[f * 2] *= g;
            self.samples[f * 2 + 1] *= g;
        }
    }
}

/// Map audio + hitsounds of the given player(s), in video time (map_ms / map.rate).
/// Map time 0 = track sample 0.
///
/// Rate adjustment defaults to pitch-preserving (`atempo`, matching DT/HT). Use
/// [`build_track_pitched`] with `pitch = true` for Nightcore/Daycore (`asetrate`-style pitch shift).
///
/// In 1v1 (`sims.len() >= 2`), player 0 plays at full `hitsound_vol` (slightly panned left) and
/// subsequent players play at `0.55 * hitsound_vol` (slightly panned right) so both plays remain
/// audible without muddying the mix.
pub fn build_track(
    map: &Map,
    sims: &[&SimResult],
    music_vol: f32,
    hitsound_vol: f32,
) -> anyhow::Result<Track> {
    build_track_with_options(map, sims, music_vol, hitsound_vol, false, None)
}

/// Same as [`build_track`], with explicit control over pitch shifting (true for NC/DC).
pub fn build_track_pitched(
    map: &Map,
    sims: &[&SimResult],
    music_vol: f32,
    hitsound_vol: f32,
    pitch: bool,
) -> anyhow::Result<Track> {
    build_track_with_options(map, sims, music_vol, hitsound_vol, pitch, None)
}

/// Full track builder supporting pitch shift (NC/DC) and an optional user skin folder for hitsounds.
pub fn build_track_with_options(
    map: &Map,
    sims: &[&SimResult],
    music_vol: f32,
    hitsound_vol: f32,
    pitch: bool,
    skin_dir: Option<&Path>,
) -> anyhow::Result<Track> {
    let rate = if map.rate.is_finite() && map.rate > 0.01 {
        map.rate
    } else {
        1.0
    };

    let mut mix: Vec<f32> = if music_vol > 0.0 {
        if let Some(audio_path) = map.files.audio.as_deref() {
            if audio_path.exists() {
                let mut pcm = decode_audio_ffmpeg(audio_path, rate, pitch)?;
                if (music_vol - 1.0).abs() > 1e-6 {
                    for s in &mut pcm {
                        *s *= music_vol;
                    }
                }
                pcm
            } else {
                Vec::new()
            }
        } else {
            Vec::new()
        }
    } else {
        Vec::new()
    };

    if hitsound_vol > 0.0 && !sims.is_empty() {
        let cfg = crate::settings::current().audio;
        let mut bank = SampleBank::new(&map.files, skin_dir);
        let multi = sims.len() >= 2;

        for (player_idx, sim) in sims.iter().enumerate() {
            let player_gain = if player_idx == 0 {
                hitsound_vol
            } else {
                hitsound_vol * 0.55
            };
            // Subtle stereo separation in 1v1; centered in solo.
            let (pan_l, pan_r) = if !multi {
                (1.0_f32, 1.0_f32)
            } else if player_idx == 0 {
                (1.0, 0.75)
            } else {
                (0.75, 1.0)
            };

            for ev in &sim.events {
                let Some(obj) = map.objects.get(ev.obj) else {
                    continue;
                };
                let tp = active_timing_point(&map.timing, ev.t);
                let resolved = match ev.kind {
                    EventKind::Object(j) if j != Judgement::Miss => {
                        // Sliders emit SliderHead / SliderRepeat / SliderTail for their edges;
                        // skip Object(_) on sliders to avoid double-triggering.
                        if matches!(obj.kind, Kind::Slider(_)) {
                            continue;
                        }
                        resolve_hitsound(obj.sound, tp)
                    }
                    EventKind::SliderHead(true) => {
                        let hs = match &obj.kind {
                            Kind::Slider(sl) => sl.edge_sounds.first().copied().unwrap_or(obj.sound),
                            _ => obj.sound,
                        };
                        resolve_hitsound(hs, tp)
                    }
                    EventKind::SliderRepeat(true) => {
                        let hs = match &obj.kind {
                            Kind::Slider(sl) => {
                                let max_repeat = sl.spans.saturating_sub(1).max(1) as f64;
                                let edge_idx = if sl.span_dur > 0.0 {
                                    ((ev.t - obj.start) / sl.span_dur)
                                        .round()
                                        .clamp(1.0, max_repeat) as usize
                                } else {
                                    1
                                };
                                sl.edge_sounds.get(edge_idx).copied().unwrap_or(obj.sound)
                            }
                            _ => obj.sound,
                        };
                        resolve_hitsound(hs, tp)
                    }
                    EventKind::SliderTail(true) => {
                        let hs = match &obj.kind {
                            Kind::Slider(sl) => sl.edge_sounds.last().copied().unwrap_or(obj.sound),
                            _ => obj.sound,
                        };
                        resolve_hitsound(hs, tp)
                    }
                    EventKind::SliderTick(true) => {
                        vec![resolve_slider_tick(tp)]
                    }
                    _ => continue,
                };

                let video_ms = ev.t / rate + cfg.hitsound_offset_ms;
                let start_frame = (video_ms / 1000.0 * SAMPLE_RATE as f64).round() as i64;

                for mut sample in resolved {
                    // Index 0 = skin/fallback only (find_file skips map samples).
                    if cfg.ignore_beatmap_samples { sample.index = 0; }
                    if cfg.ignore_beatmap_volume { sample.volume = 1.0; }
                    let gain = sample.volume * player_gain;
                    if gain <= 1e-5 {
                        continue;
                    }
                    let buf = bank.get(&sample);
                    if buf.is_empty() {
                        continue;
                    }
                    mix_stereo(&mut mix, buf, start_frame, gain * pan_l, gain * pan_r);
                }
            }
        }
    }

    soft_limit_track(&mut mix);
    Ok(Track { samples: mix })
}

/// Build an ffmpeg `-af` filter string for playback rate adjustment.
fn rate_audio_filter(rate: f64, pitch: bool) -> Option<String> {
    if (rate - 1.0).abs() <= 1e-4 {
        return None;
    }
    if pitch {
        // Resample to SAMPLE_RATE first so asetrate scales deterministically regardless of input rate.
        let target_sr = (SAMPLE_RATE as f64 * rate).max(1000.0);
        Some(format!(
            "aresample={SAMPLE_RATE},asetrate={target_sr:.3},aresample={SAMPLE_RATE}"
        ))
    } else {
        // Chain atempo filters in [0.5, 2.0] for broad ffmpeg compatibility.
        let mut r = rate;
        let mut parts = Vec::new();
        while r > 2.0 {
            parts.push("atempo=2.0".to_string());
            r /= 2.0;
        }
        while r < 0.5 {
            parts.push("atempo=0.5".to_string());
            r /= 0.5;
        }
        parts.push(format!("atempo={r:.6}"));
        Some(parts.join(","))
    }
}

/// Decode any audio file supported by ffmpeg into interleaved stereo f32 @ SAMPLE_RATE.
fn decode_audio_ffmpeg(path: &Path, rate: f64, pitch: bool) -> anyhow::Result<Vec<f32>> {
    let mut cmd = Command::new("ffmpeg");
    cmd.args(["-hide_banner", "-loglevel", "error", "-i"])
        .arg(path);
    if let Some(af) = rate_audio_filter(rate, pitch) {
        cmd.args(["-af", &af]);
    }
    cmd.args([
        "-vn",
        "-f",
        "f32le",
        "-ac",
        "2",
        "-ar",
        &SAMPLE_RATE.to_string(),
        "-",
    ])
    .stdin(Stdio::null())
    .stdout(Stdio::piped())
    .stderr(Stdio::piped());

    let out = cmd
        .output()
        .with_context(|| format!("failed to spawn ffmpeg to decode {}", path.display()))?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        bail!(
            "ffmpeg failed decoding {} ({}): {}",
            path.display(),
            out.status,
            err.trim()
        );
    }

    let sample_count = (out.stdout.len() / 4) & !1; // even count for stereo pairs
    let mut pcm = Vec::with_capacity(sample_count);
    for chunk in out.stdout[..sample_count * 4].chunks_exact(4) {
        let s = f32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
        pcm.push(if s.is_finite() { s } else { 0.0 });
    }
    Ok(pcm)
}

fn mix_stereo(dst: &mut Vec<f32>, src: &[f32], start_frame: i64, gain_l: f32, gain_r: f32) {
    let src_frames = src.len() / 2;
    if src_frames == 0 {
        return;
    }
    let end_frame = start_frame + src_frames as i64;
    if end_frame <= 0 {
        return;
    }
    let needed_samples = (end_frame as usize) * 2;
    if dst.len() < needed_samples {
        dst.resize(needed_samples, 0.0);
    }
    let first_src = if start_frame < 0 {
        (-start_frame) as usize
    } else {
        0
    };
    for sf in first_src..src_frames {
        let df = (start_frame + sf as i64) as usize;
        dst[df * 2] += src[sf * 2] * gain_l;
        dst[df * 2 + 1] += src[sf * 2 + 1] * gain_r;
    }
}

/// Prevent clipping via mild peak attenuation (if very hot) + smooth tanh soft-limiter above 0.85.
fn soft_limit_track(samples: &mut [f32]) {
    let peak = samples
        .iter()
        .fold(0.0_f32, |acc, &s| acc.max(s.abs()));
    if peak <= 0.85 {
        return;
    }
    let pre_gain = if peak > 1.35 { 1.35 / peak } else { 1.0 };
    const THRESH: f32 = 0.85;
    const KNEE: f32 = 0.14; // asymptotically approaches 0.99
    for s in samples.iter_mut() {
        let x = *s * pre_gain;
        let ax = x.abs();
        if ax > THRESH {
            let excess = (ax - THRESH) / KNEE;
            *s = x.signum() * (THRESH + KNEE * excess.tanh());
        } else {
            *s = x;
        }
    }
}

/// osu! sample set name (`1 => normal`, `2 => soft`, `3 => drum`).
pub fn sample_set_name(set: u8) -> &'static str {
    match set {
        2 => "soft",
        3 => "drum",
        _ => "normal",
    }
}

/// osu! sample filename stem (without extension), e.g. `normal-hitnormal` or `soft-hitwhistle2`.
pub fn sample_filename_stem(sample_set: u8, sound: &str, index: u32) -> String {
    let set = sample_set_name(sample_set);
    if index >= 2 {
        format!("{set}-{sound}{index}")
    } else {
        format!("{set}-{sound}")
    }
}

/// Active timing point at map time `t` (last point with `time <= t`, else first point).
pub fn active_timing_point(timing: &[TimingPoint], t: f64) -> Option<TimingPoint> {
    if timing.is_empty() {
        return None;
    }
    let idx = timing.partition_point(|tp| tp.time <= t);
    if idx == 0 {
        Some(timing[0])
    } else {
        Some(timing[idx - 1])
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ResolvedSample {
    /// 1 = normal, 2 = soft, 3 = drum.
    pub sample_set: u8,
    /// "hitnormal", "hitwhistle", "hitfinish", "hitclap", or "slidertick".
    pub sound: &'static str,
    /// Custom sample index (0 = default/skin, 1 = map custom no suffix, >=2 = map custom with suffix).
    pub index: u32,
    /// 0.0..=1.0
    pub volume: f32,
}

impl ResolvedSample {
    pub fn stem(&self) -> String {
        sample_filename_stem(self.sample_set, self.sound, self.index)
    }
}

/// Resolve an object or slider-edge `Hitsound` against the active timing point.
pub fn resolve_hitsound(hs: Hitsound, tp: Option<TimingPoint>) -> Vec<ResolvedSample> {
    let tp_set = tp.map(|p| p.sample_set).filter(|&s| s != 0).unwrap_or(1);
    let base_set = if hs.sample_set != 0 {
        hs.sample_set
    } else {
        tp_set
    };
    let add_set = if hs.addition_set != 0 {
        hs.addition_set
    } else {
        base_set
    };
    let index = if hs.index != 0 {
        hs.index
    } else {
        tp.map(|p| p.sample_index).unwrap_or(0)
    };
    let vol_u8 = if hs.volume != 0 {
        hs.volume
    } else {
        tp.map(|p| p.volume).filter(|&v| v != 0).unwrap_or(100)
    };
    let volume = (vol_u8 as f32 / 100.0).clamp(0.0, 1.0);

    let mut out = Vec::with_capacity(4);
    // In osu!, hitnormal always plays using base_set.
    out.push(ResolvedSample {
        sample_set: base_set,
        sound: "hitnormal",
        index,
        volume,
    });
    if hs.additions & 2 != 0 {
        out.push(ResolvedSample {
            sample_set: add_set,
            sound: "hitwhistle",
            index,
            volume,
        });
    }
    if hs.additions & 4 != 0 {
        out.push(ResolvedSample {
            sample_set: add_set,
            sound: "hitfinish",
            index,
            volume,
        });
    }
    if hs.additions & 8 != 0 {
        out.push(ResolvedSample {
            sample_set: add_set,
            sound: "hitclap",
            index,
            volume,
        });
    }
    out
}

pub fn resolve_slider_tick(tp: Option<TimingPoint>) -> ResolvedSample {
    let sample_set = tp.map(|p| p.sample_set).filter(|&s| s != 0).unwrap_or(1);
    let index = tp.map(|p| p.sample_index).unwrap_or(0);
    let vol_u8 = tp.map(|p| p.volume).filter(|&v| v != 0).unwrap_or(100);
    ResolvedSample {
        sample_set,
        sound: "slidertick",
        index,
        volume: (vol_u8 as f32 / 100.0).clamp(0.0, 1.0),
    }
}

/// Case-insensitive lookup + decoded sample cache for map custom samples, skin samples, and
/// synthesized built-in fallbacks.
struct SampleBank {
    /// Lowercase filename -> path for map custom samples (stable dir or lazer_samples).
    map_files: HashMap<String, PathBuf>,
    /// Lowercase filename -> path for user skin folder (if any).
    skin_files: HashMap<String, PathBuf>,
    /// Decoded file cache (empty vec allowed for intentionally silent custom wavs).
    file_cache: HashMap<PathBuf, Vec<f32>>,
    /// Synthesized built-in fallback cache keyed by `(sample_set, sound)`.
    synth_cache: HashMap<(u8, &'static str), Vec<f32>>,
}

impl SampleBank {
    fn new(files: &crate::data::MapFiles, skin_dir: Option<&Path>) -> Self {
        let mut map_files = HashMap::new();
        if let Some(dir) = &files.dir {
            index_audio_dir(dir, &mut map_files);
        }
        for (name, path) in &files.lazer_samples {
            // Keep bare filename lowercase for lookup.
            let key = Path::new(name)
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or(name)
                .to_ascii_lowercase();
            map_files.insert(key, path.clone());
        }

        let mut skin_files = HashMap::new();
        if let Some(dir) = skin_dir {
            index_audio_dir(dir, &mut skin_files);
        }

        Self {
            map_files,
            skin_files,
            file_cache: HashMap::new(),
            synth_cache: HashMap::new(),
        }
    }

    /// Find the sample file path (if any) matching a `ResolvedSample`.
    fn find_file(&self, sample: &ResolvedSample) -> Option<PathBuf> {
        // Custom index >= 1 checks beatmap samples first.
        if sample.index >= 1 {
            let stem = sample.stem().to_ascii_lowercase();
            if let Some(p) = lookup_stem(&self.map_files, &stem) {
                return Some(p.clone());
            }
        }
        // Then check user skin (unindexed default name).
        if !self.skin_files.is_empty() {
            let base = format!(
                "{}-{}",
                sample_set_name(sample.sample_set),
                sample.sound
            );
            if let Some(p) = lookup_stem(&self.skin_files, &base) {
                return Some(p.clone());
            }
        }
        None
    }

    fn get(&mut self, sample: &ResolvedSample) -> &[f32] {
        if let Some(path) = self.find_file(sample) {
            if !self.file_cache.contains_key(&path) {
                if let Ok(pcm) = decode_audio_ffmpeg(&path, 1.0, false) {
                    self.file_cache.insert(path.clone(), pcm);
                }
            }
            if let Some(pcm) = self.file_cache.get(&path) {
                return pcm.as_slice();
            }
        }
        let key = (sample.sample_set, sample.sound);
        self.synth_cache
            .entry(key)
            .or_insert_with(|| synth_hitsound(sample.sample_set, sample.sound))
            .as_slice()
    }
}

fn index_audio_dir(dir: &Path, out: &mut HashMap<String, PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in rd.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
            continue;
        };
        if matches!(
            ext.to_ascii_lowercase().as_str(),
            "wav" | "ogg" | "mp3"
        ) {
            if let Some(name) = path.file_name().and_then(|n| n.to_str()) {
                out.insert(name.to_ascii_lowercase(), path);
            }
        }
    }
}

fn lookup_stem<'a>(map: &'a HashMap<String, PathBuf>, stem_lower: &str) -> Option<&'a PathBuf> {
    for ext in ["wav", "ogg", "mp3"] {
        let key = format!("{stem_lower}.{ext}");
        if let Some(p) = map.get(&key) {
            return Some(p);
        }
    }
    None
}

/// Clean-room synthesized hitsounds at SAMPLE_RATE (stereo f32).
fn synth_hitsound(sample_set: u8, sound: &str) -> Vec<f32> {
    let sr = SAMPLE_RATE as f32;
    let mut rng: u32 = 0x1234_5678
        ^ (sample_set as u32).wrapping_mul(0x9E37_79B9)
        ^ (sound.len() as u32).wrapping_mul(0x85EB_CA6B);
    let mut next_noise = || -> f32 {
        rng ^= rng << 13;
        rng ^= rng >> 17;
        rng ^= rng << 5;
        (rng as f32 / u32::MAX as f32) * 2.0 - 1.0
    };

    let (dur_ms, amp) = match sound {
        "hitnormal" => (55.0_f32, 0.55_f32),
        "hitwhistle" => (85.0, 0.35),
        "hitfinish" => (160.0, 0.45),
        "hitclap" => (65.0, 0.45),
        "slidertick" => (22.0, 0.28),
        _ => (45.0, 0.35),
    };

    let frames = ((dur_ms / 1000.0) * sr).round() as usize;
    let mut out = Vec::with_capacity(frames * 2);
    let mut phase = 0.0_f32;
    let mut lp = 0.0_f32;

    for i in 0..frames {
        let t = i as f32 / sr;
        let u = i as f32 / frames as f32;
        let attack = (t / 0.0012).min(1.0);

        let v = match sound {
            "hitnormal" => {
                let (f_hi, f_lo, decay, click) = match sample_set {
                    2 => (175.0, 68.0, 9.0, 0.12),   // soft
                    3 => (290.0, 115.0, 11.0, 0.30), // drum
                    _ => (230.0, 78.0, 10.0, 0.22),  // normal
                };
                let freq = f_lo + (f_hi - f_lo) * (-t * 75.0).exp();
                phase += std::f32::consts::TAU * freq / sr;
                let body = phase.sin() * (-u * decay).exp();
                let n = next_noise();
                lp += 0.35 * (n - lp);
                let transient = lp * (-t * 260.0).exp() * click;
                (body + transient) * attack * amp
            }
            "hitwhistle" => {
                let base_f = match sample_set {
                    2 => 1950.0,
                    3 => 2750.0,
                    _ => 2350.0,
                };
                let env = (-u * 7.5).exp() * attack;
                let s1 = (std::f32::consts::TAU * base_f * t).sin();
                let s2 = (std::f32::consts::TAU * (base_f * 1.502) * t).sin() * 0.4;
                (s1 + s2) * env * amp
            }
            "hitfinish" => {
                let low_f = match sample_set {
                    2 => 85.0,
                    3 => 110.0,
                    _ => 95.0,
                };
                let body = (std::f32::consts::TAU * low_f * t).sin() * (-u * 6.5).exp() * 0.65;
                let n = next_noise();
                lp += 0.55 * (n - lp);
                let crash = (n - lp * 0.6) * (-u * 5.0).exp() * 0.6;
                (body + crash) * attack * amp
            }
            "hitclap" => {
                let n = next_noise();
                lp += 0.45 * (n - lp);
                let hp = n - lp * 0.7;
                let e1 = (-t * 85.0).exp();
                let e2 = if t >= 0.0045 {
                    (-((t - 0.0045) * 95.0)).exp() * 0.85
                } else {
                    0.0
                };
                let tone_f = match sample_set {
                    2 => 750.0,
                    3 => 1150.0,
                    _ => 950.0,
                };
                let tone = (std::f32::consts::TAU * tone_f * t).sin() * (-t * 140.0).exp() * 0.25;
                (hp * (e1 + e2) * 0.6 + tone) * attack * amp
            }
            "slidertick" => {
                let f = match sample_set {
                    2 => 920.0,
                    3 => 1450.0,
                    _ => 1150.0,
                };
                (std::f32::consts::TAU * f * t).sin() * (-u * 10.0).exp() * attack * amp
            }
            _ => (std::f32::consts::TAU * 880.0 * t).sin() * (-u * 10.0).exp() * attack * amp,
        };

        // Smooth tail fade in the final 1 ms to guarantee zero click at buffer end.
        let tail = if frames - i < 48 {
            (frames - i) as f32 / 48.0
        } else {
            1.0
        };
        let s = v * tail;
        out.push(s);
        out.push(s);
    }
    out
}

// ---------------------------------------------------------------------------
// Real-time preview Player (cpal 0.18)
// ---------------------------------------------------------------------------

struct ClockState {
    anchor_ms: f64,
    anchor_ns: u64,
    seek_gen: u64,
}

struct PlayerState {
    track: Mutex<Arc<Track>>,
    track_gen: AtomicU64,
    playing: AtomicBool,
    /// Preview gain (f32 bits), from settings on each play().
    volume_bits: AtomicU32,
    /// Requested seek position (in 48 kHz track frames, f64 bits).
    seek_frames_bits: AtomicU64,
    seek_gen: AtomicU64,
    /// Playback clock anchor updated from the audio device callback (no long-term wall-clock drift).
    clock: Mutex<ClockState>,
    epoch: Instant,
}

impl PlayerState {
    fn new() -> Self {
        Self {
            track: Mutex::new(Arc::new(Track::default())),
            track_gen: AtomicU64::new(0),
            playing: AtomicBool::new(false),
            volume_bits: AtomicU32::new(1.0_f32.to_bits()),
            seek_frames_bits: AtomicU64::new(0.0_f64.to_bits()),
            seek_gen: AtomicU64::new(0),
            clock: Mutex::new(ClockState {
                anchor_ms: 0.0,
                anchor_ns: 0,
                seek_gen: 0,
            }),
            epoch: Instant::now(),
        }
    }

    fn now_ns(&self) -> u64 {
        self.epoch.elapsed().as_nanos() as u64
    }

    fn read_position_ms(&self) -> f64 {
        let (anchor_ms, anchor_ns) = match self.clock.lock() {
            Ok(c) => (c.anchor_ms, c.anchor_ns),
            Err(p) => {
                let c = p.into_inner();
                (c.anchor_ms, c.anchor_ns)
            }
        };

        if !self.playing.load(Ordering::Acquire) {
            return anchor_ms;
        }
        let dt_ms = (self.now_ns().saturating_sub(anchor_ns) as f64 / 1_000_000.0).min(60.0);
        anchor_ms + dt_ms
    }
}

/// Preview playback of a `Track`.
pub struct Player {
    _stream: Stream,
    state: Arc<PlayerState>,
}

impl Player {
    /// Open the default audio output device. Returns `Err` if no audio device is available.
    pub fn new() -> anyhow::Result<Player> {
        let host = cpal::default_host();
        let device = host
            .default_output_device()
            .context("no default audio output device available")?;
        let supported = device
            .default_output_config()
            .context("failed to query default audio output config")?;
        let sample_format = supported.sample_format();
        let config: StreamConfig = supported.into();
        let state = Arc::new(PlayerState::new());

        let stream = match sample_format {
            SampleFormat::F32 => build_output_stream::<f32>(&device, config, Arc::clone(&state))?,
            SampleFormat::I16 => build_output_stream::<i16>(&device, config, Arc::clone(&state))?,
            SampleFormat::I32 => build_output_stream::<i32>(&device, config, Arc::clone(&state))?,
            SampleFormat::U16 => build_output_stream::<u16>(&device, config, Arc::clone(&state))?,
            SampleFormat::F64 => build_output_stream::<f64>(&device, config, Arc::clone(&state))?,
            SampleFormat::I8 => build_output_stream::<i8>(&device, config, Arc::clone(&state))?,
            SampleFormat::U8 => build_output_stream::<u8>(&device, config, Arc::clone(&state))?,
            other => bail!("unsupported audio output sample format: {other:?}"),
        };
        // Keep the stream running (writing silence when paused) for glitch-free play/pause/seek.
        stream
            .play()
            .context("failed to start audio output stream")?;

        Ok(Player {
            _stream: stream,
            state,
        })
    }

    /// Replace what is playing (keeps position).
    pub fn set_track(&mut self, track: Arc<Track>) {
        if let Ok(mut guard) = self.state.track.lock() {
            *guard = track;
            self.state.track_gen.fetch_add(1, Ordering::Release);
        }
    }

    pub fn play(&mut self, from_ms: f64) {
        let vol = crate::settings::current().audio.preview_volume.clamp(0.0, 1.0);
        self.state.volume_bits.store(vol.to_bits(), Ordering::Release);
        let from_frames = from_ms / 1000.0 * SAMPLE_RATE as f64;
        self.state
            .seek_frames_bits
            .store(from_frames.to_bits(), Ordering::Release);
        let new_gen = self.state.seek_gen.fetch_add(1, Ordering::AcqRel) + 1;
        let now_ns = self.state.now_ns();
        if let Ok(mut c) = self.state.clock.lock() {
            c.anchor_ms = from_ms;
            c.anchor_ns = now_ns;
            c.seek_gen = new_gen;
        }
        self.state.playing.store(true, Ordering::Release);
    }

    pub fn pause(&mut self) {
        let pos = self.position_ms();
        self.state.playing.store(false, Ordering::Release);
        let now_ns = self.state.now_ns();
        if let Ok(mut c) = self.state.clock.lock() {
            c.anchor_ms = pos;
            c.anchor_ns = now_ns;
        }
    }

    pub fn is_playing(&self) -> bool {
        self.state.playing.load(Ordering::Acquire)
    }

    /// Current playback position in ms (video time of the track).
    pub fn position_ms(&self) -> f64 {
        self.state.read_position_ms()
    }
}

fn build_output_stream<T>(
    device: &cpal::Device,
    config: StreamConfig,
    state: Arc<PlayerState>,
) -> anyhow::Result<Stream>
where
    T: SizedSample + FromSample<f32>,
{
    let channels = config.channels.max(1) as usize;
    let step = SAMPLE_RATE as f64 / config.sample_rate.max(1) as f64;

    let mut local_track = Arc::new(Track::default());
    let mut local_track_gen = 0_u64;
    let mut local_seek_gen = 0_u64;
    let mut pos_frames = 0.0_f64;

    let err_fn = |err| {
        eprintln!("audio stream error: {err}");
    };

    let stream = device.build_output_stream(
        config,
        move |output: &mut [T], _: &OutputCallbackInfo| {
            // Check for newly installed track (lock-free fast path).
            let tg = state.track_gen.load(Ordering::Acquire);
            if tg != local_track_gen {
                if let Ok(guard) = state.track.try_lock() {
                    local_track = Arc::clone(&*guard);
                    local_track_gen = tg;
                }
            }

            // Check for seek requests.
            let sg = state.seek_gen.load(Ordering::Acquire);
            if sg != local_seek_gen {
                pos_frames = f64::from_bits(state.seek_frames_bits.load(Ordering::Acquire));
                local_seek_gen = sg;
            }

            if !state.playing.load(Ordering::Acquire) {
                for s in output.iter_mut() {
                    *s = T::from_sample(0.0_f32);
                }
                return;
            }

            let buffer_start_frames = pos_frames;
            let cb_ns = state.now_ns();
            let samples = &local_track.samples;
            let total_frames = samples.len() / 2;
            let vol = f32::from_bits(state.volume_bits.load(Ordering::Acquire));

            for frame in output.chunks_mut(channels) {
                let (l, r) = if pos_frames >= 0.0 && (pos_frames as usize) < total_frames {
                    let i0 = pos_frames as usize;
                    let frac = (pos_frames - i0 as f64) as f32;
                    let i1 = (i0 + 1).min(total_frames - 1);
                    let l0 = samples[i0 * 2];
                    let r0 = samples[i0 * 2 + 1];
                    let l1 = samples[i1 * 2];
                    let r1 = samples[i1 * 2 + 1];
                    ((l0 + (l1 - l0) * frac) * vol, (r0 + (r1 - r0) * frac) * vol)
                } else {
                    (0.0_f32, 0.0_f32)
                };

                if channels == 1 {
                    frame[0] = T::from_sample((l + r) * 0.5);
                } else {
                    frame[0] = T::from_sample(l);
                    frame[1] = T::from_sample(r);
                    for ch in frame.iter_mut().skip(2) {
                        *ch = T::from_sample(0.0_f32);
                    }
                }

                pos_frames += step;
            }

            let reached_end = total_frames > 0 && pos_frames >= total_frames as f64;
            if reached_end {
                pos_frames = total_frames as f64;
                state.playing.store(false, Ordering::Release);
            }

            // Anchor to the start of this audio buffer so position_ms() interpolates smoothly
            // through the buffer duration without advancing ahead by one buffer.
            if let Ok(mut c) = state.clock.try_lock() {
                if c.seek_gen == local_seek_gen {
                    if reached_end {
                        c.anchor_ms = pos_frames / SAMPLE_RATE as f64 * 1000.0;
                        c.anchor_ns = cb_ns;
                    } else if state.playing.load(Ordering::Acquire) {
                        c.anchor_ms = buffer_start_frames / SAMPLE_RATE as f64 * 1000.0;
                        c.anchor_ns = cb_ns;
                    }
                }
            }
        },
        err_fn,
        None,
    )?;

    Ok(stream)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::MapFiles;

    #[test]
    fn hitsound_sample_name_resolution() {
        let timing = vec![
            TimingPoint {
                time: 0.0,
                beat_len: 500.0,
                meter: 4,
                sample_set: 1, // normal
                sample_index: 0,
                volume: 80,
                uninherited: true,
                kiai: false,
            },
            TimingPoint {
                time: 1000.0,
                beat_len: -100.0,
                meter: 4,
                sample_set: 2, // soft
                sample_index: 2,
                volume: 60,
                uninherited: false,
                kiai: false,
            },
            TimingPoint {
                time: 2000.0,
                beat_len: -50.0,
                meter: 4,
                sample_set: 3, // drum
                sample_index: 1,
                volume: 100,
                uninherited: false,
                kiai: true,
            },
        ];

        // At t=500ms: normal set, index 0, vol 80%, whistle + clap with default addition_set
        let tp0 = active_timing_point(&timing, 500.0);
        let hs0 = Hitsound {
            additions: 2 | 8, // whistle + clap
            sample_set: 0,
            addition_set: 0,
            index: 0,
            volume: 0,
        };
        let res0 = resolve_hitsound(hs0, tp0);
        assert_eq!(res0.len(), 3);
        assert_eq!(res0[0].stem(), "normal-hitnormal");
        assert_eq!(res0[1].stem(), "normal-hitwhistle");
        assert_eq!(res0[2].stem(), "normal-hitclap");
        assert!((res0[0].volume - 0.8).abs() < 1e-5);

        // At t=1200ms: inherited timing point sets soft + index 2 + vol 60%
        let tp1 = active_timing_point(&timing, 1200.0);
        let hs1 = Hitsound {
            additions: 2, // whistle
            sample_set: 0,
            addition_set: 0,
            index: 0,
            volume: 0,
        };
        let res1 = resolve_hitsound(hs1, tp1);
        assert_eq!(res1.len(), 2);
        assert_eq!(res1[0].stem(), "soft-hitnormal2");
        assert_eq!(res1[1].stem(), "soft-hitwhistle2");
        assert!((res1[1].volume - 0.6).abs() < 1e-5);

        // Explicit addition_set overrides base set; index 1 has no numeric suffix.
        let tp2 = active_timing_point(&timing, 2500.0);
        let hs2 = Hitsound {
            additions: 4, // finish
            sample_set: 0,
            addition_set: 2, // soft finish on drum base
            index: 0,
            volume: 90,
        };
        let res2 = resolve_hitsound(hs2, tp2);
        assert_eq!(res2[0].stem(), "drum-hitnormal");
        assert_eq!(res2[1].stem(), "soft-hitfinish");
        assert_eq!(res2[1].index, 1);
        assert!((res2[1].volume - 0.9).abs() < 1e-5);

        // Slider tick uses timing point sample set + index.
        let tick = resolve_slider_tick(tp1);
        assert_eq!(tick.stem(), "soft-slidertick2");

        // File resolution checks lazer_samples (case-insensitive) and ignores map custom on index 0.
        let files = MapFiles {
            lazer_samples: vec![
                ("Soft-HitWhistle2.WAV".into(), PathBuf::from("/fake/hash_whistle2")),
                ("normal-hitnormal.ogg".into(), PathBuf::from("/fake/hash_normal")),
            ],
            ..Default::default()
        };
        let bank = SampleBank::new(&files, None);
        assert_eq!(
            bank.find_file(&res1[1]),
            Some(PathBuf::from("/fake/hash_whistle2"))
        );
        // index == 0 should NOT pick beatmap's normal-hitnormal.ogg
        assert_eq!(bank.find_file(&res0[0]), None);
        // index == 1 DOES pick beatmap's normal-hitnormal.ogg
        let idx1_normal = ResolvedSample {
            sample_set: 1,
            sound: "hitnormal",
            index: 1,
            volume: 1.0,
        };
        assert_eq!(
            bank.find_file(&idx1_normal),
            Some(PathBuf::from("/fake/hash_normal"))
        );
    }

    #[test]
    fn track_slice_and_soft_limit() {
        // Negative slice start zero-pads properly.
        let t = Track {
            samples: vec![0.5; (SAMPLE_RATE as usize) * 2], // 1 second
        };
        let s = t.slice(-100.0, 100.0);
        assert!((s.duration_ms() - 200.0).abs() < 1.0);
        assert_eq!(s.samples[0], 0.0);
        assert_eq!(*s.samples.last().unwrap(), 0.5);

        // Soft limiter prevents clipping while keeping moderate levels untouched.
        let mut hot = vec![0.4, -0.4, 2.5, -3.0];
        soft_limit_track(&mut hot);
        for v in hot {
            assert!(v.abs() < 1.0, "clipped sample {v}");
        }
    }

    #[test]
    fn build_track_rate_and_hitsounds_end_to_end() {
        use crate::data::{HitObject, Slider};
        use crate::sim::HitEvent;
        use egui::Pos2;

        // Create a 1.5s quiet 44.1 kHz audio file via ffmpeg to test decode + resampling + rate.
        let wav_path = std::env::temp_dir().join(format!(
            "clip-thing-audio-test-{}.wav",
            std::process::id()
        ));
        let status = Command::new("ffmpeg")
            .args([
                "-y",
                "-hide_banner",
                "-loglevel",
                "error",
                "-f",
                "lavfi",
                "-i",
                "anullsrc=channel_layout=stereo:sample_rate=44100",
                "-t",
                "1.5",
            ])
            .arg(&wav_path)
            .status()
            .expect("ffmpeg failed to generate silent wav");
        assert!(status.success());

        let map = Map {
            files: MapFiles {
                audio: Some(wav_path.clone()),
                ..Default::default()
            },
            artist: "Test".into(),
            title: "Song".into(),
            version: "Hard".into(),
            creator: "Mapper".into(),
            beatmap_id: 0,
            set_id: 0,
            cs: 4.0,
            ar: 9.0,
            od: 8.0,
            hp: 5.0,
            rate: 1.5, // DT
            objects: vec![
                HitObject {
                    start: 300.0, // video time = 200 ms
                    end: 300.0,
                    pos: Pos2::ZERO,
                    new_combo: true,
                    combo_num: 1,
                    color: 0,
                    sound: Hitsound {
                        additions: 2, // whistle
                        ..Default::default()
                    },
                    kind: Kind::Circle,
                },
                HitObject {
                    start: 600.0, // video time = 400 ms
                    end: 1200.0,  // video time = 800 ms
                    pos: Pos2::ZERO,
                    new_combo: false,
                    combo_num: 2,
                    color: 0,
                    sound: Hitsound::default(),
                    kind: Kind::Slider(Slider {
                        path: vec![Pos2::ZERO, Pos2::new(100.0, 0.0)],
                        cum_len: vec![0.0, 100.0],
                        spans: 2,
                        span_dur: 300.0,
                        ticks: vec![],
                        edge_sounds: vec![
                            Hitsound { additions: 1, ..Default::default() },
                            Hitsound { additions: 8, ..Default::default() }, // clap on repeat
                            Hitsound { additions: 4, ..Default::default() }, // finish on tail
                        ],
                    }),
                },
            ],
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
            combo_colors: vec![],
            stars: 0.0,
            max_combo: 0,
            stack_leniency: 0.7,
            audio_lead_in: 0.0,
            preview_time: 0.0,
            raw: Arc::new(rosu_pp::Beatmap::default()),
        };

        let sim1 = SimResult {
            events: vec![
                HitEvent { t: 300.0, obj: 0, kind: EventKind::Object(Judgement::Great), pos: Pos2::ZERO },
                HitEvent { t: 600.0, obj: 1, kind: EventKind::SliderHead(true), pos: Pos2::ZERO },
                HitEvent { t: 750.0, obj: 1, kind: EventKind::SliderTick(true), pos: Pos2::ZERO },
                HitEvent { t: 900.0, obj: 1, kind: EventKind::SliderRepeat(true), pos: Pos2::ZERO },
                HitEvent { t: 1200.0, obj: 1, kind: EventKind::SliderTail(true), pos: Pos2::ZERO },
                // Object judgement on slider should NOT double-trigger; Miss should NOT trigger.
                HitEvent { t: 1200.0, obj: 1, kind: EventKind::Object(Judgement::Great), pos: Pos2::ZERO },
            ],
            ..Default::default()
        };
        let sim2 = SimResult {
            events: vec![
                HitEvent { t: 300.0, obj: 0, kind: EventKind::Object(Judgement::Miss), pos: Pos2::ZERO },
                HitEvent { t: 600.0, obj: 1, kind: EventKind::SliderHead(true), pos: Pos2::ZERO },
            ],
            ..Default::default()
        };

        let track_dt = build_track(&map, &[&sim1, &sim2], 1.0, 0.8).expect("build_track DT");
        let track_nc = build_track_pitched(&map, &[&sim1], 1.0, 0.8, true).expect("build_track NC");
        let _ = std::fs::remove_file(&wav_path);

        // 1.5s audio at 1.5x rate -> ~1000ms video time.
        assert!(
            (track_dt.duration_ms() - 1000.0).abs() < 30.0,
            "unexpected DT duration: {}ms",
            track_dt.duration_ms()
        );
        assert!(
            (track_nc.duration_ms() - 1000.0).abs() < 30.0,
            "unexpected NC duration: {}ms",
            track_nc.duration_ms()
        );

        // Energy before first hit (0..180ms) should be silent; energy around 200ms should be non-zero.
        let peak_in = |tr: &Track, a_ms: f64, b_ms: f64| -> f32 {
            tr.slice(a_ms, b_ms)
                .samples
                .iter()
                .fold(0.0_f32, |m, &x| m.max(x.abs()))
        };
        assert!(peak_in(&track_dt, 0.0, 180.0) < 1e-4);
        assert!(peak_in(&track_dt, 195.0, 240.0) > 0.05);
        assert!(peak_in(&track_dt, 395.0, 440.0) > 0.05);
        assert!(peak_in(&track_dt, 795.0, 860.0) > 0.05);

        // Soft limiter guarantees no clipping.
        let max_peak = track_dt
            .samples
            .iter()
            .fold(0.0_f32, |m, &x| m.max(x.abs()));
        assert!(max_peak < 1.0, "track clipped: peak={max_peak}");

        // Verify custom map folder sample decoding (index = 1 -> normal-hitnormal.wav).
        let custom_dir = std::env::temp_dir().join(format!(
            "clip-thing-custom-hs-{}",
            std::process::id()
        ));
        let _ = std::fs::create_dir_all(&custom_dir);
        let custom_wav = custom_dir.join("Normal-HitNormal.wav");
        let st = Command::new("ffmpeg")
            .args([
                "-y",
                "-hide_banner",
                "-loglevel",
                "error",
                "-f",
                "lavfi",
                "-i",
                "sine=frequency=1000:duration=0.05",
            ])
            .arg(&custom_wav)
            .status()
            .expect("ffmpeg custom wav");
        assert!(st.success());

        let mut custom_map = map.clone();
        custom_map.files.audio = None;
        custom_map.files.dir = Some(custom_dir.clone());
        custom_map.rate = 1.0;
        custom_map.timing[0].sample_index = 1;
        let sim_one = SimResult {
            events: vec![HitEvent {
                t: 100.0,
                obj: 0,
                kind: EventKind::Object(Judgement::Great),
                pos: Pos2::ZERO,
            }],
            ..Default::default()
        };
        let custom_track = build_track(&custom_map, &[&sim_one], 0.0, 1.0).expect("custom track");
        let _ = std::fs::remove_dir_all(&custom_dir);
        assert!(peak_in(&custom_track, 100.0, 150.0) > 0.2);
    }

    #[test]
    fn player_silent_smoke_test() {
        // Never panic whether or not an audio output device exists.
        if let Ok(mut player) = Player::new() {
            let silent = Arc::new(Track {
                samples: vec![0.0; (SAMPLE_RATE as usize) * 2], // 1s silence
            });
            player.set_track(silent);
            assert!(!player.is_playing());
            player.play(100.0);
            assert!(player.is_playing());
            std::thread::sleep(std::time::Duration::from_millis(60));
            let pos = player.position_ms();
            assert!(pos >= 100.0 && pos < 350.0, "unexpected player pos {pos}ms");
            player.pause();
            assert!(!player.is_playing());
            let paused_pos = player.position_ms();
            std::thread::sleep(std::time::Duration::from_millis(30));
            assert!((player.position_ms() - paused_pos).abs() < 1e-6);
        }
    }
}
