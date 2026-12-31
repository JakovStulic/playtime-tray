use jiff::{ZonedDateTime, civil::date};
use playtime_tray::steam::AppId;
use playtime_tray::tracking::{Change, Sample, Tracker};
use std::time::Duration;

const A: AppId = AppId::new(440).unwrap();
const B: AppId = AppId::new(4400).unwrap();

fn seconds(n: u64) -> Duration {
    Duration::from_secs(n)
}

fn minutes(n: u64) -> Duration {
    seconds(n * 60)
}

fn evening() -> ZonedDateTime {
    date(2026, 12, 31)
        .at(23, 55, 0, 0)
        .in_tz("Europe/Zagreb")
        .unwrap()
}

fn sample(start: &ZonedDateTime, elapsed: Duration) -> Sample {
    Sample {
        monotonic: elapsed,
        local: start.checked_add(elapsed).unwrap(),
    }
}

fn scan(tracker: &mut Tracker, now: Sample, ids: &[AppId]) -> Vec<Change> {
    tracker
        .observe(now, &ids.iter().copied().collect())
        .unwrap()
}

#[test]
fn start_mid_game_and_delayed_scans_measure_elapsed_time_without_backfill() {
    let mut tracker = Tracker::default();
    let start = evening();
    let at = |s| sample(&start, seconds(s));
    assert_eq!(scan(&mut tracker, at(55), &[A]), [Change::Started(A)]);
    assert!(tracker.day(start.date()).is_none());
    assert!(scan(&mut tracker, at(78), &[A]).is_empty());
    assert_eq!(
        scan(&mut tracker, at(96), &[]),
        [Change::Stopped(A, seconds(41))]
    );
    scan(&mut tracker, at(150), &[]);
    assert!(!tracker.is_playing());
    assert_eq!(tracker.day(start.date()).unwrap().total, seconds(41));
}

#[test]
fn duplicate_helpers_and_overlapping_games_count_once_toward_the_limit() {
    let mut tracker = Tracker::default();
    let start = evening().start_of_day().unwrap();
    let at = |m| sample(&start, minutes(m));
    assert_eq!(scan(&mut tracker, at(0), &[A, A]), [Change::Started(A)]);
    assert!(scan(&mut tracker, at(5), &[A]).is_empty());
    assert_eq!(scan(&mut tracker, at(10), &[A, B]), [Change::Started(B)]);
    assert_eq!(
        scan(&mut tracker, at(20), &[B]),
        [Change::Stopped(A, minutes(20))]
    );
    assert_eq!(
        scan(&mut tracker, at(30), &[]),
        [Change::Stopped(B, minutes(20))]
    );
    let day = tracker.day(start.date()).unwrap();
    assert_eq!(day.total, minutes(30));
    assert_eq!(day.games[&A], minutes(20));
    assert_eq!(day.games[&B], minutes(20));
}

#[test]
fn fractions_accumulate_across_relaunches_and_shutdown() {
    let mut tracker = Tracker::default();
    let start = evening();
    let at = |ms| sample(&start, Duration::from_millis(ms));
    scan(&mut tracker, at(0), &[A]);
    scan(&mut tracker, at(750), &[]);
    scan(&mut tracker, at(2000), &[A]);
    tracker.advance(at(2750)).unwrap();
    let day = tracker.day(start.date()).unwrap();
    assert_eq!(day.total, Duration::from_millis(1500));
    assert_eq!(day.games[&A], day.total);
    assert!(tracker.is_playing());
}

#[test]
fn local_midnight_splits_an_uninterrupted_session_even_with_one_delayed_tick() {
    let mut tracker = Tracker::default();
    let start = evening();
    scan(&mut tracker, sample(&start, minutes(0)), &[A]);
    let changes = scan(&mut tracker, sample(&start, minutes(15)), &[]);
    assert_eq!(changes, [Change::Stopped(A, minutes(15))]);
    for (date, duration) in [
        (date(2026, 12, 31), minutes(5)),
        (date(2027, 1, 1), minutes(10)),
    ] {
        let day = tracker.day(date).unwrap();
        assert_eq!(day.total, duration);
        assert_eq!(day.games[&A], duration);
    }
}

