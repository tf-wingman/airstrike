#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use airstrike_desktop::app::Desktop;
use clap::Parser;
use eframe::egui::ViewportBuilder;

/// Open the native AirStrike workspace. Shared servers open directly.
/// For sign-in use AIRSTRIKE_TOKEN, AIRSTRIKE_TOKEN_FILE or the window.
#[derive(Parser)]
#[command(version)]
struct Options {
    /// Server base URL without the API prefix
    #[arg(long, env = "AIRSTRIKE_URL", default_value = airstrike_sdk::DEFAULT_URL)]
    url: String,
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let options = Options::parse();
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()?;
    let _entered = runtime.enter();
    let window = eframe::NativeOptions {
        viewport: ViewportBuilder::default()
            .with_inner_size([1220., 826.])
            .with_min_inner_size([850., 580.])
            .with_app_id("org.airstrike.desktop")
            .with_icon(airstrike_desktop::navigation::icon()),
        ..Default::default()
    };
    eframe::run_native(
        "AirStrike",
        window,
        Box::new(move |cc| Ok(Box::new(Desktop::new(&cc.egui_ctx, options.url)))),
    )?;
    Ok(())
}
