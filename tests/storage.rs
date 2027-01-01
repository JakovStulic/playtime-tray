use jiff::{
    ZonedDateTime,
    civil::{Date, date},
};
use playtime_tray::steam::{AppId, GameNames};
use playtime_tray::storage::{Alert, Period, Recorder, Reminders, saved_day};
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
    r.pause(resumed(16), &mut GameNames::default()).unwrap();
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

#[test]
fn upgrade_backs_up_v1_and_preserves_playtime_and_target() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path();
    let original = db(path);
    original
        .execute_batch(include_str!("../src/storage/schema.sql"))
        .unwrap();
    original
        .execute_batch(
            "UPDATE settings SET limit_minutes=120;
        INSERT INTO days VALUES ('2026-12-31', 24000000000, 120);
        INSERT INTO games VALUES (440,'Example');
        INSERT INTO segments VALUES (1,440,'2026-12-31',0,24000,NULL,24000000000);",
        )
        .unwrap();
    drop(original);
    let date = start().date();
    let backups = || {
        std::fs::read_dir(path)
            .unwrap()
            .flatten()
            .filter(|f| f.file_name().to_string_lossy().starts_with("playtime-v1-"))
            .map(|f| f.path())
            .collect::<Vec<_>>()
    };
    assert_eq!(saved(path, date).total, seconds(24));
    assert!(backups().is_empty());
    let r = open(path);
    assert_eq!(r.reminders(), Reminders::default());
    assert_eq!(r.day(date).unwrap().games[&A], seconds(24));
    assert_eq!(r.day(date).unwrap().limit_minutes, Some(120));
    assert!(r.sessions(date, A).unwrap()[0].end.is_some());
    drop(r);
    drop(open(path));
    assert_eq!(backups().len(), 1);
    let backup = Connection::open(&backups()[0]).unwrap();
    let version: u32 = backup
        .query_row("PRAGMA user_version", [], |row| row.get(0))
        .unwrap();
    assert_eq!(version, 1);
    let total: i64 = backup
        .query_row("SELECT total_ns FROM days", [], |row| row.get(0))
        .unwrap();
    assert_eq!(total, 24_000_000_000);
    assert!(
        backup
            .prepare("SELECT 1 FROM segments WHERE end_utc_ms IS NULL")
            .unwrap()
            .exists([])
            .unwrap()
    );
}

fn configure(r: &mut Recorder, t: u64, limit: u32, lead: u32, at_limit: bool) {
    r.set_preferences(
        at(t),
        NonZeroU32::new(limit).unwrap(),
        Reminders {
            warning_minutes: lead,
            at_limit,
            sound: true,
        },
        &mut GameNames::default(),
    )
    .unwrap();
}

fn playing(r: &mut Recorder, t: u64) -> Option<Alert> {
    r.observe_with_alerts(at(t), &BTreeSet::from([A, B]), &mut GameNames::default())
        .unwrap()
}

#[test]
fn reminders_follow_unique_daily_time_and_survive_restart_and_edits() {
    let dir = tempfile::tempdir().unwrap();
    let mut r = open(dir.path());
    configure(&mut r, 0, 3, 1, true);
    assert_eq!(playing(&mut r, 0), None);
    assert_eq!(playing(&mut r, 119), None);
    assert_eq!(
        playing(&mut r, 120),
        Some(Alert::Warning { minutes_left: 1 })
    );
    drop(r);
    let mut r = open(dir.path());
    assert_eq!(
        r.reminders(),
        Reminders {
            warning_minutes: 1,
            at_limit: true,
            sound: true
        }
    );
    assert_eq!(playing(&mut r, 120), None);
    assert_eq!(playing(&mut r, 180), Some(Alert::Limit));
    drop(r);
    let mut r = open(dir.path());
    configure(&mut r, 180, 4, 1, true);
    assert_eq!(playing(&mut r, 180), None);
    assert_eq!(playing(&mut r, 240), None);
    configure(&mut r, 240, 3, 1, true);
    assert_eq!(playing(&mut r, 300), None);
    assert_eq!(
        playing(&mut r, 420),
        Some(Alert::Warning { minutes_left: 1 })
    );
    assert_eq!(playing(&mut r, 480), Some(Alert::Limit));
}

