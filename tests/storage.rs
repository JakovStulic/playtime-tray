use jiff::{
    ZonedDateTime,
    civil::{Date, date},
};
use playtime_tray::steam::{AppId, GameNames};
use playtime_tray::storage::{Recorder, saved_day};
use playtime_tray::tracking::{Change, Day, Sample};
use rusqlite::Connection;
use std::collections::BTreeSet;
use std::num::NonZeroU32;
use std::path::Path;
use std::time::Duration;

const A: AppId = AppId::new(440).unwrap();
const B: AppId = AppId::new(4400).unwrap();

fn start() -> ZonedDateTime {
    date(2026, 12, 31)
        .at(23, 55, 0, 0)
        .in_tz("Europe/Zagreb")
        .unwrap()
}

fn seconds(n: u64) -> Duration {
    Duration::from_secs(n)
}

fn at(n: u64) -> Sample {
    Sample {
        monotonic: seconds(n),
        local: start() + seconds(n),
    }
}

fn open(path: &Path) -> Recorder {
    Recorder::open(path, start().date(), None, &mut GameNames::default()).unwrap()
}

fn scan(recorder: &mut Recorder, sample: Sample, ids: &[AppId]) -> Vec<Change> {
    let ids = ids.iter().copied().collect();
    recorder
        .observe(sample, &ids, &mut GameNames::default())
        .unwrap()
}

fn saved(path: &Path, date: Date) -> Day {
    saved_day(path, date, &mut GameNames::default()).unwrap()
}

fn db(path: &Path) -> Connection {
    Connection::open(path.join("playtime.sqlite3")).unwrap()
}

fn segments(path: &Path) -> Vec<(i64, i64, Option<i64>)> {
    db(path)
        .prepare("SELECT start_utc_ms, checkpoint_utc_ms, end_utc_ms FROM segments ORDER BY id")
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap()
}

#[test]
fn normal_shutdown_persists_overlap_and_relaunch_accumulates_only_observed_time() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let mut recorder = open(dir);
    scan(&mut recorder, at(0), &[A]);
    scan(&mut recorder, at(10), &[A, B]);
    scan(&mut recorder, at(20), &[B]);
    recorder.finish(at(30), &mut GameNames::default()).unwrap();
    assert_eq!(segments(dir).len(), 2);
    assert!(
        segments(dir)
            .iter()
            .all(|(_, checkpoint, end)| Some(*checkpoint) == *end)
    );
    drop(recorder);
    let mut recorder = open(dir);
    let day = recorder.day(start().date()).unwrap();
    assert_eq!(day.total, seconds(30));
    assert_eq!(day.games[&A], seconds(20));
    assert_eq!(day.games[&B], seconds(20));
    scan(&mut recorder, at(120), &[A]);
    assert_eq!(
        scan(&mut recorder, at(125), &[]),
        [Change::Stopped(A, seconds(5))]
    );
    let day = saved(dir, start().date());
    assert_eq!(day.total, seconds(35));
    assert_eq!(day.games[&A], seconds(25));
    assert_eq!(segments(dir).len(), 3);
}

#[test]
fn crash_recovers_only_committed_intervals_and_never_charges_downtime() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let mut r = open(dir);
    scan(&mut r, at(0), &[A, B]);
    scan(&mut r, at(59), &[A, B]);
    assert_eq!(saved(dir, start().date()).total, Duration::ZERO);
    scan(&mut r, at(60), &[A, B]);
    scan(&mut r, at(95), &[A, B]);
    assert_eq!(r.day(start().date()).unwrap().total, seconds(95));
    drop(r); // no finish
    let day = saved(dir, start().date());
    assert_eq!(day.total, seconds(60));
    assert_eq!(day.games[&A], seconds(60));
    assert_eq!(day.games[&B], seconds(60));
    assert!(segments(dir).iter().all(|s| s.2.is_none()));
    let mut r = open(dir);
    let last = at(60).local.timestamp().as_millisecond();
    assert!(segments(dir).iter().all(|s| s.2 == Some(last)));
    scan(&mut r, at(200), &[A]);
    scan(&mut r, at(210), &[]);
    assert_eq!(saved(dir, start().date()).total, seconds(70));
}

