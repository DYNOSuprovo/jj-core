// What a double-click does (src/double_click.rs), on folders as the setup leaves them. That it happens only in a window of our own is
// tested in src/own_console.rs; that scripts and terminals see the help text as before, in tests/join_program.rs.
// Run: cargo test --release --test double_click
mod common;
use common::{went_well, Dir};
use jj_core::double_click::{decide, nodes, remember, running, waiting, Then, ELSEWHERE};
use jj_core::own_folders::{list, whose, yes, Whose};
use jj_core::{join::Record, rules};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

fn rules_of(network: &str) -> Value { json!({ "timedHeight": 1, "strictBlockHeight": 1, "feeHeight": 1, "blockTime": 60000, "network": network }) }
fn made(dir: &Path, network: &str, port: u16) {
    std::fs::create_dir_all(dir).unwrap();
    std::fs::write(dir.join("rules.json"), rules_of(network).to_string()).unwrap();
    Record { node: vec![("port".into(), port.to_string()), ("mine".into(), "0".into())], ..Default::default() }.save(dir).unwrap();
}
/// made by the setup: in the program's own list
fn set_up(list: &Path, dir: &Path, network: &str, port: u16) { made(dir, network, port); jj_core::own_folders::made(list, dir).unwrap(); }
fn address() -> String { jj_core::services::Identity::new_().address }
fn digest(dir: &Path) -> String { jj_core::join::Decides::read(dir).unwrap().digest() }
fn nobody(_: &str) -> Option<Value> { None }
fn ask(list: &Path, typed: &str, fetch: &dyn Fn(&str) -> Option<Value>) -> (Then, String) {
    let mut out = Vec::new();
    let then = decide(&nodes(list), &mut typed.as_bytes(), &mut out, fetch);
    (then, String::from_utf8(out).unwrap())
}

