//! Daily alerts are based on newly observed play, never on a settings edit.
use super::{Date, Day, Recorder, Result};
use crate::steam::{AppId, GameNames};
use crate::tracking::Sample;
use rusqlite::{Connection, OptionalExtension, params};
use std::collections::BTreeSet;
use std::num::NonZeroU32;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Reminders {
    /// Zero disables both the advance notification and the amber ring.
    pub warning_minutes: u32,
    pub at_limit: bool,
    pub sound: bool,
}

impl Default for Reminders {
    fn default() -> Self {
        Self {
            warning_minutes: 20,
            at_limit: true,
            sound: false,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Alert {
    Warning { minutes_left: u32 },
    Limit,
}

impl Reminders {
    // A limit-only edit (e.g. --limit) has no accompanying warning field.
    pub(super) fn for_limit(mut self, minutes: NonZeroU32) -> Self {
        if self.warning_minutes >= minutes.get() {
            self.warning_minutes = 0;
        }
        self
    }

    pub(super) fn read(db: &Connection) -> rusqlite::Result<Self> {
        db.query_row(
            "SELECT warning_minutes, notify_limit, sound FROM settings WHERE id=1",
            [],
            |row| {
                Ok(Self {
                    warning_minutes: row.get(0)?,
                    at_limit: row.get(1)?,
                    sound: row.get(2)?,
                })
            },
        )
    }

    pub(super) fn for_day(self, day: &Day, before: u64) -> Option<Alert> {
        self.crossing(day.limit_minutes?, before, day.total.as_secs() / 60)
    }

    fn crossing(self, limit: u32, before: u64, after: u64) -> Option<Alert> {
        let target = u64::from(limit);
        if after >= target {
            return (before < target && self.at_limit).then_some(Alert::Limit);
        }
        let warning = target.checked_sub(u64::from(self.warning_minutes))?;
        (before < warning && after >= warning).then_some(Alert::Warning {
            minutes_left: (target - after) as u32,
        })
    }
}

impl Recorder {
    pub fn reminders(&self) -> Reminders {
        self.reminders
    }

    pub(super) fn minutes_before(&self, today: Date) -> Result<u64> {
        let before = if today == self.date {
            self.minutes(today)
        } else {
            // A clock change can return to a day with existing playtime.
            self.db
                .query_row(
                    "SELECT total_ns FROM days WHERE local_day=?1",
                    [today.to_string()],
                    |row| super::duration(row, 0),
                )
                .optional()?
                .unwrap_or_default()
                .as_secs()
                / 60
        };
        Ok(before)
    }

    /// The terminal watcher uses observe directly and never consumes alerts.
    pub fn observe_with_alerts(
        &mut self,
        now: Sample,
        active: &BTreeSet<AppId>,
        names: &mut GameNames,
    ) -> Result<Option<Alert>> {
        let today = now.local.date();
        let before = self.minutes_before(today)?;
        self.observe(now, active, names)?;
        // A date change or a preferences edit clears the suspended alert.
        let deferred = self.deferred_alert.take();
        let day = self.day(today).ok_or("Missing current day")?;
        let alert = self.reminders.for_day(day, before).or(deferred);
        claim(&self.db, today, alert)
    }
}

pub(super) fn claim(db: &Connection, today: Date, alert: Option<Alert>) -> Result<Option<Alert>> {
    let Some(alert) = alert else { return Ok(None) };
    let kind = match alert {
        Alert::Warning { .. } => "warning",
        Alert::Limit => "limit",
    };
    // Claim the attempt before handing it to the desktop. An ambiguous
    // reply or a restart must not produce a second popup.
    let inserted = db.execute(
        "INSERT INTO daily_alerts(local_day, kind) VALUES (?1, ?2)
             ON CONFLICT(local_day, kind) DO NOTHING",
        params![today.to_string(), kind],
    )?;
    Ok((inserted == 1).then_some(alert))
}
