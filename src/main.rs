#![allow(dead_code, unused)] // ponytail: prototype, drop once modules are wired
mod app;
mod audio;
mod cards;
mod compose;
mod data;
mod director;
mod export;
mod library;
mod offscreen;
mod osu_api;
mod project;
mod render;
mod settings;
mod sim;
mod skin;
mod text;
mod theme;

use std::path::PathBuf;

/// Headless use (no window):
///   clip-thing-idk --export <replay.osr> [--length 15|30|60|full|<secs>] [--horizontal]
///                  [--versus <other.osr> [--overlay] [--opp-skin <dir>]] [--out <dir>] [--save <project.json>]
///   clip-thing-idk --project <project.json>      (re-export a saved project)
fn cli(args: &[String]) -> anyhow::Result<()> {
    let mut p = project::Project::default();
    let mut save = None;
    let mut out_dir = None;
    let mut it = args.iter();
    while let Some(a) = it.next() {
        let mut val = || it.next().cloned().ok_or_else(|| anyhow::anyhow!("{a} needs a value"));
        match a.as_str() {
            "--export" => p.replay = PathBuf::from(val()?),
            "--project" => p = project::Project::load(&PathBuf::from(val()?))?,
            "--length" => p.length = Some(match val()?.as_str() {
                "15" => project::Length::S15, "30" => project::Length::S30, "60" => project::Length::S60,
                "full" => project::Length::Full, s => project::Length::Custom(s.parse()?),
            }),
            "--horizontal" => p.orientation = project::Orientation::Horizontal,
            "--versus" => { p.opponent = Some(PathBuf::from(val()?)); p.mode = project::Mode::Versus; }
            "--split" => p.versus_view = project::VersusView::Split,
            "--overlay" => p.versus_view = project::VersusView::Overlay,
            "--opp-skin" => p.opp_skin = Some(PathBuf::from(val()?)),
            "--out" => out_dir = Some(PathBuf::from(val()?)),
            "--save" => save = Some(PathBuf::from(val()?)),
            other => anyhow::bail!("unknown argument {other}"),
        }
    }
    // Applied last so flag order doesn't matter (export settings depend on --horizontal).
    if let Some(d) = out_dir { let mut e = p.export_settings(); e.out_dir = d; p.export = Some(e); }
    let t0 = std::time::Instant::now();
    let s = compose::load_session(&p)?;
    eprintln!("loaded in {:?}: {} - {} [{}] {} | sim {:?} vs replay {:?} match={}", t0.elapsed(), s.map.artist, s.map.title, s.map.version, s.replay.mods.label(), s.sim.counts, s.replay.counts, s.sim.matches(&s.replay));
    // --length N = one best highlight of N s; full / no flag = whole play. A loaded project keeps its segments.
    if p.segments.is_empty() {
        if let Some(t) = p.length.and_then(|l| l.seconds()) { p.segments = vec![director::best_highlight(&s.map, &s.sim, t)]; }
    }
    director::apply_auto(&mut p, &s.map, &s.sim);
    for sg in &p.segments { eprintln!("segment {:.1}s..{:.1}s {}", sg.start / 1000.0, sg.end / 1000.0, sg.label); }
    if let Some(path) = save { if let Some(d) = path.parent() { std::fs::create_dir_all(d)?; } p.save(&path)?; }
    let prog = compose::Progress::default();
    let t0 = std::time::Instant::now();
    let out = compose::export(&s, &p, &prog)?;
    let n = prog.done.load(std::sync::atomic::Ordering::Relaxed);
    eprintln!("exported {n} frames in {:?} ({:.1} fps): {}", t0.elapsed(), n as f64 / t0.elapsed().as_secs_f64(), out.display());
    println!("{}", out.display());
    Ok(())
}

fn main() -> eframe::Result {
    // Panics also go to ~/.cache/clip-thing-idk/crash.log (the GUI usually has no terminal).
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let log = std::path::PathBuf::from(std::env::var("HOME").unwrap_or_default()).join(".cache/clip-thing-idk/crash.log");
        let _ = std::fs::create_dir_all(log.parent().unwrap());
        let msg = format!("{info}\n{}\n\n", std::backtrace::Backtrace::force_capture());
        let _ = std::fs::OpenOptions::new().create(true).append(true).open(&log).and_then(|mut f| std::io::Write::write_all(&mut f, msg.as_bytes()));
        default_hook(info);
    }));
    let args: Vec<String> = std::env::args().skip(1).collect();
    if !args.is_empty() {
        if let Err(e) = cli(&args) { eprintln!("error: {e:#}"); std::process::exit(1); }
        return Ok(());
    }
    let opts = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_inner_size([1600.0, 950.0]).with_title("clip-thing-idk").with_app_id("clip-thing-idk"),
        ..Default::default()
    };
    eframe::run_native("clip-thing-idk", opts, Box::new(|cc| Ok(Box::new(app::App::new(cc)))))
}
