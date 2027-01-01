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
use std::fs::File;
use std::io::Read;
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

struct Activation {
    pipe: File,
    show: Box<dyn Fn() + Send>,
}

pub struct Watcher {
    activation: Option<Activation>,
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
            activation: None,
            sleep: SleepMonitor::connect().ok(),
            // A timer that expires during suspend is ready on resume. This
            // prompts an immediate scan without waking the machine to poll.
            timer: TimerFd::new(ClockId::CLOCK_BOOTTIME, TimerFlags::TFD_CLOEXEC)?,
            quit: SignalFd::with_flags(&signals, SfdFlags::SFD_CLOEXEC)?,
        })
    }

    pub fn on_activation(&mut self, pipe: File, show: impl Fn() + Send + 'static) {
        self.activation = Some(Activation {
            pipe,
            show: Box::new(show),
        });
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
            if let Some(activation) = &self.activation {
                fds.push(PollFd::new(activation.pipe.as_fd(), PollFlags::POLLIN));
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
            // The desktop listener shares this poll without changing the scan deadline.
            if let Some(activation) = &self.activation
                && fds.last().is_some_and(|fd| fd.all() == Some(true))
            {
                // Coalesce rapid clicks into a single window activation.
                let mut buf = [0; 64];
                if let Ok(n) = (&activation.pipe).read(&mut buf)
                    && buf[..n].contains(&b'1')
                {
                    (activation.show)();
                }
            }
            if awake && fds[1].all() == Some(true) {
                self.timer.wait()?;
                return Ok(Event::Scan);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    #[test]
    fn activation_is_processed_while_waiting_for_the_next_scan()
    -> Result<(), Box<dyn std::error::Error>> {
        let (reader, writer) = nix::unistd::pipe()?;
        let (send, receive) = mpsc::channel();
        let mut watcher = Watcher {
            sleep: None,
            timer: TimerFd::new(ClockId::CLOCK_BOOTTIME, TimerFlags::TFD_CLOEXEC)?,
            quit: SignalFd::with_flags(&SigSet::empty(), SfdFlags::SFD_CLOEXEC)?,
            activation: None,
        };
        watcher.on_activation(reader.into(), move || send.send(()).unwrap());
        nix::unistd::write(&writer, b"11")?;
        assert!(matches!(
            watcher.wait(Duration::from_millis(5))?,
            Event::Scan
        ));
        receive.try_recv()?;
        assert!(receive.try_recv().is_err());
        Ok(())
    }
}
