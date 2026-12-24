//! Whose are the node folders on this computer? A folder can come from somebody else: unpacked into the JJ folder, or a link to another place. Nothing inside it, and
//! nothing beside it, can say that it is ours. So the program keeps a list of its own, outside of the JJ folder: `%LOCALAPPDATA%\JJ\folders.json`, elsewhere
//! `$XDG_STATE_HOME/jj/folders.json` (`~/.local/state/jj`).
//!
//! - `setup`: `jjnet setup` made the folder, in a place that was empty. Its node starts as its user decided there.
//! - `asked`: somebody was shown what the folder will do and said yes (`jjnet folder-yes <dir> <digest> [own]`). Its node starts with `--check-entry 1`.
//! - not in the list: nothing starts it without asking.
//!
//! An entry counts for what was in the folder, not for its path: with it stands the digest of all that decides what the node will do (`join::Decides`). Another folder in
//! its place, an archive unpacked over it, another address for the reward: it is not in the list any more, and its user is asked. What the program itself writes there
//! (`writes`) renews the digest, if the folder was as noted before.
//!
//! The key is the folder itself as the system names it (links followed), `at` the path as it was given: `{"<folder>": {"by": "setup", "at": "<path>", "digest": "<hex>"}}`.
use serde_json::{json, Map, Value};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Whose { Setup, Asked }
impl Whose { pub fn word(self) -> &'static str { match self { Whose::Setup => "setup", Whose::Asked => "asked" } } }

/// None: this computer does not say where such a list could be
pub fn list() -> Option<PathBuf> {
    let at = |n: &str| std::env::var_os(n).map(PathBuf::from).filter(|p| p.is_absolute());
    if cfg!(windows) { return at("LOCALAPPDATA").map(|p| p.join("JJ").join("folders.json")); }
    at("XDG_STATE_HOME").or_else(|| at("HOME").map(|h| h.join(".local").join("state"))).map(|p| p.join("jj").join("folders.json"))
}
/// Is this the path of a folder on a disk of this computer? For every path that stands in a file, and before the first look at it: to open `\\\\host\\share` is a connection to `host`,
/// so a list that came with an archive must not lead there. A drive letter with a disk behind it, written as Windows writes it itself: nothing for another program to read
/// differently, no device, no share. The picture has the same rule (`yerelKlasor`)
pub fn local(dir: &Path) -> bool {
    let Some(t) = dir.to_str().filter(|t| !t.chars().any(char::is_control)) else { return false };
    #[cfg(windows)]
    {
        extern "system" { fn GetFullPathNameW(name: *const u16, size: u32, out: *mut u16, part: *mut *mut u16) -> u32; fn GetDriveTypeW(root: *const u16) -> u32; }
        const DISKS: [u32; 3] = [2, 3, 6]; // removable, fixed, in memory; 4 is a share
        let b = t.as_bytes();
        if b.len() < 4 || !b[0].is_ascii_alphabetic() || &b[1..3] != br":\" || t.ends_with('\\') || t.contains(r"\\") || t[2..].contains(['"', '<', '>', '|', '?', '*', ':', '/']) { return false; }
        let wide = |t: &str| t.encode_utf16().chain([0]).collect::<Vec<u16>>();
        let mut full = [0u16; 1024];
        // SAFETY: both texts end with 0, and the buffer is as large as it is said to be. Neither call opens anything on the path
        unsafe {
            let n = GetFullPathNameW(wide(t).as_ptr(), full.len() as u32, full.as_mut_ptr(), std::ptr::null_mut()) as usize;
            n > 0 && n < full.len() && String::from_utf16_lossy(&full[..n]) == t && DISKS.contains(&GetDriveTypeW(wide(&t[..3]).as_ptr()))
        }
    }
    #[cfg(not(windows))]
    { t.starts_with('/') && !t.contains('"') }
}
/// Is this name itself a link to another place (symbolic link, junction, any reparse point)? Looks at the name, not at what it points to
pub fn link(at: &Path) -> bool {
    std::fs::symlink_metadata(at).map_or(false, |m| {
        #[cfg(windows)]
        if std::os::windows::fs::MetadataExt::file_attributes(&m) & 0x400 != 0 { return true; } // FILE_ATTRIBUTE_REPARSE_POINT
        m.file_type().is_symlink()
    })
}
/// Does a link stand anywhere on the way to this folder? From the top down, so no link is followed to look at what is behind it
pub fn through_link(dir: &Path) -> bool {
    let mut way: Vec<&Path> = dir.ancestors().skip(1).collect();
    way.reverse();
    way.iter().any(|a| std::fs::symlink_metadata(a).map_or(false, |m| m.file_type().is_symlink())) || link(dir)
}
/// The folder itself, wherever the path leads: a link counts as what it points to. The system gives its name as it is on the disk, with the case it has there
fn key(dir: &Path) -> Option<String> { std::fs::canonicalize(dir).ok()?.to_str().map(Into::into) }
fn digest(dir: &Path) -> Option<String> { crate::join::Decides::read(dir).ok().map(|d| d.digest()) }
/// Err: there is a list, and it cannot be read
fn read(list: &Path) -> std::io::Result<Map<String, Value>> {
    match std::fs::read_to_string(list) {
        Ok(t) => serde_json::from_str::<Value>(&t).ok().and_then(|v| v.as_object().cloned()).ok_or_else(|| std::io::Error::new(std::io::ErrorKind::InvalidData, "the list of folders cannot be read")),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Map::new()),
        Err(e) => Err(e),
    }
}
pub fn whose(list: &Path, dir: &Path) -> Option<Whose> { whose_as(list, dir, &digest(dir)?) }
/// `whose`, for a folder that was read already: `digest` is of what was read
pub fn whose_as(list: &Path, dir: &Path, digest: &str) -> Option<Whose> {
    let l = read(list).ok()?;
    let e = l.get(&key(dir)?)?;
    let w = match e["by"].as_str()? { "setup" => Whose::Setup, "asked" => Whose::Asked, _ => return None };
    (e["digest"].as_str()? == digest).then_some(w)
}
/// Does this path stand in the list, whatever is in the folder now
pub fn known(dir: &Path) -> bool { (|| Some(read(&list()?).ok()?.contains_key(&key(dir)?)))().unwrap_or(false) }
/// The setup made this folder just now
pub fn made(list: &Path, dir: &Path) -> std::io::Result<()> { note(list, dir, Whose::Setup, &digest(dir).ok_or_else(|| other("the folder cannot be read"))?) }
/// Its user was shown the summary with this digest and said yes. Err if the folder is not what was shown any more: a yes is for that alone.
/// What is in the list already, and as noted, stays what it is. A folder that brings more than rules, options and a chain (`join::more_than_brought`) is refused:
/// what a node writes for itself is believed at its next start, and somebody else can have written it. `own`: its user was told so, and says that it is their own node
pub fn yes(list: &Path, dir: &Path, shown: &str, own: bool) -> std::io::Result<()> {
    if digest(dir).as_deref() != Some(shown) { return Err(other("the folder is not what was shown, so the yes does not count")); }
    if whose_as(list, dir, shown).is_some() { return Ok(()); }
    let more = crate::join::more_than_brought(dir).map_err(|e| other(&e))?;
    if !own && !more.is_empty() { return Err(other(&format!("this folder holds a node's own files; a folder from somebody else must not. If it is your own node, say so once: jjnet folder-yes <folder> <digest> own\n{}", more.iter().take(5).map(|n| format!("  \"{}\"", n.chars().filter(|c| *c != '"' && (c.is_ascii_graphic() || *c == ' ')).take(40).collect::<String>())).collect::<Vec<_>>().join("\n")))); }
    note(list, dir, Whose::Asked, shown)
}
/// The program itself writes something into a folder that decides what its node does. If the folder was in the list, and as noted there, it still is afterwards
pub fn writes<T>(dir: &Path, write: impl FnOnce() -> T) -> T { let before = noted(dir); let r = write(); renew(dir, before); r }
/// Whose folder is it, by the list of this computer
pub fn noted(dir: &Path) -> Option<Whose> { whose(&list()?, dir) }
/// The folder is noted as it is now. `before`: what `noted` said before the program wrote there. If the list cannot be written its user is asked once more, and nothing else happens
fn renew(dir: &Path, before: Option<Whose>) {
    if let Some(d) = digest(dir) { renew_as(dir, before, &d); }
}
/// The same for a program that knows what has to be in the folder now: `ours`, the digest of what it read and wrote there itself. If the folder is anything else, somebody else
/// has written into it meanwhile, and the note stays as it was
pub fn renew_as(dir: &Path, before: Option<Whose>, ours: &str) {
    if let (Some(w), Some(l)) = (before, list()) { if whose_as(&l, dir, ours).is_none() && digest(dir).as_deref() == Some(ours) { let _ = note(&l, dir, w, ours); } }
}
fn other(why: &str) -> std::io::Error { std::io::Error::new(std::io::ErrorKind::Other, why) }
fn note(list: &Path, dir: &Path, w: Whose, digest: &str) -> std::io::Result<()> {
    let k = key(dir).ok_or_else(|| other("there is no such folder"))?;
    let mut l = read(list)?;
    l.insert(k, json!({ "by": w.word(), "at": std::path::absolute(dir)?.to_str(), "digest": digest }));
    if let Some(d) = list.parent() { std::fs::create_dir_all(d)?; }
    crate::chain_file::replace(list, (Value::Object(l).to_string() + "\n").as_bytes())
}
/// The folders of the list that are still there and as noted, by path
pub fn all(list: &Path) -> Vec<(PathBuf, Whose)> {
    let mut l: Vec<_> = read(list).unwrap_or_default().values().filter_map(|v| v["at"].as_str()).map(PathBuf::from).filter(|p| local(p)).filter_map(|p| whose(list, &p).map(|w| (p, w))).collect();
    l.sort_by(|a, b| a.0.cmp(&b.0));
    l
}
