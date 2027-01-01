mod desktop;
mod linux;
mod sleep;

use jiff::civil::Date;
use playtime_tray::steam::{GameNames, running_apps};
use playtime_tray::storage::{Recorder, data_directory, saved_day};
use playtime_tray::tracking::{Change, Day};
use std::error::Error;
use std::num::NonZeroU32;
use std::process::ExitCode;
use std::time::Duration;

const HELP: &str =
    "Usage: playtime-tray [--tray [--hidden] | --limit MINUTES | --today | --once | --version]
       playtime-tray --migrate-from PATH
  No arguments     Track Steam playtime in the terminal without a tray icon
  --tray           Open the Plasma tray and window
  --tray --hidden  Start tracking in the tray without opening the window
  --limit MINUTES  Set the daily target and start the terminal watcher
  --today          Show today's last saved totals
  --once           List running games without accessing history
  --migrate-from PATH  Switch generated launchers from a Cargo executable to the installed app";

fn main() -> ExitCode {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let result = match args.as_slice() {
        [] => watch(None),
        [arg] if arg == "--tray" => desktop::run(false),
        [arg, mode] if arg == "--tray" && mode == "--hidden" => desktop::run(true),
        [flag, path] if flag == "--migrate-from" => {
            desktop::migrate_from(std::path::Path::new(path))
        }
        [flag, value] if flag == "--limit" => {
            let Some(limit) = value.to_str().and_then(|v| v.parse::<NonZeroU32>().ok()) else {
                eprintln!("The daily target must be a positive whole number of minutes.");
                return ExitCode::from(2);
            };
            watch(Some(limit))
        }
        [arg] if arg == "--today" => today(),
        [arg] if arg == "--once" => snapshot(),
        [arg] if arg == "-V" || arg == "--version" => {
            println!("playtime-tray {}", env!("CARGO_PKG_VERSION"));
            return ExitCode::SUCCESS;
        }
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

fn today() -> Result<(), Box<dyn Error>> {
    let mut names = GameNames::default();
    let date = jiff::ZonedDateTime::now().date();
    let day = saved_day(&data_directory()?, date, &mut names)?;
    print_day(&day, date, &mut names);
    Ok(())
}

fn watch(limit: Option<NonZeroU32>) -> Result<(), Box<dyn Error>> {
    let mut watcher = linux::Watcher::new()?;
    let mut names = GameNames::discover();
    let start = linux::sample()?;
    let mut date = start.local.date();
    let mut tracker = Recorder::open(&data_directory()?, date, limit, &mut names)?;
    let mut initial = true;
    let mut unavailable = false;
    println!("Terminal mode (no tray icon). Press Ctrl+C to save and quit.");
    println!("For the tray icon and Settings, restart with --tray.");
    println!("Watching Steam launches. Times are seconds since startup.");
    if !tracker.excluded().is_empty() {
        println!(
            "Ignoring {} Steam app(s) from Settings.",
            tracker.excluded().len()
        );
    }
    println!("Daily totals are saved locally. Durations use h:mm:ss.");
    if let Some(day) = tracker.day(date) {
        print_day(day, date, &mut names);
    }

    'watch: loop {
        let scan = running_apps();
        let now = linux::sample()?;
        let elapsed = (now.monotonic - start.monotonic).as_secs();
        match scan {
            Ok(active) => {
                if unavailable {
                    eprintln!("[{elapsed}s] Process scan restored.");
                    unavailable = false;
                }
                if initial && !active.is_empty() && active.is_subset(tracker.excluded()) {
                    println!("[{elapsed}s] Only excluded Steam apps are running.");
                } else if initial && active.is_empty() {
                    println!("[{elapsed}s] No Steam launches detected.");
                }

                let today = now.local.date();
                let before = tracker.minutes(today);
                let changes = tracker.observe(now, &active, &mut names)?;
                if date != today
                    && let Some(day) = tracker.day(date)
                {
                    print_day(day, date, &mut names);
                }
                let stopped = changes
                    .iter()
                    .any(|change| matches!(change, Change::Stopped(..)));
                print_changes(changes, &mut names, elapsed, initial);
                if (stopped || date != today || tracker.minutes(today) != before)
                    && let Some(day) = tracker.day(today)
                {
                    print_day(day, today, &mut names);
                }
                date = today;
                initial = false;
            }
            Err(error) => {
                tracker.pause(now.local.timestamp(), &mut names)?;
                if !unavailable {
                    eprintln!("[{elapsed}s] Timing paused. Process scan failed ({error}).");
                    unavailable = true;
                }
            }
        }

        let seconds = if tracker.is_playing() { 1 } else { 3 };
        loop {
            match watcher.wait(Duration::from_secs(seconds))? {
                linux::Event::Scan => break,
                linux::Event::Sleep(delay) => {
                    tracker.suspend(linux::sample()?, &mut names)?;
                    drop(delay);
                }
                linux::Event::Quit => break 'watch,
            }
        }
    }

    let now = linux::sample()?;
    let today = now.local.date();
    tracker.finish(now, &mut names)?;
    println!("\nFinal summary");
    if date != today
        && let Some(day) = tracker.day(date)
    {
        print_day(day, date, &mut names);
    }
    if let Some(day) = tracker.day(today) {
        print_day(day, today, &mut names);
    }
    Ok(())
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

fn print_day(day: &Day, date: Date, names: &mut GameNames) {
    let target = day
        .limit_minutes
        .map_or_else(String::new, |m| format!(" · target {m} min"));
    println!("{date} · total {}{target}", format_time(day.total));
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
