use clap::Parser;

use pc_client::app::{ViewerApp, native_options};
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
    eframe::run_native(
        "Kindle Scribe",
        native_options(),
        Box::new(move |cc| Ok(Box::new(ViewerApp::new(&cc.egui_ctx, args.command, args.crop)))),
    )
}
