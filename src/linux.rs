//! Linux clocks and interruptible polling for the single-threaded watcher.

use jiff::ZonedDateTime;
use nix::errno::Errno;
use nix::poll::{PollFd, PollFlags, PollTimeout, poll};
use nix::sys::signal::{SigSet, Signal};
use nix::sys::signalfd::{SfdFlags, SignalFd};
use nix::sys::timerfd::{ClockId, Expiration, TimerFd, TimerFlags, TimerSetTimeFlags};
use nix::time::{self, clock_gettime};
use playtime_tray::tracking::Sample;
use std::os::fd::AsFd;
use std::time::Duration;

pub fn sample() -> nix::Result<Sample> {
    Ok(Sample {
        monotonic: clock_gettime(time::ClockId::CLOCK_MONOTONIC)?.into(),
        local: ZonedDateTime::now(),
    })
}

pub struct Watcher {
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
            // A timer that expires during suspend is ready on resume. This
            // prompts an immediate scan without waking the machine to poll.
            timer: TimerFd::new(ClockId::CLOCK_BOOTTIME, TimerFlags::TFD_CLOEXEC)?,
            quit: SignalFd::with_flags(&signals, SfdFlags::SFD_CLOEXEC)?,
        })
    }

    /// Return true if the user requested a final summary instead of another scan.
    pub fn wait_for_quit(&self, delay: Duration) -> nix::Result<bool> {
        self.timer.set(
            Expiration::OneShot(delay.into()),
            TimerSetTimeFlags::empty(),
        )?;
        let mut fds = [
            PollFd::new(self.quit.as_fd(), PollFlags::POLLIN),
            PollFd::new(self.timer.as_fd(), PollFlags::POLLIN),
        ];
        while let Err(error) = poll(&mut fds, PollTimeout::NONE) {
            if error != Errno::EINTR {
                return Err(error);
            }
        }
        if fds[0].all() == Some(true) {
            self.quit.read_signal()?;
            return Ok(true);
        }
        self.timer.wait()?;
        Ok(false)
    }
}
