use super::*;
use iced::advanced::widget::{Id, Operation, operation::scrollable};
use iced::{Color, Font, Pixels, Rectangle, Renderer, Vector, mouse};
use iced_runtime::{
    UserInterface,
    core::{clipboard, renderer::Headless},
};
use ksni::Tray;
use resvg::tiny_skia::{IntSize, Pixmap};

fn data() -> Dashboard {
    let mut data = Dashboard::new(
        jiff::civil::date(2026, 12, 30),
        Progress {
            played: Duration::from_secs(74 * 60),
            limit: Some(120),
            reminders: Default::default(),
        },
    );
    data.games = [
        ("Baldur’s Gate 3", 45),
        ("Hades II", 20),
        ("Stardew Valley", 9),
    ]
    .into_iter()
    .enumerate()
    .map(|(i, (name, minutes))| Game {
        id: AppId::new(i as u32 + 1).unwrap(),
        time: Duration::from_secs(minutes * 60),
        name: name.into(),
        running: i == 0,
    })
    .collect();
    data
}

#[test]
fn repeated_activation_reuses_the_window_until_it_is_closed() {
    let mut window = None;
    let _ = present(&mut window);
    let first = window.unwrap();
    let _ = present(&mut window);
    assert_eq!(window, Some(first));
    let _ = hide(&mut window);
    assert!(window.is_none());
    let _ = present(&mut window);
    assert_ne!(window, Some(first));
}

#[test]
fn panel_click_and_menu_use_the_daemon_channel() {
    let (events, mut inbox) = mpsc::unbounded();
    let mut tray = Panel::new(events, data().progress);
    assert!(tray.tool_tip().description.contains("46 min left"));
    tray.activate(0, 0, None);
    assert!(matches!(inbox.try_recv(), Ok(Message::Show(Page::Today))));
    let items = tray.menu();
    for index in [1, 3] {
        let ksni::MenuItem::Standard(item) = &items[index] else {
            panic!("expected menu entry")
        };
        (item.activate)(&mut tray, None);
    }
    assert!(matches!(
        inbox.try_recv(),
        Ok(Message::Show(Page::Settings))
    ));
    assert!(matches!(inbox.try_recv(), Ok(Message::Quit)));
}

fn sample_history(period: playtime_tray::storage::Period) -> Dashboard {
    use playtime_tray::{
        storage::{History, HistoryDay},
        tracking::Day,
    };
    let mut data = data();
    let mut days = Vec::new();
    for i in 0..period.days() {
        let date = data
            .date
            .checked_sub(jiff::Span::new().days(period.days() - 1 - i))
            .unwrap();
        let minutes = [85, 0, 133, 60, 110, 165, 74][i as usize % 7];
        let mut play = Day {
            total: Duration::from_secs(minutes * 60),
            limit_minutes: Some(if i < 2 { 90 } else { 120 }),
            ..Day::default()
        };
        if minutes > 0 {
            let times = match i % 7 {
                5 => [90, 30, 30, 15],
                6 => [45, 20, 9, 0],
                2 => [60, 43, 30, 0],
                3 => [0, 30, 0, 30],
                _ => [minutes, 0, 0, 0],
            };
            for (j, m) in times.into_iter().enumerate().filter(|(_, m)| *m > 0) {
                play.games.insert(
                    AppId::new(j as u32 + 1).unwrap(),
                    Duration::from_secs(60 * m),
                );
            }
        }
        days.push(HistoryDay { date, play });
    }
    let mut state = history::State::new(
        period,
        History {
            first_tracked: jiff::civil::date(2026, 1, 1),
            days,
        },
        &mut GameNames::default(),
    );
    for game in &data.games {
        state.names.insert(game.id, game.name.clone());
    }
    state.names.insert(AppId::new(4).unwrap(), "Balatro".into());
    state.selected -= 1;
    data.history = Some(state);
    data.page = Page::History;
    data
}

// The stock headless wgpu renderer forces 4x MSAA. Match the daemon's
// single-sample canvas when testing transitions on the same surface.
async fn preview_renderer(backend: &str) -> Renderer {
    if backend != "wgpu" {
        return Renderer::new(Font::DEFAULT, Pixels(16.), Some(backend))
            .await
            .unwrap();
    }
    use iced_wgpu::{graphics, wgpu};
    let instance = wgpu::Instance::new(&wgpu::InstanceDescriptor::from_env_or_default());
    let adapter = instance
        .request_adapter(&wgpu::RequestAdapterOptions::default())
        .await
        .unwrap();
    let (device, queue) = adapter
        .request_device(&wgpu::DeviceDescriptor {
            required_limits: wgpu::Limits {
                max_bind_groups: 2,
                ..Default::default()
            },
            ..Default::default()
        })
        .await
        .unwrap();
    let engine = iced_wgpu::Engine::new(
        &adapter,
        device,
        queue,
        wgpu::TextureFormat::Rgba8Unorm,
        None,
        graphics::Shell::headless(),
    );
    Renderer::Primary(iced_wgpu::Renderer::new(engine, Font::DEFAULT, Pixels(16.)))
}

// Use the layout computed with the host's fonts. A wrapped game name can
// move the Other button below the fold on a different desktop or CI runner.
#[derive(Default)]
struct ClickTargets {
    labels: std::collections::BTreeMap<String, Point>,
    offset: Vector,
    right: f32,
}

