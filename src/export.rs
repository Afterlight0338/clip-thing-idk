//! ffmpeg export: raw RGBA frames on stdin + a wav for audio. Owner: audio/export agent.
use crate::audio::{SAMPLE_RATE, Track};
use anyhow::{Context, anyhow, bail};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs::File;
use std::io::{BufWriter, ErrorKind, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, SyncSender};
use std::sync::{Mutex, OnceLock};
use std::thread::{self, JoinHandle};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ExportSettings {
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    /// "h264_nvenc", "libx264", "hevc_nvenc"...
    pub codec: String,
    /// kbit/s
    pub bitrate: u32,
    pub out_dir: PathBuf,
}

impl ExportSettings {
    pub fn vertical() -> Self {
        Self::from_settings(true)
    }
    pub fn horizontal() -> Self {
        Self::from_settings(false)
    }
    fn from_settings(vertical: bool) -> Self {
        let v = crate::settings::current().video;
        let [width, height] = if vertical { v.vertical } else { v.horizontal };
        Self {
            width,
            height,
            fps: v.fps,
            codec: v.codec,
            bitrate: v.bitrate,
            out_dir: crate::settings::current().general.output_dir.unwrap_or_else(dirs_videos),
        }
    }
}

fn dirs_videos() -> PathBuf {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_default()
        .join("Videos/clip-thing")
}

static TEMP_SEQ: AtomicU64 = AtomicU64::new(0);
static CODEC_PROBE_CACHE: OnceLock<Mutex<HashMap<(String, u32, u32), bool>>> = OnceLock::new();

/// Probe once whether `codec` can open in ffmpeg at `(width, height)`, cached per tuple.
fn probe_codec(codec: &str, width: u32, height: u32) -> bool {
    let cache = CODEC_PROBE_CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    let key = (codec.to_string(), width, height);
    if let Ok(guard) = cache.lock() {
        if let Some(&ok) = guard.get(&key) {
            return ok;
        }
    }

    let size = format!("{width}x{height}");
    let ok = Command::new("ffmpeg")
        .args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-f",
            "lavfi",
            "-i",
            &format!("color=c=black:s={size}:d=0.05"),
            "-frames:v",
            "1",
            "-c:v",
            codec,
            "-pix_fmt",
            "yuv420p",
            "-f",
            "null",
            "-",
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false);

    if let Ok(mut guard) = cache.lock() {
        guard.insert(key, ok);
    }
    ok
}

fn select_codec(requested: &str, width: u32, height: u32) -> String {
    if requested.to_ascii_lowercase().contains("nvenc") && !probe_codec(requested, width, height) {
        eprintln!(
            "export: codec '{requested}' unavailable at {width}x{height}, falling back to libx264"
        );
        return "libx264".to_string();
    }
    requested.to_string()
}

/// Write a stereo `Track` as a 16-bit signed PCM WAV file @ SAMPLE_RATE.
fn write_temp_wav(track: &Track) -> anyhow::Result<PathBuf> {
    let seq = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let path = std::env::temp_dir().join(format!(
        "clip-thing-audio-{}-{seq}.wav",
        std::process::id()
    ));

    let num_samples = track.samples.len() & !1;
    let data_bytes = (num_samples * 2) as u32;
    let riff_size = 36u32.saturating_add(data_bytes);
    let byte_rate = SAMPLE_RATE * 2 * 2; // 48000 * 2 ch * 2 bytes
    let block_align: u16 = 4;

    let file = File::create(&path)
        .with_context(|| format!("failed to create temp audio wav {}", path.display()))?;
    let mut w = BufWriter::with_capacity(64 * 1024, file);

    w.write_all(b"RIFF")?;
    w.write_all(&riff_size.to_le_bytes())?;
    w.write_all(b"WAVE")?;
    w.write_all(b"fmt ")?;
    w.write_all(&16u32.to_le_bytes())?; // PCM fmt chunk size
    w.write_all(&1u16.to_le_bytes())?; // format = 1 (PCM)
    w.write_all(&2u16.to_le_bytes())?; // channels = 2
    w.write_all(&SAMPLE_RATE.to_le_bytes())?;
    w.write_all(&byte_rate.to_le_bytes())?;
    w.write_all(&block_align.to_le_bytes())?;
    w.write_all(&16u16.to_le_bytes())?; // bits per sample
    w.write_all(b"data")?;
    w.write_all(&data_bytes.to_le_bytes())?;

    for &s in &track.samples[..num_samples] {
        let clamped = s.clamp(-1.0, 1.0);
        let pcm = (clamped * 32767.0).round() as i16;
        w.write_all(&pcm.to_le_bytes())?;
    }
    w.flush()?;
    Ok(path)
}

