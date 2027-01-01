//! Local SQLite history. A single writer checkpoints all open games and the
//! non-overlapping daily total together. Readers see only committed totals.

mod history;
pub use history::{History, HistoryDay, Period, Summary};
mod reminders;
pub use reminders::{Alert, Reminders};

use crate::steam::{AppId, GameNames};
use crate::tracking::{Change, Day, Interval, Sample, Tracker};
use jiff::{Timestamp, civil::Date};
use rusqlite::{Connection, OpenFlags, OptionalExtension, params};
use std::collections::BTreeSet;
use std::env;
use std::error::Error;
use std::fs::{DirBuilder, File, TryLockError};
use std::num::NonZeroU32;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::time::Duration;

type Result<T> = std::result::Result<T, Box<dyn Error>>;
const DATABASE: &str = "playtime.sqlite3";

pub fn data_home() -> Result<PathBuf> {
    env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| env::home_dir().map(|home| home.join(".local/share")))
        .ok_or_else(|| "Cannot find a home directory for playtime history".into())
}

pub fn data_directory() -> Result<PathBuf> {
    Ok(data_home()?.join("playtime-tray"))
}

fn lock_directory(dir: &Path) -> Result<File> {
    DirBuilder::new().recursive(true).mode(0o700).create(dir)?;
    let file = File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .mode(0o600)
        .open(dir.join("watcher.lock"))?;
    match file.try_lock() {
        Ok(()) => Ok(file),
        Err(TryLockError::WouldBlock) => Err(std::io::Error::new(
            std::io::ErrorKind::WouldBlock,
            "A Playtime Tray watcher is already running",
        )
        .into()),
        Err(TryLockError::Error(e)) => Err(e.into()),
    }
}

fn check_schema(db: &Connection, create: bool) -> Result<()> {
    let version: i64 = db.query_row("PRAGMA user_version", [], |row| row.get(0))?;
    match version {
        3 => return Ok(()),
        1 | 2 if !create => return Ok(()),
        1 | 2 => {}
        0 if create && !db.prepare("SELECT 1 FROM sqlite_schema")?.exists([])? => {
            db.execute_batch(include_str!("schema.sql"))?;
        }
        _ => return Err(format!("Unsupported playtime database version {version}").into()),
    }
    if version < 2 {
        db.execute_batch(include_str!("reminders.sql"))?;
    }
    db.execute_batch(include_str!("exclusions.sql"))?;
    Ok(())
}

fn backup_before_upgrade(db: &Connection, dir: &Path) -> Result<()> {
    let version: i64 = db.query_row("PRAGMA user_version", [], |row| row.get(0))?;
    if matches!(version, 1 | 2) {
        // VACUUM INTO needs to run outside the migration transaction. The
        // watcher lock is already held, so no other recorder can write.
        let backup = tempfile::Builder::new()
            .prefix(&format!("playtime-v{version}-"))
            .suffix(".sqlite3")
            .tempfile_in(dir)?;
        db.execute(
            "VACUUM INTO ?1",
            [backup.path().to_str().ok_or("Invalid backup path")?],
        )?;
        backup.keep()?;
    }
    Ok(())
}

fn ensure_day(db: &Connection, date: Date) -> rusqlite::Result<()> {
    db.execute(
        "INSERT INTO days(local_day, limit_minutes)
         SELECT ?1, limit_minutes FROM settings WHERE id = 1
         ON CONFLICT(local_day) DO NOTHING",
        [date.to_string()],
    )?;
    Ok(())
}

fn duration(row: &rusqlite::Row<'_>, column: usize) -> rusqlite::Result<Duration> {
    let ns: i64 = row.get(column)?;
    let ns = u64::try_from(ns).map_err(|_| rusqlite::Error::IntegralValueOutOfRange(column, ns))?;
    Ok(Duration::from_nanos(ns))
}

