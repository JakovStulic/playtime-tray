mod charts;
mod history;

use super::autostart::Status as LoginStatus;
use super::{Dashboard, Game, Message, Page, progress::duration, settings::Delivery};
use iced::advanced::{Layout, Renderer as _, Widget, layout, renderer, widget::Tree};
use iced::widget::{
    button, column, container, mouse_area, progress_bar, row, scrollable, space, stack, svg, text,
    text_input, toggler, tooltip,
};
use iced::{
    Alignment::Center, Color, Element, Fill, Font, Length, Rectangle, Renderer, Size, Theme,
    border, color, font, mouse, window,
};
use jiff::tz::TimeZone;
use std::time::Duration;

pub(super) const TEXT: Color = color!(0xf2f6ff);
const MUTED: Color = color!(0xafbed4);
const LINE: Color = color!(0x354159);
const MINT: Color = color!(0x5ae3bd);
const SURFACE: Color = color!(0x1a2130);
const COLORS: [Color; 5] = [
    MINT,
    color!(0xa8a0ff),
    color!(0x81c9ff),
    color!(0xffc14b),
    color!(0xff91a1),
];
const BOLD: Font = Font {
    weight: font::Weight::Bold,
    ..Font::DEFAULT
};
const SEMI: Font = Font {
    weight: font::Weight::Semibold,
    ..Font::DEFAULT
};

fn flat(_: &Theme, status: button::Status) -> button::Style {
    let background = match status {
        button::Status::Hovered => Some(color!(0x263146).into()),
        button::Status::Pressed => Some(LINE.into()),
        _ => None,
    };
    button::Style {
        text_color: MUTED,
        background,
        border: border::rounded(7),
        ..Default::default()
    }
}

fn rule() -> Element<'static, Message> {
    container(space().height(1))
        .width(Fill)
        .style(|_| container::background(LINE))
        .into()
}

fn bar(fraction: f32, color: Color) -> Element<'static, Message> {
    progress_bar(0.0..=1.0, fraction)
        .girth(4)
        .style(move |_| progress_bar::Style {
            background: LINE.into(),
            bar: color.into(),
            border: border::rounded(2),
        })
        .into()
}

