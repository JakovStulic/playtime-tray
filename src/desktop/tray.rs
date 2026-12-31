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
    images: Vec<Icon>,
    description: String,
}

impl Panel {
    pub fn new(events: UnboundedSender<Message>, progress: Progress) -> Self {
        let mut panel = Self {
            events,
            images: vec![],
            description: String::new(),
        };
        panel.refresh(progress, false);
        panel
    }

    pub fn refresh(&mut self, progress: Progress, paused: bool) {
        self.images = pixmaps(&progress.svg());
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