impl Operation for ClickTargets {
    fn traverse(&mut self, visit: &mut dyn FnMut(&mut dyn Operation)) {
        let offset = self.offset;
        visit(self);
        self.offset = offset;
    }

    fn scrollable(
        &mut self,
        _: Option<&Id>,
        _: Rectangle,
        content: Rectangle,
        translation: Vector,
        _: &mut dyn scrollable::Scrollable,
    ) {
        self.offset = translation;
        self.right = content.x + content.width;
    }

    fn text(&mut self, _: Option<&Id>, bounds: Rectangle, label: &str) {
        self.labels
            .insert(label.to_owned(), bounds.center() - self.offset);
    }
}

fn left_click() -> [iced::Event; 2] {
    [
        iced::Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
        iced::Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),
    ]
}

#[test]
fn render_compact_views_and_click_controls() {
    let mut data = data();
    let id = window::Id::unique();
    // Keep CI independent of graphics drivers. Exercise the transparent
    // presentation path explicitly with PLAYTIME_PREVIEW_BACKEND=wgpu.
    let backend = std::env::var("PLAYTIME_PREVIEW_BACKEND").unwrap_or_else(|_| "tiny-skia".into());
    let mut renderer = iced::futures::executor::block_on(preview_renderer(&backend));
    let rounded = matches!(renderer, Renderer::Primary(_));
    for name in [
        "today",
        "expanded",
        "settings",
        "login-enabled",
        "login-external",
        "notification-failure",
        "invalid",
        "small-settings",
        "short",
        "empty",
        "paused",
        "over",
        "small",
        "history",
        "shares",
        "thirty-days",
        "new-year",
        "small-history",
        "first-day",
        "single-game",
        "many-games",
        "expanded-other",
        "no-history",
        "exclusions",
        "manual-id",
        "small-exclusions",
    ] {
        match name {
            "exclusions" => {
                data = self::data();
                data.page = Page::Settings;
                let id = AppId::new(440).unwrap();
                data.excluded.insert(id);
                data.apps = Some(settings::Apps {
                    rows: vec![
                        (id, "Example launcher".into()),
                        (data.games[0].id, data.games[0].name.clone()),
                    ],
                    query: String::new(),
                    save_failed: false,
                });
            }
            "manual-id" => data.apps.as_mut().unwrap().query = "12345".into(),
            "small-exclusions" => {
                let apps = data.apps.as_mut().unwrap();
                apps.query = "launcher".into();
                apps.save_failed = true;
            }
            "history" => data = sample_history(playtime_tray::storage::Period::Week),
            "shares" => data.history.as_mut().unwrap().by_game = true,
            "thirty-days" => data = sample_history(playtime_tray::storage::Period::ThirtyDays),
            "new-year" => {
                let (_dir, mut app, _delays) = desktop().unwrap();
                let now = 10 * 86400;
                app.send_at(now, Message::Scanned(Some(BTreeSet::new())))
                    .unwrap();
                app.send_at(now, Message::Show(Page::History)).unwrap();
                app.send_at(
                    now,
                    Message::History(history::Action::Period(
                        playtime_tray::storage::Period::ThirtyDays,
                    )),
                )
                .unwrap();
                data = app.data;
            }
            "first-day" => {
                let (_dir, mut app, _delays) = desktop().unwrap();
                app.send_at(0, Message::Show(Page::History)).unwrap();
                data = app.data;
            }
            "single-game" => {
                let (_dir, mut app, _delays) = desktop().unwrap();
                let running =
                    Message::Scanned(Some(BTreeSet::from([AppId::new(2694490).unwrap()])));
                app.send_at(0, running.clone()).unwrap();
                app.send_at(165, running).unwrap();
                app.send_at(165, Message::Show(Page::History)).unwrap();
                let state = app.data.history.as_mut().unwrap();
                state
                    .names
                    .insert(AppId::new(2694490).unwrap(), "Path of Exile 2".into());
                state.by_game = true;
                data = app.data;
            }
            "expanded-other" => data.history.as_mut().unwrap().expanded = true,
            "many-games" => {
                data = sample_history(playtime_tray::storage::Period::Week);
                let state = data.history.as_mut().unwrap();
                // Force the last row below the fold even on narrow fonts.
                state.names.insert(
                    AppId::new(1).unwrap(),
                    "A game with a deliberately long title that spans several lines".into(),
                );
                for i in 5..=9 {
                    let id = AppId::new(i).unwrap();
                    state.names.insert(id, format!("Steam game {i}"));
                    state
                        .totals
                        .games
                        .insert(id, Duration::from_secs(60 * u64::from(i)));
                }
                state.by_game = true;
            }
            "no-history" => data.history = None,
            "expanded" => {
                let start = data
                    .date
                    .at(12, 10, 0, 0)
                    .in_tz("Europe/Zagreb")
                    .unwrap()
                    .timestamp();
                data.expanded = Some((data.games[0].id, vec![Session { start, end: None }]));
            }
            "settings" => data.page = Page::Settings,
            "login-enabled" => data.login = autostart::Status::Enabled,
            "login-external" => data.login = autostart::Status::External,
            "notification-failure" => {
                data.login = autostart::Status::Disabled;
                data.test_delivery = Delivery::Sent;
                data.daily_failure = Some(Alert::Limit);
            }
            "invalid" => {
                data.test_delivery = Delivery::Idle;
                data.daily_failure = None;
                data.login = autostart::Status::Disabled;
                data.form.limit = "3".into();
            }
            "small-settings" => {
                data.form.lead = "1".into();
                data.form.sound = true;
                data.test_delivery = Delivery::Sent;
            }
            "short" => {
                data.page = Page::Today;
                data.expanded = None;
                data.games.truncate(1);
                data.progress.played = Duration::from_secs(24);
                data.games[0].time = data.progress.played;
            }
            "empty" => {
                data.games.clear();
                data.progress.played = Duration::ZERO;
            }
            "paused" => data.paused = true,
            "over" => {
                data = self::data();
                data.progress.limit = Some(60);
                data.games[0].name =
                    "A game with a very long title that wraps across multiple lines".into();
            }
            _ => {}
        }
        let bounds = if name.starts_with("small") {
            Size::new(322.0, 378.0)
        } else {
            SIZE
        };
        data.narrow = bounds.width < 380.0;
        let mut ui = UserInterface::build(
            view::window(&data, id),
            bounds,
            Default::default(),
            &mut renderer,
        );
        let _ = ui.update(
            &[iced::Event::Window(window::Event::RedrawRequested(
                iced::time::Instant::now(),
            ))],
            mouse::Cursor::Unavailable,
            &mut renderer,
            &mut clipboard::Null,
            &mut vec![],
        );
        ui.draw(
            &mut renderer,
            &Theme::Dark,
            &Default::default(),
            mouse::Cursor::Unavailable,
        );
        let pixels = renderer.screenshot(
            Size::new(bounds.width as u32, bounds.height as u32),
            1.0,
            Color::TRANSPARENT,
        );
        let width = bounds.width as usize;
        let height = bounds.height as usize;
        let pixel = |x, y| &pixels[(y * width + x) * 4..][..4];
        for x in [0, width - 1] {
            for y in [0, height - 1] {
                if rounded {
                    assert_eq!(pixel(x, y), [0, 0, 0, 0], "{name} corner at {x},{y}");
                } else {
                    assert_eq!(pixel(x, y)[3], 255);
                    assert_ne!(pixel(x, y)[..3], [0, 0, 0]);
                }
            }
        }
        assert_eq!(pixel(18, 18)[3], 255);
        // Switch from game shares to 30 days and then to an empty day
        // using the same renderer. No chart should bleed into the next page.
        if name == "shares" {
            assert_eq!(pixel(120, 460), [90, 227, 189, 255]);
        }
        if name == "thirty-days" || name == "first-day" {
            assert_eq!(pixel(120, 460), [26, 33, 48, 255]);
        }
        assert!(
            pixels
                .as_chunks::<4>()
                .0
                .iter()
                .any(|p| p[0] > 180 && p[1] > 180 && p[2] > 180)
        );
        if let Some(dir) = std::env::var_os("PLAYTIME_PREVIEWS") {
            Pixmap::from_vec(
                pixels,
                IntSize::from_wh(bounds.width as u32, bounds.height as u32).unwrap(),
            )
            .unwrap()
            .save_png(std::path::Path::new(&dir).join(format!("{name}.png")))
            .unwrap();
        }
        if matches!(
            name,
            "today"
                | "settings"
                | "history"
                | "thirty-days"
                | "many-games"
                | "exclusions"
                | "manual-id"
        ) {
            if name == "many-games" {
                ui.operate(
                    &renderer,
                    &mut scrollable::snap_to(
                        Id::new("page"),
                        scrollable::RelativeOffset::END.into(),
                    ),
                );
            }
            let mut targets = ClickTargets::default();
            ui.operate(&renderer, &mut targets);
            let label = |text: &str| {
                *targets
                    .labels
                    .get(text)
                    .unwrap_or_else(|| panic!("{name}: missing label {text:?}"))
            };
            let toggle = |text: &str| Point::new(targets.right - 21., label(text).y);
            let clicks = match name {
                "exclusions" => vec![label("Track"), label("Exclude"), label("‹  Back")],
                "manual-id" => vec![label("Exclude Steam App ID 12345")],
                "many-games" => vec![label("Other  +")],
                "today" => vec![
                    label("Baldur’s Gate 3"),
                    label("History"),
                    label("Settings"),
                    label("×"),
                ],
                "thirty-days" => vec![Point::new(67., 260.), Point::new(targets.right - 5., 260.)],
                "history" => vec![
                    label("30 days"),
                    label("❮"),
                    Point::new(130., 270.),
                    label("By game"),
                ],
                _ => vec![
                    toggle("Advance warning"),
                    toggle("Notify at the limit"),
                    toggle("Notification sound"),
                    label("Test notification"),
                    label("Save settings"),
                    toggle("Start at login"),
                    label("App exclusions"),
                    label("Quit Playtime Tray"),
                ],
            };
            let mut messages = vec![];
            for point in clicks {
                let before = messages.len();
                let _ = ui.update(
                    &left_click(),
                    mouse::Cursor::Available(point),
                    &mut renderer,
                    &mut clipboard::Null,
                    &mut messages,
                );
                assert_eq!(
                    messages.len(),
                    before + 1,
                    "{name}: click {point:?}, messages {messages:?}"
                );
            }
            assert!(
                matches!(
                    (name, messages.as_slice()),
                    ("manual-id", [Message::SetExcluded(_, true)])
                        | (
                            "exclusions",
                            [
                                Message::SetExcluded(_, false),
                                Message::SetExcluded(_, true),
                                Message::Show(Page::Settings)
                            ]
                        )
                        | (
                            "thirty-days",
                            [
                                Message::History(history::Action::Select(0)),
                                Message::History(history::Action::Select(29))
                            ]
                        )
                        | (
                            "many-games",
                            [Message::History(history::Action::ToggleOther)]
                        )
                        | (
                            "today",
                            [
                                Message::Expand(_),
                                Message::Show(Page::History),
                                Message::Show(Page::Settings),
                                Message::Hide(_)
                            ]
                        )
                        | (
                            "history",
                            [
                                Message::History(history::Action::Period(
                                    playtime_tray::storage::Period::ThirtyDays
                                )),
                                Message::History(history::Action::Previous),
                                Message::History(history::Action::Select(1)),
                                Message::History(history::Action::ToggleGames),
                            ]
                        )
                        | (
                            "settings",
                            [
                                Message::Warn(false),
                                Message::AtLimit(false),
                                Message::Sound(true),
                                Message::TestNotification,
                                Message::Save,
                                Message::Login(true),
                                Message::ManageApps,
                                Message::Quit
                            ]
                        )
                ),
                "{name}: {messages:?}"
            );
        }
    }
}

