//! Linux clocks and interruptible polling for the single-threaded watcher.

use crate::sleep::SleepMonitor;
use jiff::ZonedDateTime;
use nix::errno::Errno;
use nix::poll::{PollFd, PollFlags, PollTimeout, poll};
use nix::sys::signal::{SigSet, Signal};
use nix::sys::signalfd::{SfdFlags, SignalFd};
use nix::sys::timerfd::{ClockId, Expiration, TimerFd, TimerFlags, TimerSetTimeFlags};
use nix::time::{self, clock_gettime};
use playtime_tray::tracking::Sample;
use std::os::fd::{AsFd, OwnedFd};
use std::time::Duration;

pub fn sample() -> nix::Result<Sample> {
    Ok(Sample {
        monotonic: clock_gettime(time::ClockId::CLOCK_MONOTONIC)?.into(),
        local: ZonedDateTime::now(),
    })
}

pub enum Event {
    Scan,
    Sleep(Option<OwnedFd>),
    Quit,
}

pub struct Watcher {
    sleep: Option<SleepMonitor>,
    timer: TimerFd,
    quit: SignalFd,
}

impl Watcher {
    pub fn new() -> nix::Result<Self> {
        let mut signals = SigSet::empty();
        signals.add(Signal::SIGINT);
        signals.add(Signal::SIGTERM);
        signals.thread_block()?;
        Ok(Self {
            sleep: SleepMonitor::connect().ok(),
            // A timer that expires during suspend is ready on resume. This
            // prompts an immediate scan without waking the machine to poll.
            timer: TimerFd::new(ClockId::CLOCK_BOOTTIME, TimerFlags::TFD_CLOEXEC)?,
            quit: SignalFd::with_flags(&signals, SfdFlags::SFD_CLOEXEC)?,
        })
    }

    pub fn wait(&mut self, delay: Duration) -> nix::Result<Event> {
        self.timer.set(
            Expiration::OneShot(delay.into()),
            TimerSetTimeFlags::empty(),
        )?;
        loop {
            if let Some(sleep) = &mut self.sleep {
                match sleep.receive() {
                    Ok(Some(true)) => return Ok(Event::Sleep(sleep.take_delay())),
                    Ok(Some(false)) => return Ok(Event::Scan),
                    Ok(None) => {}
                    Err(()) => {
                        self.sleep = None;
                        return Ok(Event::Scan);
                    }
                }
            }

            let mut fds = vec![PollFd::new(self.quit.as_fd(), PollFlags::POLLIN)];
            let awake = !self.sleep.as_ref().is_some_and(|s| s.preparing);
            if awake {
                fds.push(PollFd::new(self.timer.as_fd(), PollFlags::POLLIN));
            }
            if let Some(sleep) = &self.sleep {
                fds.push(PollFd::new(sleep.as_fd(), PollFlags::POLLIN));
            }
            match poll(&mut fds, PollTimeout::NONE) {
                Err(Errno::EINTR) => continue,
                Err(error) => return Err(error),
                Ok(_) => {}
            }
            if fds[0].all() == Some(true) {
                self.quit.read_signal()?;
                return Ok(Event::Quit);
            }
            if awake && fds[1].all() == Some(true) {
                self.timer.wait()?;
                return Ok(Event::Scan);
            }
        }
    }
}