#[test]
fn cli_limit_changes_only_disable_warnings_that_no_longer_fit() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path();
    let mut r = open(path);
    configure(&mut r, 0, 60, 10, false);
    drop(r);
    for (minutes, warning_minutes) in [(11, 10), (10, 0), (60, 0)] {
        let r = Recorder::open(
            path,
            start().date(),
            NonZeroU32::new(minutes),
            &mut GameNames::default(),
        )
        .unwrap();
        assert_eq!(
            r.reminders(),
            Reminders {
                warning_minutes,
                at_limit: false,
                sound: true
            }
        );
        assert_eq!(r.day(start().date()).unwrap().limit_minutes, Some(minutes));
    }
}

#[test]
fn raising_the_limit_does_not_repeat_a_warning_or_suppress_the_limit_alert() {
    let dir = tempfile::tempdir().unwrap();
    let mut r = open(dir.path());
    configure(&mut r, 0, 3, 1, true);
    assert_eq!(playing(&mut r, 0), None);
    assert_eq!(
        playing(&mut r, 120),
        Some(Alert::Warning { minutes_left: 1 })
    );
    configure(&mut r, 120, 4, 1, true);
    drop(r);
    let mut r = open(dir.path());
    assert_eq!(playing(&mut r, 120), None);
    assert_eq!(playing(&mut r, 180), None);
    assert_eq!(playing(&mut r, 240), Some(Alert::Limit));
}

#[test]
fn delayed_scan_only_sends_limit_and_muted_alerts_stay_off() {
    let dir = tempfile::tempdir().unwrap();
    let mut r = open(dir.path());
    configure(&mut r, 0, 3, 1, true);
    assert_eq!(playing(&mut r, 0), None);
    assert_eq!(playing(&mut r, 185), Some(Alert::Limit));
    configure(&mut r, 185, 3, 0, false);
    assert_eq!(playing(&mut r, 420), None);
    assert_eq!(playing(&mut r, 480), None);
    assert_eq!(r.reminders().warning_minutes, 0);
}

#[test]
fn editing_below_elapsed_does_not_notify_or_consume_the_day() {
    let dir = tempfile::tempdir().unwrap();
    let mut r = open(dir.path());
    assert_eq!(playing(&mut r, 0), None);
    assert_eq!(playing(&mut r, 70), None);
    configure(&mut r, 70, 1, 0, true);
    assert_eq!(playing(&mut r, 71), None);
    configure(&mut r, 71, 3, 1, false);
    assert_eq!(
        playing(&mut r, 120),
        Some(Alert::Warning { minutes_left: 1 })
    );
    assert_eq!(playing(&mut r, 180), None);
    assert!(
        r.set_preferences(
            at(181),
            NonZeroU32::new(1).unwrap(),
            r.reminders(),
            &mut GameNames::default()
        )
        .is_err()
    );
    assert_eq!(r.day(start().date()).unwrap().limit_minutes, Some(3));
}

#[test]
fn history_includes_live_overlap_without_writing_or_double_counting() {
    let dir = tempfile::tempdir().unwrap();
    let mut r = open(dir.path());
    configure(&mut r, 0, 1, 0, true);
    scan(&mut r, at(0), &[A, B]);
    scan(&mut r, at(60), &[A, B]);
    let date = start().date();
    let mut names = GameNames::default();
    let window = r.history(date, Period::Week, &mut names).unwrap();
    assert_eq!(window.first_tracked, date);
    assert_eq!(window.days.len(), 7);
    assert_eq!(window.summary().over, 0);
    scan(&mut r, at(77), &[A, B]);
    let stats = r
        .history(date, Period::ThirtyDays, &mut names)
        .unwrap()
        .summary();
    assert_eq!((stats.active, stats.tracked, stats.over), (1, 1, 1));
    assert_eq!(stats.total, seconds(77));
    assert_eq!(stats.average, stats.total);
    assert_eq!(stats.games[&A], seconds(77));
    assert_eq!(stats.games[&B], seconds(77));
    assert_eq!(saved(dir.path(), date).total, seconds(60));
}