fn tab(label: &'static str, page: Page, active: Page) -> Element<'static, Message> {
    button(text(label).font(SEMI).size(13).width(Fill).center())
        .height(33)
        .padding([8, 6])
        .width(Fill)
        .on_press(Message::Show(page))
        .style(move |theme, status| {
            if page == active {
                button::Style {
                    background: Some(color!(0x2a4149).into()),
                    text_color: MINT,
                    ..flat(theme, status)
                }
            } else {
                flat(theme, status)
            }
        })
        .into()
}

// Tiny Skia presents opaque XRGB buffers on Wayland. Draw a complete square
// frame there so the transparent areas of a rounded frame cannot turn black.
struct WindowFrame;

impl Widget<Message, Theme, Renderer> for WindowFrame {
    fn size(&self) -> Size<Length> {
        Size::new(Fill, Fill)
    }

    fn layout(&mut self, _: &mut Tree, _: &Renderer, limits: &layout::Limits) -> layout::Node {
        layout::Node::new(limits.max())
    }

    fn draw(
        &self,
        _: &Tree,
        renderer: &mut Renderer,
        _: &Theme,
        _: &renderer::Style,
        layout: Layout<'_>,
        _: mouse::Cursor,
        _: &Rectangle,
    ) {
        let radius = match renderer {
            Renderer::Primary(_) => 16,
            Renderer::Secondary(_) => 0,
        };
        renderer.fill_quad(
            renderer::Quad {
                bounds: layout.bounds(),
                border: border::rounded(radius).width(1).color(LINE),
                ..Default::default()
            },
            SURFACE,
        );
    }
}

pub(super) fn window(data: &Dashboard, id: window::Id) -> Element<'_, Message> {
    let icon = svg::Handle::from_memory(data.progress.svg().into_bytes());
    let title = mouse_area(
        container(
            row![
                svg(icon.clone()).width(24).height(24),
                text("Playtime Tray").font(SEMI).size(15).color(TEXT),
            ]
            .spacing(9)
            .align_y(Center),
        )
        .width(Fill)
        .center_y(34),
    )
    .interaction(mouse::Interaction::Grab)
    .on_press(Message::Drag);
    let close = tooltip(
        button(text("×").size(21).center().width(Fill))
            .width(34)
            .padding([1, 0])
            .style(flat)
            .on_press(Message::Hide(id)),
        text("Close to tray").size(13),
        tooltip::Position::Bottom,
    )
    .style(container::rounded_box);
    let header = column![
        row![title, close].align_y(Center),
        row![
            tab("Today", Page::Today, data.page),
            tab("History", Page::History, data.page),
            tab("Settings", Page::Settings, data.page)
        ]
        .spacing(6),
        rule()
    ]
    .spacing(11);
    // Keep the period buttons stationary when the chart or game list scrolls.
    let header = if let (Page::History, Some(state)) = (data.page, &data.history) {
        column![
            header,
            container(history::navigation(data, state)).padding([6, 0])
        ]
    } else {
        header
    };
    let content = match data.page {
        Page::Today => today(data, icon),
        Page::History => history::view(data),
        Page::Settings => settings(data),
    };
    let date = data.date.strftime("%A, %-d %B %Y").to_string();
    let footer = column![
        rule(),
        text(date).size(13).color(MUTED).width(Fill).center()
    ]
    .spacing(13);
    let content = container(
        column![
            header,
            scrollable(content)
                .id("page")
                .height(Fill)
                .direction(scrollable::Direction::Vertical(
                    scrollable::Scrollbar::new()
                        .width(5)
                        .scroller_width(5)
                        .spacing(10)
                )),
            if data.page == Page::History {
                Element::from(space().height(0))
            } else {
                footer.into()
            }
        ]
        .spacing(0),
    )
    .padding(iced::Padding {
        top: 9.0,
        right: 20.0,
        bottom: 17.0,
        left: 20.0,
    })
    .width(Fill)
    .height(Fill)
    .style(|_| container::Style {
        text_color: Some(TEXT),
        ..Default::default()
    });
    stack![Element::new(WindowFrame), content].into()
}

fn today(data: &Dashboard, icon: svg::Handle) -> Element<'_, Message> {
    let progress = data.progress;
    let icon_size = if data.narrow { 76 } else { 102 };
    let summary = row![
        svg(icon).width(icon_size).height(icon_size),
        column![
            text("Played today").size(14).color(MUTED),
            text(duration(progress.played))
                .size(if data.narrow { 23 } else { 30 })
                .font(BOLD),
            text(progress.balance())
                .size(15)
                .font(SEMI)
                .color(progress.color()),
        ]
        .spacing(7)
        .width(Fill),
    ]
    .spacing(21)
    .align_y(Center);
    let limit = progress
        .limit
        .map(|m| {
            format!(
                "Limit · {}",
                duration(Duration::from_secs(u64::from(m) * 60))
            )
        })
        .unwrap_or_default();
    let heading = row![
        text("Games today").size(16).font(SEMI),
        space::horizontal(),
        text(limit).size(13).color(MUTED)
    ]
    .align_y(Center);
    let mut content = column![space().height(24), summary, space().height(21)];
    content = content
        .push(if progress.limit.is_some() {
            bar(progress.fraction() as f32, progress.color())
        } else {
            rule()
        })
        .push(space().height(20))
        .push(heading)
        .push(space().height(11));
    if data.paused {
        content = content
            .push(
                text("Tracking paused. Steam processes could not be read. Retrying…")
                    .size(13)
                    .color(color!(0xffc14b)),
            )
            .push(space().height(10));
    }
    let sum: Duration = data.games.iter().map(|g| g.time).sum();
    if data.games.is_empty() && !data.paused {
        content = content.push(
            container(text("No games played today.").size(14).color(MUTED))
                .center_x(Fill)
                .center_y(86),
        );
    }
    for (index, game) in data.games.iter().enumerate() {
        let share = if sum.is_zero() {
            0.0
        } else {
            game.time.div_duration_f32(sum)
        };
        content = content.push(game_row(data, game, share, COLORS[index % COLORS.len()]));
    }
    if sum > progress.played {
        content = content.push(
            text("Overlapping games count once toward your daily total.")
                .size(13)
                .color(MUTED),
        );
    }
    content.push(space().height(14)).width(Fill).into()
}

