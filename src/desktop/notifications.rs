//! Send desktop notifications on the session bus, off the Iced event loop.
use super::{Message, registration::APP_ID};
use dbus::arg::{PropMap, Variant};
use dbus::blocking::{BlockingSender, Connection};
use iced::{Task, futures::channel::oneshot};
use playtime_tray::storage::Alert;
use std::time::Duration;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Notice {
    Test,
    Daily(Alert),
}

impl Notice {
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
            .append3("Playtime Tray", 0u32, APP_ID)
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

    #[test]
    fn notification_wire_format_and_sound_hints() {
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
        for (notice, sound, expected) in [
            (Notice::Test, false, "Test notification"),
            (
                Notice::Daily(Alert::Warning { minutes_left: 1 }),
                true,
                "1 min left today",
            ),
            (Notice::Daily(Alert::Limit), false, "Daily limit reached"),
        ] {
            let msg = notice.request(sound);
            assert_eq!(msg.member().unwrap().to_string(), "Notify");
            let (app, replace, icon, title, body, actions, hints, timeout): Args =
                msg.read_all().unwrap();
            assert_eq!(app, "Playtime Tray");
            assert_eq!(icon, APP_ID);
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
