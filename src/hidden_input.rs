//! Turns the terminal's echo off while a password or the 24 words are typed, and on again on every way out: `HiddenInput` restores
//! it when dropped, and on Unix also when a signal (Ctrl-C, Ctrl-\, a closed terminal, kill) ends the program in between.
//! SIGKILL cannot be caught: after it, `stty echo` turns the echo on again.

#[cfg(windows)]
pub(crate) use windows::HiddenInput;
#[cfg(unix)]
pub(crate) use unix::HiddenInput;

#[cfg(windows)]
mod windows {
    use std::ffi::c_void;
    extern "system" {
        fn GetStdHandle(no: u32) -> *mut c_void;
        fn GetConsoleMode(handle: *mut c_void, mode: *mut u32) -> i32;
        fn SetConsoleMode(handle: *mut c_void, mode: u32) -> i32;
    }
    const ENABLE_ECHO_INPUT: u32 = 0x0004;
    pub(crate) struct HiddenInput { handle: *mut c_void, mode: u32 }
    impl HiddenInput {
        /// None: the echo could not be turned off
        pub(crate) fn start() -> Option<HiddenInput> {
            unsafe {
                let (handle, mut mode) = (GetStdHandle(0xFFFF_FFF6), 0u32);
                (GetConsoleMode(handle, &mut mode) != 0 && SetConsoleMode(handle, mode & !ENABLE_ECHO_INPUT) != 0).then_some(HiddenInput { handle, mode })
            }
        }
    }
    impl Drop for HiddenInput { fn drop(&mut self) { unsafe { SetConsoleMode(self.handle, self.mode); } } }
}

#[cfg(unix)]
mod unix {
    use std::mem::zeroed;
    use std::ptr::{null, null_mut};
    use std::sync::atomic::{AtomicPtr, Ordering};
    const STOPS: [i32; 4] = [libc::SIGINT, libc::SIGQUIT, libc::SIGTERM, libc::SIGHUP];
    /// the settings to go back to, for the signal handler; null while nothing is hidden
    static BEFORE: AtomicPtr<libc::termios> = AtomicPtr::new(null_mut());

    /// Only async-signal-safe calls. The raised signal arrives with its default action when the handler returns: the program ends by it.
    extern "C" fn restore_and_stop(signal: i32) {
        unsafe {
            let before = BEFORE.load(Ordering::SeqCst);
            if !before.is_null() { libc::tcsetattr(libc::STDIN_FILENO, libc::TCSANOW, before); }
            libc::signal(signal, libc::SIG_DFL);
            libc::raise(signal);
        }
    }
    /// One at a time: the wallet asks its questions one after another, from one thread.
    pub(crate) struct HiddenInput { before: *mut libc::termios, handlers: Vec<(i32, libc::sigaction)> }
    impl HiddenInput {
        /// None: the echo could not be turned off
        pub(crate) fn start() -> Option<HiddenInput> {
            unsafe {
                let mut before: libc::termios = zeroed();
                if libc::tcgetattr(libc::STDIN_FILENO, &mut before) != 0 { return None; }
                let mut hidden = before;
                hidden.c_lflag &= !(libc::ECHO | libc::ECHONL);
                let mut guard = HiddenInput { before: Box::into_raw(Box::new(before)), handlers: Vec::new() };
                BEFORE.store(guard.before, Ordering::SeqCst);
                // the handlers come first: there is no moment with the echo off and nobody to turn it on
                for signal in STOPS { guard.handle(signal, restore_and_stop as extern "C" fn(i32) as libc::sighandler_t); }
                // Ctrl-Z does nothing here: after a stop the shell may hand the terminal back with the echo on
                guard.handle(libc::SIGTSTP, libc::SIG_IGN);
                // tcsetattr succeeds when any part of the request was done, so the result is read back; None drops the guard, which restores
                let mut now: libc::termios = zeroed();
                let done = libc::tcsetattr(libc::STDIN_FILENO, libc::TCSADRAIN, &hidden) == 0 && libc::tcgetattr(libc::STDIN_FILENO, &mut now) == 0 && now.c_lflag & libc::ECHO == 0;
                done.then_some(guard)
            }
        }
        /// a signal that is already ignored (nohup) stays ignored
        unsafe fn handle(&mut self, signal: i32, action: libc::sighandler_t) {
            let mut old: libc::sigaction = zeroed();
            if libc::sigaction(signal, null(), &mut old) != 0 || old.sa_sigaction == libc::SIG_IGN { return; }
            let mut new: libc::sigaction = zeroed();
            new.sa_sigaction = action;
            libc::sigemptyset(&mut new.sa_mask);
            if libc::sigaction(signal, &new, null_mut()) == 0 { self.handlers.push((signal, old)); }
        }
    }
    impl Drop for HiddenInput {
        fn drop(&mut self) {
            unsafe {
                libc::tcsetattr(libc::STDIN_FILENO, libc::TCSADRAIN, self.before);
                for (signal, old) in &self.handlers { libc::sigaction(*signal, old, null_mut()); }
                BEFORE.store(null_mut(), Ordering::SeqCst);
                drop(Box::from_raw(self.before));
            }
        }
    }
}
