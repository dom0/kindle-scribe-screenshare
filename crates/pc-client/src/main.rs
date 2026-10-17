use clap::Parser;
use eframe::egui;

use pc_client::app::ViewerApp;
use pc_client::layout::{Crop, parse_crop};

#[derive(Parser)]
#[command(about = "Mostra in una finestra lo schermo del Kindle Scribe")]
struct Args {
    /// Show only this part of the Kindle screen, in Kindle pixels: X,Y,W,H
    #[arg(long, value_parser = parse_crop)]
    crop: Option<Crop>,
    /// Command that speaks the protocol on stdout, after `--`
    /// (e.g. `-- ./target/debug/fake-kindle --scenario writing`)
    #[arg(last = true, required = true)]
    command: Vec<String>,
}

fn main() -> eframe::Result {
    let args = Args::parse();
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Kindle Scribe")
            .with_app_id("kindle-screenshare")
            .with_inner_size([600.0, 800.0]),
        ..Default::default()
    };
    eframe::run_native(
        "Kindle Scribe",
        options,
        Box::new(move |cc| Ok(Box::new(ViewerApp::new(&cc.egui_ctx, args.command, args.crop)))),
    )
}