impl PanelControl for Panel {
    fn publish(&mut self, progress: Progress, paused: bool) -> Result<()> {
        self.refresh(progress, paused);
        Ok(())
    }
    fn stop(&self) {}
}

const TEST_DATE: Date = jiff::civil::date(2026, 12, 31);

fn desktop() -> Result<(tempfile::TempDir, Desktop, sync::Receiver<Duration>)> {
    let dir = tempfile::tempdir()?;
    let mut names = GameNames::default();
    let date = TEST_DATE;
    let recorder = Recorder::open(dir.path(), date, None, &mut names)?;
    let data = Dashboard::new(date, Progress::default());
    let (events, _inbox) = mpsc::unbounded();
    let (next, delays) = sync::channel();
    let app = Desktop {
        login: autostart::Entry::new(dir.path(), std::path::Path::new("/test/playtime-tray")),
        data,
        recorder,
        names,
        window: None,
        panel: Box::new(Panel::new(events, Progress::default())),
        next,
    };
    Ok((dir, app, delays))
}

impl Desktop {
    // Count scheduled tasks without running them on the real desktop.
    fn send_at(&mut self, seconds: u64, message: Message) -> Result<usize> {
        let start = TEST_DATE.at(12, 0, 0, 0).in_tz("Europe/Zagreb")?;
        let monotonic = Duration::from_secs(seconds);
        let task = self.handle(message, || {
            Ok(Sample {
                monotonic,
                local: start + monotonic,
            })
        })?;
        Ok(task.units())
    }
}

