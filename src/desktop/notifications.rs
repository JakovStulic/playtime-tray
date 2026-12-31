//! Send desktop notifications on the session bus, off the Iced event loop.
use super::{Message, progress::rasterizer, registration::APP_ID};
use dbus::arg::{PropMap, Variant};
use dbus::blocking::{BlockingSender, Connection};
use iced::{Task, futures::channel::oneshot};
use playtime_tray::{icons, storage::Alert};
use std::time::Duration;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Notice {
    Test,
    Daily(Alert),
}

impl Notice {
    // Embed straight RGBA pixels so Plasma can display each ring even when
    // its icon theme was cached before the controller was installed.
    fn image(self) -> Variant<Box<dyn dbus::arg::RefArg>> {
        let svg = match self {
            Self::Test => icons::IDLE,
            Self::Daily(Alert::Warning { .. }) => icons::ADVANCE_WARNING,
            Self::Daily(Alert::Limit) => icons::LIMIT_REACHED,
        };
        const SIZE: i32 = 96;
        let render = rasterizer(svg);
        let rgba: Vec<u8> = render(SIZE as u32)
            .pixels()
            .iter()
            .flat_map(|pixel| {
                let c = pixel.demultiply();
                [c.red(), c.green(), c.blue(), c.alpha()]
            })
            .collect();
        // Freedesktop image-data: width, height, stride, alpha, bits, channels, bytes.
        Variant(Box::new((SIZE, SIZE, SIZE * 4, true, 8, 4, rgba)))
    }

    fn request(self, sound: bool) -> dbus::Message {
        let (title, body) = match self {
            Self::Test => (
                "Test notification",
                "Playtime Tray reminders are working.".into(),
            ),
            Self::Daily(Alert::Warning { minutes_left }) => (
                "Approaching daily limit",
                format!("{minutes_left} min left today."),
            ),
            Self::Daily(Alert::Limit) => (
                "Daily limit reached",
                "You’ve reached today’s playtime limit.".into(),
            ),
        };
        let mut hints = PropMap::new();
        hints.insert("desktop-entry".into(), Variant(Box::new(APP_ID.to_owned())));
        hints.insert("image-data".into(), self.image());
        if sound {
            hints.insert(
                "sound-name".into(),
                Variant(Box::new("message-new-instant".to_owned())),
            );
        } else {
            hints.insert("suppress-sound".into(), Variant(Box::new(true)));
        }
        let service = "org.freedesktop.Notifications";
        dbus::Message::new_method_call(service, "/org/freedesktop/Notifications", service, "Notify")
            .expect("static notification method")
            .append3("Playtime Tray", 0u32, "")
            .append3(title, body, Vec::<String>::new())
            .append2(hints, -1i32)
    }

    fn send(self, sound: bool) -> Result<(), dbus::Error> {
        let bus = Connection::new_session()?;
        let reply = bus.send_with_reply_and_block(self.request(sound), Duration::from_secs(3))?;
        let _: u32 = reply.read1()?;
        Ok(())
    }

    pub fn deliver(self, sound: bool) -> Task<Message> {
        Task::perform(
            async move {
                let (send, receive) = oneshot::channel();
                std::thread::Builder::new()
                    .name("notify".into())
                    .spawn(move || {
                        let _ = send.send(self.send(sound).map_err(|e| e.to_string()));
                    })
                    .map_err(|e| e.to_string())?;
                receive.await.map_err(|e| e.to_string())?
            },
            move |result| Message::Delivered(self, result),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dbus::arg::prop_cast;

    fn assert_controller(hints: &PropMap, ring: [u8; 4]) {
        let image = &hints["image-data"].0;
        assert_eq!(image.signature().to_string(), "(iiibiiay)");
        let mut fields = image.as_iter().unwrap();
        for value in [96, 96, 384, 1, 8, 4] {
            assert_eq!(fields.next().unwrap().as_i64(), Some(value));
        }
        let pixels = dbus::arg::cast::<Vec<u8>>(image.as_static_inner(6).unwrap()).unwrap();
        assert_eq!(pixels.len(), 96 * 96 * 4);
        let pixel = |x: usize, y: usize| &pixels[(y * 96 + x) * 4..][..4];
        assert_eq!(pixel(0, 0), [0, 0, 0, 0]);
        assert_eq!(pixel(48, 48), [247, 251, 255, 255]);
        for (x, y) in [(48, 8), (88, 48), (48, 88), (8, 48)] {
            assert_eq!(pixel(x, y), ring);
        }
    }

    #[test]
    fn notification_wire_format_ring_colors_and_sound_hints() {
        type Args = (
            String,
            u32,
            String,
            String,
            String,
            Vec<String>,
            PropMap,
            i32,
        );
        for (notice, sound, expected, ring) in [
            (
                Notice::Test,
                false,
                "Test notification",
                [149, 164, 185, 255],
            ),
            (
                Notice::Daily(Alert::Warning { minutes_left: 1 }),
                true,
                "1 min left today",
                [255, 213, 74, 255],
            ),
            (
                Notice::Daily(Alert::Limit),
                false,
                "Daily limit reached",
                [255, 101, 111, 255],
            ),
        ] {
            let msg = notice.request(sound);
            assert_eq!(msg.member().unwrap().to_string(), "Notify");
            let (app, replace, icon, title, body, actions, hints, timeout): Args =
                msg.read_all().unwrap();
            assert_eq!(app, "Playtime Tray");
            assert!(icon.is_empty());
            assert_controller(&hints, ring);
            assert_eq!(replace, 0);
            assert!(actions.is_empty());
            assert_eq!(timeout, -1);
            assert!(format!("{title} {body}").contains(expected));
            assert_eq!(
                prop_cast::<String>(&hints, "desktop-entry").unwrap(),
                APP_ID
            );
            assert_eq!(hints.contains_key("sound-name"), sound);
            assert_eq!(
                prop_cast::<bool>(&hints, "suppress-sound").copied(),
                (!sound).then_some(true)
            );
        }
    }
}
