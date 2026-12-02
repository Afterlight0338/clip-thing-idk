//! GUI shell. Owner: lead.
//! Left: library. Centre: preview (exactly the export frame). Right: inspector. Bottom: timeline.
use crate::compose::{self, Progress, Session, Tex, Timeline};
use crate::library::{self, Entry};
use crate::project::{CamKey, Caption, Length, Mode, Orientation, Project, Segment, Transition, VersusView};
use egui::{Color32, Panel, Rect, RichText, Sense, Ui, pos2, vec2};
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering::Relaxed;
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::sync::Arc;
use std::time::Instant;

type Loaded = anyhow::Result<Session>;

/// Shortest segment the editor allows (map ms).
const MIN_SEG_MS: f64 = 500.0;

pub struct App {
    library: Vec<Entry>,
    library_rx: Option<Receiver<Vec<Entry>>>,
    search: String,
    /// 0 = all, 1 = stable, 2 = lazer.
    lib_filter: u8,
    /// Scroll the library to the open replay on the next frame.
    scroll_to_sel: bool,
    project: Project,
    project_path: Option<PathBuf>,
    /// JSON of the project as last opened/saved (unsaved-changes dot).
    saved_json: String,
    session: Option<Arc<Session>>,
    loading: Option<Receiver<Loaded>>,
    /// `load_key` of the last started load: the session reloads when the key changes.
    loaded_key: String,
    error: Option<String>,
    tex: Option<Tex>,
    skin: Option<crate::skin::Skin>,
    skin_for: Option<Option<PathBuf>>,
    /// Resolved skin folder (for the inspector label).
    skin_dir: Option<PathBuf>,
    /// 1v1 opponent's own skin (project.opp_skin) and what it was loaded for.
    opp_skin: Option<crate::skin::Skin>,
    opp_skin_for: Option<Option<PathBuf>>,
    /// Video time ms.
    vt: f64,
    total_ms: f64,
    playing: bool,
    play_started: Option<(Instant, f64)>,
    player: Option<crate::audio::Player>,
    /// Video audio is rebuilt when the timeline changes.
    audio_key: String,
    export: Option<(Arc<Progress>, Receiver<anyhow::Result<PathBuf>>, Instant)>,
    last_export: Option<PathBuf>,
    status: String,
    status_err: bool,
    /// Target length (seconds) for the "Auto highlight" button: 15, 30, 60, or Custom.
    highlight_len: Length,
    /// Selected segment (index into project.segments).
    selected: Option<usize>,
    /// Segment drag in progress: (index, 0 start edge / 1 end edge / 2 whole, grab offset ms).
    drag: Option<(usize, u8, f64)>,
    /// Zoomed map-lane window (map ms); None = whole play.
    lane_view: Option<(f64, f64)>,
    show_library: bool,
    show_inspector: bool,
    /// CLIP_SCREENSHOT=<png>: save a screenshot once loaded, then close (GUI check without killing windows).
    screenshot: Option<(PathBuf, u32)>,
    /// CLIP_INPUT: scripted input for screenshot mode, one event batch per frame.
    script: std::collections::VecDeque<Vec<egui::Event>>,
    settings: crate::settings::Settings,
    /// Cached online replays (stable Data/r) for the open map: (map md5, entries).
    online: Option<(String, Vec<library::Entry>)>,
    settings_open: bool,
    settings_tab: crate::settings::Tab,
}

impl App {
    pub fn new(cc: &eframe::CreationContext) -> Self {
        let (tx, rx) = channel();
        std::thread::spawn(move || { let _ = tx.send(library::scan()); });
        let mut project = Project::default();
        project.texts.captions = Some(vec![]);
        let mut app = App {
            library: vec![], library_rx: Some(rx), search: String::new(), lib_filter: 0, scroll_to_sel: false,
            project, project_path: None, saved_json: String::new(),
            session: None, loading: None, loaded_key: String::new(), error: None, tex: None, skin: None, skin_for: None, skin_dir: None, opp_skin: None, opp_skin_for: None,
            vt: 0.0, total_ms: 0.0, playing: false, play_started: None, player: crate::audio::Player::new().ok(), audio_key: String::new(),
            export: None, last_export: None, status: String::new(), status_err: false,
            highlight_len: crate::settings::current().editor.highlight_len,
            selected: None, drag: None, lane_view: None, show_library: true, show_inspector: true,
            screenshot: std::env::var_os("CLIP_SCREENSHOT").map(|p| (PathBuf::from(p), 0)),
            script: std::env::var("CLIP_INPUT").map(|s| parse_script(&s)).unwrap_or_default(),
            settings: crate::settings::current(), online: None, settings_open: false, settings_tab: Default::default(),
        };
        // Screenshot-mode knobs (see HANDOFF.md).
        let env = |k: &str| std::env::var(k).ok().filter(|v| !v.is_empty());
        if let Some(osr) = env("CLIP_OPEN") { app.open_replay(PathBuf::from(osr)); }
        if let Some(t) = env("CLIP_SEEK") { app.vt = t.parse().unwrap_or(0.0); }
        if let Some(o) = env("CLIP_OPPONENT") { app.project.opponent = Some(PathBuf::from(o)); app.project.mode = Mode::Versus; }
        if env("CLIP_SPLIT").is_some() { app.project.versus_view = VersusView::Split; }
        if env("CLIP_HORIZONTAL").is_some() { app.project.orientation = Orientation::Horizontal; }
        if let Some(z) = env("CLIP_ZOOM") { if let Some((a, b)) = z.split_once(',') { app.lane_view = a.parse().ok().zip(b.parse().ok()); } }
        if let Some(i) = env("CLIP_SELECT") { app.selected = i.parse().ok(); }
        if let Some(h) = env("CLIP_HIDE") { app.show_library = !h.contains("library"); app.show_inspector = !h.contains("inspector"); }
        app.write_desktop_file();
        crate::theme::apply(&cc.egui_ctx);
        cc.egui_ctx.set_fonts(crate::theme::fonts(&app.settings.appearance));
        cc.egui_ctx.set_zoom_factor(app.settings.appearance.ui_scale.clamp(0.75, 2.0));
        app
    }

    /// Writes ~/.local/share/applications/clip-thing-idk.desktop pointing at this binary.
    fn write_desktop_file(&self) {
        let Ok(exe) = std::env::current_exe() else { return };
        if exe.to_string_lossy().contains("/deps/") { return; } // test binary
        let Some(home) = std::env::var_os("HOME") else { return };
        let path = PathBuf::from(home).join(".local/share/applications/clip-thing-idk.desktop");
        let text = format!("[Desktop Entry]\nType=Application\nName=clip-thing-idk\nComment=Edit osu! replays into short videos\nExec=\"{}\"\nTerminal=false\nCategories=AudioVideo;Video;\nStartupWMClass=clip-thing-idk\n", exe.display());
        if std::fs::read_to_string(&path).ok().as_deref() != Some(&text) { let _ = std::fs::write(&path, text); }
    }

    fn screenshot_tick(&mut self, ctx: &egui::Context) {
        let ready = self.loading.is_none() && self.library_rx.is_none() && (self.project.replay.as_os_str().is_empty() || load_key(&self.project) == self.loaded_key);
        let Some((path, n)) = &mut self.screenshot else { return };
        ctx.request_repaint();
        if ready && (*n < 30 || self.script.is_empty()) { *n += 1; }
        if *n == 30 && self.script.is_empty() { ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(Default::default())); }
        let shot = ctx.input(|i| i.events.iter().find_map(|e| if let egui::Event::Screenshot { image, .. } = e { Some(image.clone()) } else { None }));
        if let Some(img) = shot {
            let _ = image::save_buffer(&*path, img.as_raw(), img.size[0] as u32, img.size[1] as u32, image::ColorType::Rgba8);
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }

    fn open_replay(&mut self, path: PathBuf) {
        if path == self.project.replay && self.error.is_none() { return; } // already open: keep the edits
        let keep = std::mem::take(&mut self.project);
        // Keep the user's style choices, reset play-specific parts.
        self.project = Project {
            replay: path,
            orientation: keep.orientation,
            template: keep.template,
            hud: keep.hud,
            export: keep.export,
            audio: keep.audio,
            skin: keep.skin,
            camera: crate::project::CameraSettings { keys: vec![], ..keep.camera },
            texts: crate::project::Texts { captions: Some(vec![]), ..Default::default() },
            ..Project::default()
        };
        self.project_path = None;
        self.vt = 0.0;
        self.scroll_to_sel = true;
        self.selected = None;
        self.lane_view = None;
        self.pause();
        self.reload();
    }

    fn open_project(&mut self, f: PathBuf) {
        match Project::load(&f) {
            Ok(mut p) => {
                if p.texts.captions.is_none() { p.texts.captions = Some(vec![]); }
                self.project = p;
                self.saved_json = json(&self.project);
                self.project_path = Some(f);
                self.vt = 0.0;
                self.scroll_to_sel = true;
                self.selected = None;
                self.lane_view = None;
                self.pause();
                self.reload();
            }
            Err(e) => self.error = Some(format!("Could not open project {}: {e:#}", f.display())),
        }
    }

    fn save_project(&mut self, ask: bool) {
        let name = format!("{}.json", self.project.replay.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or("project".into()));
        let path = self.project_path.clone().filter(|_| !ask)
            .or_else(|| rfd::FileDialog::new().add_filter("project", &["json"]).set_file_name(name).save_file());
        let Some(mut path) = path else { return };
        if path.extension().is_none() { path.set_extension("json"); }
        match self.project.save(&path) {
            Ok(()) => { self.set_status(format!("Saved {}", path.display()), false); self.saved_json = json(&self.project); self.project_path = Some(path); }
            Err(e) => self.set_status(format!("Save failed: {e:#}"), true),
        }
    }

    fn set_status(&mut self, s: String, err: bool) { self.status = s; self.status_err = err; }

    /// Starts loading the session for the current project (replaces an in-flight load).
    fn reload(&mut self) {
        self.loaded_key = load_key(&self.project);
        let p = self.project.clone();
        let (tx, rx) = channel();
        std::thread::spawn(move || { let _ = tx.send(compose::load_session(&p)); });
        self.loading = Some(rx);
        self.error = None;
    }

