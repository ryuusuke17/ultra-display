// A GUI app: no console window in release builds. `--selftest-extend` re-attaches to the console
// it was started from so its report still prints there.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod prefs;
mod selftest;
mod session;
mod tray;
mod ui;

use eframe::egui;
use session::start_engine;
use tray::{spawn_tray_icon, TrayCommands, MAIN_WINDOW_TITLE};
use ultra_input::enable_per_monitor_dpi_v2;

const WINDOW_ICON_PNG: &[u8] = include_bytes!("../assets/icon-256.png");

fn attach_parent_console() {
    use windows::Win32::System::Console::{AttachConsole, ATTACH_PARENT_PROCESS};
    unsafe {
        let _ = AttachConsole(ATTACH_PARENT_PROCESS);
    }
}

fn run_selftest(args: &[String]) -> i32 {
    attach_parent_console();
    let opts = selftest::SelfTestOptions::from_args(args);
    println!("Running the Extend Mode self-test ({}x{}@{})...", opts.width, opts.height, opts.hz);
    let report = selftest::run(opts);
    println!("\n{}", report.text);
    match selftest::save(&report) {
        Ok(p) => println!("Report saved to {}", p.display()),
        Err(e) => println!("Could not save the report: {e}"),
    }
    if report.passed { 0 } else { 1 }
}

fn main() -> eframe::Result<()> {
    enable_per_monitor_dpi_v2();
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()),
        )
        .init();

    let args: Vec<String> = std::env::args().skip(1).collect();
    if let Some(pos) = args.iter().position(|a| a.eq_ignore_ascii_case("--selftest-extend")) {
        std::process::exit(run_selftest(&args[pos + 1..]));
    }

    let prefs = prefs::Prefs::load();
    let engine = start_engine();
    if let Ok(mut s) = engine.settings.write() {
        prefs.apply_to(&mut s);
    }
    let tray_cmds = TrayCommands::shared(engine.stop.clone());
    spawn_tray_icon(tray_cmds.clone());

    let mut viewport = egui::ViewportBuilder::default()
        .with_inner_size([980.0, 700.0])
        .with_min_inner_size([760.0, 520.0])
        .with_title(MAIN_WINDOW_TITLE);
    if let Ok(icon) = eframe::icon_data::from_png_bytes(WINDOW_ICON_PNG) {
        viewport = viewport.with_icon(icon);
    }
    let options = eframe::NativeOptions { viewport, ..Default::default() };
    eframe::run_native(
        MAIN_WINDOW_TITLE,
        options,
        Box::new(move |cc| Ok(Box::new(ui::app::UltraApp::new(cc, engine, tray_cmds, prefs)))),
    )
}
