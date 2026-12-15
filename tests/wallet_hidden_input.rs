// Secrets typed at a terminal are not shown (src/hidden_input.rs), on Linux and other Unix systems.
// Run: cargo test --release --test wallet_hidden_input
//
// The real program runs on a pseudo-terminal; the test types into it and looks at what the terminal shows and at its settings.
// The keystore path is in a temporary directory.
#![cfg(unix)]
use std::fs::File;
use std::io::{Read, Write};
use std::os::fd::{AsRawFd, FromRawFd};
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

struct Session { child: Child, master: File, slave: File, shown: Arc<Mutex<Vec<u8>>>, dir: PathBuf }
impl Drop for Session { fn drop(&mut self) { let _ = self.child.kill(); let _ = self.child.wait(); let _ = std::fs::remove_dir_all(&self.dir); } }
impl Session {
    /// `piped_stdout`: only stdin and stderr are the terminal
    fn start(command: &str, piped_stdout: bool) -> Session {
        static NO: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!("jj-hidden-input-{}-{}", std::process::id(), NO.fetch_add(1, Ordering::SeqCst)));
        std::fs::create_dir_all(&dir).unwrap();
        let (mut m, mut s) = (0, 0);
        assert_eq!(unsafe { libc::openpty(&mut m, &mut s, std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut()) }, 0, "openpty");
        for fd in [m, s] { unsafe { libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC); } }
        let (master, slave) = unsafe { (File::from_raw_fd(m), File::from_raw_fd(s)) };
        let end = || Stdio::from(slave.try_clone().unwrap());
        let mut c = Command::new(env!("CARGO_BIN_EXE_jjnet"));
        c.args([command, "--keystore"]).arg(dir.join("keystore.json")).env("JJ_DATA", &dir).env_remove("JJ_INPUT");
        c.stdin(end()).stderr(end()).stdout(if piped_stdout { Stdio::null() } else { end() });
        unsafe { c.pre_exec(|| if libc::setsid() < 0 || libc::ioctl(0, libc::TIOCSCTTY as _, 0) < 0 { Err(std::io::Error::last_os_error()) } else { Ok(()) }); }
        let child = c.spawn().unwrap();
        let shown = Arc::new(Mutex::new(Vec::new()));
        let (mut reader, sink) = (master.try_clone().unwrap(), shown.clone());
        std::thread::spawn(move || { let mut b = [0u8; 1024]; while let Ok(n) = reader.read(&mut b) { if n == 0 { break; } sink.lock().unwrap().extend_from_slice(&b[..n]); } });
        Session { child, master, slave, shown, dir }
    }
    fn screen(&self) -> String { String::from_utf8_lossy(&self.shown.lock().unwrap()).to_string() }
    fn wait(&self, text: &str) {
        let start = Instant::now();
        while !self.screen().contains(text) { assert!(start.elapsed() < Duration::from_secs(20), "{text:?} never shown; screen: {}", self.screen()); std::thread::sleep(Duration::from_millis(10)); }
    }
    fn type_(&mut self, text: &str) { self.master.write_all(text.as_bytes()).unwrap(); }
    fn echo(&self) -> bool {
        let mut t: libc::termios = unsafe { std::mem::zeroed() };
        assert_eq!(unsafe { libc::tcgetattr(self.slave.as_raw_fd(), &mut t) }, 0);
        t.c_lflag & libc::ECHO != 0
    }
}

#[test]
fn passwords_are_not_shown_and_the_echo_comes_back_after_an_error() {
    let mut s = Session::start("create", false);
    s.wait("Keystore password");
    assert!(!s.echo(), "the echo is on while the password is asked");
    s.type_("first-secret\n");
    s.wait("Type the password again");
    s.type_("other-secret\n");
    assert_eq!(s.child.wait().unwrap().code(), Some(1));
    s.wait("the two passwords do not match");
    assert!(s.echo(), "the echo was not turned on again");
    assert!(!s.screen().contains("secret"), "{}", s.screen());
}

#[test]
fn the_24_words_are_not_shown() {
    let mut s = Session::start("restore", false);
    s.wait("Type your 24 words");
    assert!(!s.echo());
    s.type_("abandon ability able\n");
    assert_eq!(s.child.wait().unwrap().code(), Some(1));
    s.wait("ERROR: wrong number of words");
    assert!(s.echo());
    assert!(!s.screen().contains("abandon"), "{}", s.screen());
}

#[test]
fn stdin_at_the_terminal_is_hidden_when_stdout_goes_elsewhere() {
    let mut s = Session::start("create", true);
    s.wait("Keystore password");
    assert!(!s.echo());
    s.type_("short\n");
    assert_eq!(s.child.wait().unwrap().code(), Some(1));
    s.wait("at least 8 characters");
    assert!(s.echo());
    assert!(!s.screen().contains("short"), "{}", s.screen());
}

#[test]
fn ctrl_c_and_other_stops_turn_the_echo_on_again() {
    for (key, sig) in [(Some("\x03"), libc::SIGINT), (Some("\x1c"), libc::SIGQUIT), (None, libc::SIGTERM), (None, libc::SIGHUP)] {
        let mut s = Session::start("create", false);
        s.wait("Keystore password");
        assert!(!s.echo());
        s.type_("half-typed");
        match key { Some(k) => s.type_(k), None => unsafe { libc::kill(s.child.id() as i32, sig); } }
        assert_eq!(s.child.wait().unwrap().signal(), Some(sig), "the program still ends by the signal");
        assert!(s.echo(), "signal {sig}: the echo stayed off");
        assert!(!s.screen().contains("half"), "{}", s.screen());
    }
}