    /// Reload when anything the session is built from changed (opponent, audio levels, skin...).
    /// Waits for the mouse button to be released so a slider drag reloads once.
    fn maybe_reload(&mut self, ctx: &egui::Context) {
        if self.project.replay.as_os_str().is_empty() || ctx.input(|i| i.pointer.any_down()) { return; }
        if load_key(&self.project) != self.loaded_key { self.reload(); }
    }

    fn pause(&mut self) {
        self.playing = false;
        self.play_started = None;
        if let Some(pl) = &mut self.player { pl.pause(); }
    }

    fn play(&mut self) {
        if self.vt >= self.total_ms - 1.0 { self.vt = 0.0; } // at the end: play from the start
        self.playing = true;
        self.play_started = Some((Instant::now(), self.vt));
        if let Some(pl) = &mut self.player { pl.play(self.vt); }
    }

    fn toggle_play(&mut self) { if self.playing { self.pause() } else { self.play() } }

    /// Move the playhead; while playing the audio follows.
    fn seek(&mut self, vt: f64) {
        self.vt = vt.clamp(0.0, self.total_ms);
        if self.playing {
            self.play_started = Some((Instant::now(), self.vt));
            if let Some(pl) = &mut self.player { pl.play(self.vt); }
        }
    }

    fn set_full_play(&mut self, keep_map_pos: bool) {
        let Some(s) = self.session.clone() else { return };
        let map_now = keep_map_pos.then(|| Timeline::new(&self.project, &s.map).map_time_at(self.vt));
        let mut seg = crate::director::full_play(&s.map, &s.sim);
        if matches!(seg.transition, Transition::Cut | Transition::None) { seg.transition = Transition::Fade; }
        self.project.segments = vec![seg];
        self.project.segments_manual = false;
        self.selected = Some(0);
        self.drag = None;
        let new_tl = Timeline::new(&self.project, &s.map);
        self.total_ms = new_tl.total_ms;
        if let Some(m) = map_now {
            self.seek(new_tl.map_to_video(m).unwrap_or(0.0));
        } else {
            self.vt = self.vt.clamp(0.0, new_tl.total_ms);
        }
    }

    fn set_auto_highlight(&mut self) {
        let Some(s) = self.session.clone() else { return };
        let target_s = self.highlight_len.seconds().unwrap_or(30.0);
        let mut seg = crate::director::best_highlight(&s.map, &s.sim, target_s);
        if matches!(seg.transition, Transition::Cut | Transition::None) { seg.transition = Transition::Fade; }
        self.project.segments = vec![seg];
        self.project.segments_manual = true;
        self.selected = Some(0);
        self.drag = None;
        let new_tl = Timeline::new(&self.project, &s.map);
        self.total_ms = new_tl.total_ms;
        let v0 = new_tl.segs.first().map(|v| v.0).unwrap_or(0.0);
        self.seek(v0);
    }

    fn current_segment(&self, tl: &Timeline) -> Option<usize> {
        current_segment_index(&self.project.segments, self.selected, tl, self.vt)
    }

    fn set_in(&mut self, tl: &Timeline, no_snap: bool) {
        let Some(s) = self.session.clone() else { return };
        let Some(i) = self.current_segment(tl) else { return };
        let mut m = tl.map_time_at(self.vt);
        if self.project.snap_cuts && !no_snap { m = snap_beat(&s.map, m); }
        let end = self.project.segments[i].end;
        self.project.segments[i].start = m.clamp(0.0, (end - MIN_SEG_MS).max(0.0));
        self.project.segments[i].locked = true;
        self.project.segments_manual = true;
        self.selected = Some(i);
        self.sort_segments();
        let new_tl = Timeline::new(&self.project, &s.map);
        self.total_ms = new_tl.total_ms;
        if let Some(v0) = self.selected.and_then(|idx| new_tl.segs.get(idx)).map(|v| v.0) {
            self.seek(v0);
        }
    }

    fn set_out(&mut self, tl: &Timeline, no_snap: bool) {
        let Some(s) = self.session.clone() else { return };
        let Some(i) = self.current_segment(tl) else { return };
        let map_end = s.map.end_time() + 2000.0;
        let mut m = tl.map_time_at(self.vt);
        if self.project.snap_cuts && !no_snap { m = snap_beat(&s.map, m); }
        let start = self.project.segments[i].start;
        self.project.segments[i].end = m.clamp(start + MIN_SEG_MS, map_end.max(start + MIN_SEG_MS));
        self.project.segments[i].locked = true;
        self.project.segments_manual = true;
        self.selected = Some(i);
        let new_tl = Timeline::new(&self.project, &s.map);
        self.total_ms = new_tl.total_ms;
        if let Some(&(v0, m0, m1, _)) = new_tl.segs.get(i) {
            let v1 = v0 + (m1 - m0).max(0.0) / new_tl.rate;
            self.seek((v1 - 1.0).max(v0));
        }
    }

    fn sort_segments(&mut self) {
        self.selected = sort_segments_keep_selected(&mut self.project.segments, self.selected);
    }

    fn delete_segment(&mut self, i: usize) {
        if i < self.project.segments.len() { self.project.segments.remove(i); self.project.segments_manual = true; }
        self.selected = None;
        self.drag = None;
    }

    fn sync_audio(&mut self, ctx: &egui::Context, tl: &Timeline) {
        let Some(s) = &self.session else { return };
        let key = format!("{:?}{:?}{}{}", tl.segs.iter().map(|x| (x.1 as i64, x.2 as i64)).collect::<Vec<_>>(), (tl.intro_ms, tl.outro_ms), self.project.audio.fade_ms, Arc::as_ptr(&s.track) as usize);
        if key == self.audio_key { return; }
        // Mid-drag (segment edge, fade slider): rebuild once on release instead of every frame.
        if !self.audio_key.is_empty() && ctx.input(|i| i.pointer.any_down()) { return; }
        self.audio_key = key;
        if let Some(pl) = &mut self.player {
            pl.set_track(Arc::new(tl.audio(&s.track, self.project.audio.fade_ms)));
            if self.playing { pl.play(self.vt); self.play_started = Some((Instant::now(), self.vt)); }
        }
    }

    fn poll(&mut self, ctx: &egui::Context) {
        if let Some(rx) = &self.library_rx {
            match rx.try_recv() {
                Ok(lib) => { self.library = lib; self.library_rx = None; self.scroll_to_sel = true; }
                Err(TryRecvError::Disconnected) => self.library_rx = None,
                Err(TryRecvError::Empty) => ctx.request_repaint_after(std::time::Duration::from_millis(100)),
            }
        }
        if let Some(rx) = &self.loading {
            let res = match rx.try_recv() {
                Ok(r) => Some(r),
                Err(TryRecvError::Disconnected) => Some(Err(anyhow::anyhow!("loading crashed (see terminal)"))),
                Err(TryRecvError::Empty) => { ctx.request_repaint_after(std::time::Duration::from_millis(50)); None }
            };
            if let Some(res) = res {
                self.loading = None;
                match res {
                    Ok(s) => {
                        self.tex = Some(Tex::new(ctx, &s));
                        self.session = Some(Arc::new(s));
                        self.audio_key.clear();
                        if self.project.texts.captions.is_none() { self.project.texts.captions = Some(vec![]); }
                        if self.project.segments.is_empty() { self.set_full_play(false); }
                    }
                    Err(e) => {
                        // A failed opponent/audio reload keeps the current preview; a new replay that fails clears it.
                        if self.session.as_ref().is_some_and(|s| s.replay.path != self.project.replay) {
                            self.session = None;
                            self.tex = None;
                            self.pause();
                        }
                        self.error = Some(format!("{e:#}"));
                    }
                }
            }
        }
        if let Some((prog, rx, _)) = &self.export {
            let res = match rx.try_recv() {
                Ok(r) => Some(r),
                Err(TryRecvError::Disconnected) => Some(Err(anyhow::anyhow!("export crashed (see terminal)"))),
                Err(TryRecvError::Empty) => { ctx.request_repaint_after(std::time::Duration::from_millis(200)); None }
            };
            if let Some(res) = res {
                let cancelled = prog.cancel.load(Relaxed);
                self.export = None;
                match res {
                    Ok(p) => { self.set_status(format!("Exported {}", p.display()), false); self.last_export = Some(p); }
                    Err(_) if cancelled => self.set_status("Export cancelled".into(), false),
                    Err(e) => self.set_status(format!("Export failed: {e:#}"), true),
                }
            }
        }
        // skin follows the project choice
        if self.skin_for.as_ref() != Some(&self.project.skin) {
            self.skin_dir = compose::skin_dir(&self.project);
            self.skin = self.skin_dir.as_ref().and_then(|d| crate::skin::Skin::load(d).ok());
            self.skin_for = Some(self.project.skin.clone());
        }
        if self.opp_skin_for.as_ref() != Some(&self.project.opp_skin) {
            self.opp_skin = compose::opp_skin_dir(&self.project).and_then(|d| crate::skin::Skin::load(&d).ok());
            self.opp_skin_for = Some(self.project.opp_skin.clone());
        }
    }

    fn start_export(&mut self) {
        if self.export.is_some() { return; }
        let Some(s) = self.session.clone() else { return };
        // The export works on snapshots of the session and project, so editing during it is safe.
        let p = self.project.clone();
        let prog = Arc::new(Progress::default());
        let (tx, rx) = channel();
        let pr = prog.clone();
        std::thread::spawn(move || { let _ = tx.send(compose::export(&s, &p, &pr)); });
        self.export = Some((prog, rx, Instant::now()));
        self.set_status(String::new(), false);
    }

