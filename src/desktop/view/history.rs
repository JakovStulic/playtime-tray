use super::charts::{CORAL, Days, GOLD, Shares};
use super::*;
use crate::desktop::history::{Action, State};
use iced::widget::{canvas, column};
use playtime_tray::storage::Period;

fn control(
    label: impl Into<String>,
    active: bool,
    action: Option<Action>,
) -> Element<'static, Message> {
    let label = text(label.into()).font(SEMI).size(13).center();
    let button = if matches!(action, Some(Action::Period(_))) {
        button(label.width(Fill).height(Fill))
            .width(80)
            .height(36)
            .padding(0)
    } else {
        button(label).padding([6, 9])
    };
    button
        .on_press_maybe(action.map(Message::History))
        .style(move |theme, status| {
            let mut style = flat(theme, status);
            if active {
                style.background = Some(color!(0x2a4149).into());
                style.text_color = MINT;
            } else if status == button::Status::Disabled {
                style.text_color = color!(0x64748b);
            }
            style
        })
        .into()
}

pub(super) fn navigation(data: &Dashboard, state: &State) -> Element<'static, Message> {
    let start = state.window.days[0].date;
    let end = state.end();
    let dates = if start.month() == end.month() {
        format!("{} – {}", start.day(), end.strftime("%-d %b"))
    } else {
        format!("{} – {}", start.strftime("%-d %b"), end.strftime("%-d %b"))
    };
    let mut range = column![text(dates).size(13).font(SEMI)].align_x(Center);
    if start.year() != data.date.year() {
        let years = if start.year() == end.year() {
            start.year().to_string()
        } else {
            format!("{} – {}", start.year(), end.year())
        };
        range = range.push(text(years).size(12).color(MUTED));
    }
    let period =
        |label, period| control(label, state.period == period, Some(Action::Period(period)));
    let periods = container(row![
        period("7 days", Period::Week),
        period("30 days", Period::ThirtyDays),
    ])
    .style(|_| container::Style {
        background: Some(color!(0x222c3e).into()),
        border: border::rounded(7),
        ..Default::default()
    });
    let previous = control("❮", false, state.has_previous().then_some(Action::Previous));
    let next = control("❯", false, (end < data.date).then_some(Action::Next));
    if data.narrow {
        column![
            row![periods, space::horizontal(), previous, next].align_y(Center),
            range,
        ]
        .spacing(5)
        .into()
    } else {
        row![
            periods,
            space().width(8),
            previous,
            container(range).center_x(Fill),
            next
        ]
        .align_y(Center)
        .into()
    }
}

fn metrics(state: &State, narrow: bool) -> Element<'static, Message> {
    let s = &state.totals;
    let metric = |name: &'static str, value: String, accent| {
        column![
            text(name).size(12).color(MUTED),
            text(value).size(15).font(SEMI).color(accent)
        ]
        .spacing(2)
        .width(Fill)
    };
    let total = metric("Total", duration(s.total), TEXT);
    let avg = metric("Daily avg", duration(s.average), TEXT);
    let active = metric("Active", format!("{}/{}", s.active, s.tracked), TEXT);
    let over = metric(
        "Over limit",
        format!("{} d", s.over),
        if s.over > 0 { CORAL } else { TEXT },
    );
    if narrow {
        column![row![total, avg], row![active, over]]
            .spacing(8)
            .into()
    } else {
        row![
            container(total).width(Length::FillPortion(3)),
            container(avg).width(Length::FillPortion(3)),
            container(active).width(Length::FillPortion(2)),
            container(over).width(Length::FillPortion(2))
        ]
        .into()
    }
}

pub(super) fn view(data: &Dashboard) -> Element<'_, Message> {
    let Some(state) = &data.history else {
        return column![
            text("Couldn’t load playtime history.").size(14),
            button("Try again").on_press(Message::Show(Page::History))
        ]
        .spacing(12)
        .padding(20)
        .into();
    };
    let selected = &state.window.days[state.selected];
    let day = selected.date.strftime("%a %-d %b").to_string();
    let hint = if state.window.days[0].date < state.window.first_tracked {
        format!("Since {}", state.window.first_tracked.strftime("%-d %b"))
    } else if data.narrow {
        "← →".into()
    } else {
        "← →  Select a day".into()
    };
    let legend = row![
        text("– –").color(GOLD).size(14).font(SEMI),
        text("Daily limit").color(MUTED).size(12),
        space().width(6),
        marker(CORAL),
        text("Over limit").color(MUTED).size(12),
        space::horizontal(),
        text(hint).size(12).color(MUTED)
    ]
    .align_y(Center)
    .spacing(6);
    let mut chooser = row![
        control(day, !state.by_game, Some(Action::Select(state.selected))),
        control(
            "By game",
            state.by_game,
            (!state.by_game).then_some(Action::ToggleGames)
        )
    ]
    .align_y(Center)
    .spacing(4);
    if !state.by_game && selected.date >= state.window.first_tracked {
        chooser = chooser
            .push(space::horizontal())
            .push(text(duration(selected.play.total)).size(15).font(SEMI));
    }
    let details = if state.by_game {
        games(state, data.narrow)
    } else {
        daily(state)
    };
    column![
        metrics(state, data.narrow),
        canvas(Days(state)).width(Fill).height(140),
        legend,
        rule(),
        chooser,
        details,
    ]
    .width(Fill)
    .spacing(7)
    .into()
}

