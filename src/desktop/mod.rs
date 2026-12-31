//! An Iced daemon owns the recorder. Closing the window only releases its UI.
mod notifications;
mod progress;
mod registration;
mod settings;
mod tray;
mod view;

use crate::linux;
use iced::futures::channel::mpsc::{self, UnboundedSender};
use iced::{Element, Point, Size, Subscription, Task, Theme, keyboard, window};
use jiff::civil::Date;
use ksni::blocking::TrayMethods;
use notifications::Notice;
use playtime_tray::steam::{AppId, GameNames, running_apps};
use playtime_tray::storage::{Recorder, Session, data_directory};
use playtime_tray::tracking::Sample;
use progress::Progress;
use settings::{Delivery, Form};
use std::cell::RefCell;
use std::collections::BTreeSet;
use std::error::Error;
use std::sync::mpsc as sync;
use std::time::Duration;
use tray::{Panel, PanelControl};

type Result<T> = std::result::Result<T, Box<dyn Error>>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Page {
    Today,
    Settings,
}

#[derive(Debug, Clone)]
enum Message {
    Scanned(Option<BTreeSet<AppId>>),
    Suspend,
    Failed(String),
    Show(Page),
    Drag,
    Hide(window::Id),
    Screen(window::Id, Option<Size>),
    Expand(AppId),
    Input(String),
    Lead(String),
    Warn(bool),
    AtLimit(bool),
    Sound(bool),
    TestNotification,
    Delivered(Notice, std::result::Result<(), String>),
    Save,
    Quit,
}

struct Game {
    id: AppId,
    name: String,
    time: Duration,
    running: bool,
}

struct Dashboard {
    date: Date,
    progress: Progress,
    games: Vec<Game>,
    paused: bool,
    narrow: bool,
    expanded: Option<(AppId, Vec<Session>)>,
    page: Page,
    form: Form,
    delivery: Delivery,
}

impl Dashboard {
    fn new(date: Date, progress: Progress) -> Self {
        Self {
            date,
            progress,
            games: Vec::new(),
            paused: false,
            narrow: false,
            expanded: None,
            page: if progress.limit.is_some() {
                Page::Today
            } else {
                Page::Settings
            },
            form: Form::new(progress.limit, progress.reminders),
            delivery: Delivery::Idle,
        }
    }

    fn refresh(&mut self, date: Date, recorder: &Recorder, names: &mut GameNames) -> Result<()> {
        let day = recorder.day(date).ok_or("Missing current day")?;
        if self.date != date {
            self.expanded = None;
            self.date = date;
        }
        self.progress = Progress {
            played: day.total,
            limit: day.limit_minutes,
            reminders: recorder.reminders(),
        };
        let mut ids = recorder.active().clone();
        ids.extend(day.games.keys());
        self.games = ids
            .into_iter()
            .map(|id| Game {
                id,
                name: names.name(id),
                time: day.games.get(&id).copied().unwrap_or_default(),
                running: recorder.active().contains(&id),
            })
            .collect();
        self.games.sort_by_key(|game| std::cmp::Reverse(game.time));
        if let Some((id, sessions)) = &mut self.expanded {
            *sessions = recorder.sessions(date, *id)?;
        }
        Ok(())
    }
}

struct Desktop {
    data: Dashboard,
    recorder: Recorder,
    names: GameNames,
    window: Option<window::Id>,
    panel: Box<dyn PanelControl>,
    next: sync::Sender<Duration>,
}

pub fn run() -> Result<()> {
    if std::env::var_os("WAYLAND_DISPLAY").is_none() && std::env::var_os("DISPLAY").is_none() {
        return Err(
            "Run --tray from a graphical desktop session, or omit it for terminal mode".into(),
        );
    }
    // Block termination signals before ksni or Iced creates any threads.
    let watcher = linux::Watcher::new()?;
    let (events, inbox) = mpsc::unbounded();
    let mut names = GameNames::discover();
    let date = linux::sample()?.local.date();
    let recorder = Recorder::open(&data_directory()?, date, None, &mut names)?;
    let day = recorder.day(date).ok_or("Missing current day")?;
    let mut data = Dashboard::new(
        date,
        Progress {
            played: day.total,
            limit: day.limit_minutes,
            reminders: recorder.reminders(),
        },
    );
    data.refresh(date, &recorder, &mut names)?;
    let panel = Panel::new(events.clone(), data.progress)
        .spawn()
        .map_err(|e| format!("Could not register the tray icon with Plasma. {e}"))?;
    if let Err(error) = registration::ensure_window_icon() {
        eprintln!("Could not register the taskbar icon ({error}). Tracking will continue.");
    }
    let next = start_watcher(watcher, events)?;
    println!("Tray icon registered. Opening the Playtime Tray window.");
    println!("Close the window to keep tracking. Choose Quit or press Ctrl+C to save and stop.");
    let state = Desktop {
        data,
        recorder,
        names,
        window: None,
        panel: Box::new(panel),
        next,
    };
    let boot = RefCell::new(Some((state, inbox)));
    iced::daemon(
        move || {
            let (mut app, messages) = boot.take().expect("daemon boots once");
            let show = present(&mut app.window);
            (app, Task::batch([Task::stream(messages), show]))
        },
        Desktop::update,
        Desktop::view,
    )
    .title("Playtime Tray")
    .theme(Theme::Dark)
    .style(|_, _| iced::theme::Style {
        background_color: iced::Color::TRANSPARENT,
        text_color: view::TEXT,
    })
    .subscription(Desktop::subscription)
    .run()?;
    Ok(())
}

