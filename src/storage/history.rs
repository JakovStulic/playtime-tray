//! Calendar windows over the recorder's saved daily totals and game segments.
use super::{Recorder, Result, duration};
use crate::{
    steam::{AppId, GameNames},
    tracking::Day,
};
use jiff::{Span, civil::Date};
use std::{collections::BTreeMap, time::Duration};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Period {
    #[default]
    Week,
    ThirtyDays,
    Month,
}

impl Period {
    pub fn days_ending(self, end: Date) -> i32 {
        match self {
            Self::Week => 7,
            Self::ThirtyDays => 30,
            Self::Month => i32::from(end.day()),
        }
    }
}

pub struct HistoryDay {
    pub date: Date,
    pub play: Day,
}

impl HistoryDay {
    pub fn limit(&self) -> Option<Duration> {
        self.play
            .limit_minutes
            .map(|m| Duration::from_secs(u64::from(m) * 60))
    }

    pub fn over(&self) -> bool {
        self.limit().is_some_and(|target| self.play.total > target)
    }
}

pub struct History {
    pub first_tracked: Date,
    pub days: Vec<HistoryDay>,
}

#[derive(Default)]
pub struct Summary {
    pub total: Duration,
    pub average: Duration,
    pub tracked: u32,
    pub active: u32,
    pub over: u32,
    /// Separate totals because two games can run concurrently.
    pub games: BTreeMap<AppId, Duration>,
}

impl History {
    pub fn summary(&self) -> Summary {
        let mut summary = Summary::default();
        for day in self
            .days
            .iter()
            .filter(|day| day.date >= self.first_tracked)
        {
            summary.tracked += 1;
            summary.total += day.play.total;
            summary.active += u32::from(!day.play.total.is_zero());
            summary.over += u32::from(day.over());
            for (&id, &time) in &day.play.games {
                *summary.games.entry(id).or_default() += time;
            }
        }
        summary.average = summary
            .total
            .checked_div(summary.tracked)
            .unwrap_or_default();
        summary
    }
}

impl Recorder {
    /// Read one inclusive window without creating rows for dates the app was closed.
    pub fn history(&self, end: Date, period: Period, names: &mut GameNames) -> Result<History> {
        let start = end.checked_sub(Span::new().days(period.days_ending(end) - 1))?;
        let first = self
            .db
            .query_row("SELECT min(local_day) FROM days", [], |row| {
                row.get::<_, String>(0)
            })?;
        let first_tracked = first.parse()?;
        let mut calendar = BTreeMap::new();
        for offset in 0..period.days_ending(end) {
            calendar.insert(start.checked_add(Span::new().days(offset))?, Day::default());
        }

        let range = rusqlite::params![start.to_string(), end.to_string()];
        let mut stmt = self.db.prepare(
            "SELECT local_day, total_ns, limit_minutes FROM days WHERE local_day BETWEEN ?1 AND ?2",
        )?;
        let mut rows = stmt.query(range)?;
        while let Some(row) = rows.next()? {
            let date: Date = row.get::<_, String>(0)?.parse()?;
            if let Some(day) = calendar.get_mut(&date) {
                day.total = duration(row, 1)?;
                day.limit_minutes = row.get(2)?;
            }
        }
        let mut stmt = self.db.prepare(
            "SELECT local_day, app_id, name, sum(elapsed_ns) FROM segments JOIN games USING(app_id)
             WHERE local_day BETWEEN ?1 AND ?2 GROUP BY local_day, app_id HAVING sum(elapsed_ns) > 0"
        )?;
        let mut rows = stmt.query(range)?;
        while let Some(row) = rows.next()? {
            let date: Date = row.get::<_, String>(0)?.parse()?;
            let id = AppId::new(row.get(1)?).ok_or("Invalid Steam app ID")?;
            names.remember(id, row.get(2)?);
            if let Some(day) = calendar.get_mut(&date) {
                day.games.insert(id, duration(row, 3)?);
            }
        }
        // Replace today's checkpoint with the live interval, never add it twice.
        if let Some(day) = calendar.get_mut(&self.date) {
            *day = self.day(self.date).ok_or("Missing current day")?.clone();
        }
        let days = calendar
            .into_iter()
            .map(|(date, play)| HistoryDay { date, play })
            .collect();
        Ok(History {
            first_tracked,
            days,
        })
    }
}