pub struct Encoder {
    frame_bytes: usize,
    codec: String,
    tx: Option<SyncSender<Vec<u8>>>,
    writer: Option<JoinHandle<std::io::Result<()>>>,
    stderr_reader: Option<JoinHandle<String>>,
    child: Option<Child>,
    temp_wav: Option<PathBuf>,
}

impl Encoder {
    /// Starts ffmpeg. `audio` is muxed in (stereo f32 @ audio::SAMPLE_RATE). Falls back to libx264
    /// if the NVENC encoder fails to open.
    pub fn start(settings: &ExportSettings, out: &Path, audio: &Track) -> anyhow::Result<Encoder> {
        if settings.width < 2
            || settings.height < 2
            || settings.width % 2 != 0
            || settings.height % 2 != 0
        {
            bail!(
                "export resolution {}x{} must be even and >= 2x2 for yuv420p",
                settings.width,
                settings.height
            );
        }
        if settings.fps == 0 {
            bail!("export fps must be > 0");
        }
        if let Some(parent) = out.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent).with_context(|| {
                    format!("failed to create export directory {}", parent.display())
                })?;
            }
        }

        let codec = select_codec(&settings.codec, settings.width, settings.height);
        let temp_wav = if audio.samples.len() >= 2 {
            Some(write_temp_wav(audio)?)
        } else {
            None
        };

        let size = format!("{}x{}", settings.width, settings.height);
        let fps = settings.fps.to_string();
        let bitrate = format!("{}k", settings.bitrate.max(100));

        let mut cmd = Command::new("ffmpeg");
        cmd.args([
            "-y",
            "-hide_banner",
            "-loglevel",
            "warning",
            "-f",
            "rawvideo",
            "-pix_fmt",
            "rgba",
            "-s",
            &size,
            "-r",
            &fps,
            "-i",
            "pipe:0",
        ]);

        if let Some(wav) = &temp_wav {
            cmd.arg("-i").arg(wav);
        } else {
            // Empty audio track: synthesize silence so -shortest keeps the full video length.
            cmd.args([
                "-f",
                "lavfi",
                "-i",
                &format!("anullsrc=channel_layout=stereo:sample_rate={SAMPLE_RATE}"),
            ]);
        }

        cmd.args(["-map", "0:v:0", "-map", "1:a:0", "-c:v", &codec]);
        if codec.to_ascii_lowercase().contains("nvenc") {
            cmd.args(["-preset", "p4", "-b:v", &bitrate]);
        } else if codec == "libx264" || codec == "libx265" {
            cmd.args(["-preset", "medium", "-b:v", &bitrate]);
        } else {
            cmd.args(["-b:v", &bitrate]);
        }
        cmd.args([
            "-pix_fmt",
            "yuv420p",
            "-c:a",
            "aac",
            "-b:a",
            "192k",
            "-shortest",
            "-movflags",
            "+faststart",
        ])
        .arg(out)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());

        let mut child = match cmd.spawn() {
            Ok(c) => c,
            Err(e) => {
                if let Some(wav) = &temp_wav {
                    let _ = std::fs::remove_file(wav);
                }
                return Err(e).context("failed to spawn ffmpeg for export");
            }
        };

        let mut stdin = child
            .stdin
            .take()
            .context("ffmpeg child missing stdin pipe")?;
        let mut stderr = child
            .stderr
            .take()
            .context("ffmpeg child missing stderr pipe")?;

        // Drain stderr continuously so ffmpeg never blocks on a full pipe; keep the last 8 KB.
        let stderr_reader = thread::spawn(move || {
            const MAX_TAIL: usize = 8192;
            let mut tail = Vec::new();
            let mut buf = [0u8; 2048];
            while let Ok(n) = stderr.read(&mut buf) {
                if n == 0 {
                    break;
                }
                tail.extend_from_slice(&buf[..n]);
                if tail.len() > MAX_TAIL * 2 {
                    let drop = tail.len() - MAX_TAIL;
                    tail.drain(..drop);
                }
            }
            if tail.len() > MAX_TAIL {
                let drop = tail.len() - MAX_TAIL;
                tail.drain(..drop);
            }
            String::from_utf8_lossy(&tail).into_owned()
        });

        // Bounded channel decouples the renderer from ffmpeg pipe backpressure while capping RAM.
        let (tx, rx) = mpsc::sync_channel::<Vec<u8>>(4);
        let writer = thread::spawn(move || -> std::io::Result<()> {
            while let Ok(frame) = rx.recv() {
                stdin.write_all(&frame)?;
            }
            stdin.flush()?;
            Ok(())
        });

        Ok(Encoder {
            frame_bytes: (settings.width as usize) * (settings.height as usize) * 4,
            codec,
            tx: Some(tx),
            writer: Some(writer),
            stderr_reader: Some(stderr_reader),
            child: Some(child),
            temp_wav,
        })
    }

    /// The codec ffmpeg was actually started with (e.g. `h264_nvenc` or fallback `libx264`).
    pub fn codec(&self) -> &str {
        &self.codec
    }

    /// Tightly packed RGBA8, width*height*4 bytes.
    pub fn push_frame(&mut self, rgba: &[u8]) -> anyhow::Result<()> {
        if rgba.len() != self.frame_bytes {
            bail!(
                "push_frame expected {} bytes, got {}",
                self.frame_bytes,
                rgba.len()
            );
        }
        let Some(tx) = self.tx.as_ref() else {
            bail!("encoder already finished");
        };
        if tx.send(rgba.to_vec()).is_err() {
            // Writer thread exited early; collect ffmpeg exit status + stderr tail immediately.
            self.tx.take();
            let _ = self.writer.take().and_then(|h| h.join().ok());
            let status_str = self
                .child
                .take()
                .and_then(|mut c| c.wait().ok())
                .map(|s| s.to_string())
                .unwrap_or_else(|| "unknown status".into());
            let stderr_tail = self
                .stderr_reader
                .take()
                .and_then(|h| h.join().ok())
                .unwrap_or_default();
            if let Some(wav) = self.temp_wav.take() {
                let _ = std::fs::remove_file(wav);
            }
            bail!(
                "ffmpeg closed stdin early ({status_str}, codec {}):\n{}",
                self.codec,
                stderr_tail.trim()
            );
        }
        Ok(())
    }

    pub fn finish(mut self) -> anyhow::Result<()> {
        // Drop sender to signal EOF to writer thread.
        self.tx.take();

        let write_res = self
            .writer
            .take()
            .and_then(|h| h.join().ok())
            .unwrap_or(Ok(()));

        let status = match self.child.take() {
            Some(mut child) => child.wait().context("failed waiting on ffmpeg")?,
            None => bail!("encoder already finished"),
        };

        let stderr_tail = self
            .stderr_reader
            .take()
            .and_then(|h| h.join().ok())
            .unwrap_or_default();

        if let Some(wav) = self.temp_wav.take() {
            let _ = std::fs::remove_file(wav);
        }

        if !status.success() {
            bail!(
                "ffmpeg exited with {status} (codec {}):\n{}",
                self.codec,
                stderr_tail.trim()
            );
        }

        if let Err(e) = write_res {
            // With `-shortest`, ffmpeg may cleanly exit 0 once audio ends and close stdin.
            if e.kind() != ErrorKind::BrokenPipe {
                return Err(e).context("error writing raw frames to ffmpeg stdin");
            }
        }

        Ok(())
    }
}

