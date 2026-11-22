//! Kindle Scribe screen sender: speaks the viewer protocol on stdout and
//! reads client commands on stdin. Started by the PC client over ssh.

use std::io::{self, BufWriter};
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Duration;

use clap::Parser;
use kindle_daemon::battery::{find_battery, read_battery};
use kindle_daemon::daemon::{DaemonConfig, run_daemon};
use kindle_daemon::device::EvdevPen;
use kindle_daemon::fb::FbDevice;
use kindle_daemon::scheduler::SchedulerConfig;

/// The client pings about once a second.
const CLIENT_TIMEOUT: Duration = Duration::from_secs(10);
/// The charge moves slowly: a file read every 30 s is enough.
const BATTERY_INTERVAL: Duration = Duration::from_secs(30);
/// The HUD's refresh, while the client asks for it.
const STATS_INTERVAL: Duration = Duration::from_secs(1);

#[derive(Parser)]
#[command(about = "Kindle Scribe screen sender: speaks the viewer protocol on stdout")]
struct Args {
    #[arg(long, default_value_t = 64)]
    tile: usize,
    /// Exit after this many sends (tests).
    #[arg(long)]
    max_frames: Option<u64>,
    #[arg(long, default_value = "/dev/fb0")]
    fb: PathBuf,
    #[arg(long, default_value = "/dev/input/stylus")]
    pen: PathBuf,
    /// Touchscreen, watched to show page turns quickly
    #[arg(long, default_value = "/dev/input/touch")]
    touch: PathBuf,
    /// Where the kernel lists batteries and chargers
    #[arg(long, default_value = "/sys/class/power_supply")]
    power_supply: PathBuf,
    /// Print the framebuffer geometry and pen ranges, then exit.
    #[arg(long)]
    probe: bool,
}

fn run(args: Args) -> io::Result<()> {
    let mut screen = FbDevice::open(&args.fb)?;
    let mut pen = EvdevPen::open(&args.pen)?;
    let ranges = pen.ranges()?;
    if let Err(e) = pen.open_touch(&args.touch) {
        eprintln!("kindle-daemon: touch non disponibile ({e}): i cambi pagina compariranno più lentamente");
    }
    let battery = find_battery(&args.power_supply);
    if args.probe {
        println!("geometry: {:?}", screen.geometry());
        println!("pen ranges: max_x {} max_y {}", ranges.max_x, ranges.max_y);
        println!("pen state: {:?}", pen.query_state()?);
        println!("battery: {:?} {:?}", battery, battery.as_deref().map(read_battery));
        return Ok(());
    }
    if battery.is_none() {
        eprintln!(
            "kindle-daemon: batteria non trovata in {}: il viewer non mostrerà la carica",
            args.power_supply.display()
        );
    }
    let commands = sender::spawn_command_reader(io::stdin());
    // A client that vanished without closing the connection (PC suspended,
    // laptop off the WiFi) stops pinging: quit instead of scanning for nobody.
    sender::spawn_client_watchdog(&commands, CLIENT_TIMEOUT, || {
        eprintln!("kindle-daemon: nessun segnale dal client da {} s, esco", CLIENT_TIMEOUT.as_secs());
        std::process::exit(0);
    });
    let out = BufWriter::new(io::stdout().lock());
    let cfg = DaemonConfig {
        tile: args.tile,
        sched: SchedulerConfig::default(),
        ranges,
        max_frames: args.max_frames,
        battery,
        battery_interval: BATTERY_INTERVAL,
        proc_root: PathBuf::from("/proc"),
        sys_root: PathBuf::from("/sys"),
        stats_interval: STATS_INTERVAL,
    };
    run_daemon(&mut screen, &mut pen, out, &commands, &cfg)
}

fn main() -> ExitCode {
    match run(Args::parse()) {
        Ok(()) => ExitCode::SUCCESS,
        // The client went away: a normal way for a session to end.
        Err(e) if e.kind() == io::ErrorKind::BrokenPipe => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("kindle-daemon: {e}");
            ExitCode::FAILURE
        }
    }
}