#[test]
fn without_a_node_the_setup_opens() {
    let d = Dir::new("dc-none");
    let (jj, l) = (d.0.join("JJ"), d.0.join("list/folders.json"));
    assert_eq!(ask(&l, "", &nobody), (Then::Setup, String::new()), "no list");
    // a wallet, and a node somebody started by hand, whose options nobody wrote down
    std::fs::create_dir_all(jj.join("zincir")).unwrap();
    std::fs::write(jj.join("cuzdan.json"), "{}").unwrap();
    std::fs::write(jj.join("zincir/rules.json"), rules_of("a").to_string()).unwrap();
    jj_core::own_folders::made(&l, &jj.join("zincir")).unwrap();
    assert_eq!(ask(&l, "", &nobody).0, Then::Setup);
    // a join.json a node wrote for its checkpoint, without the setup
    Record { from_genesis: true, ..Default::default() }.save(&jj.join("zincir")).unwrap();
    assert_eq!(ask(&l, "", &nobody).0, Then::Setup);
}
#[test]
fn one_node_comes_back_unless_it_runs() {
    let d = Dir::new("dc-one");
    let (l, dir) = (d.0.join("folders.json"), d.0.join("JJ/zincir"));
    set_up(&l, &dir, "a", 7821);
    let (then, out) = ask(&l, "", &nobody);
    assert_eq!(then, Then::Start(dir, Whose::Setup));
    assert!(out.contains("until you close this window") && out.contains("Bu pencereyi kapatana kadar"), "{out}");
    let hash = rules::hash(&rules_of("a"));
    let (then, out) = ask(&l, "", &|u| { assert_eq!(u, "http://127.0.0.1:7821/status"); Some(json!({ "rulesHash": hash })) });
    assert!(then == Then::Nothing && out.contains("runs already") && out.contains("zaten çalışıyor"), "{out}");
    // something else on that port is not this node
    assert!(matches!(ask(&l, "", &|_| Some(json!({ "rulesHash": "0" }))).0, Then::Start(..)));
}
#[test]
fn several_nodes_are_a_question() {
    let d = Dir::new("dc-many");
    let (l, a, b) = (d.0.join("folders.json"), d.0.join("JJ/zincir"), d.0.join("JJ/zincir-2"));
    set_up(&l, &a, "net-a", 7801);
    set_up(&l, &b, "net-b", 7821);
    let (then, out) = ask(&l, "x\n0\n9\n2\n", &nobody);
    assert_eq!(then, Then::Start(b, Whose::Setup));
    assert!(out.contains("1  net-a") && out.contains("2  net-b") && out.contains("Hangi düğüm?"), "{out}");
    assert_eq!(ask(&l, "3\n", &nobody).0, Then::Setup);
    assert_eq!(ask(&l, "", &nobody).0, Then::Nothing, "the window was closed");
    let hash = rules::hash(&rules_of("net-a"));
    let (then, out) = ask(&l, "1\n", &|u| Some(json!({ "rulesHash": if u.contains(":7801/") { hash.as_str() } else { "" } })));
    assert!(then == Then::Nothing && out.matches("(runs / çalışıyor)").count() == 1, "{out}");
}
#[test]
fn a_node_in_a_folder_elsewhere_is_found_again() {
    let d = Dir::new("dc-else");
    let (jj, l, far) = (d.0.join("JJ"), d.0.join("folders.json"), d.0.join("another disk").join("node"));
    set_up(&l, &far, "a", 7801);
    for _ in 0..2 { remember(&jj, &far).unwrap(); }
    // one in the JJ folder needs no note for the picture's menu
    let near = jj.join("zincir");
    set_up(&l, &near, "a", 7821);
    remember(&jj, &near).unwrap();
    assert_eq!(serde_json::from_str::<Vec<String>>(&std::fs::read_to_string(jj.join(ELSEWHERE)).unwrap()).unwrap(), [far.to_string_lossy()], "noted once");
    assert_eq!(nodes(&l).iter().map(|k| (k.dir.clone(), k.whose)).collect::<Vec<_>>(), [(near.clone(), Whose::Setup), (far.clone(), Whose::Setup)]);
    // moved or deleted since: the others are still there
    std::fs::remove_dir_all(&far).unwrap();
    assert!(nodes(&l).len() == 1 && ask(&l, "", &nobody).0 == Then::Start(near.clone(), Whose::Setup));
    // a join.json that cannot be read is not the one that was noted: nothing starts it, and it is one of those that wait for a question
    std::fs::write(near.join("join.json"), "{").unwrap();
    assert_eq!((ask(&l, "", &nobody).0, waiting(&jj, &l).iter().map(|k| k.dir.clone()).collect::<Vec<_>>()), (Then::Setup, vec![near]));
}
#[test]
fn a_folder_that_merely_lies_there_is_not_ours() {
    let d = Dir::new("dc-foreign");
    let (jj, l) = (d.0.join("JJ"), d.0.join("folders.json"));
    // unpacked into the JJ folder, and written into the JJ folder's own list of places
    let foreign = jj.join("zincir-9");
    made(&foreign, "a", 7801);
    std::fs::write(jj.join(ELSEWHERE), json!([foreign]).to_string()).unwrap();
    assert_eq!((nodes(&l).len(), whose(&l, &foreign), ask(&l, "", &nobody).0), (0, None, Then::Setup));
    // a list that it brings itself is not read
    std::fs::write(foreign.join("folders.json"), json!({ foreign.to_str().unwrap(): { "by": "setup", "at": foreign } }).to_string()).unwrap();
    assert_eq!(whose(&l, &foreign), None);
    std::fs::remove_file(foreign.join("folders.json")).unwrap();
    // its user was asked: it starts, and as what it is
    assert_eq!(waiting(&jj, &l).iter().map(|k| k.dir.clone()).collect::<Vec<_>>(), [foreign.clone()]);
    yes(&l, &foreign, &digest(&foreign), false).unwrap();
    assert!(waiting(&jj, &l).is_empty());
    assert_eq!(ask(&l, "", &nobody).0, Then::Start(foreign.clone(), Whose::Asked));
    // a folder of our own stays that when somebody is asked about it; a copy of it under another name is no folder of ours
    let own = jj.join("zincir");
    set_up(&l, &own, "a", 7821);
    yes(&l, &own, &digest(&own), false).unwrap();
    assert_eq!(whose(&l, &own), Some(Whose::Setup));
    std::fs::rename(&own, jj.join("zincir-2")).unwrap();
    assert_eq!(whose(&l, &jj.join("zincir-2")), None);
    // a list that cannot be read permits nothing, and is not written over
    std::fs::write(&l, "{").unwrap();
    assert!(nodes(&l).is_empty() && whose(&l, &foreign).is_none() && yes(&l, &foreign, &digest(&foreign), false).is_err() && std::fs::read_to_string(&l).unwrap() == "{");
    assert!(list().map_or(true, |p| p.is_absolute()));
}
#[test]
fn a_yes_is_written_down_by_the_program() {
    let d = Dir::new("dc-asked");
    let dir = d.0.join("JJ/zincir-9");
    made(&dir, "a", 7801);
    let run = |a: &[&str]| std::process::Command::new(env!("CARGO_BIN_EXE_jjnet")).args(a).env("LOCALAPPDATA", d.0.join("state")).env("XDG_STATE_HOME", d.0.join("state")).output().unwrap();
    let at = dir.to_str().unwrap();
    let folder = |more: &[&str]| serde_json::from_slice::<Value>(&run(&[&["folder", "--data", at], more].concat()).stdout).unwrap();
    // to read is no yes, whatever stands behind it
    assert_eq!(folder(&["--asked", "1"])["whose"], Value::Null);
    let shown = folder(&[])["digest"].as_str().unwrap().to_string();
    for a in [vec!["folder-yes", at], vec!["folder-yes", at, ""], vec!["folder-yes", at, &"0".repeat(64)], vec!["folder-yes", "nowhere", &shown], vec!["folder-yes", at, &shown, "more"]] { assert!(!went_well(run(&a).status), "{a:?}"); }
    assert_eq!(folder(&[])["whose"], Value::Null);
    // the folder changes between the summary and the yes
    Record::keep(&dir, &[("reward", &address())]).unwrap();
    assert!(!went_well(run(&["folder-yes", at, &shown]).status));
    let shown = folder(&[])["digest"].as_str().unwrap().to_string();
    assert!(run(&["folder-yes", at, &shown]).status.success());
    assert_eq!(folder(&[])["whose"], "asked");
}
#[test]
fn what_is_noted_is_the_folder_as_it_was() {
    let d = Dir::new("dc-digest");
    let l = d.0.join("folders.json");
    let halt = |c: Option<&str>| json!({ "reason": "x", "fork": 1, "time": 1, "resolved": c }).to_string();
    let changes: [(&str, &dyn Fn(&Path)); 9] = [
        ("the reward", &|f| Record::keep(f, &[("reward", &address())]).unwrap()),
        ("the peers", &|f| Record::keep(f, &[("peers", "http://127.0.0.1:4")]).unwrap()),
        ("mining", &|f| Record::keep(f, &[("mine", "1")]).unwrap()),
        ("the port", &|f| Record::keep(f, &[("port", "7802")]).unwrap()),
        ("the checkpoint", &|f| Record { checkpoint: Some((7, "ab".repeat(32))), ..Record::load(f).unwrap().unwrap() }.save(f).unwrap()),
        ("from the first block", &|f| Record { from_genesis: true, ..Record::load(f).unwrap().unwrap() }.save(f).unwrap()),
        ("the rules", &|f| std::fs::write(f.join("rules.json"), rules_of("b").to_string()).unwrap()),
        ("the key", &|f| { jj_core::services::Identity::from_file(&f.join("kimlik.json")).unwrap(); }),
        ("the decision about a halt", &|f| std::fs::write(f.join("finality-halt.json"), halt(Some(&"cd".repeat(32)))).unwrap()),
    ];
    for (i, (what, change)) in changes.iter().enumerate() {
        for by in [Whose::Setup, Whose::Asked] {
            let f = d.0.join(format!("{i}-{}", by.word()));
            made(&f, "a", 7801);
            if by == Whose::Setup { jj_core::own_folders::made(&l, &f).unwrap(); } else { yes(&l, &f, &digest(&f), false).unwrap(); }
            // what says nothing about where the node goes changes nothing: a halt that nobody decided, the branch it gave up
            std::fs::write(f.join("finality-halt.json"), halt(None)).unwrap();
            Record { left: Some(json!({ "height": 1 })), ..Record::load(&f).unwrap().unwrap() }.save(&f).unwrap();
            assert_eq!(whose(&l, &f), Some(by), "{what}");
            change(&f);
            assert_eq!(whose(&l, &f), None, "{what}");
            assert!(nodes(&l).iter().all(|k| k.dir != f), "{what}");
            // the user says yes to it as it is now: then it is a folder that was asked about, whoever made it
            yes(&l, &f, &digest(&f), true).unwrap();
            assert_eq!(whose(&l, &f), Some(Whose::Asked), "{what}");
        }
    }
    // the same path with another folder in it
    let f = d.0.join("same");
    set_up(&l, &f, "a", 7801);
    std::fs::remove_dir_all(&f).unwrap();
    made(&f, "a", 7802);
    assert_eq!(whose(&l, &f), None);
}
/// A folder from somebody else brings rules, options and a chain. What a node writes for itself, and believes at its next start, must not be among it
#[test]
fn a_foreign_folder_brings_nothing_that_a_node_writes_for_itself() {
    let d = Dir::new("dc-more");
    let l = d.0.join("folders.json");
    let more = |f: &Path| jj_core::join::describe(f, &jj_core::join::Trust::shipped()).unwrap()["more"].clone();
    for (i, name) in ["hizmet.jsonl", "anchors.json", "known-peers.json", "peer-ids.json", "noise-key.json", "saat.json", "kural.json", "verified-chain.json", "Rules.json.bak", "desktop.ini", "dosya"].iter().enumerate() {
        let f = d.0.join(i.to_string());
        made(&f, "a", 7801);
        std::fs::write(f.join("zincir.jsonl"), "").unwrap();
        assert_eq!(more(&f), json!([]));
        if *name == "dosya" { std::fs::create_dir(f.join(name)).unwrap() } else { std::fs::write(f.join(name), "{}").unwrap() }
        assert_eq!(more(&f), json!([name]));
        let e = yes(&l, &f, &digest(&f), false).unwrap_err().to_string();
        assert!(e.contains("this folder holds a node's own files") && e.lines().any(|x| x == format!("  \"{name}\"")) && whose(&l, &f).is_none(), "{e}");
        // its user was told, and says that it is their own node
        yes(&l, &f, &digest(&f), true).unwrap();
        assert_eq!(whose(&l, &f), Some(Whose::Asked));
        // once it is in the list, what its node writes there is no question again
        std::fs::write(f.join("peers-of-its-own.json"), "{}").unwrap();
        yes(&l, &f, &digest(&f), false).unwrap();
        assert_eq!(whose(&l, &f), Some(Whose::Asked));
    }
}
/// A link leads out of the folder that somebody unpacked, to whatever its maker chose: none is followed before the yes
#[test]
fn no_link_is_followed_before_the_yes() {
    // a junction needs no rights on Windows, and can carry the name of a file too
    let link = |to: &Path, at: &Path| {
        #[cfg(unix)]
        std::os::unix::fs::symlink(to, at).unwrap();
        #[cfg(windows)]
        assert!(std::process::Command::new("cmd").args(["/c", "mklink", "/J"]).arg(at).arg(to).output().unwrap().status.success());
    };
    let d = Dir::new("dc-link");
    let top = std::fs::canonicalize(&d.0).unwrap().to_str().unwrap().trim_start_matches(r"\\?\").to_string();
    let top = Path::new(&top);
    let (jj, l, far) = (top.join("JJ"), top.join("folders.json"), top.join("far").join("node"));
    std::fs::create_dir_all(&jj).unwrap();
    made(&far, "a", 7801);
    let found = |places: &[PathBuf]| { std::fs::write(jj.join(ELSEWHERE), json!(places).to_string()).unwrap(); waiting(&jj, &l).iter().map(|k| k.dir.clone()).collect::<Vec<_>>() };
    assert_eq!(found(&[far.clone()]), [far.clone()]);
    assert!(found(&[jj.join(ELSEWHERE)]).is_empty(), "a file is no folder");
    link(&far, &jj.join("zincir-9"));
    assert!(jj.join("zincir-9").join("rules.json").exists() && found(&[]).is_empty(), "in the JJ folder");
    assert!(found(&[jj.join("zincir-9")]).is_empty(), "in the list of places");
    link(&top.join("far"), &top.join("way"));
    assert!(found(&[top.join("way").join("node")]).is_empty(), "on the way");
    // one of the three files
    for name in ["rules.json", "join.json", "zincir.jsonl"] {
        let f = jj.join(format!("with-{name}"));
        made(&f, "a", 7801);
        assert_eq!(found(&[]), [f.clone()]);
        let _ = std::fs::remove_file(f.join(name));
        link(&if cfg!(windows) { far.clone() } else { far.join("rules.json") }, &f.join(name));
        assert!(found(&[]).is_empty(), "{name}");
        assert_eq!(jj_core::join::more_than_brought(&f).unwrap(), [name]);
        let read = jj_core::join::Decides::read(&f).map(|d| d.digest());
        assert_eq!(read.is_ok(), name == "zincir.jsonl", "{name}");
        assert!(yes(&l, &f, &read.unwrap_or_default(), false).is_err() && whose(&l, &f).is_none());
        std::fs::remove_dir_all(&f).unwrap();
    }
    // a key or a decision that is a link is not read either
    for name in ["kimlik.json", "finality-halt.json"] {
        link(&if cfg!(windows) { far.clone() } else { far.join("rules.json") }, &far.join(name));
        assert!(jj_core::join::Decides::read(&far).map(|d| d.digest()).unwrap_err().contains(name));
        let _ = std::fs::remove_file(far.join(name)).or_else(|_| std::fs::remove_dir(far.join(name)));
    }
}
/// A path in a file that an archive can bring must not make this computer call another one, and to look at a share is such a call
#[test]
fn a_path_from_a_file_leads_to_a_disk_of_this_computer() {
    use jj_core::own_folders::local;
    let d = Dir::new("dc-local");
    let own = std::fs::canonicalize(&d.0).unwrap().to_str().unwrap().trim_start_matches(r"\\?\").to_string();
    assert!(local(Path::new(&own)) && local(&Path::new(&own).join("it's & more")));
    for t in ["", "x", "x/y", "/x\ny", "/x\"y"] { assert!(!local(Path::new(t)), "{t}"); }
    if !cfg!(windows) { return; }
    for t in [r"\\host\share\x", r"//host/share/x", r"\\?\UNC\host\share", r"\\?\C:\x", r"\\.\C:\x", r"\\.\pipe\x", r"\??\C:\x", r"\x", r"C:x", r"C:\", r"C:\x\", r"C:\x\..\y", r"C:\x\.\y", r"C:\x.", r"C:\x ", r"C:/x",
        r"C:\x\\y", r"C:\x:y", r"C:\x*", r#"C:\x" --data "C:\y"#, "C:\\x\ty", "1:\\x", "ü:\\x"] { assert!(!local(Path::new(t)), "{t}"); }
}
#[cfg(windows)]
#[test]
fn nobody_looks_at_a_place_that_is_not_on_this_computer() {
    extern "system" {
        fn CreateNamedPipeW(name: *const u16, open: u32, mode: u32, most: u32, out: u32, into: u32, wait: u32, security: *const u8) -> isize;
        fn ConnectNamedPipe(pipe: isize, overlapped: *const u8) -> i32;
        fn GetLastError() -> u32;
    }
    // a pipe of this computer notices who opens it, by its name on the network too. It does not wait, and says 536 until the first one comes
    let pipe = |n: &str| unsafe { CreateNamedPipeW(format!(r"\\.\pipe\{n}").encode_utf16().chain([0]).collect::<Vec<u16>>().as_ptr(), 3, 1, 8, 512, 512, 0, std::ptr::null()) };
    let opened = |p: isize| unsafe { ConnectNamedPipe(p, std::ptr::null()) != 0 || GetLastError() != 536 };
    let d = Dir::new("dc-pipe");
    let jj = d.0.join("JJ");
    std::fs::create_dir_all(&jj).unwrap();
    for (i, form) in [r"\\localhost\pipe\", r"\\?\UNC\localhost\pipe\", r"\\.\pipe\", r"\\?\pipe\", "//localhost/pipe/"].iter().enumerate() {
        let (name, seen) = (format!("jj-test-{}-{i}", std::process::id()), format!("jj-test-{}-{i}-seen", std::process::id()));
        let (p, q) = (pipe(&name), pipe(&seen));
        assert!(!opened(p) && !opened(q), "{form}");
        std::fs::write(jj.join(ELSEWHERE), json!([format!("{form}{name}")]).to_string()).unwrap();
        // the list of our own is no reason either: a path in it can be old
        let l = d.0.join(format!("{i}.json"));
        std::fs::write(&l, json!({ "x": { "by": "setup", "at": format!("{form}{name}"), "digest": "" } }).to_string()).unwrap();
        assert!(waiting(&jj, &l).is_empty() && nodes(&l).is_empty());
        jj_core::double_click::remember(&jj, &d.0.join("elsewhere")).unwrap();
        assert!(!opened(p), "somebody looked at {form}");
        // the trial itself: a look is noticed
        let _ = std::fs::canonicalize(format!("{form}{seen}"));
        assert!(opened(q), "{form}");
    }
}
/// The rules come from a peer while the node starts, and in that moment somebody else writes into the folder: the start must not make that ours
#[test]
fn a_start_notes_only_what_it_read_and_wrote_itself() {
    use std::io::{Read, Write as _};
    let d = Dir::new("dc-start");
    let state = d.0.join("state");
    let l = state.join(if cfg!(windows) { "JJ" } else { "jj" }).join("folders.json");
    let rules = rules_of("start-1");
    for by_another in [false, true] {
        let f = d.0.join(format!("zincir-{by_another}"));
        std::fs::create_dir_all(&f).unwrap();
        let port = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap().local_addr().unwrap().port();
        Record { node: vec![("port".into(), port.to_string())], ..Default::default() }.save(&f).unwrap();
        jj_core::own_folders::made(&l, &f).unwrap();
        let peer = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let url = format!("http://{}", peer.local_addr().unwrap());
        let (dir, text, other) = (f.clone(), jj_core::rules::canonical(&rules), address());
        std::thread::spawn(move || for mut s in peer.incoming().flatten() {
            let mut b = [0u8; 4096];
            let n = s.read(&mut b).unwrap_or(0);
            let asked = String::from_utf8_lossy(&b[..n]).starts_with("GET /rules");
            if asked && by_another { Record::keep(&dir, &[("reward", &other)]).unwrap(); }
            let a = if asked { text.clone() } else { "null".into() };
            let _ = s.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{a}", a.len()).as_bytes());
        });
        let p = Running(std::process::Command::new(env!("CARGO_BIN_EXE_jjnet")).args(["node", "--mine", "0", "--discovery", "0", "--rules-hash", &jj_core::rules::hash(&rules), "--peers", &url, "--data"]).arg(&f)
            .env("LOCALAPPDATA", &state).env("XDG_STATE_HOME", &state).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).spawn().unwrap());
        let until = std::time::Instant::now() + std::time::Duration::from_secs(60);
        while jj_core::client::get_json(&format!("http://127.0.0.1:{port}/status")).is_none() { assert!(std::time::Instant::now() < until, "the node does not answer"); std::thread::sleep(std::time::Duration::from_millis(100)); }
        assert!(f.join("rules.json").exists() && f.join("kimlik.json").exists());
        assert_eq!(whose(&l, &f), if by_another { None } else { Some(Whose::Setup) });
        drop(p);
    }
}
/// `--check-entry 1` is for a folder whose user was asked, so it starts only one that is as it was then, whoever starts it
#[test]
fn with_the_checks_a_node_starts_only_in_a_folder_as_it_was_shown() {
    let d = Dir::new("dc-refuse");
    let state = d.0.join("state");
    let l = state.join(if cfg!(windows) { "JJ" } else { "jj" }).join("folders.json");
    let f = d.0.join("zincir-9");
    let port = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap().local_addr().unwrap().port();
    made(&f, "refuse-1", port);
    let refused = |what: &str| {
        let o = ends(std::process::Command::new(env!("CARGO_BIN_EXE_jjnet")).args(["node", "--check-entry", "1", "--mine", "0", "--data"]).arg(&f).env("LOCALAPPDATA", &state).env("XDG_STATE_HOME", &state));
        assert!(o.status.code() == Some(3) && String::from_utf8_lossy(&o.stdout).contains("FOLDER CHANGED") && !f.join("kimlik.json").exists(), "{what}: {}", String::from_utf8_lossy(&o.stdout));
    };
    refused("nobody was asked");
    yes(&l, &f, &digest(&f), false).unwrap();
    Record::keep(&f, &[("reward", &address())]).unwrap();
    refused("another reward since then");
}
/// Runs a program that should end by itself. One that is still there after 60 seconds, such as a node that should have refused, is ended, and the test fails
fn ends(c: &mut std::process::Command) -> std::process::Output {
    use std::process::Stdio;
    let mut p = c.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
    let t = std::time::Instant::now();
    while p.try_wait().unwrap().is_none() {
        if t.elapsed() > std::time::Duration::from_secs(60) {
            let _ = p.kill();
            let o = p.wait_with_output().unwrap();
            panic!("still running after 60 s: {}", String::from_utf8_lossy(&o.stdout));
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    p.wait_with_output().unwrap()
}
/// ends with the test, also with one that fails
struct Running(std::process::Child);
impl Drop for Running { fn drop(&mut self) { let _ = self.0.kill(); let _ = self.0.wait(); } }
/// The node itself writes its key, its rules and the switch of its mining into the folder: it stays what it was. And a folder from before there was a list starts after a yes with the chain it has
#[test]
fn the_nodes_own_writes_are_no_change_by_another_hand() {
    let d = Dir::new("dc-writes");
    let state = d.0.join("state");
    let l = state.join(if cfg!(windows) { "JJ" } else { "jj" }).join("folders.json");
    let start = |f: &Path, port: u16, more: &[&str]| {
        let log = std::fs::File::create(d.0.join("log.txt")).unwrap();
        let p = Running(std::process::Command::new(env!("CARGO_BIN_EXE_jjnet")).args(["node", "--data"]).arg(f).args(["--port", &port.to_string()]).args(more)
            .env("LOCALAPPDATA", &state).env("XDG_STATE_HOME", &state).stdout(log).stderr(std::process::Stdio::null()).spawn().unwrap());
        let until = std::time::Instant::now() + std::time::Duration::from_secs(60);
        while jj_core::client::get_json(&format!("http://127.0.0.1:{port}/status")).is_none() {
            assert!(std::time::Instant::now() < until, "the node does not answer: {}", std::fs::read_to_string(d.0.join("log.txt")).unwrap_or_default());
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        p
    };
    let port = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap().local_addr().unwrap().port();
    let height = || jj_core::client::get_json(&format!("http://127.0.0.1:{port}/status")).and_then(|s| s["yukseklik"].as_i64()).unwrap_or(-1);
    let stop = |f: &Path, mut p: Running| { jj_core::stop::stop(&[("data".to_string(), f.to_string_lossy().into_owned()), ("port".into(), port.to_string())].into()).unwrap(); p.0.wait().unwrap(); };
    let f = d.0.join("zincir");
    std::fs::create_dir_all(&f).unwrap();
    Record { node: vec![("port".into(), port.to_string()), ("mine".into(), "1".into()), ("network".into(), "own-writes-1".into()), ("block-time".into(), "200".into())], ..Default::default() }.save(&f).unwrap();
    jj_core::own_folders::made(&l, &f).unwrap();
    let first = digest(&f);
    let p = start(&f, port, &["--difficulty", "1"]);
    assert_eq!(whose(&l, &f), Some(Whose::Setup), "its key and its rules are new");
    assert_ne!(digest(&f), first);
    while height() < 3 { std::thread::sleep(std::time::Duration::from_millis(100)); }
    let key = std::fs::read_to_string(f.join("kapi-anahtari.txt")).unwrap();
    let body = json!({ "anahtar": key.trim(), "on": false, "reward": address() }).to_string();
    let answer = jj_core::client::request("POST", &format!("http://127.0.0.1:{port}/mine"), Some(&body), 5000);
    assert!(matches!(answer, Some((200, _))), "{answer:?}");
    assert_eq!(whose(&l, &f), Some(Whose::Setup), "mining was switched in the picture");
    // another hand has changed it while the node runs: the next switch does not make it ours again
    Record::keep(&f, &[("peers", "http://127.0.0.1:4")]).unwrap();
    assert!(matches!(jj_core::client::request("POST", &format!("http://127.0.0.1:{port}/mine"), Some(&body), 5000), Some((200, _))));
    assert_eq!(whose(&l, &f), None);
    let reached = height();
    stop(&f, p);
    // as if from before there was a list: a yes, a start with the checks, and the whole chain is there
    std::fs::remove_file(&l).unwrap();
    yes(&l, &f, &digest(&f), true).unwrap();
    let p = start(&f, port, &["--check-entry", "1", "--mine", "0"]);
    assert!(height() >= reached && reached >= 3, "{} {reached}", height());
    assert_eq!(whose(&l, &f), Some(Whose::Asked));
    stop(&f, p);
}
#[test]
fn the_window_says_that_the_node_runs() {
    let line = running(&json!({ "yukseklik": 3104, "testNetwork": jj_core::join::TEST_NETWORK }));
    for x in ["Your node runs, block 3104.", "coins have no value", "To stop it, close this window.", "Düğümün çalışıyor, blok 3104.", "paraların değeri yok", "Durdurmak için"] { assert!(line.contains(x), "{line}"); }
    assert!(!running(&json!({ "yukseklik": 1 })).contains("value"));
}
