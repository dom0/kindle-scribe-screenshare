use std::path::PathBuf;
use std::process::ExitCode;

use clap::{ArgGroup, Parser};

use pc_client::app::{ViewerApp, native_options};
use pc_client::kindle::{KindleTarget, kindle_command};
use pc_client::layout::{Crop, parse_crop};

#[derive(Parser)]
#[command(about = "Mostra in una finestra lo schermo del Kindle Scribe")]
#[command(group(ArgGroup::new("source").required(true).args(["kindle", "command"])))]
struct Args {
    /// Show only this part of the Kindle screen, in Kindle pixels: X,Y,W,H
    #[arg(long, value_parser = parse_crop)]
    crop: Option<Crop>,
    /// ssh destination of the Kindle, e.g. root@192.168.1.161
    #[arg(long)]
    kindle: Option<String>,
    #[arg(long, default_value_t = 2022)]
    port: u16,
    /// ssh private key (default: ssh agent and default keys)
    #[arg(long)]
    identity: Option<PathBuf>,
    #[arg(long, default_value = "kindle-setup/known_hosts")]
    known_hosts: PathBuf,
    /// Daemon binary copied to the Kindle's /tmp at every start
    #[arg(long, default_value = "target/armv7-unknown-linux-musleabihf/release/kindle-daemon")]
    daemon: PathBuf,
    /// Instead of --kindle: a command that speaks the protocol on stdout, after `--`
    /// (e.g. `-- ./target/release/fake-kindle --scenario writing`)
    #[arg(last = true)]
    command: Vec<String>,
}

fn main() -> ExitCode {
    let args = Args::parse();
    let command = match &args.kindle {
        Some(host) => {
            if !args.daemon.is_file() {
                eprintln!(
                    "pc-client: demone non trovato: {} (compilalo con ./build-kindle.sh --release -p kindle-daemon)",
                    args.daemon.display()
                );
                return ExitCode::from(2);
            }
            kindle_command(&KindleTarget {
                host: host.clone(),
                port: args.port,
                identity: args.identity.clone(),
                known_hosts: args.known_hosts.clone(),
                daemon: args.daemon.clone(),
            })
        }
        None => args.command.clone(),
    };
    let crop = args.crop;
    let result = eframe::run_native(
        "Kindle Scribe",
        native_options(),
        Box::new(move |cc| Ok(Box::new(ViewerApp::new(&cc.egui_ctx, command, crop)))),
    );
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("pc-client: {e}");
            ExitCode::FAILURE
        }
    }
}
