//! Started by double-click, the program gets a console window of its own, which Windows closes with the program, and with it the reason of an
//! error. Then, and only then, the program waits for a key before it ends. In a terminal somebody opened, in a script, under the supervisor or
//! with redirected input or output nothing waits. Elsewhere than on Windows this does nothing.
use std::io::{IsTerminal, Write};

#[cfg(windows)]
mod sys {
    #[link(name = "kernel32")] extern "system" { fn GetConsoleProcessList(list: *mut u32, size: u32) -> u32; fn GetStdHandle(no: u32) -> *mut std::ffi::c_void; fn AllocConsole() -> i32; fn FreeConsole() -> i32; }
    extern "C" { fn _getch() -> i32; }
    /// how many programs use this console (0: no console)
    pub fn users() -> u32 { let mut l = [0u32; 4]; unsafe { GetConsoleProcessList(l.as_mut_ptr(), 4) } }
    pub fn key() { unsafe { _getch(); } }
    /// neither input nor output nor errors go anywhere
    pub fn nowhere() -> bool { (-12i32..=-10).all(|w| matches!(unsafe { GetStdHandle(w as u32) } as isize, 0 | -1)) }
    pub fn open() { unsafe { AllocConsole(); } }
    pub fn leave() { unsafe { FreeConsole(); } }
}
#[cfg(not(windows))]
mod sys { pub fn users() -> u32 { 0 } pub fn key() {} pub fn nowhere() -> bool { false } pub fn open() {} pub fn leave() {} }

/// The rule: a person can read and press a key (both ends are the console), and nobody else uses the console
pub fn waits(input: bool, output: bool, users: u32) -> bool { input && output && users == 1 }
/// Was the program started by double-click?
pub fn double_clicked() -> bool {
    // the input is looked at last: Windows lets nobody look at a pipe while another thread reads from it, and in `swap-room` one always does
    let (output, users) = (std::io::stdout().is_terminal(), sys::users());
    waits(true, output, users) && std::io::stdin().is_terminal()
}
/// Started from the desktop, without any console: on Windows 11 a double-click opens none (`consoleAllocationPolicy` in picture/jjnet.manifest)
pub fn without_console() -> bool { sys::users() == 0 && sys::nowhere() }
/// A command started from the desktop (a shortcut with options, for example) gets the window it had before that setting: a node must not run unseen
pub fn open_if_none() { if without_console() { sys::open(); } }
/// The picture needs no console: one that was opened only for it goes away
pub fn leave_if_own() { if sys::users() == 1 { sys::leave(); } }
/// Waits for a key if the window would close with the program
pub fn wait() {
    if !double_clicked() { return; }
    print!("\nPress any key to close this window. / Pencereyi kapatmak için bir tuşa bas. ");
    let _ = std::io::stdout().flush();
    sys::key();
}
/// Ends the program after an error
pub fn exit(code: i32) -> ! { wait(); std::process::exit(code) }
/// A panic of the main thread ends the program too (a port that is taken, for example): its message stays readable
pub fn keep_panics_readable() {
    let before = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |p| { before(p); if std::thread::current().name() == Some("main") { wait(); } }));
}

#[cfg(test)]
mod tests {
    #[test]
    fn only_a_console_of_our_own_waits() {
        use super::waits;
        assert!(waits(true, true, 1));
        // somebody's terminal: the shell uses the console too; none at all; a pipe, a file or nothing at either end (scripts, the supervisor)
        for (i, o, n) in [(true, true, 2), (true, true, 0), (false, true, 1), (true, false, 1), (false, false, 1)] { assert!(!waits(i, o, n), "{i} {o} {n}"); }
    }
}