fn read_day(db: &Connection, date: Date, names: &mut GameNames) -> Result<Day> {
    let key = date.to_string();
    let mut day = db
        .query_row(
            "SELECT total_ns, limit_minutes FROM days WHERE local_day = ?1",
            [&key],
            |row| {
                Ok(Day {
                    total: duration(row, 0)?,
                    limit_minutes: row.get(1)?,
                    ..Day::default()
                })
            },
        )
        .optional()?
        .unwrap_or_default();
    let mut stmt = db.prepare(
        "SELECT app_id, name, sum(elapsed_ns) FROM segments JOIN games USING(app_id)
         WHERE local_day = ?1 GROUP BY app_id HAVING sum(elapsed_ns) > 0",
    )?;
    let mut rows = stmt.query([key])?;
    while let Some(row) = rows.next()? {
        let id = AppId::new(row.get(0)?).ok_or("Invalid Steam app ID")?;
        names.remember(id, row.get(1)?);
        day.games.insert(id, duration(row, 2)?);
    }
    Ok(day)
}

/// A snapshot never creates files or closes a live watcher's open segments.
pub fn saved_day(dir: &Path, date: Date, names: &mut GameNames) -> Result<Day> {
    let path = dir.join(DATABASE);
    if !path.try_exists()? {
        return Ok(Day::default());
    }
    let mut db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    let tx = db.transaction()?;
    check_schema(&tx, false)?;
    read_day(&tx, date, names)
}

/// One observed stretch of play. A missing end means the game is running.
#[derive(Clone, Debug)]
pub struct Session {
    pub start: Timestamp,
    pub end: Option<Timestamp>,
}

pub struct Recorder {
    db: Connection,
    reminders: Reminders,
    deferred_alert: Option<Alert>,
    excluded: BTreeSet<AppId>,
    _lock: File,
    tracker: Tracker,
    date: Date,
    // These IDs match the open rows at the last successful commit.
    recording: BTreeSet<AppId>,
    pending: Vec<Interval>,
}

