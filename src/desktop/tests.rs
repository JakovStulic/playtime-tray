use super::*;
use iced::{Color, Font, Pixels, Renderer, mouse};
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
    assert_eq!(compact_size(Size::new(1920., 1080.)), SIZE);
    let small = compact_size(Size::new(360., 480.));
    assert!(small.width <= 360. && small.height <= 480.);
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

#[test]
fn render_compact_views_and_click_controls() {
    let mut data = data();
    let id = window::Id::unique();
    // Keep CI independent of graphics drivers. Exercise the transparent
    // presentation path explicitly with PLAYTIME_PREVIEW_BACKEND=wgpu.
    let backend = std::env::var("PLAYTIME_PREVIEW_BACKEND").unwrap_or_else(|_| "tiny-skia".into());
    let mut renderer = iced::futures::executor::block_on(Renderer::new(
        Font::DEFAULT,
        Pixels(16.0),
        Some(&backend),
    ))
    .expect("requested preview renderer is unavailable");
    let rounded = matches!(renderer, Renderer::Primary(_));
    for name in [
        "today",
        "expanded",
        "settings",
        "invalid",
        "small-settings",
        "short",
        "empty",
        "paused",
        "over",
        "small",
    ] {
        match name {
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
            "invalid" => data.form.limit = "3".into(),
            "small-settings" => {
                data.form.lead = "1".into();
                data.form.sound = true;
                data.delivery = Delivery::Sent;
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
        if matches!(name, "today" | "settings") {
            let clicks: &[(f32, f32)] = match name {
                "today" => &[(80., 315.), (305., 65.), (375., 27.)],
                _ => &[
                    (370., 197.),
                    (370., 238.),
                    (370., 272.),
                    (80., 344.),
                    (315., 344.),
                ],
            };
            let mut messages = vec![];
            for &(x, y) in clicks {
                let events = [
                    iced::Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
                    iced::Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),
                ];
                let _ = ui.update(
                    &events,
                    mouse::Cursor::Available(Point::new(x, y)),
                    &mut renderer,
                    &mut clipboard::Null,
                    &mut messages,
                );
            }
            assert!(
                matches!(
                    (name, messages.as_slice()),
                    (
                        "today",
                        [
                            Message::Expand(_),
                            Message::Show(Page::Settings),
                            Message::Hide(_)
                        ]
                    ) | (
                        "settings",
                        [
                            Message::Warn(false),
                            Message::AtLimit(false),
                            Message::Sound(true),
                            Message::TestNotification,
                            Message::Save
                        ]
                    )
                ),
                "{messages:?}"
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

fn desktop() -> Result<(tempfile::TempDir, Desktop, sync::Receiver<Duration>)> {
    let dir = tempfile::tempdir()?;
    let mut names = GameNames::default();
    let date = jiff::civil::date(2026, 12, 31);
    let recorder = Recorder::open(dir.path(), date, None, &mut names)?;
    let data = Dashboard::new(date, Progress::default());
    let (events, _inbox) = mpsc::unbounded();
    let (next, delays) = sync::channel();
    let app = Desktop {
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
        let start = self.data.date.at(12, 0, 0, 0).in_tz("Europe/Zagreb")?;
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
    assert_eq!(app.data.delivery, Delivery::Failed);
    assert_eq!(app.send_at(0, Message::TestNotification)?, 1);
    app.send_at(0, Message::Delivered(Notice::Test, Ok(())))?;
    assert_eq!(app.data.delivery, Delivery::Sent);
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
    assert_eq!(app.data.delivery, Delivery::Idle);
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
