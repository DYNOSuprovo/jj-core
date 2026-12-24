//! JJ NETWORK: one program. The node and the wallet are both inside it.
//!   jjnet node --port 7801 --data <folder> --peers ...     runs the node (options: top of src/node.rs)
//!   jjnet setup                                            asks which network and which folder, in a browser or (--terminal) here, and starts the node
//!                                                          (also what `jjnet` alone does at a terminal, on a computer without a JJ folder; src/setup.rs)
//!   jjnet picture                                          the desktop program (Windows; also what a double-click opens; picture/)
//!   jjnet stop --data <folder>                             ends the node that runs in this folder
//!   jjnet mine                                             starts a mining node paying the keystore's address (no password needed)
//!   jjnet supervisor [status|stop|backup]                  keeps the network running: starts the node and the other jobs, restarts what stops
//!   jjnet repair-chain --data <folder>                     after "CHAIN FILE DAMAGED": keeps the part before the damage (src/chain_file.rs)
//!   jjnet prober --nodes ... --key <file>                  sends probe jobs to nodes, writes the results to the chain
//!   jjnet --version                                        program version and the commit it was built from
//!   jjnet create | address | balance | send | name-register | msg-send | msg-read | mail-send | mail-read | site-publish | ...
//!                                                          wallet commands (list: top of src/wallet_cli.rs)
fn main() {
    jj_core::services::system_libraries_only();
    let a: Vec<String> = std::env::args().skip(1).collect();
    // the picture (Windows): `jjnet picture`, or a double-click
    #[cfg(jj_picture)]
    {
        if a.first().map(|x| x == "picture").unwrap_or(false) { jj_core::picture::run(); }
        if a.is_empty() && std::env::var_os("JJ_INPUT").is_none() && (jj_core::own_console::without_console() || jj_core::own_console::double_clicked()) { jj_core::picture::open(); }
        jj_core::own_console::open_if_none();
    }
    jj_core::own_console::keep_panics_readable();
    if a.first().map(|x| x == "node").unwrap_or(false) {
        jj_core::node::run(jj_core::node::options(a[1..].to_vec()));
        return;
    }
    if a.first().map(|x| x == "prober").unwrap_or(false) {          // sends probe jobs to nodes (top of src/prober.rs)
        jj_core::prober::run(jj_core::node::options(a[1..].to_vec()));
        return;
    }
    if a.first().map(|x| x == "repair-chain").unwrap_or(false) {
        let o = jj_core::node::options(a[1..].to_vec());
        let Some(d) = o.get("data") else { eprintln!("usage: jjnet repair-chain --data <folder of the node>   (stop the node first)"); std::process::exit(2) };
        match jj_core::chain_file::recover(&std::path::Path::new(d).join("zincir.jsonl")) { Ok(t) => println!("{}", t), Err(e) => { eprintln!("ERROR: {}", e); std::process::exit(1) } }
        return;
    }
    if a.first().map(|x| x == "stop").unwrap_or(false) {
        match jj_core::stop::stop(&jj_core::node::options(a[1..].to_vec())) { Ok(t) => println!("{}", t), Err(e) => { eprintln!("ERROR: {}", e); std::process::exit(1) } }
        return;
    }
    if a.first().map(|x| x == "supervisor").unwrap_or(false) {             // keeps the network running: jjnet supervisor [status|stop|backup] (top of src/supervisor.rs)
        jj_core::supervisor::run(a[1..].to_vec());
        return;
    }
    if a.first().map(|x| x == "--version" || x == "-V" || x == "version").unwrap_or(false) { println!("{}", jj_core::version::line()); return; }
    if a.first().map(|x| x == "setup").unwrap_or(false) { jj_core::setup::run(&jj_core::join::Trust::shipped(), &a[1..]); return; }
    // JJ_INPUT=json: command and password are piped in as one record (the desktop app calls it this way); the command line is empty
    let from_pipe = std::env::var("JJ_INPUT").as_deref() == Ok("json");
    if !from_pipe && a.is_empty() && jj_core::own_console::double_clicked() {          // opens the setup, or brings the node it made back up
        use jj_core::double_click::{decide, nodes, Then};
        let trust = jj_core::join::Trust::shipped();
        // decided first: the lock on the input must be gone when the setup asks in the terminal
        let then = decide(&jj_core::own_folders::list().map(|l| nodes(&l)).unwrap_or_default(), &mut std::io::stdin().lock(), &mut std::io::stdout(), &jj_core::client::get_json);
        match then {
            Then::Setup => jj_core::setup::run(&trust, &[]),
            Then::Start(dir, whose) => {
                jj_core::double_click::announce(&dir);
                let mut o: std::collections::HashMap<String, String> = [("data".to_string(), dir.to_string_lossy().into_owned())].into();
                if whose != jj_core::own_folders::Whose::Setup { o.insert("check-entry".into(), "1".into()); }
                jj_core::node::run_with(o, &trust)
            }
            Then::Nothing => jj_core::own_console::wait(),
        }
        return;
    }
    // somebody was shown what `folder` says and said yes to it: written down, so that the node may be started. A command of its own, so that no option of a reading one can do it
    if a.first().map(|x| x == "folder-yes").unwrap_or(false) {
        let (d, shown, own) = match &a[1..] { [d, s] => (d, s, false), [d, s, o] if o == "own" => (d, s, true), _ => { eprintln!("usage: jjnet folder-yes <folder of a node> <digest that jjnet folder gave> [own]\n  own: the folder holds a whole node with its own files, and it is your own node"); std::process::exit(2) } };
        let noted = jj_core::own_folders::list().ok_or("there is no place for the list of folders".to_string()).and_then(|l| jj_core::own_folders::yes(&l, std::path::Path::new(d), shown, own).map_err(|e| e.to_string()));
        if let Err(e) = noted { eprintln!("ERROR: {}", e); std::process::exit(1) }
        return;
    }
    if a.first().map(|x| x == "folder").unwrap_or(false) {                 // what the node in a folder will do and whose folder it is, as one line of JSON; starts nothing
        let o = jj_core::node::options(a[1..].to_vec());
        let Some(d) = o.get("data") else { eprintln!("usage: jjnet folder --data <folder of a node>"); std::process::exit(2) };
        let d = std::path::Path::new(d);
        match jj_core::join::describe(d, &jj_core::join::Trust::shipped()) {
            Ok(mut v) => { v["whose"] = serde_json::json!(jj_core::own_folders::noted(d).map(|w| w.word())); v["known"] = serde_json::json!(jj_core::own_folders::known(d)); println!("{}", v) } Err(e) => { eprintln!("ERROR: {}", e); std::process::exit(1) }
        }
        return;
    }
    if !from_pipe && a.is_empty() && jj_core::setup::first_run() { jj_core::setup::run(&jj_core::join::Trust::shipped(), &[]); return; }
    if !from_pipe && (a.is_empty() || a[0] == "help" || a[0] == "--help") {
        println!("JJ network\n  jjnet setup                     asks which network and folder, and starts a node (--terminal: without a browser)\n  jjnet node [options]            runs the node\n  jjnet stop --data <dir>         ends the node that runs in this folder\n  jjnet mine                      starts a mining node paying the keystore's address\n  jjnet repair-chain --data <dir> repairs a damaged chain file (stop the node first)\n  jjnet create                    new keystore: asks for a password, shows the 24 words once\n  jjnet restore [--file path]     rebuilds the keystore from the 24 words\n  jjnet address [account]         prints the JJ address (no password needed)\n  jjnet mnemonic                  shows the 24 words again (asks for the password)\n  jjnet balance                   balances of the accounts\n  jjnet send <to> <JJ>            sends JJ (to: jj1 address, .jj name or a bound .eth name)\n  jjnet name-register <name>      registers a .jj name · names · name-transfer <name> <to>\n  jjnet bond --identity <kimlik.json>     locks the finality bond of a node's identity · unbond --identity <kimlik.json>\n  jjnet msg-send <to> \"message\" · msg-read\n  jjnet mail-send <to> \"subject\" \"text\" · mail-read · mailbox-open\n  jjnet site-publish <folder> · page-write \"title\" \"text\"\n  options: --keystore <file> --node <address> --port <port> --account <no>\n  jjnet --version                 program version and the commit it was built from");
        if a.is_empty() { jj_core::own_console::wait(); }          // by double-click: the help text can be read
        return;
    }
    if let Err(e) = jj_core::wallet_cli::run(a) { eprintln!("ERROR: {}", e); jj_core::own_console::exit(1); }
}
