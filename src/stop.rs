//! `jjnet stop`: a command beside the node, not a part of it. It talks to the node on this computer like the wallet does.
use serde_json::json;
use std::collections::HashMap;
use std::net::TcpStream;
use std::time::Duration;

/// `jjnet stop --data <folder>`: ends the node that runs in this folder. The key in the folder is new at every start, so no other node takes the request.
pub fn stop(o: &HashMap<String, String>) -> Result<String, String> {
    let dir = o.get("data").map(std::path::Path::new).ok_or("usage: jjnet stop --data <folder of the node> [--port <port>]   (a node started by `jjnet supervisor`: jjnet supervisor stop)")?;
    let kept = crate::join::Record::load(dir)?.and_then(|r| r.node.into_iter().find(|x| x.0 == "port").map(|x| x.1));
    let port: u16 = o.get("port").cloned().or(kept).map_or(Ok(7801), |p| p.parse()).map_err(|_| "--port needs a number")?;
    let key = std::fs::read_to_string(dir.join("kapi-anahtari.txt")).map_err(|_| format!("no node has run in {}", dir.display()))?;
    let at = format!("http://127.0.0.1:{}", port);
    match crate::client::request("POST", &format!("{}/stop", at), Some(&json!({ "anahtar": key.trim() }).to_string()), 60000) {
        Some((200, _)) => {}
        Some((403, _)) => return Err(format!("the node on port {} does not run in {}; it was not stopped", port, dir.display())),
        Some(_) => return Err(format!("the node on port {} does not know this request (older than this program); it was not stopped", port)),
        None => return Err(format!("no node answers on port {}", port)),
    }
    for _ in 0..150 { if TcpStream::connect(("127.0.0.1", port)).is_err() { return Ok("the node has stopped".into()); } std::thread::sleep(Duration::from_millis(100)); }
    Err("the node took the request but still runs".into())
}
