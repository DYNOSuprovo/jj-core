//! JJ SUPERVISOR (built into the one program): keeps the network on this computer running. Starts its jobs,
//! restarts any that exits, restarts the node if it stops answering, and backs up the chain once a day. Needs no password.
//!   jjnet supervisor          runs the supervisor (exits if one is already running)
//!   jjnet supervisor status   prints the status of the running supervisor
//!   jjnet supervisor stop     stops the running supervisor and everything it started
//!   jjnet supervisor backup   takes today's backup again now (e.g. after a rules change)
//! Data and logs: %USERPROFILE%\JJ (or JJ_DATA). bekci.txt is its own log; each job's output is appended to its own log file.
//! Jobs are read from `bekci.json` (if missing, one job: the node, `jjnet mine`):
//!   { "kapi": 7899, "yedek": true, "isler": [ { "ad", "komut", "arg": [..], "kayit", "bekle": sec, "nabiz": "http://.../tip" } ] }
//!   komut "@jjag": this program itself · "@veri" inside arg: the data dir (e.g. "@veri\\deneyici.json")
use crate::client::request;
use crate::services::random32;
use serde_json::Value;
use std::fs;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[cfg(windows)]
#[repr(C)]
struct SystemTimeW { year: u16, month: u16, weekday: u16, day: u16, clock: u16, minutes: u16, seconds: u16, ms: u16 }
#[cfg(windows)]
extern "system" { fn GetLocalTime(z: *mut SystemTimeW); }
/// local date and time: ("2026-11-16", "21:50:03")
#[cfg(windows)]
fn local() -> (String, String) {
    let mut z = SystemTimeW { year: 0, month: 0, weekday: 0, day: 0, clock: 0, minutes: 0, seconds: 0, ms: 0 };
    unsafe { GetLocalTime(&mut z) };
    (format!("{:04}-{:02}-{:02}", z.year, z.month, z.day), format!("{:02}:{:02}:{:02}", z.clock, z.minutes, z.seconds))
}
#[cfg(not(windows))]
fn local() -> (String, String) {
    let s = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
    let (g, k) = (s.div_euclid(86400) + 719468, s.rem_euclid(86400));
    let (epoch_, gc) = (g.div_euclid(146097), g.rem_euclid(146097));
    let yc = (gc - gc / 1460 + gc / 36524 - gc / 146096) / 365;
    let gy = gc - (365 * yc + yc / 4 - yc / 100);
    let ap = (5 * gy + 2) / 153;
    let (day, month) = (gy - (153 * ap + 2) / 5 + 1, if ap < 10 { ap + 3 } else { ap - 9 });
    (format!("{:04}-{:02}-{:02}", yc + epoch_ * 400 + if month <= 2 { 1 } else { 0 }, month, day), format!("{:02}:{:02}:{:02}", k / 3600, k / 60 % 60, k % 60))
}

