//! Own the terminal modes for one interactive TUI session.
use crossterm::{
    cursor::{Hide, Show},
    event::{
        DisableBracketedPaste, DisableFocusChange, EnableBracketedPaste, EnableFocusChange,
        KeyboardEnhancementFlags, PopKeyboardEnhancementFlags, PushKeyboardEnhancementFlags,
    },
    execute,
    terminal::{
        disable_raw_mode, enable_raw_mode, EndSynchronizedUpdate, EnterAlternateScreen,
        LeaveAlternateScreen,
    },
};
use std::{
    io::{self, stdout},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
};

struct Cleanup<F> {
    pending: AtomicBool,
    restore: F,
}

impl<F: Fn() -> io::Result<()>> Cleanup<F> {
    fn run(&self) -> io::Result<()> {
        if self.pending.swap(false, Ordering::AcqRel) {
            (self.restore)()
        } else {
            Ok(())
        }
    }
}

/// Owns cleanup even when terminal initialization or the event loop returns early.
pub(crate) struct TerminalSession<F: Fn() -> io::Result<()>> {
    cleanup: Arc<Cleanup<F>>,
}

impl<F: Fn() -> io::Result<()>> TerminalSession<F> {
    fn new(restore: F) -> Self {
        Self {
            cleanup: Arc::new(Cleanup {
                pending: AtomicBool::new(true),
                restore,
            }),
        }
    }

    fn cleanup_handle(&self) -> Arc<Cleanup<F>> {
        Arc::clone(&self.cleanup)
    }

    pub(crate) fn finish(self) -> io::Result<()> {
        self.cleanup.run()
    }
}

impl<F: Fn() -> io::Result<()>> Drop for TerminalSession<F> {
    fn drop(&mut self) {
        let _ = self.cleanup.run();
    }
}

pub(crate) fn enter() -> io::Result<TerminalSession<impl Fn() -> io::Result<()>>> {
    let keyboard_pushed = Arc::new(AtomicBool::new(false));
    let restore_keyboard = Arc::clone(&keyboard_pushed);
    enable_raw_mode()?;
    let session =
        TerminalSession::new(move || restore_terminal(restore_keyboard.load(Ordering::Acquire)));
    let cleanup = session.cleanup_handle();
    let previous_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let _ = cleanup.run();
        previous_hook(info);
    }));

    // From here on, every failed startup operation is covered by the guard.
    let mut out = stdout();
    execute!(
        out,
        EnterAlternateScreen,
        EnableFocusChange,
        EnableBracketedPaste,
        Hide
    )?;
    execute!(
        out,
        PushKeyboardEnhancementFlags(KeyboardEnhancementFlags::DISAMBIGUATE_ESCAPE_CODES)
    )?;
    keyboard_pushed.store(true, Ordering::Release);
    Ok(session)
}

fn restore_terminal(keyboard_pushed: bool) -> io::Result<()> {
    yute::terminal::stop_notifications();
    let mut out = stdout();
    // Attempt every step, even if output has failed. Return the first error.
    let mut result = execute!(out, DisableFocusChange, DisableBracketedPaste);
    result = result.and(execute!(out, EndSynchronizedUpdate));
    if keyboard_pushed {
        result = result.and(execute!(out, PopKeyboardEnhancementFlags));
    }
    result = result.and(execute!(out, LeaveAlternateScreen));
    result = result.and(execute!(out, Show));
    result.and(disable_raw_mode())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    #[test]
    fn restores_on_early_error() {
        fn fail_after_enter(calls: &Cell<usize>) -> io::Result<()> {
            let _session = TerminalSession::new(|| {
                calls.set(calls.get() + 1);
                Ok(())
            });
            Err(io::Error::other("render failed"))?;
            Ok(())
        }

        let calls = Cell::new(0);
        let result = fail_after_enter(&calls);
        assert_eq!(result.unwrap_err().to_string(), "render failed");
        assert_eq!(calls.get(), 1);
    }

    #[test]
    fn panic_hook_and_drop_share_one_cleanup() {
        let calls = Cell::new(0);
        let session = TerminalSession::new(|| {
            calls.set(calls.get() + 1);
            Ok(())
        });
        let hook = session.cleanup_handle();
        hook.run().unwrap();
        drop(session);
        hook.run().unwrap();
        assert_eq!(calls.get(), 1);
    }

    #[test]
    fn normal_exit_reports_cleanup_error_without_retry() {
        let calls = Cell::new(0);
        let session = TerminalSession::new(|| {
            calls.set(calls.get() + 1);
            Err(io::Error::other("restore failed"))
        });
        assert_eq!(session.finish().unwrap_err().to_string(), "restore failed");
        assert_eq!(calls.get(), 1);
    }

    #[test]
    fn normal_exit_restores_once() {
        let calls = Cell::new(0);
        let session = TerminalSession::new(|| {
            calls.set(calls.get() + 1);
            Ok(())
        });
        session.finish().unwrap();
        assert_eq!(calls.get(), 1);
    }

    #[test]
    #[ignore = "requires an isolated PTY"]
    fn restores_real_terminal_after_error() {
        use crossterm::terminal::is_raw_mode_enabled;

        assert!(!is_raw_mode_enabled().unwrap());
        let failure: io::Result<()> = (|| {
            let _session = enter()?;
            assert!(is_raw_mode_enabled()?);
            Err(io::Error::other("injected event-loop error"))
        })();
        assert_eq!(
            failure.unwrap_err().to_string(),
            "injected event-loop error"
        );
        assert!(!is_raw_mode_enabled().unwrap());
    }
}