#[test]
fn settings_validate_and_schedule_reminders_even_with_the_window_closed() -> Result<()> {
    let (_dir, mut app, _delays) = desktop()?;
    let running = Message::Scanned(Some(BTreeSet::from([AppId::new(440).unwrap()])));
    app.send_at(0, Message::Show(Page::Settings))?;
    app.send_at(0, Message::Input("3".into()))?;
    app.send_at(0, Message::Lead("3".into()))?;
    app.send_at(0, Message::Save)?;
    assert_eq!(app.data.page, Page::Settings);
    assert_eq!(app.data.progress.limit, None);
    app.send_at(0, Message::Lead("1".into()))?;
    app.send_at(0, Message::Sound(true))?;
    assert_eq!(app.send_at(0, Message::TestNotification)?, 1);
    assert_eq!(app.send_at(0, Message::TestNotification)?, 0);
    app.send_at(0, Message::Delivered(Notice::Test, Err("offline".into())))?;
    assert_eq!(app.data.test_delivery, Delivery::Failed);
    assert_eq!(app.send_at(0, Message::TestNotification)?, 1);
    app.send_at(0, Message::Delivered(Notice::Test, Ok(())))?;
    assert_eq!(app.data.test_delivery, Delivery::Sent);
    assert!(!app.recorder.reminders().sound);
    app.send_at(0, Message::Save)?;
    assert_eq!(app.data.page, Page::Today);
    assert!(app.recorder.reminders().sound);
    app.send_at(0, Message::Hide(app.window.unwrap()))?;
    assert_eq!(app.send_at(0, running.clone())?, 0);
    assert_eq!(app.send_at(119, running.clone())?, 0);
    assert_eq!(app.send_at(120, running.clone())?, 1);
    assert!(app.data.progress.svg().contains("#ffc14b"));
    assert_eq!(app.send_at(121, running.clone())?, 0);
    assert_eq!(app.send_at(180, running)?, 1);
    assert_eq!(app.data.progress.svg(), playtime_tray::icons::LIMIT_REACHED);
    assert!(app.window.is_none());
    app.send_at(180, Message::Show(Page::Settings))?;
    assert_eq!(app.data.form.lead, "1");
    assert_eq!(app.data.test_delivery, Delivery::Idle);
    app.send_at(180, Message::Warn(false))?;
    app.send_at(180, Message::AtLimit(false))?;
    app.send_at(180, Message::Save)?;
    assert_eq!(app.recorder.reminders().warning_minutes, 0);
    assert!(!app.recorder.reminders().at_limit);
    Ok(())
}