// The scanner sleeps in poll, even with no visible windows. Wait for the
// recorder to finish each update before scheduling more work or releasing
// logind's delay lock. No UI timer or periodic database reads are needed.
fn start_watcher(
    mut watcher: linux::Watcher,
    events: UnboundedSender<Message>,
) -> Result<sync::Sender<Duration>> {
    let (next, delays) = sync::channel();
    std::thread::Builder::new()
        .name("steam-watch".into())
        .spawn(move || {
            let mut event = linux::Event::Scan;
            loop {
                let message = match &event {
                    linux::Event::Scan => Message::Scanned(running_apps().ok()),
                    linux::Event::Sleep(_) => Message::Suspend,
                    linux::Event::Quit => {
                        let _ = events.unbounded_send(Message::Quit);
                        break;
                    }
                };
                if events.unbounded_send(message).is_err() {
                    break;
                }
                let Ok(delay) = delays.recv() else {
                    break;
                };
                drop(event);
                event = match watcher.wait(delay) {
                    Ok(event) => event,
                    Err(error) => {
                        let _ = events.unbounded_send(Message::Failed(error.to_string()));
                        break;
                    }
                };
            }
        })?;
    Ok(next)
}

impl Desktop {
    fn view(&self, id: window::Id) -> Element<'_, Message> {
        view::window(&self.data, id)
    }

    fn subscription(&self) -> Subscription<Message> {
        let Some(id) = self.window else {
            return Subscription::none();
        };
        Subscription::batch([
            window::close_requests().map(Message::Hide),
            keyboard::listen()
                .with(id)
                .filter_map(|(id, event)| match event {
                    keyboard::Event::KeyPressed {
                        key: keyboard::Key::Named(keyboard::key::Named::Escape),
                        ..
                    } => Some(Message::Hide(id)),
                    _ => None,
                }),
        ])
    }

    fn update(&mut self, message: Message) -> Task<Message> {
        self.handle(message, linux::sample).unwrap_or_else(|error| {
            eprintln!("Playtime Tray stopped ({error}).");
            self.panel.stop();
            iced::exit()
        })
    }

    fn refresh(&mut self, date: Date) -> Result<()> {
        self.data.refresh(date, &self.recorder, &mut self.names)?;
        self.panel.publish(self.data.progress, self.data.paused)
    }

    fn handle(
        &mut self,
        message: Message,
        sample: impl FnOnce() -> nix::Result<Sample>,
    ) -> Result<Task<Message>> {
        match message {
            Message::Scanned(scan) => {
                let now = sample()?;
                let today = now.local.date();
                let paused = scan.is_none();
                let mut refresh = paused != self.data.paused || today != self.data.date;
                let mut alert = None;
                self.data.paused = paused;
                if let Some(active) = scan {
                    refresh |= &active != self.recorder.active();
                    alert = self
                        .recorder
                        .observe_with_alerts(now, &active, &mut self.names)?;
                    let day = self.recorder.day(today).ok_or("Missing current day")?;
                    let played = day.total;
                    let previous = self.data.progress.played;
                    refresh |= played.as_secs() / 60 != previous.as_secs() / 60
                        || previous.is_zero() != played.is_zero()
                        || self.data.games.iter().filter(|g| g.running).any(|g| {
                            day.games.get(&g.id).is_some_and(|time| {
                                g.time.is_zero() != time.is_zero()
                                    || g.time.as_secs() / 60 != time.as_secs() / 60
                            })
                        });
                    if refresh {
                        self.refresh(today)?;
                    }
                } else {
                    self.recorder
                        .pause(now.local.timestamp(), &mut self.names)?;
                    if refresh {
                        self.refresh(self.data.date)?;
                    }
                }
                let seconds = if self.recorder.is_playing() { 1 } else { 3 };
                self.next.send(Duration::from_secs(seconds))?;
                if let Some(alert) = alert {
                    return Ok(Notice::Daily(alert).deliver(self.recorder.reminders().sound));
                }
            }
            Message::Suspend => {
                let now = sample()?;
                let date = now.local.date();
                self.recorder.suspend(now, &mut self.names)?;
                self.next.send(Duration::from_secs(1))?;
                // A game might be gone on wake, leaving both scans empty.
                // Clear the Playing label and close its displayed segment now.
                self.refresh(date)?;
            }
            Message::Show(page) => {
                if page == Page::Settings && (self.data.page != page || self.window.is_none()) {
                    self.data.form = Form::new(self.data.progress.limit, self.recorder.reminders());
                    if self.data.delivery == Delivery::Sent {
                        self.data.delivery = Delivery::Idle;
                    }
                }
                self.data.page = page;
                self.data
                    .refresh(self.data.date, &self.recorder, &mut self.names)?;
                return Ok(present(&mut self.window));
            }
            Message::Hide(id) if self.window == Some(id) => {
                self.data.expanded = None;
                return Ok(hide(&mut self.window));
            }
            Message::Drag => {
                if let Some(id) = self.window {
                    return Ok(window::drag(id));
                }
            }
            Message::Screen(id, Some(screen)) if self.window == Some(id) => {
                let size = compact_size(screen);
                self.data.narrow = size.width < 380.0;
                if size != SIZE {
                    return Ok(window::resize(id, size));
                }
            }
            Message::Expand(id) => {
                self.data.expanded = if self
                    .data
                    .expanded
                    .as_ref()
                    .is_some_and(|(selected, _)| *selected == id)
                {
                    None
                } else {
                    Some((id, self.recorder.sessions(self.data.date, id)?))
                };
            }
            Message::Input(value) => self.data.form.limit = value,
            Message::Lead(value) => self.data.form.lead = value,
            Message::Warn(value) => self.data.form.warn = value,
            Message::AtLimit(value) => self.data.form.at_limit = value,
            Message::Sound(value) => self.data.form.sound = value,
            Message::TestNotification if self.data.delivery != Delivery::Testing => {
                self.data.delivery = Delivery::Testing;
                return Ok(Notice::Test.deliver(self.data.form.sound));
            }
            Message::Delivered(notice, result) => {
                if let Err(error) = &result {
                    eprintln!("Desktop notification failed ({error}). Tracking continues.");
                }
                if notice == Notice::Test || self.data.delivery != Delivery::Testing {
                    self.data.delivery = match (notice, result) {
                        (_, Err(_)) => Delivery::Failed,
                        (Notice::Test, Ok(())) => Delivery::Sent,
                        _ => Delivery::Idle,
                    };
                }
            }
            Message::Save => {
                if let Ok((limit, reminders)) = self.data.form.parse() {
                    let now = sample()?;
                    let date = now.local.date();
                    self.recorder
                        .set_preferences(now, limit, reminders, &mut self.names)?;
                    self.data.page = Page::Today;
                    self.refresh(date)?;
                }
            }
            Message::Quit | Message::Failed(_) => {
                self.recorder.finish(sample()?, &mut self.names)?;
                if let Message::Failed(error) = message {
                    eprintln!("Steam watcher stopped ({error}).");
                }
                self.panel.stop();
                return Ok(iced::exit());
            }
            _ => {}
        }
        Ok(Task::none())
    }
}