#[test]
fn history_preserves_targets_and_includes_gaps_only_since_tracking_began() {
    let dir = tempfile::tempdir().unwrap();
    let mut names = GameNames::default();
    let mut r = open(dir.path());
    configure(&mut r, 0, 2, 0, true);
    scan(&mut r, at(0), &[A]);
    scan(&mut r, at(180), &[]);
    drop(r);
    let today = date(2027, 1, 3);
    let r = Recorder::open(dir.path(), today, NonZeroU32::new(120), &mut names).unwrap();
    for period in [Period::Week, Period::ThirtyDays] {
        let window = r.history(today, period, &mut names).unwrap();
        let n = period.days_ending(today) as usize;
        assert_eq!(window.days.len(), n);
        assert_eq!(window.days[n - 4].date, start().date());
        assert_eq!(window.days[n - 4].play.limit_minutes, Some(2));
        assert_eq!(window.days[n - 3].play.limit_minutes, None);
        assert_eq!(window.days[n - 1].play.limit_minutes, Some(120));
        let stats = window.summary();
        assert_eq!((stats.active, stats.tracked, stats.over), (1, 4, 1));
        assert_eq!(stats.average, seconds(45));
        assert_eq!(stats.games[&A], seconds(180));
    }
    let old = r
        .history(date(2026, 12, 30), Period::Week, &mut names)
        .unwrap();
    assert_eq!(old.summary().tracked, 0);
    assert_eq!(old.summary().average, Duration::ZERO);
    let count: i64 = db(dir.path())
        .query_row("SELECT count(*) FROM days", [], |row| row.get(0))
        .unwrap();
    assert_eq!(count, 2);
}

#[test]
fn excluding_mid_session_preserves_overlap_history_and_resumes_on_scan() {
    let dir = tempfile::tempdir().unwrap();
    let mut r = open(dir.path());
    let mut names = GameNames::default();
    configure(&mut r, 0, 2, 1, true);
    scan(&mut r, at(0), &[A, B]);
    assert_eq!(r.set_excluded(at(30), A, true, &mut names).unwrap(), None);
    assert_eq!(r.active(), &BTreeSet::from([B]));
    assert!(r.sessions(start().date(), A).unwrap()[0].end.is_some());
    assert_eq!(
        playing(&mut r, 60),
        Some(Alert::Warning { minutes_left: 1 })
    );
    r.set_excluded(at(70), B, true, &mut names).unwrap();
    assert!(!r.is_playing());
    assert_eq!(playing(&mut r, 140), None);
    drop(r);
    let mut r = open(dir.path());
    assert_eq!(r.excluded(), &BTreeSet::from([A, B]));
    assert!(scan(&mut r, at(150), &[A, B]).is_empty());
    assert_eq!(r.known_apps(&mut names).unwrap().len(), 2);
    r.set_excluded(at(160), A, false, &mut names).unwrap();
    assert_eq!(playing(&mut r, 170), None);
    assert_eq!(playing(&mut r, 220), Some(Alert::Limit));
    r.finish(at(230), &mut names).unwrap();
    let day = saved(dir.path(), start().date());
    assert_eq!(day.total, seconds(130));
    assert_eq!(day.games[&A], seconds(90));
    assert_eq!(day.games[&B], seconds(70));
    assert_eq!(r.sessions(start().date(), A).unwrap().len(), 2);
}

#[test]
fn upgrade_v2_and_exclude_before_first_launch_without_creating_game_history() {
    let dir = tempfile::tempdir().unwrap();
    let original = db(dir.path());
    original
        .execute_batch(include_str!("../src/storage/schema.sql"))
        .unwrap();
    original
        .execute_batch(include_str!("../src/storage/reminders.sql"))
        .unwrap();
    original
        .execute_batch(
            "UPDATE settings SET limit_minutes=90,warning_minutes=10,sound=1;
        INSERT INTO days VALUES ('2026-12-31', 0, 90);
        INSERT INTO daily_alerts VALUES ('2026-12-31','warning');",
        )
        .unwrap();
    drop(original);
    assert_eq!(saved(dir.path(), start().date()).limit_minutes, Some(90));
    let mut r = open(dir.path());
    assert!(r.reminders().sound);
    assert_eq!(r.reminders().warning_minutes, 10);
    let mut names = GameNames::default();
    r.set_excluded(at(0), A, true, &mut names).unwrap();
    assert!(scan(&mut r, at(10), &[A]).is_empty());
    assert!(scan(&mut r, at(120), &[A]).is_empty());
    assert!(!r.is_playing());
    assert_eq!(r.known_apps(&mut names).unwrap()[0].0, A);
    drop(r);
    let backup = std::fs::read_dir(dir.path())
        .unwrap()
        .flatten()
        .find(|f| f.file_name().to_string_lossy().starts_with("playtime-v2-"))
        .unwrap();
    let old = Connection::open(backup.path()).unwrap();
    assert_eq!(
        old.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))
            .unwrap(),
        2
    );
    let database = db(dir.path());
    assert_eq!(
        database
            .query_row("SELECT count(*) FROM games", [], |r| r.get::<_, i64>(0))
            .unwrap(),
        0
    );
    assert_eq!(
        database
            .query_row("SELECT count(*) FROM daily_alerts", [], |r| r
                .get::<_, i64>(0))
            .unwrap(),
        1
    );
    let mut r = open(dir.path());
    r.set_excluded(at(130), A, false, &mut names).unwrap();
    drop(r);
    assert!(open(dir.path()).excluded().is_empty());
}