#[test]
fn closing_the_window_keeps_tracking_and_quit_commits_the_final_interval() -> Result<()> {
    let (dir, mut app, delays) = desktop()?;
    let id = AppId::new(440).unwrap();
    let running = Message::Scanned(Some(BTreeSet::from([id])));
    assert_eq!(app.data.page, Page::Settings);
    app.send_at(0, Message::Show(Page::Settings))?;
    let first = app.window.unwrap();
    app.send_at(1, Message::Input("90".into()))?;
    app.send_at(2, Message::Save)?;
    assert_eq!(app.data.page, Page::Today);
    app.send_at(12, running.clone())?;
    assert_eq!(delays.try_recv()?, Duration::from_secs(1));
    app.send_at(13, Message::Hide(first))?;
    assert!(app.window.is_none());
    app.send_at(29, running)?;
    assert!(app.recorder.is_playing());
    assert!(app.data.games[0].running);
    app.send_at(30, Message::Show(Page::Today))?;
    assert_ne!(app.window, Some(first));
    assert_eq!(app.data.progress.played, Duration::from_secs(17));
    assert_eq!(progress::duration(app.data.progress.played), "Under 1 min");
    app.send_at(30, Message::Expand(id))?;
    assert_eq!(app.data.expanded.as_ref().unwrap().1.len(), 1);
    app.send_at(36, Message::Quit)?;
    assert!(!app.recorder.is_playing());
    let date = app.data.date;
    assert!(app.recorder.sessions(date, id)?[0].end.is_some());
    let saved = playtime_tray::storage::saved_day(dir.path(), date, &mut app.names)?;
    assert_eq!(saved.total, Duration::from_secs(24));
    assert_eq!(saved.limit_minutes, Some(90));
    assert_eq!(saved.games[&id], saved.total);
    Ok(())
}

#[test]
fn interrupted_scans_and_sleep_clear_running_labels_and_end_segments() -> Result<()> {
    let (_dir, mut app, _delays) = desktop()?;
    let id = AppId::new(440).unwrap();
    let running = Message::Scanned(Some(BTreeSet::from([id])));
    app.send_at(0, running.clone())?;
    app.send_at(10, running.clone())?;
    app.send_at(10, Message::Expand(id))?;
    app.send_at(11, Message::Scanned(None))?;
    assert!(app.data.paused);
    assert!(!app.data.games[0].running);
    app.send_at(20, running)?;
    assert!(!app.data.paused);
    assert!(app.data.games[0].running);
    app.send_at(25, Message::Suspend)?;
    app.send_at(26, Message::Scanned(Some(BTreeSet::new())))?;
    assert!(!app.data.games[0].running);
    assert_eq!(app.data.progress.played, Duration::from_secs(15));
    let (_, sessions) = app.data.expanded.unwrap();
    assert_eq!(sessions.len(), 2);
    assert!(sessions.iter().all(|s| s.end.is_some()));
    Ok(())
}

#[test]
fn history_follows_play_and_midnight_only_while_visible() -> Result<()> {
    use history::Action;
    let (_dir, mut app, _delays) = desktop()?;
    let id = AppId::new(440).unwrap();
    let running = Message::Scanned(Some(BTreeSet::from([id])));
    app.send_at(0, Message::Show(Page::History))?;
    let window = app.window.unwrap();
    let date = app.data.date;
    app.send_at(0, running.clone())?;
    app.send_at(60, running.clone())?;
    let state = app.data.history.as_ref().unwrap();
    assert_eq!(state.selected, 6);
    assert_eq!(state.ranked(), vec![(id, Duration::from_secs(60))]);
    app.send_at(60, Message::History(Action::ToggleGames))?;
    app.send_at(12 * 3600 + 10, running.clone())?;
    let state = app.data.history.as_ref().unwrap();
    assert!(state.by_game);
    assert_eq!(state.end(), date.tomorrow()?);
    assert_eq!(
        state.window.days[5].play.total,
        Duration::from_secs(12 * 3600)
    );
    assert_eq!(state.window.days[6].play.total, Duration::from_secs(10));
    assert_eq!(state.totals.active, 2);
    app.send_at(12 * 3600 + 10, Message::History(Action::Step(-1)))?;
    let state = app.data.history.as_ref().unwrap();
    assert!(!state.by_game);
    assert_eq!(state.selected, 5);
    app.send_at(12 * 3600 + 10, Message::Hide(window))?;
    assert!(app.data.history.is_none());
    app.send_at(12 * 3600 + 70, running)?;
    assert!(app.data.history.is_none());
    assert!(app.recorder.is_playing());
    Ok(())
}