fn marker(color: Color) -> Element<'static, Message> {
    container(space().width(9).height(9))
        .style(move |_| container::Style {
            background: Some(color.into()),
            border: border::rounded(3),
            ..Default::default()
        })
        .into()
}

fn daily(state: &State) -> Element<'_, Message> {
    let day = &state.window.days[state.selected];
    if day.date < state.window.first_tracked {
        return text(format!(
            "Tracking began {}.",
            state.window.first_tracked.strftime("%-d %b %Y")
        ))
        .size(14)
        .color(MUTED)
        .into();
    }
    let limit = match day.limit() {
        Some(limit) if day.over() => format!(
            "{} over the {} limit",
            duration(day.play.total - limit),
            duration(limit)
        ),
        Some(limit) => format!("Daily limit · {}", duration(limit)),
        None => "No saved limit".into(),
    };
    let mut list = column![
        text(limit)
            .size(12)
            .color(if day.over() { CORAL } else { MUTED })
    ]
    .width(Fill)
    .spacing(7);
    if day.play.total.is_zero() {
        list = list.push(text("No games played on this day.").size(14).color(MUTED));
    }
    let sum: Duration = day.play.games.values().sum();
    for (i, (id, time)) in state.ranked().into_iter().enumerate() {
        let color = COLORS[i % COLORS.len()];
        list = list.push(
            column![
                row![
                    text(&state.names[&id])
                        .width(Fill)
                        .size(14)
                        .shaping(text::Shaping::Advanced),
                    text(duration(time)).size(14)
                ]
                .spacing(10),
                bar(time.div_duration_f32(sum), color)
            ]
            .spacing(2),
        );
    }
    if sum > day.play.total {
        list = list.push(overlap());
    }
    list.into()
}

fn overlap() -> Element<'static, Message> {
    text("Games overlapped. Shares use summed game times. Daily totals count each minute once.")
        .size(12)
        .color(MUTED)
        .into()
}

fn percentage(share: f32) -> String {
    if share <= 0.005 {
        "<1%".into()
    } else {
        format!("{:.0}%", share * 100.)
    }
}

fn games(state: &State, narrow: bool) -> Element<'_, Message> {
    let ranked = state.ranked();
    let total: Duration = state.totals.games.values().sum();
    if total.is_zero() {
        return text("No games played in this period.")
            .size(14)
            .color(MUTED)
            .into();
    }
    let mut slices = Vec::new();
    let mut list = column![].spacing(8).width(Fill);
    let item = |name: String, time: Duration, color: Color| {
        let share = time.div_duration_f32(total);
        row![
            marker(color),
            text(name)
                .size(13)
                .shaping(text::Shaping::Advanced)
                .width(Fill),
            text(duration(time)).size(13),
            text(percentage(share))
                .size(12)
                .color(MUTED)
                .width(38)
                .align_x(iced::Right)
        ]
        .spacing(6)
        .align_y(Center)
    };
    for (i, &(id, time)) in ranked.iter().take(COLORS.len()).enumerate() {
        slices.push((time.div_duration_f32(total), COLORS[i]));
        list = list.push(item(state.names[&id].clone(), time, COLORS[i]));
    }
    let other: Duration = ranked.iter().skip(COLORS.len()).map(|r| r.1).sum();
    if !other.is_zero() {
        slices.push((other.div_duration_f32(total), MUTED));
        let label = if state.expanded {
            "Other  −"
        } else {
            "Other  +"
        };
        list = list.push(
            button(item(label.into(), other, MUTED))
                .width(Fill)
                .padding(0)
                .style(flat)
                .on_press(Message::History(Action::ToggleOther)),
        );
    }
    let chart = canvas(Shares {
        count: ranked.len(),
        slices,
    })
    .width(108)
    .height(108);
    let breakdown: Element<'_, Message> = if narrow {
        column![container(chart).center_x(Fill), list]
            .spacing(10)
            .into()
    } else {
        row![chart, list].align_y(Center).spacing(14).into()
    };
    let mut content = column![breakdown].spacing(12).width(Fill);
    if !other.is_zero() && state.expanded {
        content = content.push(rule());
        for &(id, time) in ranked.iter().skip(COLORS.len()) {
            content = content.push(item(state.names[&id].clone(), time, MUTED));
        }
    }
    if total > state.totals.total {
        content = content.push(overlap());
    }
    content.into()
}
