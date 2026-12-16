//! One input owner: terminal replies are separated before ordinary key decoding.
#[cfg(unix)]
use crate::input_decoder::{Capability, Decoder};
use crossterm::event::Event;
use std::{io, time::Duration};

/// Detect terminal EOF even when no controlling-session HUP is delivered.
/// This is a readiness/health probe only: Crossterm still owns input parsing.
pub fn check_terminal() -> io::Result<()> {
    #[cfg(unix)]
    {
        let mut descriptor = libc::pollfd {
            fd: libc::STDIN_FILENO,
            events: libc::POLLIN,
            revents: 0,
        };
        let result = unsafe { libc::poll(&mut descriptor, 1, 0) };
        if result < 0 {
            let error = io::Error::last_os_error();
            if error.kind() != io::ErrorKind::Interrupted {
                return Err(error);
            }
        } else if descriptor.revents & (libc::POLLHUP | libc::POLLERR | libc::POLLNVAL) != 0 {
            return Err(io::Error::new(
                io::ErrorKind::BrokenPipe,
                "terminal input closed",
            ));
        }
    }
    Ok(())
}
#[cfg(unix)]
fn wait_readable(fd: std::os::fd::RawFd, timeout: Duration) -> io::Result<bool> {
    #[cfg(target_os = "macos")]
    let result = {
        // Darwin poll() reports POLLNVAL for /dev/tty even while read() works.
        // select() supports that controlling-terminal descriptor.
        if fd < 0 || fd as usize >= libc::FD_SETSIZE {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "terminal descriptor exceeds select capacity",
            ));
        }
        // SAFETY: all-zero fd_set represents the empty descriptor set.
        let mut read_fds: libc::fd_set = unsafe { std::mem::zeroed() };
        let mut timeout = libc::timeval {
            tv_sec: timeout.as_secs().min(libc::time_t::MAX as u64) as libc::time_t,
            tv_usec: timeout.subsec_micros() as libc::suseconds_t,
        };
        // SAFETY: fd is within fd_set capacity; all pointers refer to live values.
        unsafe {
            libc::FD_SET(fd, &mut read_fds);
            libc::select(
                fd + 1,
                &mut read_fds,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                &mut timeout,
            )
        }
    };
    #[cfg(not(target_os = "macos"))]
    let result = {
        let mut descriptor = libc::pollfd {
            fd,
            events: libc::POLLIN,
            revents: 0,
        };
        // SAFETY: one live pollfd owned by the session's only terminal reader.
        let result = unsafe {
            libc::poll(
                &mut descriptor,
                1,
                timeout.as_millis().min(i32::MAX as u128) as i32,
            )
        };
        if result > 0 && descriptor.revents & libc::POLLNVAL != 0 {
            return Err(io::Error::from_raw_os_error(libc::EBADF));
        }
        result
    };
    if result < 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(result > 0)
    }
}

pub(super) struct Input {
    #[cfg(unix)]
    pub decoder: Decoder,
    #[cfg(unix)]
    tty: std::fs::File,
    size: (u16, u16),
}
impl Input {
    pub fn new() -> io::Result<Self> {
        #[cfg(unix)]
        let tty = {
            use std::os::{fd::FromRawFd, unix::fs::OpenOptionsExt};
            match std::fs::OpenOptions::new()
                .read(true)
                .custom_flags(libc::O_NONBLOCK)
                .open("/dev/tty")
            {
                Ok(tty) => tty,
                Err(_) => {
                    // SAFETY: dup gives this session independent ownership of stdin's FD.
                    let fd = unsafe { libc::dup(libc::STDIN_FILENO) };
                    if fd < 0 {
                        return Err(io::Error::last_os_error());
                    }
                    unsafe { std::fs::File::from_raw_fd(fd) }
                }
            }
        };
        Ok(Self {
            #[cfg(unix)]
            decoder: Decoder::default(),
            #[cfg(unix)]
            tty,
            size: crossterm::terminal::size()?,
        })
    }
    pub fn poll(&mut self, timeout: Duration) -> io::Result<Option<Event>> {
        #[cfg(unix)]
        if let Some(event) = self.decoder.pop_event() {
            return Ok(Some(event));
        }
        let size = crossterm::terminal::size()?;
        if size != self.size {
            self.size = size;
            return Ok(Some(Event::Resize(size.0, size.1)));
        }
        #[cfg(windows)]
        {
            if crossterm::event::poll(timeout)? {
                return crossterm::event::read().map(Some);
            }
        }
        #[cfg(unix)]
        {
            use std::{io::Read, os::fd::AsRawFd};
            let ready = match wait_readable(self.tty.as_raw_fd(), timeout) {
                Ok(ready) => ready,
                Err(error) if error.kind() == io::ErrorKind::Interrupted => return Ok(None),
                Err(error) => return Err(error),
            };
            if ready {
                let mut bytes = [0; 4096];
                match self.tty.read(&mut bytes) {
                    Ok(0) => return Err(io::ErrorKind::UnexpectedEof.into()),
                    Ok(n) => self.decoder.feed(&bytes[..n]),
                    Err(e)
                        if matches!(
                            e.kind(),
                            io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted
                        ) => {}
                    Err(e) => return Err(e),
                }
            } else {
                self.decoder.finish_escape();
            }
            Ok(self.decoder.pop_event())
        }
        #[cfg(windows)]
        Ok(None)
    }
}