struct Work { name: String, command: String, arg: Vec<String>, log: String, wait_: u64, heartbeat: Option<String>, pid: Option<u32>, started: Option<Instant>, number: u32 }
struct Supervisor { jj: PathBuf, jobs: Mutex<Vec<Work>>, stopped: AtomicBool }
impl Supervisor {
    fn write_(&self, line_: &str) {
        let (day, clock) = local();
        if let Ok(mut f) = fs::OpenOptions::new().create(true).append(true).open(self.jj.join("bekci.txt")) { let _ = writeln!(f, "{} {} {}", day, clock, line_); }
    }
    fn launch(&self, i: usize) -> std::io::Result<Child> {
        let (command, arg, log) = { let l = self.jobs.lock().unwrap(); (l[i].command.clone(), l[i].arg.clone(), l[i].log.clone()) };
        let output = fs::OpenOptions::new().create(true).append(true).open(self.jj.join(log))?;
        let mut c = Command::new(&command);
        c.args(&arg).stdin(Stdio::null()).stdout(output.try_clone()?).stderr(output);
        if let Some(place) = Path::new(&command).parent().filter(|p| p.is_dir()) { c.current_dir(place); }
        #[cfg(windows)]
        { use std::os::windows::process::CommandExt; c.creation_flags(0x0800_0000); }      // without opening a window
        c.spawn()
    }
    /// runs a job; restarts it when it exits (backs off if it exits quickly, at most 120 s)
    fn job_loop(self: Arc<Self>, i: usize) {
        let (name, wait_) = { let l = self.jobs.lock().unwrap(); (l[i].name.clone(), l[i].wait_) };
        let mut lag = wait_;
        loop {
            if self.stopped.load(Ordering::SeqCst) { return; }
            let t = Instant::now();
            match self.launch(i) {
                Ok(mut c) => {
                    { let mut l = self.jobs.lock().unwrap(); l[i].pid = Some(c.id()); l[i].started = Some(t); l[i].number += 1; }
                    self.write_(&format!("{} started, process {}", name, c.id()));
                    let code_ = c.wait().ok().and_then(|d| d.code());
                    self.jobs.lock().unwrap()[i].pid = None;
                    if self.stopped.load(Ordering::SeqCst) { return; }
                    let lifetime = t.elapsed().as_secs();
                    lag = if lifetime < 30 { (lag * 2).min(120) } else { wait_ };
                    self.write_(&format!("{} exited (code {}, ran {} s); restarting in {} s", name, code_.map(|k| k.to_string()).unwrap_or_else(|| "?".into()), lifetime, lag));
                }
                Err(e) => { lag = (lag * 2).min(120); self.write_(&format!("{} could not start: {}; retrying in {} s", name, e, lag)); }
            }
            for _ in 0..lag { if self.stopped.load(Ordering::SeqCst) { return; } std::thread::sleep(Duration::from_secs(1)); }
        }
    }
    /// once a day (or on request): copies the chain log and site files to another folder (against corruption; the last 7 days are kept)
    fn backup(&self, force: bool) -> String {
        let (day, _) = local();
        let (source, target) = (self.jj.join("zincir"), self.jj.join("yedek").join(&day));
        if !source.join("zincir.jsonl").exists() { return "no chain".into(); }
        if target.exists() && !force { return "today's backup already exists".into(); }
        let result = (|| -> std::io::Result<String> {
            backup_to(&source, &target)?;
            let mut olds: Vec<String> = fs::read_dir(self.jj.join("yedek"))?.flatten().filter_map(|e| e.file_name().into_string().ok()).filter(|x| x.len() == 10 && x.bytes().enumerate().all(|(i, c)| if i == 4 || i == 7 { c == b'-' } else { c.is_ascii_digit() })).collect();
            olds.sort();
            for e in olds.iter().take(olds.len().saturating_sub(7)) { let _ = fs::remove_dir_all(self.jj.join("yedek").join(e)); }
            Ok(format!("backup taken: {} {} KB", target.display(), fs::metadata(target.join("zincir.jsonl"))?.len() / 1024))
        })();
        let hash_ = result.unwrap_or_else(|e| format!("backup failed: {}", e));
        self.write_(&hash_);
        hash_
    }
    fn state(&self) -> String {
        self.jobs.lock().unwrap().iter().map(|work| format!("{}: {} · started {} times\n", work.name, match (work.pid, work.started) { (Some(p), Some(t)) => format!("running (process {}, {} min)", p, t.elapsed().as_secs() / 60), _ => "waiting".into() }, work.number)).collect()
    }
    fn stop(&self) {
        self.stopped.store(true, Ordering::SeqCst);
        self.write_("stopping");
        let pids: Vec<u32> = self.jobs.lock().unwrap().iter().filter_map(|work| work.pid).collect();
        for p in pids { close_tree(p); }
    }
}
/// The node's files in a backup. A restore is copying them back into an empty data directory. `vote-log-marker.json` is left out on
/// purpose: without it the node knows that its vote log comes from a backup and may miss votes (votelog.rs). `noise-key.json` is in it
/// because peers refuse this identity with another transport key; `finality-halt.json` because a halt waits for the operator's decision;
/// `join.json` because it names the entry checkpoint (join.rs).
pub const BACKUP_FILES: [&str; 11] = ["zincir.jsonl", "rules.json", "join.json", "kilit.json", "kimlik.json", "noise-key.json", "peer-ids.json", "hizmet.jsonl", "zarflar.jsonl", "finality-halt.json", crate::votelog::LOG_FILE];
/// Takes the backup `target`, beside an earlier one of the same name until it is whole: if it fails, the earlier one stays, and there is never half of one.
pub fn backup_to(source: &Path, target: &Path) -> std::io::Result<()> {
    let (new, old) = (target.with_extension("new"), target.with_extension("old"));
    for d in [&new, &old] { if d.exists() { fs::remove_dir_all(d)?; } }
    if let Err(e) = copy_node_data(source, &new).and_then(|_| sync_all(&new)) { let _ = fs::remove_dir_all(&new); return Err(e); }
    if target.exists() { fs::rename(target, &old)?; }
    fs::rename(&new, target)?;
    let _ = fs::remove_dir_all(&old);
    Ok(())
}
/// Copies the node's data directory `source` into the backup `target`.
pub fn copy_node_data(source: &Path, target: &Path) -> std::io::Result<()> {
    fs::create_dir_all(target)?;
    if source.join("dosya").is_dir() { copy_dir(&source.join("dosya"), &target.join("dosya"))?; }
    for a in BACKUP_FILES { if source.join(a).exists() { fs::copy(source.join(a), target.join(a))?; } }
    for a in ["zincir.jsonl", "hizmet.jsonl", "zarflar.jsonl", crate::votelog::LOG_FILE] {              // a half-written last line is dropped
        if !target.join(a).exists() { continue; }
        let z = fs::read(target.join(a))?;
        let whole = z.iter().rposition(|c| *c == b'\n').map_or(0, |i| i + 1);
        if whole < z.len() { fs::write(target.join(a), &z[..whole])?; }
    }
    Ok(())
}
fn copy_dir(source: &Path, target: &Path) -> std::io::Result<()> {
    fs::create_dir_all(target)?;
    for e in fs::read_dir(source)?.flatten() {
        let (k, h) = (e.path(), target.join(e.file_name()));
        if k.is_dir() { copy_dir(&k, &h)?; } else { fs::copy(&k, &h)?; }
    }
    Ok(())
}
/// every file below `dir` is on the disk, so that a power cut after the swap cannot leave an incomplete backup in place of the earlier one
fn sync_all(dir: &Path) -> std::io::Result<()> {
    for e in fs::read_dir(dir)? {
        let p = e?.path();
        if p.is_dir() { sync_all(&p)?; } else { fs::OpenOptions::new().append(true).open(&p)?.sync_all()?; }
    }
    Ok(())
}
/// kills the process and everything it started
fn close_tree(pid: u32) {
    #[cfg(windows)]
    { use std::os::windows::process::CommandExt; let _ = Command::new(crate::services::system_folder().join("taskkill.exe")).args(["/PID", &pid.to_string(), "/T", "/F"]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).creation_flags(0x0800_0000).status(); }
    #[cfg(not(windows))]
    { let _ = Command::new("kill").args(["-9", &pid.to_string()]).status(); }
}
/// file in the data directory that holds the control key of the running supervisor
const KEY_FILE: &str = "supervisor-key.txt";
fn data_dir() -> PathBuf {
    std::env::var("JJ_DATA").map(PathBuf::from).unwrap_or_else(|_| PathBuf::from(std::env::var("USERPROFILE").or_else(|_| std::env::var("HOME")).unwrap_or_else(|_| ".".into())).join("JJ"))
}

