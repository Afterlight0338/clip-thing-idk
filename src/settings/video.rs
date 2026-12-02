use serde::{Deserialize, Serialize};

/// Export/encoding defaults. Read by `export::ExportSettings::vertical()/horizontal()`.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Video {
    pub vertical: [u32; 2],
    pub horizontal: [u32; 2],
    pub fps: u32,
    /// ffmpeg video encoder; nvenc falls back to libx264 when the GPU can't open it.
    pub codec: String,
    /// kbit/s
    pub bitrate: u32,
}

impl Default for Video {
    fn default() -> Self {
        Self {
            vertical: [1080, 1920],
            horizontal: [1920, 1080],
            fps: 60,
            codec: "h264_nvenc".into(),
            bitrate: 12000,
        }
    }
}

const CODECS: [(&str, &str); 4] = [
    ("h264_nvenc", "NVIDIA GPU, H.264. Fast; falls back to libx264 if unavailable."),
    ("hevc_nvenc", "NVIDIA GPU, H.265. Smaller files; falls back to libx264 if unavailable."),
    ("libx264", "CPU, H.264. Plays everywhere, slower."),
    ("libx265", "CPU, H.265. Smallest files, slowest."),
];

fn res_row(ui: &mut egui::Ui, label: &str, hover: &str, wh: &mut [u32; 2], presets: &[[u32; 2]]) {
    ui.label(label).on_hover_text(hover);
    ui.horizontal(|ui| {
        egui::ComboBox::from_id_salt(label)
            .selected_text(format!("{}x{}", wh[0], wh[1]))
            .show_ui(ui, |ui| {
                for p in presets {
                    ui.selectable_value(wh, *p, format!("{}x{}", p[0], p[1]));
                }
            });
        for v in wh.iter_mut() {
            ui.add(egui::DragValue::new(v).range(2..=7680).speed(2));
            *v &= !1; // encoders need even dimensions
        }
    });
    ui.end_row();
}

impl Video {
    pub fn ui(&mut self, ui: &mut egui::Ui) {
        egui::Grid::new("video_settings").num_columns(2).spacing([16.0, 8.0]).show(ui, |ui| {
            res_row(ui, "Vertical", "Export size for vertical (9:16) clips.", &mut self.vertical,
                &[[720, 1280], [1080, 1920], [1440, 2560], [2160, 3840]]);
            res_row(ui, "Horizontal", "Export size for horizontal (16:9) clips.", &mut self.horizontal,
                &[[1280, 720], [1920, 1080], [2560, 1440], [3840, 2160]]);

            ui.label("Frame rate").on_hover_text("Output frames per second.");
            ui.horizontal(|ui| {
                for f in [30, 60, 120] {
                    ui.selectable_value(&mut self.fps, f, f.to_string());
                }
                ui.add(egui::DragValue::new(&mut self.fps).range(1..=240).suffix(" fps"));
            });
            ui.end_row();

            ui.label("Encoder").on_hover_text("ffmpeg video encoder.");
            egui::ComboBox::from_id_salt("video_codec").selected_text(&self.codec).show_ui(ui, |ui| {
                for (c, hover) in CODECS {
                    ui.selectable_value(&mut self.codec, c.to_string(), c).on_hover_text(hover);
                }
            });
            ui.end_row();

            ui.label("Bitrate").on_hover_text("Target video bitrate. ~12000 is good for 1080p60.");
            ui.add(egui::Slider::new(&mut self.bitrate, 1000..=80000).suffix(" kbit/s").logarithmic(true));
            ui.end_row();
        });
        ui.weak("Projects that already saved their own export settings keep them.");
    }
}