    /// Global shortcuts. Consumed before widgets run, so Space never also clicks a focused button.
    fn keys(&mut self, ctx: &egui::Context, tl: Option<&Timeline>) {
        use egui::{Key, KeyboardShortcut as Ks, Modifiers as M};
        let (save_as, save, export) = ctx.input_mut(|i| (
            i.consume_shortcut(&Ks::new(M::COMMAND | M::SHIFT, Key::S)),
            i.consume_shortcut(&Ks::new(M::COMMAND, Key::S)),
            i.consume_shortcut(&Ks::new(M::COMMAND, Key::E)),
        ));
        if save_as || save { self.save_project(save_as); }
        if export { self.start_export(); }
        if ctx.text_edit_focused() || self.session.is_none() { return; }
        let (space, left, right, home, end, del, key_i, key_o, shift) = ctx.input_mut(|i| (
            i.consume_key(M::NONE, Key::Space),
            i.consume_key(M::NONE, Key::ArrowLeft) | i.consume_key(M::SHIFT, Key::ArrowLeft),
            i.consume_key(M::NONE, Key::ArrowRight) | i.consume_key(M::SHIFT, Key::ArrowRight),
            i.consume_key(M::NONE, Key::Home),
            i.consume_key(M::NONE, Key::End),
            i.consume_key(M::NONE, Key::Delete) | i.consume_key(M::NONE, Key::Backspace),
            i.consume_key(M::NONE, Key::I) | i.consume_key(M::SHIFT, Key::I),
            i.consume_key(M::NONE, Key::O) | i.consume_key(M::SHIFT, Key::O),
            i.modifiers.shift,
        ));
        let step = if shift { 1000.0 / self.project.export_settings().fps.max(1) as f64 } else { self.settings.editor.seek_step_s * 1000.0 };
        if space { self.toggle_play(); }
        if left { self.seek(self.vt - step); }
        if right { self.seek(self.vt + step); }
        if home { self.seek(0.0); }
        if end { self.seek(self.total_ms); }
        if key_i { if let Some(tl) = tl { self.set_in(tl, shift); } }
        else if key_o { if let Some(tl) = tl { self.set_out(tl, shift); } }
        if del { if let Some(i) = self.selected { self.delete_segment(i); } }
    }