pub fn run(a: Vec<String>) {
    let jj = data_dir();
    let config: Value = fs::read_to_string(jj.join("bekci.json")).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or(Value::Null);
    let gateway = config["kapi"].as_u64().unwrap_or(7899);
    if let Some(command) = a.first().filter(|k| ["status", "stop", "backup"].contains(&k.as_str())) {
        // stop and backup carry the key the running supervisor wrote into the data directory
        let key = fs::read_to_string(jj.join(KEY_FILE)).unwrap_or_default();
        let url = if command == "status" { format!("http://127.0.0.1:{}/status", gateway) } else { format!("http://127.0.0.1:{}/{}?key={}", gateway, command, key.trim()) };
        match request(if command == "status" { "GET" } else { "POST" }, &url, if command == "status" { None } else { Some("{}") }, 60000) { Some((_, g)) => { println!("{}", String::from_utf8_lossy(&g).trim_end()); } None => { println!("supervisor not running"); std::process::exit(1); } }
        return;
    }
    let listener = match TcpListener::bind(("127.0.0.1", gateway as u16)) { Ok(d) => d, Err(_) => return };      // another supervisor is running
    let _ = fs::create_dir_all(&jj);
    // control key: a new random value at every start, readable only through the data directory (a web page cannot read it)
    let control_key = hex::encode(random32());
    let _ = fs::write(jj.join(KEY_FILE), &control_key);
    let me = std::env::current_exe().map(|p| p.to_string_lossy().to_string()).unwrap_or_else(|_| "jjnet".into());
    let swap_places = |s: &str| s.replace("@veri", &jj.to_string_lossy());
    let mut jobs: Vec<Work> = config["isler"].as_array().map(|l| l.iter().filter_map(|i| Some(Work {
        name: i["ad"].as_str()?.to_string(), command: match i["komut"].as_str()? { "@jjag" => me.clone(), k => k.to_string() },
        arg: i["arg"].as_array().map(|l| l.iter().filter_map(|x| x.as_str().map(swap_places)).collect()).unwrap_or_default(),
        log: i["kayit"].as_str().map(|k| k.to_string()).unwrap_or_else(|| format!("{}.txt", i["ad"].as_str().unwrap_or("job"))),
        wait_: i["bekle"].as_u64().unwrap_or(10).max(1), heartbeat: i["nabiz"].as_str().map(|n| n.to_string()), pid: None, started: None, number: 0 })).collect()).unwrap_or_default();
    if jobs.is_empty() { jobs.push(Work { name: "node".into(), command: me.clone(), arg: vec!["mine".into()], log: "kazici.txt".into(), wait_: 5, heartbeat: Some("http://127.0.0.1:7801/tip".into()), pid: None, started: None, number: 0 }); }
    let count_ = jobs.len();
    let b = Arc::new(Supervisor { jj, jobs: Mutex::new(jobs), stopped: AtomicBool::new(false) });
    b.write_(&format!("supervisor started, process {} ({} jobs; program {})", std::process::id(), count_, me));
    for i in 0..count_ { let b2 = b.clone(); std::thread::spawn(move || { std::thread::sleep(Duration::from_secs(4 * i as u64)); b2.job_loop(i); }); }      // jobs start one by one, 4 s apart
    {   // heartbeat: restart a node that looks up but does not answer
        let b2 = b.clone();
        std::thread::spawn(move || {
            let mut unanswered = vec![0u32; count_];
            loop {
                std::thread::sleep(Duration::from_secs(60));
                if b2.stopped.load(Ordering::SeqCst) { return; }
                for i in 0..count_ {
                    let (name, heartbeat, pid, started) = { let l = b2.jobs.lock().unwrap(); (l[i].name.clone(), l[i].heartbeat.clone(), l[i].pid, l[i].started) };
                    let (Some(heartbeat), Some(pid), Some(started)) = (heartbeat, pid, started) else { continue };
                    if started.elapsed().as_secs() <= 60 { continue; }
                    if request("GET", &heartbeat, None, 5000).map(|(k, _)| k == 200).unwrap_or(false) { unanswered[i] = 0; }
                    else { unanswered[i] += 1; if unanswered[i] >= 3 { unanswered[i] = 0; b2.write_(&format!("{} did not answer 3 times, restarting", name)); close_tree(pid); } }
                }
            }
        });
    }
    if config["yedek"].as_bool().unwrap_or(true) {
        let b2 = b.clone();
        std::thread::spawn(move || { std::thread::sleep(Duration::from_secs(90)); loop { if b2.stopped.load(Ordering::SeqCst) { return; } b2.backup(false); std::thread::sleep(Duration::from_secs(3600)); } });
    }
    for connection in listener.incoming().flatten() {
        let mut connection = connection;
        let _ = connection.set_read_timeout(Some(Duration::from_secs(4)));
        // read the whole header block (up to 8 KB), so that no header can be pushed out of view
        let (mut buffer, mut part) = (Vec::new(), [0u8; 1024]);
        while buffer.len() < 8192 && !buffer.windows(4).any(|w| w == b"\r\n\r\n") {
            match connection.read(&mut part) { Ok(0) | Err(_) => break, Ok(n) => buffer.extend_from_slice(&part[..n]) }
        }
        let request_line = String::from_utf8_lossy(&buffer).to_string();
        let target = request_line.split_whitespace().nth(1).unwrap_or("/").to_string();
        let path_ = target.split('?').next().unwrap_or("/").to_string();
        let key_ok = target.split_once('?').map(|(_, q)| q.split('&').any(|p| p.strip_prefix("key=") == Some(control_key.as_str()))).unwrap_or(false);
        // /stop and /backup change things: only a POST without browser headers. A web page can make the browser send a GET
        // (an <img> is enough) or a cross-site POST, but a cross-site POST always carries Origin (and usually Referer).
        let method = request_line.split_whitespace().next().unwrap_or("").to_string();
        let from_browser = request_line.lines().skip(1).any(|l| { let k = l.split(':').next().unwrap_or("").trim(); k.eq_ignore_ascii_case("origin") || k.eq_ignore_ascii_case("referer") });
        let changing = path_ == "/stop" || path_ == "/backup";
        let refused = changing && (method != "POST" || from_browser || !key_ok);
        let body = if refused { "refused: use `jjnet supervisor stop` or `jjnet supervisor backup`".to_string() } else { match path_.as_str() { "/stop" => "supervisor stopping".to_string(), "/backup" => b.backup(true), _ => b.state() } };
        let _ = connection.write_all(format!("HTTP/1.0 {}\r\nContent-Type: text/plain; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}", if refused { "403 Forbidden" } else { "200 OK" }, body.len(), body).as_bytes());
        drop(connection);
        if path_ == "/stop" && !refused { b.stop(); std::thread::sleep(Duration::from_millis(1500)); std::process::exit(0); }
    }
}
