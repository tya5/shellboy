//! Terminal mode restoration owned by the single terminal session.
use crossterm::{
    event::{
        DisableBracketedPaste, DisableMouseCapture, KeyboardEnhancementFlags,
        PopKeyboardEnhancementFlags, PushKeyboardEnhancementFlags,
    },
    execute,
    terminal::{self, LeaveAlternateScreen},
};
use std::io;

use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::thread::ThreadId;

type PanicHook = Box<dyn Fn(&std::panic::PanicHookInfo<'_>) + Send + Sync>;

struct Restore {
    owner: ThreadId,
    active: AtomicBool,
    keyboard_enhancement: AtomicBool,
}
impl Restore {
    fn restore_owner(&self) {
        if std::thread::current().id() != self.owner || !self.active.swap(false, Ordering::AcqRel) {
            return;
        }
        if self.keyboard_enhancement.swap(false, Ordering::AcqRel) {
            let _ = execute!(io::stdout(), PopKeyboardEnhancementFlags);
        }
        let _ = terminal::disable_raw_mode();
        let _ = execute!(
            io::stdout(),
            DisableMouseCapture,
            DisableBracketedPaste,
            LeaveAlternateScreen
        );
    }
}
pub struct TerminalGuard {
    restore: Arc<Restore>,
    clear_width: fn(),
    previous: Option<Arc<PanicHook>>,
}
impl TerminalGuard {
    pub fn new(clear_width: fn()) -> Self {
        let previous = Arc::new(std::panic::take_hook());
        let restore = Arc::new(Restore {
            owner: std::thread::current().id(),
            active: AtomicBool::new(true),
            keyboard_enhancement: AtomicBool::new(false),
        });
        let hook_previous = Arc::clone(&previous);
        let hook_restore = Arc::clone(&restore);
        std::panic::set_hook(Box::new(move |info| {
            hook_restore.restore_owner();
            hook_previous(info);
        }));
        Self {
            restore,
            clear_width,
            previous: Some(previous),
        }
    }

    pub fn push_keyboard_enhancement(&self) -> io::Result<()> {
        execute!(
            io::stdout(),
            PushKeyboardEnhancementFlags(KeyboardEnhancementFlags::DISAMBIGUATE_ESCAPE_CODES)
        )?;
        self.restore
            .keyboard_enhancement
            .store(true, Ordering::Release);
        Ok(())
    }
}
impl Drop for TerminalGuard {
    fn drop(&mut self) {
        self.restore.restore_owner();
        (self.clear_width)();
        // Rust forbids hook replacement from a panicking thread. In that fatal
        // path the installed hook remains an inactive delegate until process exit.
        if !std::thread::panicking() {
            drop(std::panic::take_hook());
            let previous = self.previous.take().expect("session owns previous hook");
            std::panic::set_hook(match Arc::try_unwrap(previous) {
                Ok(previous) => previous,
                Err(previous) => Box::new(move |info| previous(info)),
            });
        }
    }
}