    fn top_bar(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            if ui.selectable_label(self.show_library, "☰ Library").on_hover_text("Show / hide the replay library").clicked() { self.show_library = !self.show_library; }
            if ui.button("Open replay…").clicked() {
                if let Some(f) = rfd::FileDialog::new().add_filter("osu! replay", &["osr"]).pick_file() { self.open_replay(f); }
            }
            if ui.selectable_label(self.settings_open, "⚙ Settings").clicked() { self.settings_open = !self.settings_open; }
            if ui.button("Open project…").clicked() {
                if let Some(f) = rfd::FileDialog::new().add_filter("project", &["json"]).pick_file() { self.open_project(f); }
            }
            let dirty = self.project_path.is_some() && json(&self.project) != self.saved_json;
            if ui.add_enabled(self.session.is_some(), egui::Button::new(if dirty { "Save project •" } else { "Save project" }))
                .on_hover_text(match &self.project_path { Some(p) => format!("{} (Ctrl+S, Ctrl+Shift+S = save as)", p.display()), None => "Ctrl+S".into() })
                .clicked() { self.save_project(false); }
            ui.separator();
            let p = &mut self.project;
            egui::ComboBox::from_id_salt("mode").selected_text(match p.mode { Mode::Solo => "Solo", Mode::Versus => "1v1" }).show_ui(ui, |ui| {
                ui.selectable_value(&mut p.mode, Mode::Solo, "Solo");
                ui.selectable_value(&mut p.mode, Mode::Versus, "1v1");
            });
            egui::ComboBox::from_id_salt("orient").selected_text(match p.orientation { Orientation::Vertical => "Vertical 9:16", Orientation::Horizontal => "Horizontal 16:9" }).show_ui(ui, |ui| {
                ui.selectable_value(&mut p.orientation, Orientation::Vertical, "Vertical 9:16");
                ui.selectable_value(&mut p.orientation, Orientation::Horizontal, "Horizontal 16:9");
            });
            let templates = crate::cards::builtin_templates();
            let cur = compose::template(p);
            egui::ComboBox::from_id_salt("tpl").selected_text(if p.template.is_none() { format!("Auto ({})", cur.name) } else { cur.name.clone() }).show_ui(ui, |ui| {
                ui.selectable_value(&mut p.template, None, "Auto");
                for t in &templates { ui.selectable_value(&mut p.template, Some(t.id.clone()), &t.name); }
            });
            ui.separator();
            if let Some((prog, _, t0)) = &self.export {
                let (d, t) = (prog.done.load(Relaxed), prog.total.load(Relaxed).max(1));
                let k = d as f32 / t as f32;
                let eta = if d > 0 { t0.elapsed().as_secs_f64() * 1000.0 * (t - d.min(t)) as f64 / d as f64 } else { 0.0 };
                let text = if prog.cancel.load(Relaxed) { "cancelling…".to_string() } else { format!("{:.0}% · {} left", k * 100.0, fmt_ms(eta)) };
                ui.add(egui::ProgressBar::new(k).desired_width(170.0).text(text)).on_hover_text(format!("frame {d}/{t}"));
                if ui.button("Cancel").clicked() { prog.cancel.store(true, Relaxed); }
            } else if ui.add_enabled(self.session.is_some(), egui::Button::new(RichText::new("Export").strong())).on_hover_text("Ctrl+E").clicked() {
                self.start_export();
            }
            if let Some(out) = self.last_export.clone().filter(|_| self.export.is_none() && !self.status_err) {
                if ui.small_button("Open folder").on_hover_text(out.display().to_string()).clicked() { open_path(out.parent().unwrap_or(Path::new("."))); }
            }
            if ui.selectable_label(self.show_inspector, "☰ Inspector").on_hover_text("Show / hide the inspector").clicked() { self.show_inspector = !self.show_inspector; }
            if !self.status.is_empty() {
                let col = if self.status_err { Color32::LIGHT_RED } else { ui.visuals().text_color() };
                ui.add(egui::Label::new(RichText::new(&self.status).color(col)).truncate()).on_hover_text(&self.status);
            }
        });
    }

    fn library_panel(&mut self, ui: &mut Ui) {
        let scanning = self.library_rx.is_some();
        ui.horizontal(|ui| {
            ui.heading("Replays");
            if scanning { ui.spinner(); } else { ui.weak(format!("{}", self.library.len())); }
        });
        ui.add(egui::TextEdit::singleline(&mut self.search).hint_text("search player, map, mods").desired_width(f32::INFINITY));
        ui.horizontal(|ui| {
            for (v, l) in [(0, "All"), (1, "Stable"), (2, "Lazer")] { ui.selectable_value(&mut self.lib_filter, v, l); }
        });
        ui.add_space(2.0);
        let f = self.lib_filter;
        let list: Vec<Entry> = library::search(&self.library, &self.search).into_iter().filter(|e| f == 0 || e.lazer == (f == 2)).cloned().collect();
        if list.is_empty() {
            ui.add_space(20.0);
            ui.vertical_centered(|ui| {
                if scanning { ui.weak("Scanning replays…"); }
                else if self.library.is_empty() { ui.weak("No replays found.\nUse Open replay… to pick a file."); }
                else { ui.weak("No replays match."); }
            });
            return;
        }
        let cur_md5 = self.session.as_ref().map(|s| s.replay.map_md5.clone());
        let mut open = None;
        let mut opp = None;
        let row_h = 38.0;
        let mut area = egui::ScrollArea::vertical().auto_shrink(false);
        if std::mem::take(&mut self.scroll_to_sel) {
            if let Some(i) = list.iter().position(|e| e.path == self.project.replay) {
                let step = row_h + ui.spacing().item_spacing.y;
                area = area.vertical_scroll_offset((i as f32 * step - ui.available_height() / 2.0).max(0.0));
            }
        }
        area.show_rows(ui, row_h, list.len(), |ui, range| {
            for e in &list[range] {
                let sel = e.path == self.project.replay;
                let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), row_h - 2.0), Sense::click());
                let vis = ui.style().interact_selectable(&r, sel);
                if sel || r.hovered() { ui.painter().rect_filled(rect, 3.0, vis.weak_bg_fill); }
                let pt = ui.painter_at(rect.shrink2(vec2(4.0, 0.0)));
                let date = fmt_date(e.timestamp);
                let dw = 64.0;
                pt.text(rect.right_top() + vec2(-4.0, 3.0), egui::Align2::RIGHT_TOP, &date, egui::FontId::proportional(10.0), Color32::GRAY);
                if e.lazer { pt.text(rect.right_top() + vec2(-4.0, 20.0), egui::Align2::RIGHT_TOP, "lazer", egui::FontId::proportional(10.0), Color32::from_rgb(230, 120, 200)); }
                let pt1 = ui.painter_at(Rect::from_min_max(rect.min, pos2(rect.right() - dw, rect.bottom())));
                pt1.text(rect.left_top() + vec2(4.0, 2.0), egui::Align2::LEFT_TOP, &e.map_label, egui::FontId::proportional(12.0), vis.text_color());
                let l2 = format!("{} · {} · {}x · {} miss", e.player, if e.mods.is_empty() { "NM" } else { &e.mods }, e.max_combo, e.counts.miss);
                pt1.text(rect.left_top() + vec2(4.0, 19.0), egui::Align2::LEFT_TOP, l2, egui::FontId::proportional(11.0), Color32::GRAY);
                let r = r.on_hover_text(format!("{}\n{}", e.map_label, e.path.display()));
                if r.clicked() { open = Some(e.path.clone()); }
                r.context_menu(|ui| {
                    let ok = cur_md5.as_ref().is_some_and(|m| m.eq_ignore_ascii_case(&e.map_md5)) && !sel;
                    if ui.add_enabled(ok, egui::Button::new("Use as 1v1 opponent")).on_disabled_hover_text("Needs a replay of the same map as the open one").clicked() { opp = Some(e.path.clone()); ui.close(); }
                    if ui.button("Show in folder").clicked() { open_path(e.path.parent().unwrap_or(Path::new("."))); ui.close(); }
                });
            }
        });
        if let Some(p) = open { self.open_replay(p); }
        if let Some(p) = opp { self.project.opponent = Some(p); self.project.mode = Mode::Versus; }
    }

    fn preview(&mut self, ui: &mut Ui, tl: Option<&Timeline>) {
        let mut avail = ui.available_rect_before_wrap();
        ui.painter().rect_filled(avail, 0.0, Color32::from_gray(18));
        if let Some(e) = self.error.clone() {
            let bg = ui.painter().add(egui::Shape::Noop);
            let inner = ui.scope_builder(egui::UiBuilder::new().max_rect(avail.shrink(8.0)), |ui| {
                ui.horizontal(|ui| {
                    if ui.small_button("✖").on_hover_text("Dismiss").clicked() { self.error = None; }
                    if e.contains("map not found") && ui.button("Pick .osu file…").clicked() {
                        if let Some(f) = rfd::FileDialog::new().add_filter("osu! map", &["osu"]).pick_file() { self.project.map_override = Some(f); }
                    }
                    ui.add(egui::Label::new(RichText::new(&e).color(Color32::from_rgb(255, 170, 170))).wrap());
                });
            });
            let banner = Rect::from_x_y_ranges(avail.x_range(), avail.top()..=inner.response.rect.bottom() + 8.0);
            ui.painter().set(bg, egui::Shape::rect_filled(banner, 0.0, Color32::from_rgb(70, 25, 25)));
            avail.min.y = banner.bottom();
        }
        let (Some(s), Some(tex), Some(tl)) = (self.session.clone(), self.tex.as_ref(), tl) else {
            if self.loading.is_some() { ui.put(Rect::from_center_size(avail.center(), vec2(40.0, 40.0)), egui::Spinner::new()); }
            else if self.error.is_none() { ui.painter().text(avail.center(), egui::Align2::CENTER_CENTER, "Pick a replay on the left (or Open replay…)", egui::FontId::proportional(16.0), Color32::GRAY); }
            return;
        };
        let aspect = if self.project.orientation == Orientation::Vertical { 9.0 / 16.0 } else { 16.0 / 9.0 };
        let (w, h) = if avail.width() / avail.height() > aspect { (avail.height() * aspect, avail.height()) } else { (avail.width(), avail.width() / aspect) };
        let rect = Rect::from_center_size(avail.center(), vec2(w, h));
        let opp_skin = if self.project.opp_skin.is_some() { self.opp_skin.as_ref() } else { self.skin.as_ref() };
        compose::draw_video(&ui.painter_at(rect), rect, &s, &self.project, tl, tex, self.skin.as_ref(), opp_skin, self.vt);
        // a reload (opponent, audio levels...) keeps showing the current session with a spinner
        if self.loading.is_some() { ui.put(Rect::from_min_size(rect.right_top() + vec2(-34.0, 8.0), vec2(26.0, 26.0)), egui::Spinner::new()); }
        let r = ui.allocate_rect(rect, Sense::click());
        if r.clicked() { self.toggle_play(); }
    }

    fn timeline(&mut self, ui: &mut Ui, tl: &Timeline) {
        let Some(s) = self.session.clone() else { return };
        let caps = compose::captions(&s, &self.project, tl);
        let map_end = s.map.end_time() + 2000.0;
        let map_now = tl.map_time_at(self.vt);
        // Follow the playhead when zoomed in and playing.
        if let (true, Some((a, b))) = (self.playing, self.lane_view) {
            if map_now < a || map_now > b { let span = b - a; let a = (map_now - span * 0.1).clamp(0.0, (map_end - span).max(0.0)); self.lane_view = Some((a, a + span)); }
        }
        let shift = ui.input(|i| i.modifiers.shift);
        ui.horizontal_wrapped(|ui| {
            if ui.button(if self.playing { "⏸" } else { "▶" }).on_hover_text("Play / pause (Space)").clicked() { self.toggle_play(); }
            ui.label(RichText::new(format!("{} / {}", fmt_ms(self.vt), fmt_ms(tl.total_ms))).monospace());
            ui.label(RichText::new(format!("map {}", fmt_ms(map_now))).monospace().weak()).on_hover_text("Map time at the playhead");
            if self.playing { ui.weak(format!("{:.0} fps", 1.0 / ui.input(|i| i.stable_dt).max(1e-3))); }
            ui.separator();
            let has_seg = !self.project.segments.is_empty();
            if ui.add_enabled(has_seg, egui::Button::new("Set in")).on_hover_text("Trim current segment start to the playhead (I; Shift: no snap)").clicked() {
                self.set_in(tl, shift);
            }
            if ui.add_enabled(has_seg, egui::Button::new("Set out")).on_hover_text("Trim current segment end to the playhead (O; Shift: no snap)").clicked() {
                self.set_out(tl, shift);
            }
            ui.checkbox(&mut self.project.snap_cuts, "Snap to beat").on_hover_text("Hold Shift while dragging or pressing I/O to place freely");
            ui.separator();
            if ui.button("Full play").on_hover_text("One segment covering the whole play").clicked() {
                self.set_full_play(true);
            }
            let hl_label = |l: Length| match l {
                Length::S15 => "15 s".to_string(),
                Length::S30 => "30 s".into(),
                Length::S60 => "60 s".into(),
                Length::Custom(s) => format!("{s:.0} s"),
                Length::Full => "30 s".into(),
            };
            egui::ComboBox::from_id_salt("hl_len").width(62.0).selected_text(hl_label(self.highlight_len)).show_ui(ui, |ui| {
                for l in [Length::S15, Length::S30, Length::S60] {
                    ui.selectable_value(&mut self.highlight_len, l, hl_label(l));
                }
                let custom = matches!(self.highlight_len, Length::Custom(_));
                if ui.selectable_label(custom, "Custom…").clicked() && !custom { self.highlight_len = Length::Custom(45.0); }
            });
            if let Length::Custom(secs) = &mut self.highlight_len {
                ui.add(egui::DragValue::new(secs).range(3.0..=600.0).suffix(" s"));
            }
            if ui.button("Auto highlight").on_hover_text("Replace segments with one highlight of the chosen length").clicked() {
                self.set_auto_highlight();
            }
            ui.separator();
            if ui.button("+ Segment").on_hover_text("Add a 5 s segment at the playhead (Fade transition)").clicked() {
                let dur = 5000.0 * s.map.rate.max(0.1);
                let mut m = map_now.clamp(0.0, (map_end - dur).max(0.0));
                if self.project.snap_cuts && !shift { m = snap_beat(&s.map, m); }
                m = m.clamp(0.0, (map_end - MIN_SEG_MS).max(0.0));
                let end = (m + dur).min(map_end).max(m + MIN_SEG_MS);
                self.project.segments.push(Segment { start: m, end, transition: Transition::Fade, locked: true, label: "manual".into() });
                self.project.segments_manual = true;
                self.selected = Some(self.project.segments.len() - 1);
                self.sort_segments();
            }
            if ui.button("+ Camera key").on_hover_text("Keyframe the current camera at the playhead (overrides auto follow)").clicked() {
                let cam = crate::director::camera_at(&self.project.camera, &s.replay, &s.map, Some(&s.sim), map_now);
                self.project.camera.keys.push(CamKey { t: map_now, center: [cam.center.x, cam.center.y], zoom: cam.zoom });
                self.project.camera.keys.sort_by(|a, b| a.t.total_cmp(&b.t));
            }
            if !self.project.camera.keys.is_empty() && ui.button("Camera: auto").on_hover_text("Remove all camera keys").clicked() { self.project.camera.keys.clear(); }
            if self.lane_view.is_some() && ui.button("Fit").on_hover_text("Show the whole play").clicked() { self.lane_view = None; }
            ui.weak("⌨ keys").on_hover_text("Space play/pause · ←/→ 5 s (Shift: 1 frame) · Home/End · I/O set in/out (Shift: no snap) · Del removes the selected segment\nCtrl+S save · Ctrl+Shift+S save as · Ctrl+E export\nMap lane: wheel zooms, Shift+wheel pans, drag segments or their edges (Shift: no snapping)");
        });
        let tl = &Timeline::new(&self.project, &s.map);
        let map_now = tl.map_time_at(self.vt);

        // Video scrub bar (video time): intro/outro shaded, cuts in yellow.
        let w = ui.available_width();
        let (bar, resp) = ui.allocate_exact_size(vec2(w, 18.0), Sense::click_and_drag());
        let vx = |t: f64| bar.left() + (t / tl.total_ms.max(1.0)) as f32 * bar.width();
        let p = ui.painter_at(bar.expand(3.0));
        p.rect_filled(bar, 3.0, Color32::from_gray(40));
        let card = Color32::from_rgb(90, 70, 140);
        p.rect_filled(Rect::from_x_y_ranges(bar.left()..=vx(tl.intro_ms), bar.y_range()), 3.0, card);
        p.rect_filled(Rect::from_x_y_ranges(vx(tl.gameplay_end())..=bar.right(), bar.y_range()), 3.0, card);
        for (i, (v0, ..)) in tl.segs.iter().enumerate() {
            if i > 0 { let x = vx(*v0); p.line_segment([pos2(x, bar.top()), pos2(x, bar.bottom())], (2.0, Color32::YELLOW)); }
            if self.selected == Some(i) {
                let v1 = tl.segs.get(i + 1).map(|s| s.0).unwrap_or(tl.gameplay_end());
                p.rect_stroke(Rect::from_x_y_ranges(vx(*v0)..=vx(v1), bar.y_range()), 2.0, (1.5, Color32::WHITE), egui::StrokeKind::Inside);
            }
        }
        let px = vx(self.vt);
        p.line_segment([pos2(px, bar.top() - 2.0), pos2(px, bar.bottom() + 2.0)], (2.0, Color32::WHITE));
        if let Some(pos) = resp.interact_pointer_pos() { self.seek(((pos.x - bar.left()) / bar.width()) as f64 * tl.total_ms); }
        if let Some(h) = resp.hover_pos() { resp.on_hover_text_at_pointer(fmt_ms(((h.x - bar.left()) / bar.width()) as f64 * tl.total_ms)); }

        // Caption lane (video time).
        let (clane, _) = ui.allocate_exact_size(vec2(w, 14.0), Sense::hover());
        let p = ui.painter_at(clane);
        p.rect_filled(clane, 2.0, Color32::from_gray(24));
        if caps.is_empty() { p.text(clane.left_center() + vec2(4.0, 0.0), egui::Align2::LEFT_CENTER, "no captions", egui::FontId::proportional(9.0), Color32::from_gray(90)); }
        for (i, c) in caps.iter().enumerate() {
            let r = Rect::from_x_y_ranges(vx(c.t)..=vx(c.t + c.dur).max(vx(c.t) + 3.0), clane.y_range());
            p.rect_filled(r, 2.0, Color32::from_rgb(70, 120, 170));
            ui.painter_at(r.intersect(clane)).text(r.left_center() + vec2(3.0, 0.0), egui::Align2::LEFT_CENTER, &c.text, egui::FontId::proportional(9.0), Color32::WHITE);
            let cr = ui.interact(r, ui.id().with(("cap", i)), Sense::click()).on_hover_text(format!("caption “{}”\n{} – {}", c.text, fmt_ms(c.t), fmt_ms(c.t + c.dur)));
            if cr.clicked() { self.seek(c.t); }
        }

        // Map lane: the whole play (or the zoomed window); segments draggable.
        let (m0, m1) = self.lane_view.unwrap_or((0.0, map_end));
        let (lane, lresp) = ui.allocate_exact_size(vec2(w, 46.0), Sense::click());
        let mx = |m: f64| lane.left() + ((m - m0) / (m1 - m0)) as f32 * lane.width();
        let mof = |x: f32| m0 + ((x - lane.left()) / lane.width()) as f64 * (m1 - m0);
        let snap_on = self.project.snap_cuts && !shift;
        let snap = |m: f64| if snap_on { snap_beat(&s.map, m) } else { m };
        let ptr = ui.input(|i| i.pointer.interact_pos());
        let mut remove = None;
        let mut seek_to = None;
        let multi = self.project.segments.len() >= 2;
        for i in 0..self.project.segments.len() {
            let seg = self.project.segments[i].clone();
            let r = Rect::from_x_y_ranges(mx(seg.start)..=mx(seg.end), lane.top() + 10.0..=lane.bottom() - 8.0);
            if r.right() < lane.left() || r.left() > lane.right() { continue; }
            let body = ui.interact(r.intersect(lane), ui.id().with(("seg", i)), Sense::click_and_drag());
            let ew = (r.width() / 3.0).clamp(3.0, 8.0);
            let el = ui.interact(Rect::from_center_size(pos2(r.left(), r.center().y), vec2(ew, r.height())), ui.id().with(("edge", i, 0)), Sense::drag());
            let er = ui.interact(Rect::from_center_size(pos2(r.right(), r.center().y), vec2(ew, r.height())), ui.id().with(("edge", i, 1)), Sense::drag());
            for (resp, kind) in [(&body, 2u8), (&el, 0), (&er, 1)] {
                if resp.drag_started() { if let Some(pp) = ptr { self.drag = Some((i, kind, mof(pp.x) - seg.start)); self.selected = Some(i); } }
            }
            if el.hovered() || er.hovered() || matches!(self.drag, Some((j, k, _)) if j == i && k < 2) { ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal); }
            else if body.hovered() || matches!(self.drag, Some((j, 2, _)) if j == i) { ui.ctx().set_cursor_icon(if self.drag.is_some() { egui::CursorIcon::Grabbing } else { egui::CursorIcon::Grab }); }
            if body.clicked() {
                self.selected = Some(i);
                seek_to = tl.segs.get(i).map(|&(v0, m0, m1, _)| {
                    body.interact_pointer_pos().map_or(v0, |pos| v0 + (mof(pos.x).clamp(m0, m1) - m0) / tl.rate)
                });
            }
            let body = if self.drag.is_none() {
                body.on_hover_ui(|ui| {
                    ui.strong(if seg.label.is_empty() { "segment" } else { &seg.label });
                    ui.label(format!("map {} – {}  ({:.1} s in the video)", fmt_ms(seg.start), fmt_ms(seg.end), (seg.end - seg.start) / tl.rate / 1000.0));
                    if let Some(v) = tl.segs.get(i) { ui.label(format!("starts at {} in the video", fmt_ms(v.0))); }
                    ui.weak("drag to move · drag edges to trim · I/O set in/out · right-click for options");
                })
            } else { body };
            let sg = &mut self.project.segments[i];
            body.context_menu(|ui| {
                if multi && i > 0 {
                    ui.menu_button("Transition in", |ui| { for t in TRANSITIONS { if ui.selectable_label(sg.transition == t, format!("{t:?}")).clicked() { sg.transition = t; } } });
                }
                if ui.button("Delete").clicked() { remove = Some(i); ui.close(); }
            });
        }
        if let Some((i, kind, off)) = self.drag {
            if !ui.input(|i| i.pointer.primary_down()) {
                self.drag = None;
                self.sort_segments();
            } else if let (Some(pp), Some(seg)) = (ptr, self.project.segments.get_mut(i)) {
                let m = mof(pp.x);
                let (a, b) = (seg.start, seg.end);
                match kind {
                    0 => seg.start = snap(m).min(seg.end - MIN_SEG_MS).max(0.0),
                    1 => seg.end = snap(m).min(map_end).max(seg.start + MIN_SEG_MS),
                    _ => { let len = b - a; seg.start = snap(m - off).min(map_end - len).max(0.0); seg.end = seg.start + len; }
                }
                if (a, b) != (seg.start, seg.end) { seg.locked = true; self.project.segments_manual = true; }
            }
        }
        if let Some(i) = remove { self.delete_segment(i); }
        // Wheel zooms around the pointer, horizontal wheel / Shift+wheel pans.
        if let Some(h) = ui.ctx().pointer_hover_pos().filter(|h| lane.contains(*h)) {
            let d = ui.input(|i| i.smooth_scroll_delta);
            if d != egui::Vec2::ZERO {
                let span0 = m1 - m0;
                let span = (span0 * (-(d.y as f64) * 0.004).exp()).clamp(1000.0, map_end);
                let k = ((h.x - lane.left()) / lane.width()) as f64;
                let a = (mof(h.x) - k * span - d.x as f64 * span / lane.width() as f64).clamp(0.0, (map_end - span).max(0.0));
                self.lane_view = if span >= map_end - 1.0 { None } else { Some((a, a + span)) };
            }
        }
        // Paint (after the edits above so a drag shows this frame's position).
        let p = ui.painter_at(lane);
        p.rect_filled(lane, 3.0, Color32::from_gray(28));
        // beat grid once beats are far enough apart to read
        let (_, beat) = s.map.beat_at(m0);
        if beat * lane.width() as f64 / (m1 - m0) >= 6.0 {
            let mut t = s.map.snap_to_beat(m0);
            for _ in 0..4000 {
                if t > m1 { break; }
                p.line_segment([pos2(mx(t), lane.top()), pos2(mx(t), lane.bottom())], (1.0, Color32::from_gray(38)));
                t += s.map.beat_at(t).1.max(10.0);
            }
        }
        let vis: Vec<_> = s.map.objects.iter().filter(|o| o.start >= m0 && o.start <= m1).collect();
        for o in vis.iter().step_by((vis.len() / 800).max(1)) {
            let x = mx(o.start);
            p.line_segment([pos2(x, lane.bottom() - 6.0), pos2(x, lane.bottom())], (1.0, Color32::from_gray(80)));
        }
        for e in s.sim.events.iter().filter(|e| matches!(e.kind, crate::sim::EventKind::Object(crate::sim::Judgement::Miss))) {
            let x = mx(e.t);
            p.line_segment([pos2(x, lane.top()), pos2(x, lane.top() + 8.0)], (2.0, Color32::RED));
        }
        for (i, seg) in self.project.segments.iter().enumerate() {
            let r = Rect::from_x_y_ranges(mx(seg.start)..=mx(seg.end), lane.top() + 10.0..=lane.bottom() - 8.0);
            let col = if self.selected == Some(i) { Color32::from_rgb(230, 160, 60) } else { Color32::from_rgb(80, 150, 230) };
            p.rect_filled(r, 2.0, col.gamma_multiply(0.7));
            if self.selected == Some(i) { p.rect_stroke(r, 2.0, (1.5, Color32::WHITE), egui::StrokeKind::Inside); }
            ui.painter_at(r.intersect(lane)).text(r.left_top() + vec2(3.0, 1.0), egui::Align2::LEFT_TOP, &seg.label, egui::FontId::proportional(10.0), Color32::WHITE);
        }
        let x = mx(map_now);
        p.line_segment([pos2(x, lane.top()), pos2(x, lane.bottom())], (1.5, Color32::WHITE));
        if let Some(h) = ui.ctx().pointer_hover_pos().filter(|h| lane.contains(*h) && self.drag.is_none()) {
            p.line_segment([pos2(h.x, lane.top()), pos2(h.x, lane.bottom())], (1.0, Color32::from_white_alpha(60)));
            p.text(pos2(h.x + 4.0, lane.bottom() - 2.0), egui::Align2::LEFT_BOTTOM, fmt_ms(mof(h.x)), egui::FontId::monospace(9.0), Color32::from_gray(170));
        }
        if let Some((_, _, _)) = self.drag {
            // show where the dragged edge snapped to
            p.text(lane.right_top() + vec2(-4.0, 1.0), egui::Align2::RIGHT_TOP, if snap_on { "snapped to beat (Shift = free)" } else { "free" }, egui::FontId::proportional(9.0), Color32::from_gray(170));
        }
        if lresp.clicked() {
            if let Some(pos) = lresp.interact_pointer_pos() {
                self.selected = None;
                if let Some(v) = tl.map_to_video(mof(pos.x)) { seek_to = Some(v); }
            }
        }

        // Camera lane: keyframes as diamonds (map time).
        let (cl, _) = ui.allocate_exact_size(vec2(w, 16.0), Sense::hover());
        let p = ui.painter_at(cl);
        p.rect_filled(cl, 2.0, Color32::from_gray(24));
        if self.project.camera.keys.is_empty() { p.text(cl.left_center() + vec2(4.0, 0.0), egui::Align2::LEFT_CENTER, "camera: auto", egui::FontId::proportional(9.0), Color32::from_gray(90)); }
        let mut remove_key = None;
        for (i, k) in self.project.camera.keys.iter().enumerate() {
            let x = mx(k.t);
            if x < cl.left() - 6.0 || x > cl.right() + 6.0 { continue; }
            let c = pos2(x, cl.center().y);
            p.add(egui::Shape::convex_polygon(vec![c + vec2(0.0, -6.0), c + vec2(6.0, 0.0), c + vec2(0.0, 6.0), c + vec2(-6.0, 0.0)], Color32::from_rgb(120, 220, 140), egui::Stroke::NONE));
            let kr = ui.interact(Rect::from_center_size(c, vec2(12.0, 16.0)), ui.id().with(("cam", i)), Sense::click())
                .on_hover_text(format!("camera key {}\nx {:.0} y {:.0} zoom {:.2}\nclick: go there · right-click: delete", fmt_ms(k.t), k.center[0], k.center[1], k.zoom));
            if kr.clicked() { seek_to = tl.map_to_video(k.t); }
            kr.context_menu(|ui| { if ui.button("Delete key").clicked() { remove_key = Some(i); ui.close(); } });
        }
        if let Some(i) = remove_key { self.project.camera.keys.remove(i); }
        if let Some(v) = seek_to { self.seek(v); }
    }

    fn inspector(&mut self, ui: &mut Ui) {
        let s = self.session.clone();
        let mut seek_to = None;
        // Player pictures (intro/results cards), stored per player name.
        if let Some(s) = &s {
            let mut names = vec![s.replay.player.clone()];
            if let Some((r, _)) = &s.opp { names.push(r.player.clone()); }
            ui.horizontal_wrapped(|ui| {
                for name in names {
                    let has = compose::avatar_path(&name).exists();
                    if ui.button(format!("{} picture{}", name, if has { " ✔" } else { "…" })).on_hover_text("Shown on the intro/results cards").clicked() {
                        if let Some(f) = rfd::FileDialog::new().add_filter("image", &["png", "jpg", "jpeg", "webp"]).pick_file() {
                            match compose::set_avatar(&name, &f) {
                                Ok(()) => self.tex = Some(Tex::new(ui.ctx(), s)),
                                Err(e) => self.error = Some(format!("{e:#}")),
                            }
                        }
                    }
                }
            });
        }
        egui::ScrollArea::vertical().show(ui, |ui| {
            let p = &mut self.project;
            if let Some(s) = &s {
                ui.heading(format!("{} - {}", s.map.artist, s.map.title));
                ui.label(format!("[{}] by {} · {:.2}★ · {}", s.map.version, s.map.creator, s.map.stars, s.replay.mods.label()));
                let ok = s.sim.matches(&s.replay);
                let c = s.replay.counts; let sc = s.sim.counts;
                ui.label(RichText::new(format!("Judgements: replay {}/{}/{}/{}x  sim {}/{}/{}/{}x {}", c.n300, c.n100, c.n50, c.miss, sc.n300, sc.n100, sc.n50, sc.miss, if ok { "✔" } else { "≠" }))
                    .color(if ok { Color32::LIGHT_GREEN } else { Color32::YELLOW }));
                ui.separator();
            } else {
                ui.weak("Open a replay to edit it.");
                return;
            }
            section("Segments", true).show(ui, |ui| {
                let tl = s.as_ref().map(|s| Timeline::new(p, &s.map));
                let rate = tl.as_ref().map_or(1.0, |t| t.rate);
                let multi = p.segments.len() >= 2;
                if p.segments.is_empty() {
                    ui.weak("No segments. Use Full play, Auto highlight, or + Segment.");
                }
                let mut remove = None;
                for (i, sg) in p.segments.iter_mut().enumerate() {
                    ui.horizontal(|ui| {
                        let name = format!("{} {}", i + 1, if sg.label.is_empty() { "segment" } else { &sg.label });
                        if ui.selectable_label(self.selected == Some(i), name).on_hover_text("Select and jump to it").clicked() {
                            self.selected = Some(i);
                            seek_to = tl.as_ref().and_then(|t| t.segs.get(i)).map(|v| v.0);
                        }
                        ui.weak(format!("{:.1} s", (sg.end - sg.start) / rate / 1000.0));
                    });
                    ui.horizontal(|ui| {
                        let mut a = sg.start / 1000.0; let mut b = sg.end / 1000.0;
                        let ch = ui.add(egui::DragValue::new(&mut a).speed(0.05).suffix(" s").max_decimals(2)).changed() | ui.add(egui::DragValue::new(&mut b).speed(0.05).suffix(" s").max_decimals(2)).changed();
                        if ch { sg.start = (a * 1000.0).max(0.0); sg.end = (b * 1000.0).max(sg.start + MIN_SEG_MS); sg.locked = true; p.segments_manual = true; }
                        if multi && i > 0 {
                            egui::ComboBox::from_id_salt(("tr", i)).width(70.0).selected_text(format!("{:?}", sg.transition)).show_ui(ui, |ui| { for t in TRANSITIONS { ui.selectable_value(&mut sg.transition, t, format!("{t:?}")); } });
                        }
                        if ui.small_button("✖").on_hover_text("Delete (Del)").clicked() { remove = Some(i); }
                    });
                }
                if let Some(i) = remove { p.segments.remove(i); p.segments_manual = true; self.selected = None; }
                if multi {
                    ui.horizontal(|ui| {
                        ui.label("All cuts:");
                        egui::ComboBox::from_id_salt("deftr").selected_text(p.default_transition.map(|t| format!("{t:?}")).unwrap_or("Per segment".into())).show_ui(ui, |ui| {
                            ui.selectable_value(&mut p.default_transition, None, "Per segment");
                            for t in TRANSITIONS { ui.selectable_value(&mut p.default_transition, Some(t), format!("{t:?}")); }
                        });
                    });
                }
                ui.checkbox(&mut p.intro, "Intro card");
                ui.checkbox(&mut p.outro, "Results card");
            });
            if p.mode == Mode::Versus {
                section("1v1", true).show(ui, |ui| {
                    ui.horizontal(|ui| { ui.selectable_value(&mut p.versus_view, VersusView::Overlay, "Overlay"); ui.selectable_value(&mut p.versus_view, VersusView::Split, "Split"); });
                    ui.horizontal(|ui| {
                        if p.opponent.is_some() && ui.small_button("✖").on_hover_text("Remove the opponent").clicked() { p.opponent = None; }
                        let name = s.as_ref().and_then(|s| s.opp.as_ref()).map(|o| o.0.player.clone())
                            .or_else(|| p.opponent.as_ref().and_then(|o| o.file_name()).map(|f| f.to_string_lossy().to_string()));
                        let r = ui.add(egui::Label::new(format!("Opponent: {}", name.as_deref().unwrap_or("none — pick one below, or right-click a replay"))).truncate());
                        if let Some(o) = &p.opponent { r.on_hover_text(o.display().to_string()); }
                    });
                    if let Some(s) = &s {
                        let same = library::same_map(&self.library, &s.replay.map_md5, &p.replay);
                        let md5 = s.replay.map_md5.to_ascii_lowercase();
                        if self.online.as_ref().is_none_or(|(m, _)| *m != md5) { self.online = Some((md5.clone(), library::online_replays(&md5))); }
                        let online = self.online.as_ref().map(|(_, v)| &v[..]).unwrap_or(&[]);
                        let mut pick = None;
                        let row = |e: &library::Entry| format!("{} · {} · {}x · {} miss · {}", e.player, e.mods, e.max_combo, e.counts.miss, fmt_date(e.timestamp));
                        ui.label("Your replays");
                        if same.is_empty() { ui.weak(if self.library_rx.is_some() { "Scanning replays…" } else { "No other local replays of this map." }); }
                        for e in same.iter().take(20) {
                            if ui.selectable_label(p.opponent.as_ref() == Some(&e.path), row(e)).clicked() { pick = Some(e.path.clone()); }
                        }
                        ui.label("Leaderboard replays you watched in osu!").on_hover_text("osu!stable keeps every leaderboard replay you watched in Data/r");
                        if online.is_empty() { ui.weak("None cached. Watch one from the map's leaderboard in osu!stable, or pick an .osr."); }
                        for e in online.iter().take(50) {
                            if ui.selectable_label(p.opponent.as_ref() == Some(&e.path), format!("{} · {}", row(e), e.score)).clicked() { pick = Some(e.path.clone()); }
                        }
                        if ui.button("Pick .osr…").clicked() { pick = rfd::FileDialog::new().add_filter("osu! replay", &["osr"]).pick_file(); }
                        if let Some(o) = pick { p.opponent = Some(o); }
                    }
                });
            }
            section("Camera", false).show(ui, |ui| {
                ui.checkbox(&mut p.camera.follow, "Follow cursor (vertical)");
                ui.add(egui::Slider::new(&mut p.camera.smoothing, 0.0..=1.0).text("smoothing"));
                ui.add(egui::Slider::new(&mut p.camera.zoom, 1.0..=3.0).text("zoom"));
                ui.checkbox(&mut p.camera.punch_in, "Punch-in on peaks");
                if !p.camera.keys.is_empty() {
                    ui.label("Keyframes (override auto follow):");
                    let mut remove = None;
                    for (i, k) in p.camera.keys.iter_mut().enumerate() {
                        ui.horizontal(|ui| {
                            ui.label(fmt_ms(k.t));
                            ui.add(egui::DragValue::new(&mut k.center[0]).range(0.0..=512.0).prefix("x "));
                            ui.add(egui::DragValue::new(&mut k.center[1]).range(0.0..=384.0).prefix("y "));
                            ui.add(egui::DragValue::new(&mut k.zoom).range(0.5..=4.0).speed(0.01).prefix("zoom "));
                            if ui.small_button("✖").clicked() { remove = Some(i); }
                        });
                    }
                    if let Some(i) = remove { p.camera.keys.remove(i); }
                }
            });
            section("Text", false).show(ui, |ui| {
                let Some(s) = &s else { return };
                ui.horizontal(|ui| {
                    ui.label("Title");
                    if ui.small_button("Copy").clicked() { ui.ctx().copy_text(compose::title(s, p)); }
                });
                let variants = compose::title_variants(s);
                egui::ComboBox::from_id_salt("variant").selected_text(format!("Auto variant {}", p.texts.variant + 1)).show_ui(ui, |ui| {
                    for (i, v) in variants.iter().enumerate() { ui.selectable_value(&mut p.texts.variant, i, v); }
                });
                let mut t = p.texts.title.clone().unwrap_or_else(|| compose::title(s, p));
                if ui.add(egui::TextEdit::multiline(&mut t).desired_rows(2).desired_width(f32::INFINITY)).on_hover_text("Fields: {player} {opponent} {artist} {title} {diff} {creator} {mods} {pp} {acc} {combo} {max_combo} {stars} {misses} {fc} {rank}").changed() { p.texts.title = Some(t); }
                if let Some(t) = &p.texts.title {
                    if t.contains('{') { ui.label(RichText::new(compose::title(s, p)).weak()); }
                    ui.horizontal(|ui| {
                        if ui.small_button("Reset to auto").clicked() { p.texts.title = None; }
                        if ui.small_button("Save as my template").clicked() {
                            if let Err(e) = compose::save_user_template(p.texts.title.as_deref().unwrap_or_default()) { self.status = format!("{e:#}"); self.status_err = true; } else { self.status = "Template saved".into(); self.status_err = false; }
                        }
                    });
                }
                ui.horizontal(|ui| {
                    ui.label("Description");
                    if ui.small_button("Copy").clicked() { ui.ctx().copy_text(compose::description(s, p)); }
                    if ui.small_button("Copy title + description").clicked() { ui.ctx().copy_text(format!("{}\n\n{}", compose::title(s, p), compose::description(s, p))); }
                });
                let mut d = p.texts.description.clone().unwrap_or_else(|| compose::description(s, p));
                if ui.add(egui::TextEdit::multiline(&mut d).desired_rows(4).desired_width(f32::INFINITY)).changed() { p.texts.description = Some(d); }
                if p.texts.description.is_some() && ui.small_button("Reset description to auto").clicked() { p.texts.description = None; }
                ui.label("Captions");
                let tl = Timeline::new(p, &s.map);
                let mut caps = compose::captions(s, p, &tl);
                let mut edited = false;
                let mut remove = None;
                for (i, c) in caps.iter_mut().enumerate() {
                    ui.horizontal(|ui| {
                        if ui.small_button("⏵").on_hover_text("Go to this caption").clicked() { seek_to = Some(c.t); }
                        edited |= ui.add(egui::DragValue::new(&mut c.t).speed(10.0).suffix(" ms")).changed();
                        edited |= ui.add(egui::TextEdit::singleline(&mut c.text).desired_width(150.0)).changed();
                        if ui.small_button("✖").clicked() { remove = Some(i); }
                    });
                }
                if let Some(i) = remove { caps.remove(i); edited = true; }
                if ui.small_button("+ caption at playhead").clicked() { caps.push(Caption { t: self.vt, dur: 2000.0, text: "text".into() }); caps.sort_by(|a, b| a.t.total_cmp(&b.t)); edited = true; }
                if edited { p.texts.captions = Some(caps); }
            });
            section("Thumbnail", false).show(ui, |ui| {
                ui.label(match p.thumbnail.time { None => "Frame: clip midpoint (auto)".into(), Some(t) => format!("Frame: map {}", fmt_ms(t)) });
                ui.horizontal(|ui| {
                    if let Some(s) = &s {
                        if ui.button("Use current frame").clicked() { p.thumbnail.time = Some(Timeline::new(p, &s.map).map_time_at(self.vt)); }
                    }
                    if p.thumbnail.time.is_some() && ui.small_button("Auto frame").clicked() { p.thumbnail.time = None; }
                });
                let mut t = p.thumbnail.text.clone().unwrap_or_default();
                if ui.add(egui::TextEdit::singleline(&mut t).hint_text("text (empty = title)")).changed() { p.thumbnail.text = if t.is_empty() { None } else { Some(t) }; }
            });
            section("Template elements", false).show(ui, |ui| {
                let t = compose::template(p);
                for id in crate::cards::element_ids(&t) {
                    let idx = p.overrides.iter().position(|o| o.id == id);
                    ui.horizontal(|ui| {
                        ui.label(id);
                        let mut o = idx.map(|i| p.overrides[i].clone()).unwrap_or(crate::project::ElementOverride { id: id.to_string(), ..Default::default() });
                        let mut ch = ui.checkbox(&mut o.hidden, "hide").changed();
                        let mut sc = o.scale.unwrap_or(1.0);
                        if ui.add(egui::DragValue::new(&mut sc).speed(0.01).range(0.2..=3.0).prefix("×")).changed() { o.scale = Some(sc); ch = true; }
                        let mut pos = o.pos.unwrap_or([f32::NAN; 2]);
                        if pos[0].is_nan() { if ui.small_button("move").clicked() { o.pos = Some([0.5, 0.5]); ch = true; } } else {
                            ch |= ui.add(egui::DragValue::new(&mut pos[0]).speed(0.005).range(0.0..=1.0)).changed() | ui.add(egui::DragValue::new(&mut pos[1]).speed(0.005).range(0.0..=1.0)).changed();
                            o.pos = Some(pos);
                        }
                        let mut col = o.color.map(|c| Color32::from_rgba_unmultiplied(c[0], c[1], c[2], c[3])).unwrap_or(Color32::WHITE);
                        if ui.color_edit_button_srgba(&mut col).changed() { o.color = Some(col.to_srgba_unmultiplied()); ch = true; }
                        let mut txt = o.text.clone().unwrap_or_default();
                        if ui.add(egui::TextEdit::singleline(&mut txt).desired_width(80.0).hint_text("text")).changed() { o.text = if txt.is_empty() { None } else { Some(txt) }; ch = true; }
                        if idx.is_some() && ui.small_button("↺").on_hover_text("Back to template default").clicked() { p.overrides.retain(|x| x.id != id); return; }
                        if ch { match idx { Some(i) => p.overrides[i] = o, None => p.overrides.push(o) } }
                    });
                }
            });
            section("HUD", false).show(ui, |ui| {
                let h = &mut p.hud;
                ui.checkbox(&mut h.combo, "Combo"); ui.checkbox(&mut h.accuracy, "Accuracy"); ui.checkbox(&mut h.pp, "Live pp");
                ui.checkbox(&mut h.score, "Score"); ui.checkbox(&mut h.key_overlay, "Key overlay"); ui.checkbox(&mut h.hit_errors, "Hit error bar");
                ui.checkbox(&mut h.score_bar, "1v1 score bar");
            });
            section("Skin", false).show(ui, |ui| {
                ui.label(match &p.skin {
                    None => format!("Auto: {}", self.skin_dir.as_ref().map(|d| d.display().to_string()).unwrap_or("built-in".into())),
                    Some(d) if d.as_os_str().is_empty() => "Built-in plain style".into(),
                    Some(d) => d.display().to_string(),
                });
                ui.horizontal(|ui| {
                    if ui.selectable_label(p.skin.is_none(), "Auto").clicked() { p.skin = None; }
                    if ui.selectable_label(p.skin.as_ref().is_some_and(|d| d.as_os_str().is_empty()), "Built-in").clicked() { p.skin = Some(PathBuf::new()); }
                    if ui.button("Pick folder…").clicked() { if let Some(d) = rfd::FileDialog::new().set_directory(crate::data::stable::stable_dir().join("Skins")).pick_folder() { p.skin = Some(d); } }
                });
                if p.mode == Mode::Versus {
                    ui.horizontal(|ui| {
                        ui.label("Opponent");
                        crate::settings::skin::skin_picker(ui, "opp_skin", &mut p.opp_skin, "Same as player 1");
                    }).response.on_hover_text("Used for the opponent's half in Split view; Overlay shares player 1's skin");
                }
            });
            section("Audio", false).show(ui, |ui| {
                let a = &mut p.audio;
                ui.add(egui::Slider::new(&mut a.music, 0.0..=1.0).text("music"));
                ui.add(egui::Slider::new(&mut a.hitsounds, 0.0..=1.0).text("hitsounds"));
                ui.checkbox(&mut a.hitsounds_on, "Hitsounds");
                ui.add(egui::Slider::new(&mut a.fade_ms, 0.0..=3000.0).text("fade ms"));
                ui.weak("Levels apply when you let go of the slider.");
            });
            section("Export", false).show(ui, |ui| {
                let mut e = p.export_settings();
                let mut ch = false;
                ui.horizontal(|ui| { ui.label("Size"); ch |= ui.add(egui::DragValue::new(&mut e.width).range(240..=3840)).changed(); ui.label("×"); ch |= ui.add(egui::DragValue::new(&mut e.height).range(240..=3840)).changed(); });
                ui.horizontal(|ui| { ui.label("FPS"); ch |= ui.add(egui::DragValue::new(&mut e.fps).range(24..=240)).changed(); ui.label("kbit/s"); ch |= ui.add(egui::DragValue::new(&mut e.bitrate).range(1000..=100000).speed(100)).changed(); });
                egui::ComboBox::from_id_salt("codec").selected_text(&e.codec).show_ui(ui, |ui| { for c in ["h264_nvenc", "hevc_nvenc", "libx264"] { ch |= ui.selectable_value(&mut e.codec, c.to_string(), c).changed(); } });
                ui.horizontal(|ui| {
                    ui.label("Folder");
                    if ui.button("…").on_hover_text("Choose the output folder").clicked() { if let Some(d) = rfd::FileDialog::new().pick_folder() { e.out_dir = d; ch = true; } }
                    if ui.small_button("Open").clicked() { open_path(&e.out_dir); }
                    ui.add(egui::Label::new(e.out_dir.display().to_string()).truncate());
                });
                if ch { p.export = Some(e); }
                if p.export.is_some() && ui.small_button("Reset to auto").clicked() { p.export = None; }
                if let Some(out) = &self.last_export {
                    ui.separator();
                    ui.label("Last export (video, .png thumbnail, .txt title + description):");
                    ui.add(egui::Label::new(RichText::new(out.display().to_string()).monospace()).wrap());
                    ui.horizontal(|ui| {
                        if ui.button("Open folder").clicked() { open_path(out.parent().unwrap_or(Path::new("."))); }
                        if ui.button("Play video").clicked() { open_path(out); }
                        if ui.small_button("Copy path").clicked() { ui.ctx().copy_text(out.display().to_string()); }
                    });
                }
            });
        });
        if let Some(v) = seek_to { self.seek(v); }
    }
}

