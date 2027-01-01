//! An Iced daemon owns the recorder. Closing the window only releases its UI.
mod activation;
mod autostart;
mod history;
mod notifications;
mod progress;
mod registration;
mod settings;
mod tray;
mod view;

pub(crate) use registration::migrate_from;

use crate::linux;
use iced::futures::channel::mpsc::{self, UnboundedSender};
use iced::{Element, Point, Size, Subscription, Task, Theme, keyboard, window};
use jiff::civil::Date;
use ksni::blocking::TrayMethods;
use notifications::Notice;
use playtime_tray::steam::{AppId, GameNames, running_apps};
use playtime_tray::storage::{Alert, Recorder, Session, data_directory};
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
    History,
    Settings,
}

#[derive(Debug, Clone)]
enum Message {
    Scanned(Option<BTreeSet<AppId>>),
    Suspend,
    Failed(String),
    Activate,
    Show(Page),
    History(history::Action),
    Drag,
    Hide(window::Id),
    Screen(window::Id, Option<Size>),
    Expand(AppId),
    Input(String),
    Lead(String),
    Warn(bool),
    AtLimit(bool),
    Sound(bool),
    Login(bool),
    ManageApps,
    FilterApps(String),
    SetExcluded(AppId, bool),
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
    history: Option<history::State>,
    form: Form,
    excluded: BTreeSet<AppId>,
    apps: Option<settings::Apps>,
    test_delivery: Delivery,
    daily_failure: Option<Alert>,
    login: autostart::Status,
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
            history: None,
            excluded: BTreeSet::new(),
            apps: None,
            page: if progress.limit.is_some() {
                Page::Today
            } else {
                Page::Settings
            },
            form: Form::new(progress.limit, progress.reminders),
            test_delivery: Delivery::Idle,
            daily_failure: None,
            login: autostart::Status::Disabled,
        }
    }

    fn refresh(&mut self, date: Date, recorder: &Recorder, names: &mut GameNames) -> Result<()> {
        let day = recorder.day(date).ok_or("Missing current day")?;
        if self.date != date {
            self.expanded = None;
            self.daily_failure = None;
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
        self.excluded.clone_from(recorder.excluded());
        if let Some(apps) = &mut self.apps {
            for game in self.games.iter().filter(|g| g.running) {
                if !apps.rows.iter().any(|(id, _)| *id == game.id) {
                    apps.rows.push((game.id, game.name.clone()));
                }
            }
        }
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
    login: std::io::Result<autostart::Entry>,
    panel: Box<dyn PanelControl>,
    next: sync::Sender<Duration>,
}

pub fn run(hidden: bool) -> Result<()> {
    if std::env::var_os("WAYLAND_DISPLAY").is_none() && std::env::var_os("DISPLAY").is_none() {
        return Err(
            "Run --tray from a graphical desktop session, or omit it for terminal mode".into(),
        );
    }
    // Block termination signals before ksni or Iced creates any threads.
    let mut watcher = linux::Watcher::new()?;
    let (events, inbox) = mpsc::unbounded();
    let mut names = GameNames::discover();
    let date = linux::sample()?.local.date();
    let dir = data_directory()?;
    let recorder = match Recorder::open(&dir, date, None, &mut names) {
        Ok(recorder) => recorder,
        Err(error)
            if !hidden
                && error
                    .downcast_ref::<std::io::Error>()
                    .is_some_and(|e| e.kind() == std::io::ErrorKind::WouldBlock)
                && activation::request(&dir) =>
        {
            return Ok(());
        }
        Err(error) => return Err(error),
    };
    match activation::listen(&dir) {
        Ok(pipe) => {
            let sender = events.clone();
            watcher.on_activation(pipe, move || {
                let _ = sender.unbounded_send(Message::Activate);
            });
        }
        Err(error) => {
            eprintln!("Could not enable menu activation ({error}). Use the tray icon to reopen.");
        }
    }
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
        .assume_sni_available(hidden)
        .spawn()
        .map_err(|e| format!("Could not register the tray icon with Plasma. {e}"))?;
    if let Err(error) = registration::ensure_window_icon() {
        eprintln!("Could not register the taskbar icon ({error}). Tracking will continue.");
    }
    let next = start_watcher(watcher, events)?;
    if hidden {
        println!("Starting in the tray. Click the controller icon to open Playtime Tray.");
    } else {
        println!("Tray icon registered. Opening the Playtime Tray window.");
    }
    println!("Close the window to keep tracking. Choose Quit or press Ctrl+C to save and stop.");
    let mut state = Desktop {
        login: std::env::current_exe().and_then(|path| autostart::Entry::discover(&path)),
        data,
        recorder,
        names,
        window: None,
        panel: Box::new(panel),
        next,
    };
    state.update_login(None);
    let boot = RefCell::new(Some((state, inbox)));
    iced::daemon(
        move || {
            let (mut app, messages) = boot.take().expect("daemon boots once");
            let show = app.start_window(hidden);
            (app, Task::batch([Task::stream(messages), show]))
        },
        Desktop::update,
        Desktop::view,
    )
    .title("Playtime Tray")
    // Avoid stale chart pixels when OpenGL resolves successive multisampled canvases.
    .antialiasing(false)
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
    fn start_window(&mut self, hidden: bool) -> Task<Message> {
        if hidden {
            Task::none()
        } else {
            present(&mut self.window)
        }
    }

    fn update_login(&mut self, change: Option<bool>) {
        let result = match &self.login {
            Ok(entry) => match change {
                Some(enable) => entry.set(enable),
                None => entry.status(),
            },
            Err(error) => Err(std::io::Error::other(error.to_string())),
        };
        self.data.login = result.unwrap_or_else(|error| {
            eprintln!("Could not access login startup ({error}). Tracking continues.");
            autostart::Status::Unavailable
        });
    }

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
                    keyboard::Event::KeyPressed { key, .. } => {
                        history::Action::from_key(key).map(Message::History)
                    }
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
        let previous = self.data.date;
        self.data.refresh(date, &self.recorder, &mut self.names)?;
        if let Some(history) = &mut self.data.history
            && let Err(error) = history.refresh(&self.recorder, &mut self.names, previous, date)
        {
            self.history_error(error);
        }
        self.panel.publish(self.data.progress, self.data.paused)
    }

    fn history_error(&mut self, error: Box<dyn Error>) {
        eprintln!("Could not read history ({error}). Tracking continues.");
        self.data.history = None;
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
                    refresh |= active
                        .difference(self.recorder.excluded())
                        .ne(self.recorder.active());
                    alert = self
                        .recorder
                        .observe_with_alerts(now, &active, &mut self.names)?;
                    let day = self.recorder.day(today).ok_or("Missing current day")?;
                    let played = day.total;
                    let previous = self.data.progress.played;
                    refresh |= played.as_secs() / 60 != previous.as_secs() / 60
                        || previous.is_zero() != played.is_zero()
                        || day.limit_minutes.is_some_and(|minutes| {
                            let limit = Duration::from_secs(u64::from(minutes) * 60);
                            previous <= limit && played > limit
                        })
                        || self.data.games.iter().filter(|g| g.running).any(|g| {
                            day.games.get(&g.id).is_some_and(|time| {
                                g.time.is_zero() != time.is_zero()
                                    || g.time.as_secs() / 60 != time.as_secs() / 60
                            })
                        });
                } else {
                    self.recorder.pause(now, &mut self.names)?;
                }
                if refresh {
                    self.refresh(today)?;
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
            Message::Login(enabled) => self.update_login(Some(enabled)),
            Message::ManageApps if self.data.page == Page::Settings => {
                self.data.apps = Some(settings::Apps {
                    rows: self.recorder.known_apps(&mut self.names)?,
                    query: String::new(),
                    save_failed: false,
                });
                return Ok(scroll_to_top());
            }
            Message::FilterApps(query) => {
                if let Some(apps) = &mut self.data.apps {
                    apps.query = query;
                }
            }
            Message::SetExcluded(id, excluded) if self.data.apps.is_some() => {
                let now = sample()?;
                let date = if self.recorder.active().contains(&id) {
                    now.local.date()
                } else {
                    self.data.date
                };
                let alert = match self
                    .recorder
                    .set_excluded(now, id, excluded, &mut self.names)
                {
                    Ok(alert) => alert,
                    Err(error) => {
                        eprintln!("Could not save app exclusion ({error}). Tracking continues.");
                        if let Some(apps) = &mut self.data.apps {
                            apps.save_failed = true;
                        }
                        return Ok(scroll_to_top());
                    }
                };
                if let Some(apps) = &mut self.data.apps {
                    apps.save_failed = false;
                    apps.rows = self.recorder.known_apps(&mut self.names)?;
                }
                self.refresh(date)?;
                if let Some(alert) = alert {
                    return Ok(Notice::Daily(alert).deliver(self.recorder.reminders().sound));
                }
            }
            Message::Activate if self.window.is_some() => return Ok(present(&mut self.window)),
            Message::Activate => return self.handle(Message::Show(Page::Today), sample),
            Message::Show(page) => {
                if page == Page::Settings {
                    self.update_login(None);
                }
                let leaving_apps = self.data.apps.take().is_some();
                if page == Page::Settings && (self.data.page != page || self.window.is_none()) {
                    self.data.form = Form::new(self.data.progress.limit, self.recorder.reminders());
                    if self.data.test_delivery == Delivery::Sent {
                        self.data.test_delivery = Delivery::Idle;
                    }
                }
                let changed = self.data.page != page || leaving_apps;
                if page != Page::History {
                    self.data.history = None;
                } else if self.data.history.is_none() {
                    let period = playtime_tray::storage::Period::Week;
                    match self
                        .recorder
                        .history(self.data.date, period, &mut self.names)
                    {
                        Ok(window) => {
                            self.data.history =
                                Some(history::State::new(period, window, &mut self.names))
                        }
                        Err(error) => self.history_error(error),
                    }
                }
                self.data.page = page;
                self.data
                    .refresh(self.data.date, &self.recorder, &mut self.names)?;
                let was_open = self.window.is_some();
                let mut task = present(&mut self.window);
                if changed
                    && was_open
                    && let Some(id) = self.window
                {
                    task = Task::batch([
                        task,
                        window::monitor_size(id).map(move |size| Message::Screen(id, size)),
                        scroll_to_top(),
                    ]);
                }
                return Ok(task);
            }
            Message::History(action) => {
                use history::Action;
                if let Some(history) = &mut self.data.history {
                    if let Err(error) =
                        history.update(action, &self.recorder, &mut self.names, self.data.date)
                    {
                        self.history_error(error);
                    } else if matches!(action, Action::Period(_) | Action::Previous | Action::Next)
                    {
                        return Ok(scroll_to_top());
                    }
                }
            }
            Message::Hide(id) if self.window == Some(id) => {
                self.data.expanded = None;
                self.data.apps = None;
                self.data.history = None;
                return Ok(hide(&mut self.window));
            }
            Message::Drag => {
                if let Some(id) = self.window {
                    return Ok(window::drag(id));
                }
            }
            Message::Screen(id, screen) if self.window == Some(id) => {
                let size = compact_size(screen.unwrap_or(Size::INFINITE), self.data.page);
                self.data.narrow = size.width < 380.0;
                return Ok(window::resize(id, size));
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
            Message::TestNotification if self.data.test_delivery != Delivery::Testing => {
                self.data.test_delivery = Delivery::Testing;
                return Ok(Notice::Test.deliver(self.data.form.sound));
            }
            Message::Delivered(notice, result) => {
                if let Err(error) = &result {
                    eprintln!("Desktop notification failed ({error}). Tracking continues.");
                }
                match notice {
                    Notice::Test => {
                        self.data.test_delivery = if result.is_ok() {
                            Delivery::Sent
                        } else {
                            Delivery::Failed
                        }
                    }
                    Notice::Daily(alert) => self.data.daily_failure = result.err().map(|_| alert),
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

const HISTORY_SIZE: Size = Size::new(412.0, 566.0);

fn compact_size(screen: Size, page: Page) -> Size {
    let desired = if page == Page::History {
        HISTORY_SIZE
    } else {
        SIZE
    };
    Size::new(
        desired.width.min((screen.width - 24.0).max(1.0)),
        desired.height.min((screen.height - 84.0).max(1.0)),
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
                (screen.height - HISTORY_SIZE.height - 72.0).max(0.0),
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
    const SIZE_PX: u32 = 64;
    let image = progress::rgba(playtime_tray::icons::IDLE, SIZE_PX);
    settings.icon = window::icon::from_rgba(image, SIZE_PX, SIZE_PX).ok();
    let (id, open) = window::open(settings);
    *window = Some(id);
    open.then(|id| window::monitor_size(id).map(move |size| Message::Screen(id, size)))
}

fn scroll_to_top() -> Task<Message> {
    use iced::widget::operation;
    operation::snap_to("page", operation::RelativeOffset::START)
}

fn hide(window: &mut Option<window::Id>) -> Task<Message> {
    window.take().map_or_else(Task::none, window::close)
}

#[cfg(test)]
mod tests;