pub struct SessionInput {
    input: Input,
    pub keyboard_enabled: bool,
    pub width_observation: Option<u8>,
    measured_width: Option<u8>,
    changed: bool,
    observer: Option<Box<dyn FnMut(u8)>>,
}
impl SessionInput {
    pub fn new(width: Option<u8>, keyboard_enabled: bool) -> io::Result<Self> {
        let input = Input::new()?;
        #[cfg(unix)]
        let input = {
            let mut input = input;
            use std::io::Write;
            let (cols, rows) = input.size;
            let queries = input.decoder.queries(cols >= 5 && rows >= 11);
            let mut output = io::stdout();
            output.write_all(queries)?;
            output.flush()?;
            input
        };
        Ok(Self {
            input,
            keyboard_enabled,
            width_observation: width,
            measured_width: None,
            changed: false,
            observer: None,
        })
    }
    pub fn set_observer(&mut self, mut observer: Box<dyn FnMut(u8)>) {
        if let Some(width) = self.measured_width {
            observer(width);
        }
        self.observer = Some(observer);
    }
    pub fn take_changed(&mut self) -> bool {
        std::mem::take(&mut self.changed)
    }
    pub fn poll(
        &mut self,
        timeout: Duration,
        guard: &crate::terminal_guard::TerminalGuard,
        record_width: impl FnOnce(u8),
    ) -> io::Result<Option<Event>> {
        let event = self.input.poll(timeout)?;
        #[cfg(windows)]
        let _ = (guard, record_width);
        #[cfg(unix)]
        {
            if self.input.decoder.keyboard == Capability::Measured(true) && !self.keyboard_enabled {
                match guard.push_keyboard_enhancement() {
                    Ok(()) => {
                        self.keyboard_enabled = true;
                        self.changed = true;
                    }
                    Err(e) if e.kind() == io::ErrorKind::Unsupported => {}
                    Err(e) => return Err(e),
                }
            }
            if let Capability::Measured(width) = self.input.decoder.width
                && self.measured_width != Some(width)
            {
                self.measured_width = Some(width);
                self.changed |= self.width_observation != Some(width);
                self.width_observation = Some(width);
                crate::text_width::set_process_terminal_width(Some(width));
                record_width(width);
                if let Some(observer) = &mut self.observer {
                    observer(width);
                }
            }
        }
        Ok(event)
    }
}

#[deny(clippy::disallowed_methods, clippy::disallowed_types)]
#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

    #[test]
    fn readiness_distinguishes_input_idle_and_eof() {
        use std::{
            io::{Read, Write},
            os::{fd::AsRawFd, unix::net::UnixStream},
        };
        let (mut reader, mut writer) = UnixStream::pair().unwrap();
        reader.set_nonblocking(true).unwrap();
        assert!(!wait_readable(reader.as_raw_fd(), Duration::ZERO).unwrap());
        writer.write_all(b"\x1b").unwrap();
        assert!(wait_readable(reader.as_raw_fd(), Duration::ZERO).unwrap());
        let mut bytes = [0];
        reader.read_exact(&mut bytes).unwrap();
        assert_eq!(bytes, [0x1b]);
        assert!(!wait_readable(reader.as_raw_fd(), Duration::ZERO).unwrap());
        drop(writer);
        assert!(wait_readable(reader.as_raw_fd(), Duration::ZERO).unwrap());
        assert_eq!(reader.read(&mut bytes).unwrap(), 0);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn select_rejects_out_of_range_descriptors_before_fd_set() {
        for fd in [-1, libc::FD_SETSIZE as i32] {
            assert_eq!(
                wait_readable(fd, Duration::ZERO).unwrap_err().kind(),
                io::ErrorKind::InvalidInput
            );
        }
    }

    #[test]
    fn queued_escape_events_are_delivered_before_a_terminal_read_error() {
        use std::os::fd::FromRawFd;
        let mut descriptors = [0; 2];
        // SAFETY: both descriptors are transferred to independently owned Files.
        assert_eq!(unsafe { libc::pipe(descriptors.as_mut_ptr()) }, 0);
        let read = unsafe { std::fs::File::from_raw_fd(descriptors[0]) };
        let write = unsafe { std::fs::File::from_raw_fd(descriptors[1]) };
        let mut input = Input {
            decoder: Decoder::default(),
            tty: read,
            size: (0, 0),
        };
        input.decoder.feed(b"\x1bx\x1b[A");
        drop(write);
        assert_eq!(
            input.poll(Duration::ZERO).unwrap(),
            Some(Event::Key(KeyEvent::new(
                KeyCode::Char('x'),
                KeyModifiers::ALT
            )))
        );
        assert_eq!(
            input.poll(Duration::ZERO).unwrap(),
            Some(Event::Key(KeyCode::Up.into()))
        );
        // Exercise the failing read directly: resize discovery may be unavailable
        // when the unit-test process has no controlling terminal.
        use std::io::Read;
        assert_eq!(input.tty.read(&mut [0]).unwrap(), 0);
        assert!(input.decoder.pop_event().is_none());
    }
}