/// Everything the loaded session depends on; a change reloads it.
fn load_key(p: &Project) -> String {
    let opp = p.opponent.as_ref().filter(|_| p.mode == Mode::Versus);
    format!("{:?}|{:?}|{:?}|{}|{}|{}|{:?}", p.replay, p.map_override, opp, p.audio.music, p.audio.hitsounds, p.audio.hitsounds_on, p.skin)
}

fn json(p: &Project) -> String { serde_json::to_string(p).unwrap_or_default() }

/// Collapsing inspector section; CLIP_SECTIONS=Text,Export opens them (screenshot checks).
fn section(name: &str, open: bool) -> egui::CollapsingHeader {
    let env = std::env::var("CLIP_SECTIONS").is_ok_and(|v| v.split(',').any(|x| x.trim() == name));
    egui::CollapsingHeader::new(name).default_open(open || env)
}

/// Open a file/folder with the desktop's default app (waited on a thread: no zombies).
fn open_path(p: &Path) {
    let p = p.to_path_buf();
    std::thread::spawn(move || { let _ = std::process::Command::new("xdg-open").arg(p).status(); });
}

const TRANSITIONS: [Transition; 5] = [Transition::Fade, Transition::Cut, Transition::Zoom, Transition::Flash, Transition::None];

fn snap_beat(map: &crate::data::Map, t: f64) -> f64 {
    let (_, len) = map.beat_at(t);
    if len > 1.0 && len.is_finite() { map.snap_to_beat(t) } else { t }
}

