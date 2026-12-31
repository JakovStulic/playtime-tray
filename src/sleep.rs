//! Optional logind sleep notifications. Without a system bus the boot-time
//! timer still prompts a fresh scan on wake and elapsed time excludes sleep.

use dbus::Message;
use dbus::blocking::Connection;
use dbus::channel::{BusType, Channel};
use dbus::message::MatchRule;
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use std::time::Duration;

const SERVICE: &str = "org.freedesktop.login1";
const PATH: &str = "/org/freedesktop/login1";
const MANAGER: &str = "org.freedesktop.login1.Manager";

pub struct SleepMonitor {
    bus: Connection,
    delay: Option<OwnedFd>,
    pub preparing: bool,
}

impl SleepMonitor {
    pub fn connect() -> Result<Self, dbus::Error> {
        let mut channel = Channel::get_private(BusType::System)?;
        channel.set_watch_enabled(true);
        let bus = Connection::from(channel);
        bus.add_match_no_cb(&sleep_rule().match_str())?;
        let delay = delay_lock(&bus);
        Ok(Self {
            bus,
            delay,
            preparing: false,
        })
    }

    pub fn receive(&mut self) -> Result<Option<bool>, ()> {
        let channel = self.bus.channel();
        channel.read_write(Some(Duration::ZERO))?;
        while let Some(message) = channel.pop_message() {
            if let Some(sleep) = sleep_state(&message) {
                self.preparing = sleep;
                if !sleep {
                    self.delay = delay_lock(&self.bus);
                }
                return Ok(Some(sleep));
            }
        }
        Ok(None)
    }

    pub fn take_delay(&mut self) -> Option<OwnedFd> {
        self.delay.take()
    }
}

impl AsFd for SleepMonitor {
    fn as_fd(&self) -> BorrowedFd<'_> {
        // SAFETY: this private channel owns the socket. Only the watcher
        // thread accesses it, and it never dispatches D-Bus while polling.
        unsafe { BorrowedFd::borrow_raw(self.bus.channel().watch().fd) }
    }
}

fn sleep_rule() -> MatchRule<'static> {
    MatchRule::new_signal(MANAGER, "PrepareForSleep")
        .with_sender(SERVICE)
        .with_path(PATH)
}

fn sleep_state(message: &Message) -> Option<bool> {
    // Accept broadcasts delivered by the bus match rule, never direct calls.
    if message.destination().is_some() || !sleep_rule().matches(message) {
        return None;
    }
    message.get1()
}

fn delay_lock(bus: &Connection) -> Option<OwnedFd> {
    // The delay lock gives SQLite a chance to finish a transaction before
    // suspend. If logind denies it, still handle the broadcast best-effort.
    let proxy = bus.with_proxy(SERVICE, PATH, Duration::from_secs(1));
    let (fd,): (OwnedFd,) = proxy
        .method_call(
            MANAGER,
            "Inhibit",
            ("sleep", "Playtime Tray", "Save active game time", "delay"),
        )
        .ok()?;
    Some(fd)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_sleep_broadcasts_with_a_boolean_state_change_the_watcher() {
        let signal = |member| Message::new_signal(PATH, MANAGER, member).unwrap();
        for sleeping in [true, false] {
            assert_eq!(
                sleep_state(&signal("PrepareForSleep").append1(sleeping)),
                Some(sleeping)
            );
        }
        assert_eq!(
            sleep_state(&signal("PrepareForShutdown").append1(true)),
            None
        );
        assert_eq!(
            sleep_state(&signal("PrepareForSleep").append1("true")),
            None
        );
    }
}