#[test]
fn history_shortcuts_navigate_periods_without_exceeding_recorded_dates() -> Result<()> {
    use history::Action;
    use keyboard::{Key, key::Named};
    use playtime_tray::storage::Period;
    let (dir, mut app, _delays) = desktop()?;
    let today = app.data.date;
    rusqlite::Connection::open(dir.path().join("playtime.sqlite3"))?
        .execute("INSERT INTO days (local_day) VALUES ('2026-11-30')", [])?;
    app.send_at(0, Message::Show(Page::History))?;
    let key = |key| Message::History(Action::from_key(key).unwrap());
    app.send_at(0, key(Key::Character("3".into())))?;
    let state = app.data.history.as_ref().unwrap();
    assert_eq!(state.period, Period::ThirtyDays);
    assert_eq!(state.selected, 29);
    assert_eq!(state.totals.tracked, 30);
    app.send_at(0, key(Key::Named(Named::PageUp)))?;
    app.send_at(0, key(Key::Named(Named::PageUp)))?;
    let state = app.data.history.as_ref().unwrap();
    assert_eq!(state.end(), jiff::civil::date(2026, 12, 1));
    assert_eq!(state.totals.tracked, 2);
    assert!(!state.has_previous());
    app.send_at(0, key(Key::Named(Named::PageDown)))?;
    app.send_at(0, key(Key::Named(Named::PageDown)))?;
    assert_eq!(app.data.history.as_ref().unwrap().end(), today);
    app.send_at(0, key(Key::Character("7".into())))?;
    app.send_at(0, key(Key::Named(Named::ArrowLeft)))?;
    app.send_at(0, key(Key::Character("g".into())))?;
    app.send_at(0, key(Key::Character("a".into())))?;
    let state = app.data.history.as_ref().unwrap();
    assert_eq!(state.selected, 5);
    assert!(state.by_game && state.expanded);
    app.send_at(0, Message::Show(Page::Today))?;
    assert!(app.data.history.is_none());
    Ok(())
}

#[test]
fn history_handles_overlap_and_preserves_a_selection_during_live_updates() -> Result<()> {
    use history::Action;
    let (_dir, mut app, _delays) = desktop()?;
    let a = AppId::new(440).unwrap();
    let b = AppId::new(4400).unwrap();
    app.send_at(0, Message::Show(Page::History))?;
    app.send_at(0, Message::Scanned(Some(BTreeSet::from([a, b]))))?;
    app.send_at(0, Message::History(Action::Select(2)))?;
    app.send_at(60, Message::Scanned(Some(BTreeSet::from([b]))))?;
    assert_eq!(app.data.history.as_ref().unwrap().selected, 2);
    app.send_at(60, Message::History(Action::ToggleGames))?;
    app.send_at(180, Message::Scanned(Some(BTreeSet::new())))?;
    let state = app.data.history.as_ref().unwrap();
    assert!(state.by_game);
    assert_eq!(state.totals.total, Duration::from_secs(180));
    assert_eq!(
        state.ranked(),
        vec![(b, Duration::from_secs(180)), (a, Duration::from_secs(60))]
    );
    app.send_at(180, Message::History(Action::Select(6)))?;
    assert!(!app.data.history.as_ref().unwrap().by_game);
    Ok(())
}

#[test]
fn thirty_day_pages_cross_leap_day_without_gaps() -> Result<()> {
    use history::Action;
    use jiff::civil::date;
    use playtime_tray::storage::Period;
    let dir = tempfile::tempdir()?;
    let today = date(2024, 3, 8);
    let mut names = GameNames::default();
    let recorder = Recorder::open(dir.path(), today, None, &mut names)?;
    rusqlite::Connection::open(dir.path().join("playtime.sqlite3"))?.execute_batch(
        "INSERT INTO days (local_day,total_ns) VALUES ('2024-02-01',120000000000), ('2024-02-29',180000000000);"
    )?;
    let window = recorder.history(today, Period::ThirtyDays, &mut names)?;
    let mut state = history::State::new(Period::ThirtyDays, window, &mut names);
    assert_eq!(state.window.days[0].date, date(2024, 2, 8));
    assert_eq!(state.totals.total, Duration::from_secs(180));
    state.update(Action::Previous, &recorder, &mut names, today)?;
    assert_eq!(state.end(), date(2024, 2, 7));
    assert_eq!(state.totals.total, Duration::from_secs(120));
    assert!(!state.has_previous());
    state.update(Action::Next, &recorder, &mut names, today)?;
    assert_eq!(state.window.days[0].date, date(2024, 2, 8));
    assert_eq!(state.end(), today);
    Ok(())
}

#[test]
fn app_exclusions_apply_without_a_limit_and_keep_unsaved_settings() -> Result<()> {
    let (_dir, mut app, _delays) = desktop()?;
    let id = AppId::new(440).unwrap();
    let running = Message::Scanned(Some(BTreeSet::from([id])));
    app.send_at(0, Message::Show(Page::Settings))?;
    app.send_at(0, Message::Input("90".into()))?;
    app.send_at(0, Message::ManageApps)?;
    assert!(app.data.apps.as_ref().unwrap().rows.is_empty());
    app.send_at(0, running.clone())?;
    assert_eq!(app.data.apps.as_ref().unwrap().rows[0].0, id);
    app.send_at(20, Message::SetExcluded(id, true))?;
    assert!(!app.data.games[0].running);
    app.send_at(60, running.clone())?;
    app.send_at(80, Message::SetExcluded(id, false))?;
    app.send_at(81, running.clone())?;
    assert!(app.data.games[0].running);
    app.send_at(91, Message::Scanned(Some(BTreeSet::new())))?;
    assert_eq!(app.data.progress.played, Duration::from_secs(30));
    app.send_at(91, Message::Show(Page::Settings))?;
    assert!(app.data.apps.is_none());
    assert_eq!(app.data.form.limit, "90");
    assert_eq!(app.data.progress.limit, None);
    Ok(())
}