fn current_segment_index(segments: &[Segment], selected: Option<usize>, tl: &Timeline, vt: f64) -> Option<usize> {
    if let Some(i) = selected.filter(|&i| i < segments.len()) {
        return Some(i);
    }
    if segments.is_empty() { return None; }
    match tl.at(vt) {
        compose::Part::Gameplay { seg, .. } if seg < segments.len() => Some(seg),
        compose::Part::Intro { .. } => Some(0),
        compose::Part::Outro { .. } => Some(segments.len() - 1),
        _ => Some(0),
    }
}

fn sort_segments_keep_selected(segments: &mut Vec<Segment>, selected: Option<usize>) -> Option<usize> {
    let mut order: Vec<usize> = (0..segments.len()).collect();
    order.sort_by(|&a, &b| segments[a].start.total_cmp(&segments[b].start));
    let mut slots: Vec<Option<Segment>> = std::mem::take(segments).into_iter().map(Some).collect();
    *segments = order.iter().map(|&i| slots[i].take().unwrap()).collect();
    selected.and_then(|s| order.iter().position(|&i| i == s))
}

fn fmt_ms(ms: f64) -> String {
    let s = (ms / 1000.0).max(0.0);
    format!("{}:{:04.1}", (s / 60.0) as u32, s % 60.0)
}

