mod linux;

use jiff::civil::Date;
use playtime_tray::steam::{GameNames, running_apps};
use playtime_tray::tracking::{Change, Tracker};
use std::error::Error;
use std::process::ExitCode;
use std::time::Duration;

const HELP: &str = "Usage: playtime-tray [--once]\nTrack Steam playtime until Ctrl+C, or list running games once with --once.";

fn main() -> ExitCode {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let result = match args.as_slice() {
        [] => watch(),
        [arg] if arg == "--once" => snapshot(),
        [arg] if arg == "-h" || arg == "--help" => {
            println!("{HELP}");
            return ExitCode::SUCCESS;
        }
        _ => {
            eprintln!("{HELP}");
            return ExitCode::from(2);
        }
    };
    if let Err(error) = result {
        eprintln!("Playtime Tray failed ({error}).");
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}

fn snapshot() -> Result<(), Box<dyn Error>> {
    let mut names = GameNames::discover();
    let active = running_apps()?;
    if active.is_empty() {
        println!("[0s] No Steam launches detected.");
    }
    for id in active {
        println!("[0s] Running {} (AppId={id})", names.name(id));
    }
    Ok(())
}

fn watch() -> Result<(), Box<dyn Error>> {
    let watcher = linux::Watcher::new()?;
    let mut names = GameNames::discover();
    let mut tracker = Tracker::default();
    let start = linux::sample()?;
    let mut date = start.local.date();
    let mut initial = true;
    let mut unavailable = false;
    println!(
        "Watching Steam launches. Times are seconds since startup. Press Ctrl+C for a final summary."
    );
    println!("Daily totals cover this run only. Durations use h:mm:ss.");

    loop {
        let scan = running_apps();
        let now = linux::sample()?;
        let elapsed = (now.monotonic - start.monotonic).as_secs();
        match scan {
            Ok(active) => {
                if unavailable {
                    eprintln!("[{elapsed}s] Process scan restored.");
                    unavailable = false;
                }
                if initial && active.is_empty() {
                    println!("[{elapsed}s] No Steam launches detected.");
                }

                let today = now.local.date();
                let before = minutes(&tracker, today);
                let changes = tracker.observe(now, &active)?;
                if date != today && tracker.day(date).is_some() {
                    print_day(&tracker, date, &mut names);
                }
                let stopped = changes
                    .iter()
                    .any(|change| matches!(change, Change::Stopped(..)));
                print_changes(changes, &mut names, elapsed, initial);
                if stopped || date != today || minutes(&tracker, today) != before {
                    print_day(&tracker, today, &mut names);
                }
                date = today;
                initial = false;
            }
            Err(error) => {
                tracker.pause();
                if !unavailable {
                    eprintln!("[{elapsed}s] Timing paused. Process scan failed ({error}).");
                    unavailable = true;
                }
            }
        }

        let seconds = if tracker.is_playing() { 1 } else { 3 };
        if watcher.wait_for_quit(Duration::from_secs(seconds))? {
            let now = linux::sample()?;
            let today = now.local.date();
            tracker.advance(now)?;
            println!("\nFinal summary");
            if date != today && tracker.day(date).is_some() {
                print_day(&tracker, date, &mut names);
            }
            print_day(&tracker, today, &mut names);
            return Ok(());
        }
    }
}

fn print_changes(changes: Vec<Change>, names: &mut GameNames, elapsed: u64, initial: bool) {
    for change in changes {
        match change {
            Change::Started(id) => {
                let event = if initial { "Running" } else { "Started" };
                println!("[{elapsed}s] {event} {} (AppId={id})", names.name(id));
            }
            Change::Stopped(id, duration) => {
                println!(
                    "[{elapsed}s] Stopped {} (AppId={id}) · session {}",
                    names.name(id),
                    format_time(duration)
                );
            }
        }
    }
}

fn minutes(tracker: &Tracker, date: Date) -> u64 {
    tracker.day(date).map_or(0, |day| day.total.as_secs() / 60)
}

fn print_day(tracker: &Tracker, date: Date, names: &mut GameNames) {
    let Some(day) = tracker.day(date) else {
        println!("{date} · No playtime recorded.");
        return;
    };
    println!("{date} · total {}", format_time(day.total));
    let mut games: Vec<_> = day.games.iter().collect();
    games.sort_by_key(|&(_, time)| std::cmp::Reverse(*time));
    for (&id, &time) in games {
        println!("  {}  {}", format_time(time), names.name(id));
    }
    if day.games.values().sum::<Duration>() > day.total {
        println!("  Overlapping playtime counts once toward the total.");
    }
}

fn format_time(duration: Duration) -> String {
    let secs = duration.as_secs();
    format!("{}:{:02}:{:02}", secs / 3600, secs / 60 % 60, secs % 60)
}