impl Drop for Encoder {
    fn drop(&mut self) {
        self.tx.take();
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
        if let Some(h) = self.writer.take() {
            let _ = h.join();
        }
        if let Some(h) = self.stderr_reader.take() {
            let _ = h.join();
        }
        if let Some(wav) = self.temp_wav.take() {
            let _ = std::fs::remove_file(wav);
        }
    }
}

/// Write a PNG (thumbnail).
pub fn save_png(path: &Path, width: u32, height: u32, rgba: &[u8]) -> anyhow::Result<()> {
    image::save_buffer(path, rgba, width, height, image::ColorType::Rgba8)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn synthetic_sine_track(duration_s: f64, freq_hz: f32) -> Track {
        let frames = (duration_s * SAMPLE_RATE as f64).round() as usize;
        let mut samples = Vec::with_capacity(frames * 2);
        for i in 0..frames {
            let t = i as f32 / SAMPLE_RATE as f32;
            let v = (std::f32::consts::TAU * freq_hz * t).sin() * 0.25;
            samples.push(v);
            samples.push(v);
        }
        Track { samples }
    }

    fn ffprobe_json(path: &Path) -> serde_json::Value {
        let out = Command::new("ffprobe")
            .args([
                "-v",
                "error",
                "-print_format",
                "json",
                "-show_format",
                "-show_streams",
            ])
            .arg(path)
            .output()
            .expect("failed to run ffprobe");
        assert!(
            out.status.success(),
            "ffprobe failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        serde_json::from_slice(&out.stdout).expect("invalid ffprobe json")
    }

    #[test]
    fn encode_synthetic_2s_mp4_verified_with_ffprobe() {
        let width = 320u32;
        let height = 240u32;
        let fps = 30u32;
        let total_frames = fps * 2; // 2.0 s

        let settings = ExportSettings {
            width,
            height,
            fps,
            codec: "h264_nvenc".into(),
            bitrate: 2000,
            out_dir: std::env::temp_dir(),
        };
        let out_path = std::env::temp_dir().join(format!(
            "clip-thing-export-test-{}.mp4",
            std::process::id()
        ));
        let track = synthetic_sine_track(2.0, 440.0);

        let mut enc = Encoder::start(&settings, &out_path, &track).expect("Encoder::start");
        let mut frame = vec![0u8; (width * height * 4) as usize];
        for f in 0..total_frames {
            let shift = (f * 4) as u32;
            for y in 0..height {
                for x in 0..width {
                    let idx = ((y * width + x) * 4) as usize;
                    frame[idx] = ((x + shift) % 256) as u8;
                    frame[idx + 1] = ((y + shift) % 256) as u8;
                    frame[idx + 2] = ((x + y) % 256) as u8;
                    frame[idx + 3] = 255;
                }
            }
            enc.push_frame(&frame).expect("push_frame");
        }
        enc.finish().expect("Encoder::finish");

        let info = ffprobe_json(&out_path);
        let _ = std::fs::remove_file(&out_path);

        let duration: f64 = info["format"]["duration"]
            .as_str()
            .expect("missing format.duration")
            .parse()
            .expect("duration float");
        assert!(
            (duration - 2.0).abs() < 0.2,
            "expected duration ~2.0s, got {duration}s"
        );

        let streams = info["streams"].as_array().expect("streams array");
        let video = streams
            .iter()
            .find(|s| s["codec_type"] == "video")
            .expect("missing video stream");
        assert_eq!(video["width"].as_u64(), Some(width as u64));
        assert_eq!(video["height"].as_u64(), Some(height as u64));

        let audio = streams
            .iter()
            .find(|s| s["codec_type"] == "audio")
            .expect("missing audio stream");
        assert_eq!(audio["codec_name"].as_str(), Some("aac"));
    }

    #[test]
    fn nvenc_failure_falls_back_to_libx264() {
        let settings = ExportSettings {
            width: 160,
            height: 120,
            fps: 15,
            codec: "nonexistent_nvenc".into(),
            bitrate: 1000,
            out_dir: std::env::temp_dir(),
        };
        let out_path = std::env::temp_dir().join(format!(
            "clip-thing-fallback-test-{}.mp4",
            std::process::id()
        ));
        let track = synthetic_sine_track(0.4, 330.0);

        let mut enc = Encoder::start(&settings, &out_path, &track).expect("fallback start");
        assert_eq!(enc.codec(), "libx264");
        let frame = vec![128u8; (160 * 120 * 4) as usize];
        for _ in 0..6 {
            enc.push_frame(&frame).expect("push_frame");
        }
        enc.finish().expect("finish");

        let info = ffprobe_json(&out_path);
        let _ = std::fs::remove_file(&out_path);
        let streams = info["streams"].as_array().expect("streams");
        assert!(streams.iter().any(|s| s["codec_type"] == "video"));
        assert!(streams.iter().any(|s| s["codec_type"] == "audio"));
    }
}
