//! Navigation and selection for a visible History page.
use super::{AppId, Date, Duration, GameNames, Recorder, Result};
use iced::keyboard::{Key, key::Named};
use jiff::Span;
use playtime_tray::storage::{History, Period, Summary};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy)]
pub(super) enum Action {
    Period(Period),
    Previous,
    Next,
    Select(usize),
    Step(i32),
    ToggleGames,
    ToggleOther,
}

impl Action {
    pub fn from_key(key: Key) -> Option<Self> {
        match key.as_ref() {
            Key::Named(Named::ArrowLeft) => Some(Self::Step(-1)),
            Key::Named(Named::ArrowRight) => Some(Self::Step(1)),
            Key::Named(Named::PageUp) => Some(Self::Previous),
            Key::Named(Named::PageDown) => Some(Self::Next),
            Key::Character("7") => Some(Self::Period(Period::Week)),
            Key::Character("3") => Some(Self::Period(Period::ThirtyDays)),
            Key::Character("m") => Some(Self::Period(Period::Month)),
            Key::Character("g") => Some(Self::ToggleGames),
            Key::Character("a") => Some(Self::ToggleOther),
            _ => None,
        }
    }
}

pub(super) struct State {
    pub period: Period,
    pub window: History,
    pub totals: Summary,
    pub names: BTreeMap<AppId, String>,
    pub selected: usize,
    pub by_game: bool,
    pub expanded: bool,
}

impl State {
    pub fn new(period: Period, window: History, names: &mut GameNames) -> Self {
        let totals = window.summary();
        let names = totals
            .games
            .keys()
            .map(|&id| (id, names.name(id)))
            .collect();
        Self {
            period,
            totals,
            names,
            selected: window.days.len() - 1,
            window,
            by_game: false,
            expanded: false,
        }
    }

    pub fn end(&self) -> Date {
        self.window.days.last().unwrap().date
    }

    pub fn has_previous(&self) -> bool {
        self.window.days[0].date > self.window.first_tracked
    }

    pub fn ranked(&self) -> Vec<(AppId, Duration)> {
        let games = if self.by_game {
            &self.totals.games
        } else {
            &self.window.days[self.selected].play.games
        };
        let mut rows: Vec<_> = games.iter().map(|(&id, &time)| (id, time)).collect();
        rows.sort_by_key(|(_, time)| std::cmp::Reverse(*time));
        rows
    }

    fn load(
        &mut self,
        recorder: &Recorder,
        names: &mut GameNames,
        period: Period,
        end: Date,
    ) -> Result<()> {
        let window = recorder.history(end, period, names)?;
        let by_game = self.by_game;
        *self = Self::new(period, window, names);
        self.by_game = by_game;
        Ok(())
    }

    pub fn refresh(
        &mut self,
        recorder: &Recorder,
        names: &mut GameNames,
        previous: Date,
        today: Date,
    ) -> Result<()> {
        if previous != today {
            // Follow midnight only when viewing the latest period.
            if self.end() == previous || self.end() > today {
                self.load(recorder, names, self.period, today)?;
            }
        } else if self.end() == today {
            let day = recorder.day(today).ok_or("Missing current day")?;
            self.window.days.last_mut().unwrap().play = day.clone();
            for &id in day.games.keys() {
                self.names.entry(id).or_insert_with(|| names.name(id));
            }
            self.totals = self.window.summary();
        }
        Ok(())
    }

    pub fn update(
        &mut self,
        action: Action,
        recorder: &Recorder,
        names: &mut GameNames,
        today: Date,
    ) -> Result<()> {
        match action {
            Action::Period(period) => self.load(recorder, names, period, today)?,
            Action::Previous if self.has_previous() => {
                self.load(
                    recorder,
                    names,
                    self.period,
                    self.window.days[0].date.yesterday()?,
                )?;
            }
            Action::Next if self.end() < today => {
                let end = match self.period {
                    Period::Month => self.end().tomorrow()?.last_of_month(),
                    period => self
                        .end()
                        .checked_add(Span::new().days(period.days_ending(self.end())))?,
                };
                self.load(recorder, names, self.period, end.min(today))?;
            }
            Action::Select(index) if index < self.window.days.len() => {
                self.selected = index;
                self.by_game = false;
            }
            Action::Step(delta) => {
                self.selected = self
                    .selected
                    .saturating_add_signed(delta as isize)
                    .min(self.window.days.len() - 1);
                self.by_game = false;
            }
            Action::ToggleGames => self.by_game = !self.by_game,
            Action::ToggleOther if self.by_game => self.expanded = !self.expanded,
            _ => {}
        }
        Ok(())
    }
}