#[test]
fn sleep_across_midnight_credits_three_minutes_to_each_day() {
    let mut tracker = Tracker::default();
    let start = evening();
    scan(&mut tracker, sample(&start, minutes(0)), &[A, B]);
    scan(&mut tracker, sample(&start, minutes(3)), &[A, B]); // 23:58
    // At 00:07 the monotonic clock still reads three minutes. Only A remains.
    let resumed = Sample {
        monotonic: minutes(3),
        local: &start + minutes(12),
    };
    assert_eq!(
        scan(&mut tracker, resumed, &[A]),
        [Change::Stopped(B, minutes(3))]
    );
    let end = Sample {
        monotonic: minutes(6),
        local: &start + minutes(15),
    };
    assert_eq!(
        scan(&mut tracker, end, &[]),
        [Change::Stopped(A, minutes(6))]
    );
    assert_eq!(tracker.day(start.date()).unwrap().total, minutes(3));
    let next = tracker.day(date(2027, 1, 1)).unwrap();
    assert_eq!(next.total, minutes(3));
    assert_eq!(next.games[&A], minutes(3));
    assert!(!next.games.contains_key(&B));
}

#[test]
fn wall_clock_jumps_reanchor_the_next_interval_without_inflating_or_erasing_totals() {
    let mut tracker = Tracker::default();
    let start = evening();
    scan(&mut tracker, sample(&start, seconds(0)), &[A]);
    let forward = Sample {
        monotonic: seconds(2),
        local: &start + minutes(60),
    };
    scan(&mut tracker, forward, &[A]);
    let back = Sample {
        monotonic: seconds(5),
        local: start.clone(),
    };
    scan(&mut tracker, back, &[A]);
    let changes = scan(&mut tracker, sample(&start, seconds(10)), &[]);
    assert_eq!(changes, [Change::Stopped(A, seconds(10))]);
    assert_eq!(tracker.day(start.date()).unwrap().total, seconds(7));
    assert_eq!(tracker.day(date(2027, 1, 1)).unwrap().total, seconds(3));
}

#[test]
fn zagreb_clock_changes_have_short_and_long_days() {
    for (day, hours) in [(date(2026, 3, 29), 23), (date(2026, 10, 25), 25)] {
        let mut tracker = Tracker::default();
        let start = day.at(0, 0, 0, 0).in_tz("Europe/Zagreb").unwrap();
        scan(&mut tracker, sample(&start, seconds(0)), &[A]);
        scan(&mut tracker, sample(&start, minutes(hours * 60 + 1)), &[]);
        assert_eq!(tracker.day(day).unwrap().total, minutes(hours * 60));
        assert_eq!(
            tracker.day(day.tomorrow().unwrap()).unwrap().total,
            minutes(1)
        );
    }
}

#[test]
fn unavailable_scans_pause_timing_without_reporting_false_exits() {
    let mut tracker = Tracker::default();
    let start = evening();
    let at = |s| sample(&start, seconds(s));
    scan(&mut tracker, at(0), &[A]);
    scan(&mut tracker, at(3), &[A]);
    tracker.pause();
    tracker.pause();
    assert!(tracker.is_playing());
    assert!(scan(&mut tracker, at(63), &[A]).is_empty());
    assert_eq!(
        scan(&mut tracker, at(65), &[]),
        [Change::Stopped(A, seconds(5))]
    );
    assert_eq!(tracker.day(start.date()).unwrap().total, seconds(5));
}

#[test]
fn an_exit_at_midnight_and_a_new_launch_keep_separate_days() {
    let mut tracker = Tracker::default();
    let start = evening();
    scan(&mut tracker, sample(&start, minutes(0)), &[A]);
    let changes = scan(&mut tracker, sample(&start, minutes(5)), &[B]);
    assert_eq!(
        changes,
        [Change::Stopped(A, minutes(5)), Change::Started(B)]
    );
    assert!(tracker.day(date(2027, 1, 1)).is_none());
    scan(&mut tracker, sample(&start, minutes(6)), &[]);
    let first = tracker.day(start.date()).unwrap();
    let second = tracker.day(date(2027, 1, 1)).unwrap();
    assert_eq!(first.games[&A], minutes(5));
    assert!(!first.games.contains_key(&B));
    assert_eq!(second.games[&B], minutes(1));
    assert!(!second.games.contains_key(&A));
}