#[test]
fn failed_exclusion_keeps_recording_and_can_be_retried() {
    let dir = tempfile::tempdir().unwrap();
    let mut r = open(dir.path());
    let mut names = GameNames::default();
    configure(&mut r, 0, 2, 1, true);
    scan(&mut r, at(0), &[A, B]);
    scan(&mut r, at(40), &[A, B]);
    let db = db(dir.path());
    for trigger in [
        "UPDATE OF elapsed_ns ON segments",
        "INSERT ON daily_alerts",
        "INSERT ON excluded_apps",
    ] {
        db.execute_batch(&format!(
            "CREATE TRIGGER fail BEFORE {trigger}
            BEGIN SELECT RAISE(ABORT, 'simulated failure'); END;"
        ))
        .unwrap();
        assert!(r.set_excluded(at(60), A, true, &mut names).is_err());
        assert!(r.excluded().is_empty());
        assert_eq!(r.active(), &BTreeSet::from([A, B]));
        assert_eq!(r.day(start().date()).unwrap().total, seconds(40));
        assert_eq!(saved(dir.path(), start().date()).total, Duration::ZERO);
        for table in ["excluded_apps", "daily_alerts"] {
            assert_eq!(
                db.query_row(&format!("SELECT count(*) FROM {table}"), [], |row| row
                    .get::<_, i64>(0))
                    .unwrap(),
                0
            );
        }
        db.execute_batch("DROP TRIGGER fail").unwrap();
    }
    assert_eq!(
        r.set_excluded(at(61), A, true, &mut names).unwrap(),
        Some(Alert::Warning { minutes_left: 1 })
    );
    scan(&mut r, at(76), &[]);
    drop(r);
    let r = open(dir.path());
    assert_eq!(r.excluded(), &BTreeSet::from([A]));
    let day = r.day(start().date()).unwrap();
    assert_eq!(day.total, seconds(76));
    assert_eq!(day.games[&A], seconds(61));
    assert_eq!(day.games[&B], seconds(76));
}

#[test]
fn suspend_defers_threshold_until_same_day_resume_only_once() {
    for (limit, expected) in [(1, Alert::Limit), (2, Alert::Warning { minutes_left: 1 })] {
        let dir = tempfile::tempdir().unwrap();
        let mut r = open(dir.path());
        let mut names = GameNames::default();
        configure(&mut r, 0, limit, limit - 1, true);
        assert_eq!(playing(&mut r, 0), None);
        assert_eq!(playing(&mut r, 59), None);
        r.suspend(at(60), &mut names).unwrap();
        assert_eq!(saved(dir.path(), start().date()).total, seconds(60));
        r.pause(at(60), &mut names).unwrap();
        let wake = Sample {
            monotonic: seconds(60),
            local: at(90).local,
        };
        assert_eq!(
            r.observe_with_alerts(wake, &BTreeSet::from([A, B]), &mut names)
                .unwrap(),
            Some(expected)
        );
        let next = Sample {
            monotonic: seconds(61),
            local: at(91).local,
        };
        assert_eq!(
            r.observe_with_alerts(next, &BTreeSet::from([A, B]), &mut names)
                .unwrap(),
            None
        );
        assert_eq!(r.day(start().date()).unwrap().total, seconds(61));
    }
}

#[test]
fn suspend_discards_yesterdays_alert_and_does_not_consume_todays() {
    let dir = tempfile::tempdir().unwrap();
    let mut r = open(dir.path());
    configure(&mut r, 0, 1, 0, true);
    assert_eq!(playing(&mut r, 0), None);
    r.suspend(at(60), &mut GameNames::default()).unwrap();
    assert_eq!(playing(&mut r, 301), None);
    assert_eq!(playing(&mut r, 361), Some(Alert::Limit));
}

#[test]
fn disabling_alerts_before_the_first_wake_scan_cancels_the_pending_limit() {
    let dir = tempfile::tempdir().unwrap();
    let mut r = open(dir.path());
    configure(&mut r, 0, 1, 0, true);
    assert_eq!(playing(&mut r, 0), None);
    r.suspend(at(60), &mut GameNames::default()).unwrap();
    configure(&mut r, 61, 1, 0, false);
    assert_eq!(playing(&mut r, 62), None);
}
