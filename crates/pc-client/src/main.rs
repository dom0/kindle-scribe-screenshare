use std::env;
use std::path::PathBuf;
use std::process::ExitCode;

use clap::{ArgGroup, Parser};

use pc_client::app::{AppSetup, ViewerApp, native_options};
use pc_client::config::{DEFAULT_PORT, config_dir_from};
use pc_client::desktop::{self, Current};
use pc_client::kindle::KindleTarget;
use pc_client::layout::{Crop, parse_crop};
use pc_client::target::Source;

#[derive(Parser)]
#[command(about = "Mostra in una finestra lo schermo del Kindle Scribe")]
#[command(group(ArgGroup::new("source").args(["kindle", "command"])))]
struct Args {
    /// Show only this part of the Kindle screen, in Kindle pixels: X,Y,W,H
    #[arg(long, value_parser = parse_crop)]
    crop: Option<Crop>,
    /// ssh destination of the Kindle for this session, e.g. root@192.168.1.161
    /// (default: the saved settings)
    #[arg(long)]
    kindle: Option<String>,
    #[arg(long, default_value_t = DEFAULT_PORT)]
    port: u16,
    /// ssh private key (default: ssh agent and default keys)
    #[arg(long)]
    identity: Option<PathBuf>,
    /// Default: known_hosts in the settings directory
    #[arg(long)]
    known_hosts: Option<PathBuf>,
    /// Daemon binary copied to the Kindle's /tmp at every start
    /// (default: the installed one, else the development build)
    #[arg(long)]
    daemon: Option<PathBuf>,
    /// Instead of the Kindle: a command that speaks the protocol on stdout, after `--`
    /// (e.g. `-- ./target/release/fake-kindle --scenario writing`)
    #[arg(last = true)]
    command: Vec<String>,
}

fn main() -> ExitCode {
    let args = Args::parse();
    let home = env::var_os("HOME");
    let config_dir = config_dir_from(env::var_os("XDG_CONFIG_HOME").as_deref(), home.as_deref())
        .unwrap_or_else(|| PathBuf::from(".kindle-screenshare"));
    let known_hosts = args.known_hosts.clone().unwrap_or_else(|| config_dir.join("known_hosts"));
    let exe = env::current_exe().unwrap_or_default();
    let cwd = env::current_dir().unwrap_or_default();
    let source = match (&args.kindle, args.command.is_empty()) {
        (Some(host), _) => Source::CliKindle(KindleTarget {
            host: host.clone(),
            port: args.port,
            identity: args.identity.clone(),
            known_hosts: known_hosts.clone(),
            // Replaced at every connect by the daemon found then.
            daemon: PathBuf::new(),
        }),
        (None, false) => Source::Command(args.command.clone()),
        (None, true) => Source::Config,
    };
    let setup = AppSetup {
        source,
        config_dir,
        known_hosts,
        daemon: args.daemon.clone(),
        exe,
        cwd,
        home: home.map(PathBuf::from),
        crop: args.crop,
    };
    let result = eframe::run_native(
        "Kindle Scribe",
        native_options(),
        Box::new(move |cc| {
            // The desktop's look, followed while the window is open.
            let desktop = env::var("XDG_CURRENT_DESKTOP").ok();
            let (look, looks) = desktop::start(cc.egui_ctx.clone(), desktop.as_deref());
            egui_extras::install_image_loaders(&cc.egui_ctx);
            let look = Current::new(&cc.egui_ctx, look, Some(looks));
            Ok(Box::new(ViewerApp::new(&cc.egui_ctx, setup, look)))
        }),
    );
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("pc-client: {e}");
            ExitCode::FAILURE
        }
    }
}