#[test]
fn hidden_start_tracks_once_until_the_tray_opens_the_window() -> Result<()> {
    let (dir, mut app, _delays) = desktop()?;
    assert_eq!(app.start_window(true).units(), 0);
    assert!(app.window.is_none());
    assert!(Recorder::open(dir.path(), app.data.date, None, &mut GameNames::default()).is_err());
    let game = Message::Scanned(Some(BTreeSet::from([AppId::new(440).unwrap()])));
    app.send_at(0, game.clone())?;
    app.send_at(60, game)?;
    assert!(app.window.is_none());
    assert_eq!(app.data.progress.played, Duration::from_secs(60));
    app.send_at(60, Message::Show(Page::Today))?;
    assert!(app.window.is_some());
    Ok(())
}

#[test]
fn login_changes_are_immediate_and_independent_of_daily_settings() -> Result<()> {
    use autostart::Status;
    let (dir, mut app, _delays) = desktop()?;
    let _ = app.start_window(false);
    assert!(app.window.is_some());
    app.send_at(0, Message::Show(Page::Settings))?;
    assert_eq!(app.data.login, Status::Disabled);
    app.send_at(0, Message::Login(true))?;
    assert_eq!(app.data.login, Status::Enabled);
    assert_eq!(app.data.progress.limit, None);
    let path = dir.path().join("autostart/playtime-tray.desktop");
    assert!(path.is_file());
    app.send_at(0, Message::Login(false))?;
    assert!(!path.exists());
    std::fs::write(&path, "user entry")?;
    app.send_at(0, Message::Show(Page::Settings))?;
    assert_eq!(app.data.login, Status::External);
    app.login = Err(std::io::Error::other("test error"));
    app.send_at(0, Message::Login(true))?;
    assert_eq!(app.data.login, Status::Unavailable);
    assert!(app.window.is_some());
    Ok(())
}

#[test]
fn menu_activation_reopens_today_and_preserves_a_visible_draft() -> Result<()> {
    let (_dir, mut app, _delays) = desktop()?;
    app.send_at(0, Message::Activate)?;
    let first = app.window.unwrap();
    assert_eq!(app.data.page, Page::Today);
    app.send_at(0, Message::Show(Page::Settings))?;
    app.send_at(0, Message::Input("45".into()))?;
    app.send_at(0, Message::Activate)?;
    assert_eq!(app.window, Some(first));
    assert_eq!(app.data.page, Page::Settings);
    assert_eq!(app.data.form.limit, "45");
    app.send_at(0, Message::Hide(first))?;
    app.send_at(1, Message::Activate)?;
    assert_eq!(app.data.page, Page::Today);
    assert_ne!(app.window.unwrap(), first);
    Ok(())
}

#[test]
fn failed_scan_rolls_today_and_history_forward_without_counting_the_gap() -> Result<()> {
    let (dir, mut app, _delays) = desktop()?;
    let yesterday = app.data.date;
    let today = yesterday.tomorrow()?;
    let running = Message::Scanned(Some(BTreeSet::from([AppId::new(440).unwrap()])));
    app.send_at(0, running.clone())?;
    app.send_at(90, running.clone())?;
    app.send_at(90, Message::Show(Page::History))?;
    app.send_at(43202, Message::Scanned(None))?;
    assert!(app.data.paused);
    assert_eq!(app.data.date, today);
    assert!(app.data.progress.played.is_zero());
    assert!(app.data.games.is_empty());
    assert_eq!(app.data.history.as_ref().unwrap().end(), today);
    assert_eq!(
        playtime_tray::storage::saved_day(dir.path(), yesterday, &mut app.names)?.total,
        Duration::from_secs(90)
    );
    app.send_at(43203, Message::Scanned(None))?;
    app.send_at(43204, running)?;
    assert!(!app.data.paused);
    app.send_at(43214, Message::Scanned(Some(BTreeSet::new())))?;
    assert_eq!(app.data.progress.played, Duration::from_secs(10));
    Ok(())
}

#[test]
fn test_notification_cannot_hide_a_daily_failure() -> Result<()> {
    let (_dir, mut app, _delays) = desktop()?;
    let daily = Notice::Daily(Alert::Limit);
    app.send_at(0, Message::TestNotification)?;
    app.send_at(0, Message::Delivered(daily, Err("offline".into())))?;
    assert_eq!(app.data.test_delivery, Delivery::Testing);
    assert_eq!(app.data.daily_failure, Some(Alert::Limit));
    app.send_at(0, Message::Delivered(Notice::Test, Ok(())))?;
    assert_eq!(app.data.test_delivery, Delivery::Sent);
    assert_eq!(app.data.daily_failure, Some(Alert::Limit));

    app.send_at(0, Message::TestNotification)?;
    app.send_at(0, Message::Delivered(Notice::Test, Err("offline".into())))?;
    app.send_at(0, Message::Delivered(daily, Ok(())))?;
    assert_eq!(app.data.test_delivery, Delivery::Failed);
    assert_eq!(app.data.daily_failure, None);
    app.send_at(0, Message::Delivered(daily, Err("offline".into())))?;
    app.send_at(43200, Message::Scanned(None))?;
    assert_eq!(app.data.daily_failure, None);
    Ok(())
}

