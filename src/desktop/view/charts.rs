use super::*;
use crate::desktop::history::{Action, State};
use iced::{
    Point, Radians, alignment,
    widget::canvas::{self, Frame, Geometry, Path, Stroke},
};
use std::f32::consts::{FRAC_PI_2, TAU};

pub(super) const CORAL: Color = color!(0xff7884);
pub(super) const GOLD: Color = color!(0xffc14b);

pub(super) struct Days<'a>(pub &'a State);

const LEFT: f32 = 42.0;
const TOP: f32 = 11.0;
const BASE: f32 = 112.0;

impl Days<'_> {
    fn hit(&self, bounds: Rectangle, cursor: mouse::Cursor) -> Option<usize> {
        let p = cursor.position_in(bounds)?;
        if p.x < LEFT || bounds.width <= LEFT {
            return None;
        }
        let count = self.0.window.days.len();
        let i = ((p.x - LEFT) * count as f32 / (bounds.width - LEFT)) as usize;
        (i < count).then_some(i)
    }
}

fn label(frame: &mut Frame, content: String, x: f32, y: f32, color: Color, size: f32) {
    frame.fill_text(canvas::Text {
        content,
        position: Point::new(x, y),
        color,
        size: size.into(),
        align_x: text::Alignment::Center,
        align_y: alignment::Vertical::Center,
        ..Default::default()
    });
}

impl canvas::Program<Message> for Days<'_> {
    type State = Option<usize>;

    fn update(
        &self,
        hovered: &mut Self::State,
        event: &canvas::Event,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> Option<canvas::Action<Message>> {
        if matches!(
            event,
            canvas::Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left))
        ) {
            let index = self.hit(bounds, cursor)?;
            return Some(
                canvas::Action::publish(Message::History(Action::Select(index))).and_capture(),
            );
        }
        if matches!(
            event,
            canvas::Event::Mouse(mouse::Event::CursorMoved { .. } | mouse::Event::CursorLeft)
        ) {
            let next = self.hit(bounds, cursor);
            if *hovered != next {
                *hovered = next;
                return Some(canvas::Action::request_redraw());
            }
        }
        None
    }

    fn mouse_interaction(
        &self,
        _: &Self::State,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> mouse::Interaction {
        if self.hit(bounds, cursor).is_some() {
            mouse::Interaction::Pointer
        } else {
            mouse::Interaction::default()
        }
    }

    fn draw(
        &self,
        _: &Self::State,
        renderer: &Renderer,
        _: &Theme,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> Vec<Geometry> {
        let mut frame = Frame::new(renderer, bounds.size());
        let days = &self.0.window.days;
        let width = (bounds.width - LEFT).max(1.);
        let step = width / days.len() as f32;
        let max = days
            .iter()
            .map(|day| day.play.total.max(day.limit().unwrap_or_default()))
            .max()
            .unwrap_or_default();
        let minutes = max.as_secs().div_ceil(60);
        let tick = [1, 2, 5, 10, 15, 30, 60, 120, 180, 240, 360, 480]
            .into_iter()
            .find(|t| t * 3 >= minutes)
            .unwrap_or_else(|| minutes.div_ceil(180) * 60);
        let height = |d: Duration| d.as_secs_f32() / (tick * 180) as f32 * (BASE - TOP);
        for i in 0..=3 {
            let y = BASE - (BASE - TOP) * i as f32 / 3.;
            let value = i * tick;
            let unit = if value == 0 {
                "0".into()
            } else if value % 60 == 0 {
                format!("{} h", value / 60)
            } else {
                format!("{value}m")
            };
            label(&mut frame, unit, 17., y, MUTED, 11.);
            frame.fill_rectangle(Point::new(LEFT, y), Size::new(width, 1.), LINE);
        }

        let hovered = self.hit(bounds, cursor);
        for (i, day) in days.iter().enumerate() {
            let left = LEFT + i as f32 * step;
            let x = left + step / 2.;
            let selected = i == self.0.selected && !self.0.by_game;
            let tracked = day.date >= self.0.window.first_tracked;
            if selected || hovered == Some(i) {
                let bg = if selected { color!(0x294449) } else { LINE };
                frame.fill(
                    &Path::rounded_rectangle(
                        Point::new(left + 1., TOP - 5.),
                        Size::new((step - 2.).max(1.), BASE - TOP + 10.),
                        4.into(),
                    ),
                    bg,
                );
            }
            let w = (step * 0.63).min(25.);
            let bar = |frame: &mut Frame, h: f32, color| {
                frame.fill_rectangle(Point::new(x - w * 0.5, BASE - h), Size::new(w, h), color);
            };
            if !tracked {
                label(&mut frame, "–".into(), x, BASE - 5., MUTED, 10.);
            } else if day.play.total.is_zero() {
                bar(&mut frame, 2., MUTED);
            } else {
                let h = height(day.play.total).max(2.);
                if let Some(target) = day.limit().filter(|_| day.over()) {
                    bar(&mut frame, h, CORAL);
                    bar(&mut frame, height(target), MINT);
                } else {
                    bar(&mut frame, h, MINT);
                }
            }
            if let Some(limit) = day.limit() {
                let y = BASE - height(limit);
                let mut dash = 0.;
                while dash < step {
                    frame.fill_rectangle(
                        Point::new(left + dash, y - 0.7),
                        Size::new((step - dash).min(4.), 1.4),
                        GOLD,
                    );
                    dash += 7.;
                }
            }
            let week = self.0.period == playtime_tray::storage::Period::Week;
            let last = days.len() - 1;
            let tick = step >= 28. || i == last || (i % 5 == 0 && (last - i) as f32 * step >= 24.);
            if week || tick {
                let format = if week && step >= 33. { "%a" } else { "%-d" };
                label(
                    &mut frame,
                    day.date.strftime(format).to_string(),
                    x.clamp(9., (bounds.width - 9.).max(9.)),
                    BASE + 17.,
                    if selected { MINT } else { MUTED },
                    12.,
                );
            }
        }
        vec![frame.into_geometry()]
    }
}

pub(super) struct Shares {
    pub count: usize,
    pub slices: Vec<(f32, Color)>,
}

impl canvas::Program<Message> for Shares {
    type State = ();

    fn draw(
        &self,
        _: &(),
        renderer: &Renderer,
        _: &Theme,
        bounds: Rectangle,
        _: mouse::Cursor,
    ) -> Vec<Geometry> {
        let mut frame = Frame::new(renderer, bounds.size());
        let center = frame.center();
        let radius = bounds.width.min(bounds.height) / 2. - 9.;
        let mut start = -FRAC_PI_2;
        for &(share, color) in &self.slices {
            let angle = share * TAU;
            let gap = (angle / 4.).min(0.035);
            let path = if self.slices.len() == 1 {
                Path::circle(center, radius)
            } else {
                Path::new(|builder| {
                    builder.arc(canvas::path::Arc {
                        center,
                        radius,
                        start_angle: Radians(start + gap / 2.),
                        end_angle: Radians(start + angle - gap / 2.),
                    })
                })
            };
            frame.stroke(&path, Stroke::default().with_width(13.).with_color(color));
            start += angle;
        }
        label(
            &mut frame,
            self.count.to_string(),
            center.x,
            center.y - 7.,
            TEXT,
            22.,
        );
        label(
            &mut frame,
            if self.count == 1 { "game" } else { "games" }.into(),
            center.x,
            center.y + 12.,
            MUTED,
            12.,
        );
        vec![frame.into_geometry()]
    }
}