#[test]
fn snapshot_does_not_create_files_or_interfere_with_a_live_watcher() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("data");
    let today = start().date();
    assert!(saved(&dir, today).games.is_empty());
    assert!(!dir.exists());
    let mut r = open(&dir);
    scan(&mut r, at(0), &[A]);
    assert!(Recorder::open(&dir, today, NonZeroU32::new(10), &mut GameNames::default()).is_err());
    assert_eq!(saved(&dir, today).limit_minutes, None);
    assert!(segments(&dir)[0].2.is_none());
    drop(r);
    let _next = open(&dir);
    assert!(segments(&dir)[0].2.is_some());
}

#[test]
fn delayed_midnight_splits_segments_and_limit_edits_keep_earlier_targets() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let day = start().date();
    let next = day.tomorrow().unwrap();
    let mut names = GameNames::default();
    let mut r = Recorder::open(dir, day, NonZeroU32::new(120), &mut names).unwrap();
    scan(&mut r, at(0), &[A]);
    scan(&mut r, at(900), &[A]);
    assert_eq!(r.day(next).unwrap().total, seconds(600));
    assert_eq!(r.day(next).unwrap().limit_minutes, Some(120));
    r.finish(at(905), &mut names).unwrap();
    drop(r);
    let midnight = at(300).local.timestamp().as_millisecond();
    let rows = segments(dir);
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].2, Some(midnight));
    assert_eq!(rows[1].0, midnight);
    let mut r = Recorder::open(dir, next, NonZeroU32::new(45), &mut names).unwrap();
    assert_eq!(saved(dir, day).limit_minutes, Some(120));
    assert_eq!(saved(dir, day).total, seconds(300));
    assert_eq!(saved(dir, next).limit_minutes, Some(45));
    assert_eq!(saved(dir, next).games[&A], seconds(605));
    scan(&mut r, at(86400 * 2), &[]);
    assert_eq!(saved(dir, next.tomorrow().unwrap()).limit_minutes, Some(45));
}

#[test]
fn suspend_splits_utc_segments_and_scan_failures_do_not_bridge_gaps() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let mut r = open(dir);
    scan(&mut r, at(0), &[A]);
    scan(&mut r, at(10), &[A]);
    let resumed = |n| Sample {
        monotonic: seconds(n),
        local: at(n + 80).local,
    };
    scan(&mut r, resumed(10), &[A]);
    scan(&mut r, resumed(15), &[A]);
    r.pause(resumed(16).local.timestamp(), &mut GameNames::default())
        .unwrap();
    scan(&mut r, resumed(45), &[A]);
    let changes = scan(&mut r, resumed(50), &[]);
    assert_eq!(changes, [Change::Stopped(A, seconds(20))]);
    assert_eq!(saved(dir, start().date()).total, seconds(20));
    let rows = segments(dir);
    assert_eq!(rows.len(), 3);
    assert_eq!(rows[0].2, Some(at(10).local.timestamp().as_millisecond()));
    assert_eq!(rows[1].0, at(90).local.timestamp().as_millisecond());
    assert_eq!(rows[1].2, Some(at(95).local.timestamp().as_millisecond()));
    assert_eq!(rows[2].0, at(125).local.timestamp().as_millisecond());
}

#[test]
fn failed_segment_update_rolls_back_daily_total_too() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let mut r = open(dir);
    scan(&mut r, at(0), &[A]);
    db(dir)
        .execute_batch(
            "CREATE TRIGGER fail BEFORE UPDATE OF elapsed_ns ON segments
                           BEGIN SELECT RAISE(ABORT, 'simulated failure'); END;",
        )
        .unwrap();
    let result = r.observe(at(61), &BTreeSet::from([A]), &mut GameNames::default());
    assert!(result.is_err());
    let day = saved(dir, start().date());
    assert_eq!(day.total, Duration::ZERO);
    assert!(day.games.is_empty());
}