#[test]
fn exclusion_failure_leaves_the_desktop_running_and_allows_retry() -> Result<()> {
    let (dir, mut app, _delays) = desktop()?;
    let id = AppId::new(440).unwrap();
    let running = Message::Scanned(Some(BTreeSet::from([id])));
    app.send_at(0, running.clone())?;
    app.send_at(0, Message::Show(Page::Settings))?;
    app.send_at(0, Message::ManageApps)?;
    let db = rusqlite::Connection::open(dir.path().join("playtime.sqlite3"))?;
    db.execute_batch(
        "CREATE TRIGGER fail BEFORE INSERT ON excluded_apps
        BEGIN SELECT RAISE(ABORT, 'simulated failure'); END;",
    )?;
    app.send_at(10, Message::SetExcluded(id, true))?;
    assert!(app.data.apps.as_ref().unwrap().save_failed);
    assert!(app.data.games[0].running);
    assert!(!app.data.excluded.contains(&id));
    app.send_at(15, running)?;
    db.execute_batch("DROP TRIGGER fail")?;
    app.send_at(20, Message::SetExcluded(id, true))?;
    assert!(!app.data.apps.as_ref().unwrap().save_failed);
    assert!(app.data.excluded.contains(&id));
    assert!(!app.data.games[0].running);
    assert_eq!(app.data.progress.played, Duration::from_secs(20));
    Ok(())
}

#[test]
fn history_period_buttons_stay_put_and_accept_clicks_near_their_edges() -> Result<()> {
    use playtime_tray::storage::Period;
    let mut renderer = iced::futures::executor::block_on(preview_renderer("tiny-skia"));
    for size in [SIZE, Size::new(322., 378.)] {
        let (_dir, mut app, _delays) = desktop()?;
        // Only the 30-day range crosses New Year. The short window also scrolls.
        let now = 10 * 86400;
        app.send_at(now, Message::Scanned(Some(BTreeSet::new())))?;
        app.send_at(now, Message::Show(Page::History))?;
        let id = app.window.unwrap();
        assert_eq!(app.send_at(now, Message::WindowSize(id, size))?, 0);
        assert_eq!(app.data.narrow, size.width < 380.);
        let mut cache = Default::default();
        let mut original = None;
        for (i, offset) in [
            Vector::ZERO,
            Vector::ZERO,
            Vector::new(-36., -15.),
            Vector::new(36., 15.),
            Vector::new(36., 15.),
            Vector::new(-36., -15.),
        ]
        .into_iter()
        .enumerate()
        {
            let mut ui =
                UserInterface::build(view::window(&app.data, id), size, cache, &mut renderer);
            if i == 2 {
                ui.operate(
                    &renderer,
                    &mut scrollable::snap_to(
                        Id::new("page"),
                        scrollable::RelativeOffset::END.into(),
                    ),
                );
            }
            let mut targets = ClickTargets::default();
            ui.operate(&renderer, &mut targets);
            let centers = [targets.labels["7 days"], targets.labels["30 days"]];
            assert_eq!(
                centers,
                *original.get_or_insert(centers),
                "layout shifted at {size:?}"
            );
            let (index, expected) = if i % 2 == 0 {
                (1, Period::ThirtyDays)
            } else {
                (0, Period::Week)
            };
            let point = centers[index] + offset;
            let mut messages = vec![];
            let _ = ui.update(
                &left_click(),
                mouse::Cursor::Available(point),
                &mut renderer,
                &mut clipboard::Null,
                &mut messages,
            );
            assert!(
                matches!(messages.as_slice(), [Message::History(history::Action::Period(p))] if *p == expected),
                "{size:?} {point:?}: {messages:?}"
            );
            cache = ui.into_cache();
            assert_eq!(app.send_at(now, messages.pop().unwrap())?, 1);
            assert_eq!(app.data.history.as_ref().unwrap().period, expected);
        }
    }
    Ok(())
}

#[test]
fn page_switches_do_not_resize_the_wayland_surface() -> Result<()> {
    use iced::futures::{StreamExt, executor::block_on};
    use iced_runtime::{Action, task, window::Action as WindowAction};

    let (_dir, mut app, _delays) = desktop()?;
    let _ = app.start_window(false);
    for page in [Page::History, Page::Settings, Page::Today] {
        let task = app.handle(Message::Show(page), || unreachable!())?;
        if let Some(mut actions) = task::into_stream(task) {
            while let Some(action) = block_on(actions.next()) {
                // A monitor query on tab change used to initiate an asynchronous
                // resize, stretching the old frame while retaining its hitboxes.
                assert!(
                    !matches!(
                        action,
                        Action::Window(WindowAction::Resize(..) | WindowAction::GetMonitorSize(..))
                    ),
                    "unexpected window sizing on {page:?}"
                );
            }
        }
    }
    Ok(())
}
