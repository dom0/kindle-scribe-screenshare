//! Simulated Kindle Scribe: speaks the protocol on stdout and reads client
//! commands on stdin, exactly like the daemon will over SSH.

mod scenario;

use std::io::{self, BufWriter};
use std::process::ExitCode;
use std::time::Duration;

use clap::Parser;
use protocol::Battery;
use sender::RunConfig;

use scenario::{Kind, Scenario};

#[derive(Parser)]
#[command(about = "Simulated Kindle Scribe screen speaking the viewer protocol on stdout")]
struct Args {
    #[arg(long, value_enum, default_value_t = Kind::Writing)]
    scenario: Kind,
    /// Real pacing; scenario time always advances 1/30 s per frame.
    #[arg(long, default_value_t = 30)]
    fps: u32,
    #[arg(long, default_value_t = 64)]
    tile: usize,
    /// Exit after this many frames (default: run until the reader goes away).
    #[arg(long)]
    max_frames: Option<u64>,
    /// Battery charge reported to the viewer, in percent.
    #[arg(long, default_value_t = 80, value_parser = clap::value_parser!(u8).range(0..=100))]
    battery: u8,
    /// Report the battery as charging.
    #[arg(long)]
    charging: bool,
}

fn main() -> ExitCode {
    let args = Args::parse();
    let mut source = Scenario::new(args.scenario);
    source.battery = Some(Battery { percent: args.battery, charging: args.charging });
    let cfg = RunConfig {
        tile: args.tile,
        fps: args.fps,
        max_frames: args.max_frames,
        stats_interval: Duration::from_secs(1),
    };
    let out = BufWriter::new(io::stdout().lock());
    match sender::run(&mut source, out, io::stdin(), &cfg) {
        Ok(()) => ExitCode::SUCCESS,
        // The viewer closed the pipe: a normal way for a session to end.
        Err(e) if e.kind() == io::ErrorKind::BrokenPipe => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("fake-kindle: {e}");
            ExitCode::FAILURE
        }
    }
}