impl Recorder {
    pub fn open(
        dir: &Path,
        date: Date,
        limit: Option<NonZeroU32>,
        names: &mut GameNames,
    ) -> Result<Self> {
        let lock = lock_directory(dir)?;
        let path = dir.join(DATABASE);
        File::options()
            .create(true)
            .truncate(false)
            .write(true)
            .mode(0o600)
            .open(&path)?;
        let mut db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_WRITE)?;
        db.pragma_update(None, "foreign_keys", true)?;
        backup_before_upgrade(&db, dir)?;
        let tx = db.transaction()?;
        check_schema(&tx, true)?;
        // The lock proves any remaining open rows belong to an interrupted run.
        // Never reconstruct elapsed time from the gap between processes.
        close_all(&tx)?;
        ensure_day(&tx, date)?;
        let mut reminders = Reminders::read(&tx)?;
        if let Some(minutes) = limit {
            reminders = reminders.for_limit(minutes);
            save_preferences(&tx, date, minutes, reminders)?;
        }
        let excluded = tx
            .prepare("SELECT app_id FROM excluded_apps")?
            .query_map([], |row| row.get::<_, AppId>(0))?
            .collect::<rusqlite::Result<_>>()?;
        let mut tracker = Tracker::default();
        tracker.restore_day(date, read_day(&tx, date, names)?);
        tx.commit()?;
        Ok(Self {
            db,
            reminders,
            deferred_alert: None,
            excluded,
            _lock: lock,
            tracker,
            date,
            recording: BTreeSet::new(),
            pending: Vec::new(),
        })
    }

    pub fn day(&self, date: Date) -> Option<&Day> {
        self.tracker.day(date)
    }

    pub fn active(&self) -> &BTreeSet<AppId> {
        &self.recording
    }

    pub fn excluded(&self) -> &BTreeSet<AppId> {
        &self.excluded
    }

    /// Only list recorded apps and IDs explicitly supplied by the user.
    pub fn known_apps(&self, names: &mut GameNames) -> Result<Vec<(AppId, String)>> {
        let mut ids = self.excluded.clone();
        let mut stmt = self.db.prepare("SELECT app_id,name FROM games")?;
        let mut rows = stmt.query([])?;
        while let Some(row) = rows.next()? {
            let id = row.get(0)?;
            names.remember(id, row.get(1)?);
            ids.insert(id);
        }
        let mut apps: Vec<_> = ids.into_iter().map(|id| (id, names.name(id))).collect();
        apps.sort_by_cached_key(|(id, name)| (!self.excluded.contains(id), name.to_lowercase()));
        Ok(apps)
    }

    /// Close a running segment exactly at the edit. Re-enabling waits for
    /// the next successful scan, so the excluded interval is never backfilled.
    pub fn set_excluded(
        &mut self,
        now: Sample,
        id: AppId,
        exclude: bool,
        names: &mut GameNames,
    ) -> Result<Option<Alert>> {
        if self.excluded.contains(&id) == exclude {
            return Ok(None);
        }
        if !exclude {
            self.db
                .execute("DELETE FROM excluded_apps WHERE app_id=?1", [id.get()])?;
            self.excluded.remove(&id);
            return Ok(None);
        }

        let insert =
            |db: &Connection| db.execute("INSERT INTO excluded_apps VALUES (?1)", [id.get()]);
        let alert = if self.recording.contains(&id) {
            let today = now.local.date();
            let at = now.local.timestamp();
            let before = self.minutes_before(today)?;
            let reminders = self.reminders;
            let mut active = self.recording.clone();
            active.remove(&id);

            // Only a live exclusion needs a rollback snapshot. Keep the clock and
            // pending playtime intact so a failed edit can be retried safely.
            let previous = (self.tracker.clone(), self.pending.clone());
            let result = self.advance(now).and_then(|split| {
                self.checkpoint_with(today, at, &active, split, names, |db, day| {
                    insert(db)?;
                    reminders::claim(db, today, reminders.for_day(day, before))
                })
            });
            let alert = match result {
                Ok(alert) => alert,
                Err(error) => {
                    (self.tracker, self.pending) = previous;
                    return Err(error);
                }
            };
            self.tracker.set_active(&active);
            alert
        } else {
            insert(&self.db)?;
            None
        };
        self.excluded.insert(id);
        Ok(alert)
    }

    pub fn sessions(&self, date: Date, id: AppId) -> Result<Vec<Session>> {
        let mut stmt = self.db.prepare(
            "SELECT start_utc_ms, end_utc_ms FROM segments
             WHERE local_day = ?1 AND app_id = ?2 ORDER BY id DESC",
        )?;
        let mut rows = stmt.query(params![date.to_string(), id.get()])?;
        let mut sessions = Vec::new();
        while let Some(row) = rows.next()? {
            sessions.push(Session {
                start: Timestamp::from_millisecond(row.get(0)?)?,
                end: row
                    .get::<_, Option<i64>>(1)?
                    .map(Timestamp::from_millisecond)
                    .transpose()?,
            });
        }
        Ok(sessions)
    }

    /// Checkpoint before editing today's target. Earlier snapshots are immutable.
    pub fn set_limit(
        &mut self,
        now: Sample,
        minutes: NonZeroU32,
        names: &mut GameNames,
    ) -> Result<()> {
        self.set_preferences(now, minutes, self.reminders.for_limit(minutes), names)
    }

    pub fn set_preferences(
        &mut self,
        now: Sample,
        minutes: NonZeroU32,
        reminders: Reminders,
        names: &mut GameNames,
    ) -> Result<()> {
        if reminders.warning_minutes >= minutes.get() {
            return Err("Advance warning must be shorter than the daily limit".into());
        }
        let date = now.local.date();
        let at = now.local.timestamp();
        let split = !self.recording.is_empty() && self.advance(now)?;
        self.checkpoint(date, at, &self.recording.clone(), split, names)?;
        let tx = self.db.transaction()?;
        save_preferences(&tx, date, minutes, reminders)?;
        tx.commit()?;
        self.reminders = reminders;
        self.deferred_alert = None;
        self.tracker
            .restore_day(date, read_day(&self.db, date, names)?);
        Ok(())
    }

    pub fn is_playing(&self) -> bool {
        self.tracker.is_playing()
    }

    pub fn observe(
        &mut self,
        now: Sample,
        active: &BTreeSet<AppId>,
        names: &mut GameNames,
    ) -> Result<Vec<Change>> {
        let today = now.local.date();
        let at = now.local.timestamp();
        let before = self.minutes(today);
        let split = self.advance(now)?;
        let filtered;
        let active = if active.is_disjoint(&self.excluded) {
            active
        } else {
            filtered = active.difference(&self.excluded).copied().collect();
            &filtered
        };
        let changes = self.tracker.set_active(active);
        // Keep --today in sync with each printed minute, even after a restart.
        if self.minutes(today) != before
            || split
            || today != self.date
            || active != &self.recording
            || self.pending.len() > 1
        {
            self.checkpoint(today, at, active, split, names)?;
        }
        Ok(changes)
    }

    pub fn minutes(&self, date: Date) -> u64 {
        self.day(date).map_or(0, |day| day.total.as_secs() / 60)
    }

    fn advance(&mut self, now: Sample) -> Result<bool> {
        let split = self.tracker.advance_with(now, |part| {
            if let Some(prev) = self.pending.last_mut().filter(|p| p.date == part.date) {
                prev.elapsed += part.elapsed;
                prev.end = part.end;
            } else {
                self.pending.push(part);
            }
        })?;
        Ok(split)
    }

    /// Save through the sleep notification and require a fresh scan on wake.
    pub fn suspend(&mut self, now: Sample, names: &mut GameNames) -> Result<()> {
        let today = now.local.date();
        let before = self.minutes_before(today)?;
        let at = now.local.timestamp();
        self.advance(now)?;
        self.pause_at(today, at, names)?;
        // Delivery waits for a successful scan on wake. Do not mark the
        // reminder as attempted while the desktop is going to sleep.
        if let Some(alert) = self
            .day(today)
            .and_then(|day| self.reminders.for_day(day, before))
        {
            self.deferred_alert = Some(alert);
        }
        Ok(())
    }

    /// End segments at the last good scan. The calendar still advances while
    /// detection is unavailable, but the unobserved gap is never charged.
    pub fn pause(&mut self, now: Sample, names: &mut GameNames) -> Result<()> {
        self.pause_at(now.local.date(), now.local.timestamp(), names)
    }

    fn pause_at(&mut self, today: Date, at: Timestamp, names: &mut GameNames) -> Result<()> {
        self.tracker.pause();
        if !self.recording.is_empty() || self.date != today {
            self.checkpoint(today, at, &BTreeSet::new(), true, names)?;
        }
        Ok(())
    }

    pub fn finish(&mut self, now: Sample, names: &mut GameNames) -> Result<()> {
        self.observe(now, &BTreeSet::new(), names)?;
        Ok(())
    }

    fn checkpoint(
        &mut self,
        today: Date,
        at: Timestamp,
        active: &BTreeSet<AppId>,
        split: bool,
        names: &mut GameNames,
    ) -> Result<()> {
        self.checkpoint_with(today, at, active, split, names, |_, _| Ok(()))
    }

    fn checkpoint_with<T>(
        &mut self,
        today: Date,
        at: Timestamp,
        active: &BTreeSet<AppId>,
        split: bool,
        names: &mut GameNames,
        edit: impl FnOnce(&Connection, &Day) -> Result<T>,
    ) -> Result<T> {
        let tx = self.db.transaction()?;
        let mut date = self.date;
        // A delayed scan can span more than one local midnight. Each part
        // belongs to the games that were running before this scan.
        for part in &self.pending {
            if date != part.date {
                close_all(&tx)?;
                date = part.date;
                ensure_day(&tx, date)?;
                for &id in &self.recording {
                    start_segment(&tx, id, date, part.start)?;
                }
            }
            let ns = i64::try_from(part.elapsed.as_nanos())?;
            tx.execute(
                "UPDATE days SET total_ns = total_ns + ?1 WHERE local_day = ?2",
                params![ns, date.to_string()],
            )?;
            tx.execute(
                "UPDATE segments SET elapsed_ns = elapsed_ns + ?1, checkpoint_utc_ms = ?2
                        WHERE end_utc_ms IS NULL",
                params![ns, part.end.as_millisecond()],
            )?;
        }
        let restart = split || date != today;
        if restart {
            close_all(&tx)?;
        } else {
            for id in self.recording.difference(active) {
                tx.execute(
                    "UPDATE segments SET end_utc_ms = checkpoint_utc_ms
                            WHERE app_id = ?1 AND end_utc_ms IS NULL",
                    [id.get()],
                )?;
            }
        }
        if today != date {
            ensure_day(&tx, today)?;
        }
        for &id in active {
            if !self.recording.contains(&id) {
                save_game(&tx, id, names)?;
            }
            if restart || !self.recording.contains(&id) {
                start_segment(&tx, id, today, at)?;
            }
        }
        // A date change can revisit saved playtime. Read it inside the
        // transaction so that nothing fallible remains after commit.
        let restored = (self.date != today)
            .then(|| read_day(&tx, today, names))
            .transpose()?;
        let day = restored
            .as_ref()
            .or_else(|| self.tracker.day(today))
            .ok_or("Missing current day")?;
        let result = edit(&tx, day)?;
        tx.commit()?;
        self.pending.clear();
        self.recording.clone_from(active);
        if let Some(day) = restored {
            self.tracker.restore_day(today, day);
            self.deferred_alert = None;
            self.date = today;
        }
        Ok(result)
    }
}

