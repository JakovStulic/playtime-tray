//! Measure observed playtime independently of the Steam scanner and system clocks.

use crate::steam::AppId;
use jiff::{Timestamp, ZonedDateTime, civil::Date};
use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

/// A single observation. Only the monotonic clock measures playtime.
/// Local time identifies the calendar day and its next boundary.
#[derive(Clone)]
pub struct Sample {
    pub monotonic: Duration,
    pub local: ZonedDateTime,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Change {
    Started(AppId),
    Stopped(AppId, Duration),
}

#[derive(Clone, Default)]
pub struct Day {
    /// Time with at least one active game.
    pub total: Duration,
    pub limit_minutes: Option<u32>,
    pub games: BTreeMap<AppId, Duration>,
}

/// One uninterrupted interval for the entire set of running games.
#[derive(Clone)]
pub(crate) struct Interval {
    pub date: Date,
    pub start: Timestamp,
    pub end: Timestamp,
    pub elapsed: Duration,
}

#[derive(Clone, Default)]
pub struct Tracker {
    last: Option<Sample>,
    sessions: BTreeMap<AppId, Duration>,
    days: BTreeMap<Date, Day>,
}

impl Tracker {
    pub fn day(&self, date: Date) -> Option<&Day> {
        self.days.get(&date)
    }

    pub(crate) fn restore_day(&mut self, date: Date, day: Day) {
        self.days.insert(date, day);
    }

    pub fn is_playing(&self) -> bool {
        !self.sessions.is_empty()
    }

    /// Attribute the interval to the previous snapshot, then apply launches
    /// and exits. Starting the tracker mid-game never backfills earlier time.
    pub fn observe(
        &mut self,
        now: Sample,
        active: &BTreeSet<AppId>,
    ) -> Result<Vec<Change>, jiff::Error> {
        self.advance(now)?;
        Ok(self.set_active(active))
    }

    pub(crate) fn set_active(&mut self, active: &BTreeSet<AppId>) -> Vec<Change> {
        let mut changes = Vec::new();
        self.sessions.retain(|id, elapsed| {
            if active.contains(id) {
                true
            } else {
                changes.push(Change::Stopped(*id, *elapsed));
                false
            }
        });
        for &id in active {
            self.sessions.entry(id).or_insert_with(|| {
                changes.push(Change::Started(id));
                Duration::ZERO
            });
        }
        changes
    }

    /// Keep the last known launches on a failed scan, but leave the
    /// unobserved gap out of both session lengths and daily totals.
    pub fn pause(&mut self) {
        self.last = None;
    }

    /// Account for time up to a scan or final shutdown without implying exits.
    pub fn advance(&mut self, now: Sample) -> Result<(), jiff::Error> {
        self.advance_with(now, |_| {}).map(|_| ())
    }

    /// Emit the same day splits used for display. A clock discontinuity ends
    /// the current history segment without ending the launch.
    pub(crate) fn advance_with(
        &mut self,
        now: Sample,
        mut record: impl FnMut(Interval),
    ) -> Result<bool, jiff::Error> {
        let monotonic = now.monotonic;
        let wall = now.local.timestamp();
        let Some(previous) = self.last.replace(now) else {
            return Ok(false);
        };
        if !self.is_playing() {
            return Ok(false);
        }

        // Project only awake time from the previous observation. A wall clock
        // change or suspend reanchors the *next* interval without adding hours.
        let elapsed = monotonic.saturating_sub(previous.monotonic);
        let mut cursor = previous.local;
        let end = cursor.checked_add(elapsed)?;
        while cursor < end {
            let date = cursor.date();
            let boundary = if date == end.date() {
                end.clone()
            } else {
                date.tomorrow()?
                    .to_zoned_datetime(cursor.time_zone().clone())?
            };
            let part = cursor.duration_until(&boundary).unsigned_abs();
            record(Interval {
                date,
                start: cursor.timestamp(),
                end: boundary.timestamp(),
                elapsed: part,
            });
            let day = self.days.entry(date).or_default();
            day.total += part;
            for &id in self.sessions.keys() {
                *day.games.entry(id).or_default() += part;
            }
            cursor = boundary;
        }
        for duration in self.sessions.values_mut() {
            *duration += elapsed;
        }
        // Ignore small differences between the two clock reads.
        Ok(end.timestamp().duration_until(wall).unsigned_abs() >= Duration::from_secs(1))
    }
}
