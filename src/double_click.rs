//! `jjnet` started by double-click, or without arguments by somebody who has no JJ folder yet: what does this person want?
//!
//! - no node made by `jjnet setup` on this computer: the setup;
//! - one: that node, exactly as `jjnet node --data <folder>` starts it, unless it runs already;
//! - several: a question, which one.
//!
//! Only a window of our own counts as a double-click (`own_console`). `jjnet` typed in a terminal, in a script or by the supervisor prints the
//! help text as always. Nothing here starts with the computer.
//!
//! A node counts if its folder has a `join.json` with a port, which only the setup writes. Looked at are the folders in the JJ folder and those
//! in its `nodes.json`: the setup notes there what was put somewhere else. The language of the person is not known here, so every line is
//! said in English and in Turkish.
use crate::join::Record;
use serde_json::{json, Value};
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};

/// in the JJ folder: a JSON array of the node folders outside of it
pub const ELSEWHERE: &str = "nodes.json";

/// a node made by the setup
#[derive(Debug, Clone, PartialEq)]
pub struct Known { pub dir: PathBuf, pub port: Option<u16>, pub network: String, rules_hash: Option<String> }
impl Known {
    /// None: no such node in this folder. A join.json that cannot be read counts: the node says what is wrong with it.
    fn at(dir: &Path) -> Option<Known> {
        let port = match Record::load(dir) {
            Ok(r) => Some(r?.node.iter().find(|(k, _)| k == "port")?.1.parse().ok()?),
            Err(_) => None,
        };
        let rules: Option<Value> = std::fs::read_to_string(dir.join("rules.json")).ok().and_then(|t| serde_json::from_str(&t).ok());
        Some(Known { dir: dir.into(), port, network: rules.as_ref().map(|r| crate::rules::network(r).to_string()).unwrap_or_default(), rules_hash: rules.as_ref().map(crate::rules::hash) })
    }
    /// does a node of the same network answer on this node's port
    fn runs(&self, fetch: &dyn Fn(&str) -> Option<Value>) -> bool {
        let (Some(port), Some(hash)) = (self.port, &self.rules_hash) else { return false };
        fetch(&format!("http://127.0.0.1:{}/status", port)).map_or(false, |s| s["rulesHash"] == hash.as_str())
    }
}
fn elsewhere(jj: &Path) -> Vec<PathBuf> {
    std::fs::read_to_string(jj.join(ELSEWHERE)).ok().and_then(|t| serde_json::from_str::<Vec<PathBuf>>(&t).ok()).unwrap_or_default()
}
/// The nodes the setup made on this computer, by folder
pub fn nodes(jj: &Path) -> Vec<Known> {
    let mut dirs: Vec<PathBuf> = std::fs::read_dir(jj).map(|l| l.flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect()).unwrap_or_default();
    dirs.extend(elsewhere(jj));
    dirs.sort();
    dirs.dedup();
    dirs.iter().filter_map(|d| Known::at(d)).collect()
}
/// Notes the folder of a node just made by the setup, if `nodes` would not find it by itself
pub fn remember(jj: &Path, dir: &Path) -> std::io::Result<()> {
    let mut l = elsewhere(jj);
    if dir.parent() == Some(jj) || l.iter().any(|d| d == dir) { return Ok(()); }
    l.push(dir.into());
    std::fs::create_dir_all(jj)?;
    crate::chain_file::replace(&jj.join(ELSEWHERE), (json!(l).to_string() + "\n").as_bytes())
}

#[derive(Debug, PartialEq)]
pub enum Then { Setup, Start(PathBuf), Nothing }
/// Decides, and asks where there is a choice
pub fn decide(known: &[Known], input: &mut dyn BufRead, out: &mut dyn Write, fetch: &dyn Fn(&str) -> Option<Value>) -> Then {
    let k = match known {
        [] => return Then::Setup,
        [k] => k,
        _ => {
            let _ = writeln!(out, "Which node? / Hangi düğüm?\n");
            for (i, k) in known.iter().enumerate() {
                let _ = writeln!(out, "  {}  {}  {}{}", i + 1, k.network, k.dir.display(), if k.runs(fetch) { "  (runs / çalışıyor)" } else { "" });
            }
            let _ = writeln!(out, "  {}  Set up another one / Yeni bir düğüm kur\n", known.len() + 1);
            loop {
                let _ = write!(out, "Number / Numara: ");
                let _ = out.flush();
                let mut s = String::new();
                if input.read_line(&mut s).map_or(true, |n| n == 0) { return Then::Nothing; }
                match s.trim().parse::<usize>() { Ok(n) if n == known.len() + 1 => return Then::Setup, Ok(n) if (1..=known.len()).contains(&n) => break &known[n - 1], _ => {} }
            }
        }
    };
    if k.runs(fetch) {
        let _ = writeln!(out, "Your node runs already, in another window. There is nothing to do.\nDüğümün zaten çalışıyor, başka bir pencerede. Yapacak bir şey yok.");
        return Then::Nothing;
    }
    let _ = writeln!(out, "Your node starts. It runs until you close this window.\nDüğümün başlıyor. Bu pencereyi kapatana kadar çalışır.\n\n  {}\n", k.dir.display());
    Then::Start(k.dir.clone())
}

/// What the window says about a running node, from its /status, so that nobody has to guess whether it works
pub fn running(status: &Value) -> String {
    let (h, test) = (status["yukseklik"].as_i64().unwrap_or(0), status["testNetwork"].is_string());
    format!("\nYour node runs, block {}.{} To stop it, close this window.\nDüğümün çalışıyor, blok {}.{} Durdurmak için bu pencereyi kapat.\n", h, if test { " Test network, coins have no value." } else { "" }, h, if test { " Deneme ağı, paraların değeri yok." } else { "" })
}
/// Says so when the node in `dir` answers, and again with each new height, at most once a minute (the node's own log runs in between)
pub fn announce(dir: &Path) {
    let Some(port) = Known::at(dir).and_then(|k| k.port) else { return };
    std::thread::spawn(move || {
        let mut said = None;
        loop {
            let height = |s: &Value| s["yukseklik"].as_i64();
            match crate::client::get_json(&format!("http://127.0.0.1:{}/status", port)) {
                Some(s) if said != height(&s) => { println!("{}", running(&s)); said = height(&s); std::thread::sleep(std::time::Duration::from_secs(60)); }
                _ => std::thread::sleep(std::time::Duration::from_secs(1)),
            }
        }
    });
}
