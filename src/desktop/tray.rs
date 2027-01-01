use super::{
    Message, Page,
    progress::{Progress, duration, pixmaps},
};
use iced::futures::channel::mpsc::UnboundedSender;
use ksni::menu::StandardItem;
use ksni::{Icon, MenuItem, ToolTip, Tray};

pub(super) trait PanelControl {
    fn publish(&mut self, progress: Progress, paused: bool) -> super::Result<()>;
    fn stop(&self);
}

impl PanelControl for ksni::blocking::Handle<Panel> {
    fn publish(&mut self, progress: Progress, paused: bool) -> super::Result<()> {
        self.update(|panel| panel.refresh(progress, paused))
            .ok_or_else(|| "Tray service stopped".into())
    }

    fn stop(&self) {
        self.shutdown().wait();
    }
}

pub(super) struct Panel {
    events: UnboundedSender<Message>,
    artwork: String,
    images: Vec<Icon>,
    description: String,
}

impl Panel {
    pub fn new(events: UnboundedSender<Message>, progress: Progress) -> Self {
        let mut panel = Self {
            events,
            artwork: String::new(),
            images: vec![],
            description: String::new(),
        };
        panel.refresh(progress, false);
        panel
    }

    pub fn refresh(&mut self, progress: Progress, paused: bool) {
        // The tooltip can change while the ring stays idle, paused or full.
        let artwork = progress.svg();
        if self.artwork != artwork {
            self.images = pixmaps(&artwork);
            self.artwork = artwork;
        }
        let status = if paused { "Tracking paused · " } else { "" };
        self.description = format!(
            "{status}{} played today · {}",
            duration(progress.played),
            progress.balance()
        );
    }

    fn send(&self, message: Message) {
        let _ = self.events.unbounded_send(message);
    }

    fn item(label: &str, message: Message) -> MenuItem<Self> {
        StandardItem {
            label: label.into(),
            activate: Box::new(move |tray: &mut Self, _| tray.send(message.clone())),
            ..Default::default()
        }
        .into()
    }
}

impl Tray for Panel {
    fn id(&self) -> String {
        "playtime-tray".into()
    }
    fn title(&self) -> String {
        "Playtime Tray".into()
    }
    fn icon_pixmap(&self) -> Vec<Icon> {
        self.images.clone()
    }
    fn tool_tip(&self) -> ToolTip {
        ToolTip {
            title: self.title(),
            description: self.description.clone(),
            ..Default::default()
        }
    }
    fn activate(&mut self, _: i32, _: i32, _: Option<String>) {
        self.send(Message::Show(Page::Today));
    }
    fn menu(&self) -> Vec<MenuItem<Self>> {
        vec![
            Self::item("Today", Message::Show(Page::Today)),
            Self::item("Settings", Message::Show(Page::Settings)),
            MenuItem::Separator,
            Self::item("Quit", Message::Quit),
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn a_full_ring_is_reused_while_the_tooltip_tracks_overtime() {
        let (sender, _) = iced::futures::channel::mpsc::unbounded();
        let mut progress = Progress {
            limit: Some(60),
            played: Duration::from_secs(3600),
            ..Progress::default()
        };
        let mut panel = Panel::new(sender, progress);
        let pixels = panel.images[0].data.as_ptr();
        progress.played += Duration::from_secs(120);
        panel.refresh(progress, true);
        assert_eq!(pixels, panel.images[0].data.as_ptr());
        assert!(panel.description.contains("2 min over"));
        assert!(panel.description.contains("Tracking paused"));
        progress.played = Duration::ZERO;
        panel.refresh(progress, false);
        assert_eq!(panel.artwork, playtime_tray::icons::IDLE);
        assert!(!panel.description.contains("Tracking paused"));
    }
}
