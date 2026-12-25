//! The picture (picture/, C++): the desktop program inside jjnet on Windows. It draws, and asks for passwords in its own windows; node and wallet
//! are this same file, started by it with the usual commands. Nothing of the rules, the chain or the keys is decided there.
use crate::double_click::{nodes, waiting, Known};
use crate::own_folders::{list, whose};
use crate::own_console;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;

extern "C" { fn jj_picture(folder: *const u16, port: i32, fresh: i32) -> i32; fn jj_picture_opens() -> i32; }

/// `jjnet picture [options]`
pub fn run() -> ! { if std::env::args().nth(2).as_deref() == Some(SET_UP) { set_up() } show(None, false) }
/// `jjnet picture --setup`: the picture starts this when its user says no to the folder it opened with: the setup, as if that folder were not there
const SET_UP: &str = "--setup";
/// By double-click. Without a node the setup asks first, in the browser; the picture then starts the node the setup made, and the page of the setup
/// sees it running. A folder that is not in the program's own list (from before there was one, or changed since) is not started: the picture opens with it, shows what
/// it will do, and asks. With nodes the picture shows the network chosen last, or, if none was ever chosen, one that runs, otherwise the first.
pub fn open() -> ! {
    own_console::leave_if_own();
    let mut known = list().map(|l| nodes(&l)).unwrap_or_default();
    if known.is_empty() { known = list().map(|l| waiting(&crate::setup::jj_dir(), &l)).unwrap_or_default().into_iter().filter(|k| k.port.is_some()).collect(); }
    let first = known.iter().find(|k| k.runs(&crate::client::get_json)).or(known.first());
    if let Some(k) = first { show(place(k), false) }
    set_up()
}
fn set_up() -> ! {
    own_console::leave_if_own();
    // a build with the trial options opens nothing on the screen of whoever uses this computer, the browser included
    // SAFETY: it only looks at the environment and at the desktop of this thread
    if unsafe { jj_picture_opens() } == 0 { eprintln!("this is a check build of the picture: it does not open on this screen"); std::process::exit(3) }
    let Some(dir) = crate::setup::ask_in_browser(&crate::join::Trust::shipped()) else { std::process::exit(0) };
    let made = list().and_then(|l| whose(&l, &dir)).and_then(|w| Known::at(&dir, w));
    show(made.as_ref().and_then(place), true)
}
fn place(k: &Known) -> Option<(&Path, u16)> { Some((&k.dir, k.port?)) }
fn show(node: Option<(&Path, u16)>, fresh: bool) -> ! {
    own_console::leave_if_own();
    let folder = node.map(|(d, _)| d.as_os_str().encode_wide().chain([0]).collect::<Vec<u16>>());
    // SAFETY: the folder is a text that ends with 0 and lives until the call returns, which it does only at the end of the program
    let code = unsafe { jj_picture(folder.as_ref().map_or(std::ptr::null(), |f| f.as_ptr()), node.map_or(0, |(_, p)| p as i32), fresh as i32) };
    std::process::exit(code)
}
