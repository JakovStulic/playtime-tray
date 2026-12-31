use playtime_tray::steam::{GameNames, running_apps};
use std::collections::BTreeSet;
use std::process::ExitCode;
use std::thread;
use std::time::{Duration, Instant};

const HELP: &str =
    "Usage: playtime-tray [--once]\nWatch for Steam launches or print one snapshot with --once.";

fn main() -> ExitCode {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let once = match args.as_slice() {
        [] => false,
        [arg] if arg == "--once" => true,
        [arg] if arg == "-h" || arg == "--help" => {
            println!("{HELP}");
            return ExitCode::SUCCESS;
        }
        _ => {
            eprintln!("{HELP}");
            return ExitCode::from(2);
        }
    };

    let mut names = GameNames::discover();
    let mut previous = BTreeSet::new();
    let mut initial = true;
    let mut unavailable = false;
    let start = Instant::now();
    if !once {
        println!("Watching Steam launches. Times are seconds since startup. Press Ctrl+C to stop.");
    }
    loop {
        let elapsed = start.elapsed().as_secs();
        match running_apps() {
            Ok(active) => {
                if unavailable {
                    eprintln!("[{elapsed}s] Process scan restored.");
                    unavailable = false;
                }
                if initial && active.is_empty() {
                    println!("[{elapsed}s] No Steam launches detected.");
                }
                for &id in previous.difference(&active) {
                    println!("[{elapsed}s] Stopped {} (AppId={id})", names.name(id));
                }
                let event = if initial { "Running" } else { "Started" };
                for &id in active.difference(&previous) {
                    println!("[{elapsed}s] {event} {} (AppId={id})", names.name(id));
                }
                if once {
                    return ExitCode::SUCCESS;
                }
                previous = active;
                initial = false;
            }
            Err(error) => {
                if !unavailable {
                    eprintln!(
                        "[{elapsed}s] Steam launch detection unavailable. Process scan failed ({error})."
                    );
                    unavailable = true;
                }
                if once {
                    return ExitCode::FAILURE;
                }
            }
        }
        let seconds = if previous.is_empty() { 3 } else { 1 };
        thread::sleep(Duration::from_secs(seconds));
    }
}