#[test]
fn a_newer_database_is_rejected_without_overwriting_it() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    db(dir).execute_batch("PRAGMA user_version=99;").unwrap();
    assert!(Recorder::open(dir, start().date(), None, &mut GameNames::default()).is_err());
    let version: i64 = db(dir)
        .query_row("PRAGMA user_version", [], |row| row.get(0))
        .unwrap();
    assert_eq!(version, 99);
}

#[test]
fn sleep_notification_saves_immediately_and_wake_requires_a_fresh_snapshot() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let mut r = open(dir);
    scan(&mut r, at(270), &[A, B]);
    r.suspend(at(280), &mut GameNames::default()).unwrap();
    assert_eq!(saved(dir, start().date()).total, seconds(10));
    assert!(segments(dir).iter().all(|row| row.2.is_some()));
    let changes = scan(
        &mut r,
        Sample {
            monotonic: seconds(282),
            local: at(900).local,
        },
        &[A],
    );
    assert_eq!(changes, [Change::Stopped(B, seconds(10))]);
    let changes = scan(
        &mut r,
        Sample {
            monotonic: seconds(302),
            local: at(920).local,
        },
        &[],
    );
    assert_eq!(changes, [Change::Stopped(A, seconds(30))]);
    let day = saved(dir, at(900).local.date());
    assert_eq!(day.total, seconds(20));
    assert_eq!(day.games.len(), 1);
    assert_eq!(day.games[&A], seconds(20));
}

#[test]
fn subsecond_time_survives_restart_and_first_minute_is_checkpointed() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let mut r = open(dir);
    scan(&mut r, at(0), &[A]);
    let fraction = Duration::from_millis(750);
    scan(
        &mut r,
        Sample {
            monotonic: fraction,
            local: start() + fraction,
        },
        &[],
    );
    drop(r);
    let mut r = open(dir);
    scan(&mut r, at(10), &[A]);
    let elapsed = Duration::from_millis(69250);
    scan(
        &mut r,
        Sample {
            monotonic: elapsed,
            local: start() + elapsed,
        },
        &[A],
    );
    let day = saved(dir, start().date());
    assert_eq!(day.total, seconds(60));
    assert_eq!(day.games[&A], seconds(60));
}

#[test]
fn missing_manifest_preserves_the_saved_name_on_later_launches() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let mut r = open(dir);
    scan(&mut r, at(0), &[A]);
    scan(&mut r, at(5), &[]);
    drop(r);
    db(dir)
        .execute(
            "UPDATE games SET name = 'Demo Δ' WHERE app_id = ?1",
            [A.get()],
        )
        .unwrap();
    let mut r = open(dir);
    scan(&mut r, at(10), &[A]);
    scan(&mut r, at(20), &[]);
    let mut names = GameNames::default();
    let day = saved_day(dir, start().date(), &mut names).unwrap();
    assert_eq!(names.name(A), "Demo Δ");
    assert_eq!(day.games[&A], seconds(15));
}

#[test]
fn live_limit_change_checkpoints_without_restarting_the_game() {
    let tmp = tempfile::tempdir().unwrap();
    let mut r = open(tmp.path());
    let mut names = GameNames::default();
    let today = start().date();
    scan(&mut r, at(0), &[A]);
    r.set_limit(at(25), NonZeroU32::new(90).unwrap(), &mut names)
        .unwrap();
    assert_eq!(saved(tmp.path(), today).total, seconds(25));
    assert_eq!(r.day(today).unwrap().limit_minutes, Some(90));
    assert!(r.active().contains(&A));
    assert_eq!(r.sessions(today, A).unwrap()[0].end, None);
    assert_eq!(scan(&mut r, at(36), &[]), [Change::Stopped(A, seconds(36))]);
    scan(&mut r, at(40), &[A]);
    let sessions = r.sessions(today, A).unwrap();
    assert_eq!(sessions.len(), 2);
    assert_eq!(sessions[0].start, at(40).local.timestamp());
    assert_eq!(sessions[1].end, Some(at(36).local.timestamp()));
}