fn game_row<'a>(
    data: &'a Dashboard,
    game: &'a Game,
    share: f32,
    accent: Color,
) -> Element<'a, Message> {
    let details = data.expanded.as_ref().filter(|(id, _)| *id == game.id);
    let marker = container(space().width(9).height(9)).style(move |_| container::Style {
        background: Some(accent.into()),
        border: border::rounded(3),
        ..Default::default()
    });
    let mut label = row![
        text(&game.name)
            .color(TEXT)
            .size(14)
            .shaping(text::Shaping::Advanced)
            .width(Fill),
    ]
    .spacing(8)
    .align_y(Center);
    if game.running {
        label = label.push(text("Playing").font(SEMI).size(12).color(MINT));
    }
    label = label
        .push(text(duration(game.time)).size(14).color(TEXT))
        .push(
            text(if details.is_some() { "−" } else { "+" })
                .size(14)
                .color(MUTED),
        );
    let entry = row![
        container(marker).padding(iced::Padding::from(0).top(5)),
        column![label, bar(share, accent)].spacing(6).width(Fill)
    ]
    .spacing(9);
    let mut group = column![
        button(entry)
            .width(Fill)
            .padding([9, 2])
            .style(flat)
            .on_press(Message::Expand(game.id))
    ];
    if let Some((_, sessions)) = details {
        let zone = TimeZone::system();
        let clock = |ts: jiff::Timestamp| {
            ts.to_zoned_datetime(zone.clone())
                .strftime("%H:%M:%S")
                .to_string()
        };
        for session in sessions {
            let when = format!(
                "{}  –  {}",
                clock(session.start),
                session.end.map(clock).unwrap_or_else(|| "Now".into())
            );
            group = group.push(container(text(when).color(MUTED).size(13)).padding([4, 20]));
        }
        group = group.push(space().height(8));
    }
    group.into()
}

fn minutes_input<'a>(
    value: &'a str,
    on_input: fn(String) -> Message,
    valid: bool,
) -> Element<'a, Message> {
    text_input("Min", value)
        .size(15)
        .padding([8, 10])
        .width(76)
        .style(input_style)
        .on_input(on_input)
        .on_submit_maybe(valid.then_some(Message::Save))
        .into()
}

fn switch(on: bool, toggle: fn(bool) -> Message) -> Element<'static, Message> {
    toggler(on)
        .size(21)
        .on_toggle(toggle)
        .style(move |theme, status| {
            let hovered = matches!(status, toggler::Status::Hovered { .. });
            let background = match (on, hovered) {
                (true, true) => color!(0x89f3cf),
                (true, false) => MINT,
                (false, true) => color!(0x536278),
                (false, false) => LINE,
            };
            toggler::Style {
                background: background.into(),
                foreground: if on { SURFACE } else { TEXT }.into(),
                ..toggler::default(theme, status)
            }
        })
        .into()
}

