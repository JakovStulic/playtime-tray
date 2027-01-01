use iced::Color;
use playtime_tray::icons;
use playtime_tray::storage::Reminders;
use resvg::{tiny_skia, usvg};
use std::time::Duration;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Progress {
    pub played: Duration,
    pub limit: Option<u32>,
    pub reminders: Reminders,
}

pub(super) fn duration(elapsed: Duration) -> String {
    let minutes = elapsed.as_secs() / 60;
    if minutes == 0 && !elapsed.is_zero() {
        return "Under 1 min".into();
    }
    match (minutes / 60, minutes % 60) {
        (0, m) => format!("{m} min"),
        (h, 0) => format!("{h} h"),
        (h, m) => format!("{h} h {m} min"),
    }
}

impl Progress {
    fn target(self) -> Option<Duration> {
        self.limit.map(|m| Duration::from_secs(u64::from(m) * 60))
    }

    pub fn fraction(self) -> f64 {
        self.target()
            .map_or(0.0, |limit| self.played.div_duration_f64(limit).min(1.0))
    }

    pub fn color(self) -> Color {
        let (r, g, b) = self.rgb();
        Color::from_rgb8(r, g, b)
    }

    fn rgb(self) -> (u8, u8, u8) {
        let lead = Duration::from_secs(u64::from(self.reminders.warning_minutes) * 60);
        match self.target() {
            Some(target) if self.played >= target => (255, 101, 111),
            Some(target) if target > lead && target - self.played <= lead => (255, 193, 75),
            _ => (68, 227, 173),
        }
    }

    pub fn balance(self) -> String {
        let Some(target) = self.target() else {
            return "No daily limit".into();
        };
        match self.played.cmp(&target) {
            std::cmp::Ordering::Less => {
                let left = target - self.played;
                let minutes = left.as_nanos().div_ceil(60_000_000_000) as u64;
                format!("{} left", duration(Duration::from_secs(minutes * 60)))
            }
            std::cmp::Ordering::Equal => "Daily limit reached".into(),
            std::cmp::Ordering::Greater => format!("{} over", duration(self.played - target)),
        }
    }

    pub fn svg(self) -> String {
        let fraction = self.fraction();
        if fraction == 0.0 {
            return icons::IDLE.into();
        }
        if fraction >= 1.0 {
            return icons::LIMIT_REACHED.into();
        }
        let angle = std::f64::consts::TAU * fraction;
        let x = 12.0 + 10.0 * angle.sin();
        let y = 12.0 - 10.0 * angle.cos();
        let large = u8::from(fraction > 0.5);
        let (r, g, b) = self.rgb();
        let arc = format!(
            r##"<path d="M12 2 A10 10 0 {large} 1 {x:.7} {y:.7}" fill="none" stroke="#{r:02x}{g:02x}{b:02x}" stroke-width="2.5" stroke-linecap="butt"/></svg>"##
        );
        icons::PROGRESS_BASE.replace("</svg>", &arc)
    }
}

/// Parse once when rendering several tray sizes from the same artwork.
fn rasterizer(svg: &str) -> impl Fn(u32) -> tiny_skia::Pixmap {
    let tree = usvg::Tree::from_str(svg, &usvg::Options::default()).expect("embedded icon SVG");
    move |size| {
        let mut pixels = tiny_skia::Pixmap::new(size, size).unwrap();
        let scale = size as f32 / tree.size().width();
        resvg::render(
            &tree,
            tiny_skia::Transform::from_scale(scale, scale),
            &mut pixels.as_mut(),
        );
        pixels
    }
}

/// Windows and notifications use a single straight-alpha RGBA image.
pub(super) fn rgba(svg: &str, size: u32) -> Vec<u8> {
    rasterizer(svg)(size)
        .pixels()
        .iter()
        .flat_map(|pixel| {
            let c = pixel.demultiply();
            [c.red(), c.green(), c.blue(), c.alpha()]
        })
        .collect()
}

/// StatusNotifierItem expects straight-alpha ARGB bytes in network order.
pub(super) fn pixmaps(svg: &str) -> Vec<ksni::Icon> {
    let render = rasterizer(svg);
    [16, 22, 24, 32, 44, 48, 64]
        .into_iter()
        .map(|size| {
            let data = render(size)
                .pixels()
                .iter()
                .flat_map(|p| {
                    let c = p.demultiply();
                    [c.alpha(), c.red(), c.green(), c.blue()]
                })
                .collect();
            ksni::Icon {
                width: size as i32,
                height: size as i32,
                data,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(minutes: u64) -> Progress {
        Progress {
            played: Duration::from_secs(minutes * 60),
            limit: Some(120),
            reminders: Reminders::default(),
        }
    }

    #[test]
    fn arc_tracks_time_and_changes_color_without_jumping() {
        assert_eq!(at(0).svg(), icons::IDLE);
        assert!(at(30).svg().contains("A10 10 0 0 1 22.0000000 12.0000000"));
        assert!(at(99).svg().contains("#44e3ad"));
        assert!(at(100).svg().contains("#ffc14b"));
        let mut adjusted = at(100);
        adjusted.reminders.warning_minutes = 10;
        assert!(adjusted.svg().contains("#44e3ad"));
        assert_eq!(adjusted.fraction(), at(100).fraction());
        adjusted.played = at(110).played;
        assert!(adjusted.svg().contains("#ffc14b"));
        adjusted.reminders.warning_minutes = 0;
        assert!(adjusted.svg().contains("#44e3ad"));
        assert_eq!(at(100).fraction() * 360.0, 300.0);
        assert_eq!(at(120).svg(), icons::LIMIT_REACHED);
        assert_eq!(at(128).svg(), icons::LIMIT_REACHED);
        assert_eq!(at(128).balance(), "8 min over");
        assert_eq!(at(74).balance(), "46 min left");
        assert_eq!(duration(at(74).played), "1 h 14 min");
        assert_eq!(Progress::default().balance(), "No daily limit");
    }

    #[test]
    fn window_pixels_match_the_largest_tray_icon_with_rgba_channels() {
        let tray = pixmaps(icons::IDLE).pop().unwrap();
        let image = rgba(icons::IDLE, 64);
        assert_eq!(image.len(), tray.data.len());
        for (pixel, argb) in image
            .as_chunks::<4>()
            .0
            .iter()
            .zip(tray.data.as_chunks::<4>().0)
        {
            assert_eq!(*pixel, [argb[1], argb[2], argb[3], argb[0]]);
        }
    }

    #[test]
    fn panel_sizes_have_transparent_corners_and_opaque_argb_controller() {
        for icon in pixmaps(&at(74).svg()) {
            assert_eq!(icon.data.len(), (icon.width * icon.height * 4) as usize);
            assert_eq!(icon.data[0], 0);
            let center = ((icon.height / 2 * icon.width + icon.width / 2) * 4) as usize;
            // On the 16 px version the center sample also covers the
            // antialiased edge of the controller.
            assert_eq!(icon.data[center], 255);
            assert!(icon.data[center + 1..center + 4].iter().all(|v| *v >= 190));
            assert!(icon.data.as_chunks::<4>().0.contains(&[255, 68, 227, 173]));
        }
    }
}