fn save_preferences(
    db: &Connection,
    date: Date,
    minutes: NonZeroU32,
    reminders: Reminders,
) -> rusqlite::Result<()> {
    db.execute(
        "UPDATE settings SET limit_minutes=?1, warning_minutes=?2, notify_limit=?3, sound=?4 WHERE id=1",
        params![minutes.get(), reminders.warning_minutes, reminders.at_limit, reminders.sound],
    )?;
    db.execute(
        "UPDATE days SET limit_minutes = ?1 WHERE local_day = ?2",
        params![minutes.get(), date.to_string()],
    )?;
    Ok(())
}

fn close_all(db: &Connection) -> rusqlite::Result<()> {
    db.execute(
        "UPDATE segments SET end_utc_ms = checkpoint_utc_ms WHERE end_utc_ms IS NULL",
        [],
    )?;
    Ok(())
}

fn start_segment(db: &Connection, id: AppId, date: Date, at: Timestamp) -> rusqlite::Result<()> {
    db.execute(
        "INSERT INTO segments(app_id, local_day, start_utc_ms, checkpoint_utc_ms)
                VALUES (?1, ?2, ?3, ?3)",
        params![id.get(), date.to_string(), at.as_millisecond()],
    )?;
    Ok(())
}

fn save_game(db: &Connection, id: AppId, names: &mut GameNames) -> rusqlite::Result<()> {
    if let Some(name) = db
        .query_row(
            "SELECT name FROM games WHERE app_id = ?1",
            [id.get()],
            |r| r.get(0),
        )
        .optional()?
    {
        names.remember(id, name);
    }
    db.execute(
        "INSERT INTO games(app_id, name) VALUES (?1, ?2)
                            ON CONFLICT(app_id) DO UPDATE SET name = excluded.name",
        params![id.get(), names.name(id)],
    )?;
    Ok(())
}