fn settings(data: &Dashboard) -> Element<'_, Message> {
    if let Some(apps) = &data.apps {
        return app_exclusions(data, apps);
    }
    let form = &data.form;
    let parsed = form.parse();
    let valid = parsed.is_ok();
    let label = |s: &'static str| text(s).size(14).width(Fill);
    let minutes = || text("min").size(14).color(MUTED);
    let limit = row![
        text("Daily limit").font(SEMI).size(17).width(Fill),
        minutes_input(&form.limit, Message::Input, valid),
        minutes()
    ]
    .spacing(10)
    .align_y(Center);
    let mut warning = row![label("Advance warning")]
        .spacing(10)
        .align_y(Center)
        .height(36);
    if form.warn {
        warning = warning
            .push(minutes_input(&form.lead, Message::Lead, valid))
            .push(minutes());
    }
    let warning = warning.push(switch(form.warn, Message::Warn));
    let at_limit = row![
        label("Notify at the limit"),
        switch(form.at_limit, Message::AtLimit)
    ]
    .align_y(Center);
    let sound = row![
        label("Notification sound"),
        switch(form.sound, Message::Sound)
    ]
    .align_y(Center);
    let failure = data.daily_failure.map(|alert| match alert {
        super::Alert::Limit => "Daily limit alert failed. Check desktop notifications.",
        super::Alert::Warning { .. } => "Advance warning failed. Check desktop notifications.",
    });
    let status = match data.test_delivery {
        Delivery::Idle => None,
        Delivery::Failed => Some(
            text("Test notification failed. Check desktop notifications.").color(color!(0xffc14b)),
        ),
        Delivery::Testing => Some(text("Sending a test notification…").color(MUTED)),
        Delivery::Sent => Some(text("Test sent to the desktop.").color(MINT)),
    };
    let note = match parsed {
        Err(error) if !form.limit.is_empty() => text(error).color(color!(0xffc14b)),
        Err(_) => text("Enter a daily limit in minutes to get started.").color(MUTED),
        Ok((limit, prefs)) => {
            let time = |m: u32| duration(Duration::from_secs(u64::from(m) * 60));
            let message = match (form.warn, form.at_limit) {
                (true, true) => format!(
                    "Warning at {} · Limit at {}",
                    time(limit.get() - prefs.warning_minutes),
                    time(limit.get())
                ),
                (true, false) => format!(
                    "Warning at {} of play",
                    time(limit.get() - prefs.warning_minutes)
                ),
                (false, true) => format!("Limit alert at {} of play", time(limit.get())),
                (false, false) => "Daily notifications are off.".into(),
            };
            text(message).color(MUTED)
        }
    };
    let test = button(
        text("Test notification")
            .size(14)
            .font(SEMI)
            .width(Fill)
            .center(),
    )
    .style(|theme, status| button::Style {
        border: border::rounded(7).width(1).color(LINE),
        ..flat(theme, status)
    })
    .width(Fill)
    .padding(10)
    .on_press_maybe((data.test_delivery != Delivery::Testing).then_some(Message::TestNotification));
    let save = button(
        text("Save settings")
            .size(14)
            .font(SEMI)
            .width(Fill)
            .center(),
    )
    .style(|_, status| button::Style {
        text_color: SURFACE,
        background: Some(
            match status {
                button::Status::Disabled => MUTED,
                button::Status::Hovered => color!(0x89f3cf),
                _ => MINT,
            }
            .into(),
        ),
        border: border::rounded(7),
        ..Default::default()
    })
    .padding(10)
    .width(Fill)
    .on_press_maybe(valid.then_some(Message::Save));
    let login: Element<'_, Message> = match data.login {
        LoginStatus::Enabled | LoginStatus::Disabled => row![
            column![
                text("Start at login").size(14),
                text("Start hidden in the tray. Saves immediately.")
                    .size(12)
                    .color(MUTED)
            ]
            .width(Fill)
            .spacing(2),
            switch(data.login == LoginStatus::Enabled, Message::Login),
        ]
        .spacing(10)
        .align_y(Center)
        .into(),
        LoginStatus::External => text("Custom login entry detected. Manage it in KDE Autostart.")
            .size(13)
            .color(MUTED)
            .into(),
        LoginStatus::Unavailable => text(
            "Can’t access login settings. Check your configuration folder and reopen Settings.",
        )
        .size(13)
        .color(color!(0xffc14b))
        .into(),
    };
    column![
        space().height(4),
        limit,
        rule(),
        warning,
        at_limit,
        sound,
        note.size(13),
        row![test, save].spacing(10),
    ]
    .extend(failure.map(|s| text(s).size(13).color(color!(0xffc14b)).into()))
    .extend(status.map(|s| s.size(13).into()))
    .extend([
        rule(),
        login,
        row![
            secondary("App exclusions", Message::ManageApps),
            secondary("Quit Playtime Tray", Message::Quit)
        ]
        .spacing(10)
        .into(),
        space().height(1).into(),
    ])
    .spacing(10)
    .width(Fill)
    .into()
}