const SIZE: Size = Size::new(412.0, 512.0);

fn compact_size(screen: Size) -> Size {
    Size::new(
        SIZE.width.min((screen.width - 24.0).max(1.0)),
        SIZE.height.min((screen.height - 84.0).max(1.0)),
    )
}

fn present(window: &mut Option<window::Id>) -> Task<Message> {
    if let Some(id) = *window {
        return Task::batch([window::minimize(id, false), window::gain_focus(id)]);
    }
    let mut settings = window::Settings {
        size: SIZE,
        position: window::Position::SpecificWith(|size, screen| {
            Point::new(
                (screen.width - size.width - 16.0).max(0.0),
                (screen.height - size.height - 72.0).max(0.0),
            )
        }),
        decorations: false,
        transparent: true,
        exit_on_close_request: false,
        resizable: false,
        ..Default::default()
    };
    settings.platform_specific.application_id = registration::APP_ID.into();
    // X11 uses these pixels directly. Wayland looks up the desktop entry.
    let mut image = progress::pixmaps(playtime_tray::icons::IDLE).pop().unwrap();
    for argb in image.data.as_chunks_mut::<4>().0 {
        argb.rotate_left(1);
    }
    settings.icon =
        window::icon::from_rgba(image.data, image.width as u32, image.height as u32).ok();
    let (id, open) = window::open(settings);
    *window = Some(id);
    open.then(|id| window::monitor_size(id).map(move |size| Message::Screen(id, size)))
}

fn hide(window: &mut Option<window::Id>) -> Task<Message> {
    window.take().map_or_else(Task::none, window::close)
}

#[cfg(test)]
mod tests;