/// Unix seconds -> "YYYY-MM-DD" (UTC; civil-from-days).
fn fmt_date(unix: i64) -> String {
    if unix <= 0 { return String::new(); }
    let z = unix.div_euclid(86400) + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    format!("{}-{:02}-{:02}", yoe + era * 400 + (m <= 2) as i64, m, d)
}

/// CLIP_INPUT="key:Delete;key:shift+ArrowRight;click:x,y;drag:x0,y0,x1,y1;wheel:x,y,dy;wait"
/// -> one batch of egui events per frame (screenshot-mode checks of keyboard and mouse handling).
fn parse_script(s: &str) -> std::collections::VecDeque<Vec<egui::Event>> {
    use egui::{Event, Modifiers, PointerButton::Primary};
    let mut out = std::collections::VecDeque::new();
    let nums = |a: &str| a.split(',').filter_map(|x| x.trim().parse::<f32>().ok()).collect::<Vec<_>>();
    let button = |pos, pressed| Event::PointerButton { pos, button: Primary, pressed, modifiers: Modifiers::NONE };
    for step in s.split(';').map(str::trim) {
        let (cmd, arg) = step.split_once(':').unwrap_or((step, ""));
        match cmd {
            "key" => {
                let (shift, name) = arg.strip_prefix("shift+").map_or((false, arg), |n| (true, n));
                let Some(key) = egui::Key::from_name(name) else { eprintln!("CLIP_INPUT: unknown key {name}"); continue };
                let modifiers = if shift { Modifiers::SHIFT } else { Modifiers::NONE };
                let ev = |pressed| Event::Key { key, physical_key: None, pressed, repeat: false, modifiers };
                out.push_back(vec![ev(true)]);
                out.push_back(vec![ev(false)]);
            }
            "click" => if let [x, y] = nums(arg)[..] {
                let p = pos2(x, y);
                out.extend([vec![Event::PointerMoved(p)], vec![button(p, true)], vec![button(p, false)]]);
            },
            "drag" => if let [x0, y0, x1, y1] = nums(arg)[..] {
                let (a, b) = (pos2(x0, y0), pos2(x1, y1));
                out.extend([vec![Event::PointerMoved(a)], vec![button(a, true)]]);
                for k in 1..=6 { out.push_back(vec![Event::PointerMoved(a.lerp(b, k as f32 / 6.0))]); }
                out.push_back(vec![button(b, false)]);
            },
            "wheel" => if let [x, y, dy] = nums(arg)[..] {
                out.push_back(vec![Event::PointerMoved(pos2(x, y))]);
                out.push_back(vec![Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta: vec2(0.0, dy), phase: egui::TouchPhase::Move, modifiers: Modifiers::NONE }]);
            },
            _ => {}
        }
        for _ in 0..5 { out.push_back(vec![]); } // let it settle ("wait" = just this)
    }
    out
}