fn input_style(_: &Theme, status: text_input::Status) -> text_input::Style {
    text_input::Style {
        background: color!(0x121c2c).into(),
        border: border::rounded(7).width(1).color(match status {
            text_input::Status::Focused { .. } => MINT,
            text_input::Status::Hovered => MUTED,
            _ => LINE,
        }),
        value: TEXT,
        placeholder: MUTED,
        icon: MUTED,
        selection: color!(0x28645b),
    }
}

fn secondary(label: &'static str, action: Message) -> Element<'static, Message> {
    button(text(label).size(14).font(SEMI).width(Fill).center())
        .width(Fill)
        .padding([9, 4])
        .style(|theme, status| button::Style {
            border: border::rounded(7).width(1).color(LINE),
            ..flat(theme, status)
        })
        .on_press(action)
        .into()
}

fn app_exclusions<'a>(data: &Dashboard, apps: &'a super::settings::Apps) -> Element<'a, Message> {
    let query = apps.query.trim();
    let filter = query.to_lowercase();
    let mut list = column![
        row![
            text("App exclusions").size(17).font(SEMI).width(Fill),
            button(text("‹  Back").size(14))
                .style(flat)
                .on_press(Message::Show(Page::Settings))
        ]
        .align_y(Center),
        if apps.save_failed {
            text("Couldn’t save this change. Tracking is unchanged. Try again.")
                .color(color!(0xffc14b))
        } else {
            text("Changes apply immediately. Existing playtime stays in History.").color(MUTED)
        }
        .size(13),
        text_input("Search by name or enter a Steam App ID", &apps.query)
            .size(14)
            .padding(10)
            .style(input_style)
            .on_input(Message::FilterApps),
    ]
    .spacing(11)
    .padding(iced::Padding::from(0).top(10).bottom(12))
    .width(Fill);
    let id = query
        .parse::<super::AppId>()
        .ok()
        .filter(|_| query.bytes().all(|b| b.is_ascii_digit()));
    let manual = id.filter(|id| !apps.rows.iter().any(|(known, _)| known == id));
    if let Some(id) = manual {
        list = list.push(
            button(
                text(format!("Exclude Steam App ID {id}"))
                    .size(14)
                    .center()
                    .width(Fill),
            )
            .padding(9)
            .width(Fill)
            .style(|theme, status| button::Style {
                background: Some(color!(0x2a4149).into()),
                text_color: MINT,
                ..flat(theme, status)
            })
            .on_press(Message::SetExcluded(id, true)),
        );
    }
    let mut count = 0;
    for (id, name) in &apps.rows {
        if !filter.is_empty()
            && !name.to_lowercase().contains(&filter)
            && !id.to_string().contains(query)
        {
            continue;
        }
        count += 1;
        let excluded = data.excluded.contains(id);
        let state = if excluded {
            "Excluded"
        } else if data.games.iter().any(|g| g.id == *id && g.running) {
            "Playing"
        } else {
            "Tracked"
        };
        let label = if excluded { "Track" } else { "Exclude" };
        let action = button(text(label).size(13).font(SEMI).center().width(Fill))
            .width(78)
            .padding([7, 3])
            .style(move |theme, status| button::Style {
                border: border::rounded(7).width(1).color(LINE),
                text_color: if excluded { MINT } else { TEXT },
                ..flat(theme, status)
            })
            .on_press(Message::SetExcluded(*id, !excluded));
        list = list.push(rule()).push(
            row![
                column![
                    text(name).size(14).shaping(text::Shaping::Advanced),
                    text(format!("{state} · ID {id}"))
                        .size(12)
                        .color(if excluded { color!(0xffc14b) } else { MUTED })
                ]
                .width(Fill)
                .spacing(3),
                action
            ]
            .spacing(10)
            .align_y(Center),
        );
    }
    if count == 0 && manual.is_none() {
        let hint = if query.is_empty() {
            "Apps appear here after their first launch. You can also enter an ID above."
        } else if query.bytes().all(|b| b.is_ascii_digit()) {
            "Enter a valid, nonzero Steam App ID."
        } else {
            "No matching apps."
        };
        list = list.push(text(hint).size(13).color(MUTED));
    }
    list.into()
}