impl eframe::App for App {
    fn raw_input_hook(&mut self, _ctx: &egui::Context, raw: &mut egui::RawInput) {
        if self.screenshot.as_ref().is_some_and(|s| s.1 >= 10) {
            if let Some(evs) = self.script.pop_front() { raw.events.extend(evs); }
        }
    }

    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.poll(&ctx);
        self.maybe_reload(&ctx);
        self.screenshot_tick(&ctx);
        if self.loading.is_none() && self.selected.is_some_and(|i| i >= self.project.segments.len()) { self.selected = None; }
        let tl = self.session.as_ref().map(|s| Timeline::new(&self.project, &s.map));
        self.total_ms = tl.as_ref().map_or(0.0, |t| t.total_ms);
        self.keys(&ctx, tl.as_ref());
        let tl = self.session.as_ref().map(|s| Timeline::new(&self.project, &s.map));
        self.total_ms = tl.as_ref().map_or(0.0, |t| t.total_ms);
        if let Some(tl) = &tl {
            self.sync_audio(&ctx, tl);
            if self.playing {
                self.vt = match (&self.player, self.play_started) {
                    (Some(pl), _) if pl.is_playing() => pl.position_ms(),
                    (_, Some((t0, v0))) => v0 + t0.elapsed().as_secs_f64() * 1000.0,
                    _ => self.vt,
                };
                if self.vt >= tl.total_ms { self.vt = tl.total_ms; self.pause(); }
                ctx.request_repaint();
            }
            // segments got shorter / removed: keep the playhead inside the video
            self.vt = self.vt.clamp(0.0, tl.total_ms);
        }
        Panel::top("top").show(ui, |ui| self.top_bar(ui));
        Panel::bottom("timeline").resizable(false).show(ui, |ui| match &tl { Some(tl) => self.timeline(ui, tl), None => { ui.weak("The timeline appears when a replay is loaded."); } });
        let mut show = self.show_library;
        Panel::left("library").resizable(true).default_size(300.0).size_range(180.0..=520.0).show_collapsible(ui, &mut show, |ui| self.library_panel(ui));
        self.show_library = show;
        let mut show = self.show_inspector;
        Panel::right("inspector").resizable(true).default_size(340.0).size_range(240.0..=560.0).show_collapsible(ui, &mut show, |ui| self.inspector(ui));
        self.show_inspector = show;
        let tl = self.session.as_ref().map(|s| Timeline::new(&self.project, &s.map));
        self.total_ms = tl.as_ref().map_or(0.0, |t| t.total_ms);
        self.vt = self.vt.clamp(0.0, self.total_ms);
        egui::CentralPanel::default().show(ui, |ui| self.preview(ui, tl.as_ref()));
        let mut open = self.settings_open;
        egui::Window::new("Settings").open(&mut open).default_size([620.0, 480.0]).show(ui.ctx(), |ui| {
            let prev_app = self.settings.appearance.clone();
            if self.settings.ui(ui, &mut self.settings_tab) {
                if self.settings.appearance != prev_app {
                    if self.settings.appearance.ui_font != prev_app.ui_font || self.settings.appearance.ui_font_bold != prev_app.ui_font_bold {
                        ctx.set_fonts(crate::theme::fonts(&self.settings.appearance));
                    }
                    ctx.set_zoom_factor(self.settings.appearance.ui_scale.clamp(0.75, 2.0));
                }
                crate::settings::set(self.settings.clone());
                if let Err(e) = self.settings.save() { self.status = format!("Settings not saved: {e}"); self.status_err = true; }
            }
        });
        self.settings_open = open;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mk_seg(start: f64, end: f64, label: &str) -> Segment {
        Segment { start, end, transition: Transition::Fade, locked: true, label: label.into() }
    }

    #[test]
    fn dates() {
        assert_eq!(fmt_date(1_700_000_000), "2023-11-14");
        assert_eq!(fmt_date(951_782_400), "2000-02-29");
        assert_eq!(fmt_date(1_772_323_200), "2026-03-01");
        assert_eq!(fmt_date(0), "");
    }

    #[test]
    fn reload_key_ignores_opponent_in_solo() {
        let mut p = Project::default();
        let k = load_key(&p);
        p.opponent = Some("x.osr".into());
        assert_eq!(load_key(&p), k, "solo ignores the remembered opponent");
        p.mode = Mode::Versus;
        assert_ne!(load_key(&p), k);
        p.mode = Mode::Solo;
        p.audio.music = 0.5;
        assert_ne!(load_key(&p), k);
    }

    #[test]
    fn sort_segments_preserves_selection_with_equal_starts() {
        let mut segs = vec![mk_seg(20_000.0, 30_000.0, "b"), mk_seg(10_000.0, 15_000.0, "a1"), mk_seg(10_000.0, 18_000.0, "a2")];
        let sel = sort_segments_keep_selected(&mut segs, Some(2));
        assert_eq!(sel, Some(1));
        assert_eq!(segs[sel.unwrap()].label, "a2");
        assert_eq!(segs.iter().map(|s| s.label.as_str()).collect::<Vec<_>>(), vec!["a1", "a2", "b"]);
    }

    #[test]
    fn current_segment_picks_selected_or_playhead() {
        let segs = vec![mk_seg(10_000.0, 20_000.0, "first"), mk_seg(40_000.0, 50_000.0, "second")];
        let tl = Timeline {
            intro_ms: 2000.0,
            outro_ms: 2000.0,
            segs: vec![(2000.0, 10_000.0, 20_000.0, Transition::None), (12_000.0, 40_000.0, 50_000.0, Transition::Fade)],
            rate: 1.0,
            total_ms: 24_000.0,
        };
        assert_eq!(current_segment_index(&segs, Some(1), &tl, 3000.0), Some(1));
        assert_eq!(current_segment_index(&segs, None, &tl, 5000.0), Some(0));
        assert_eq!(current_segment_index(&segs, None, &tl, 15_000.0), Some(1));
        assert_eq!(current_segment_index(&segs, None, &tl, 500.0), Some(0));
        assert_eq!(current_segment_index(&segs, None, &tl, 23_000.0), Some(1));
        assert_eq!(current_segment_index(&[], None, &tl, 5000.0), None);
    }
}
