//! Small HTTP client for talking to a node (used by the wallet; http:// only).
use serde_json::Value;
use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::time::Duration;

/// Sends a request to `http://host:port/path`; returns (status code, body). None if the node cannot be reached.
pub fn request(method: &str, url: &str, body: Option<&str>, duration_ms: u64) -> Option<(u16, Vec<u8>)> {
    let remaining = url.strip_prefix("http://")?;
    let (server, path_) = match remaining.find('/') { Some(i) => (&remaining[..i], &remaining[i..]), None => (remaining, "/") };
    let duration = Duration::from_millis(duration_ms);
    let mut b = TcpStream::connect_timeout(&server.to_socket_addrs().ok()?.next()?, duration).ok()?;
    b.set_read_timeout(Some(duration)).ok()?;
    b.set_write_timeout(Some(duration)).ok()?;
    let g = body.unwrap_or("");
    b.write_all(format!("{} {} HTTP/1.0\r\nHost: {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}", method, path_, server, g.len(), g).as_bytes()).ok()?;
    let mut response = Vec::new();
    b.read_to_end(&mut response).ok()?;
    let separator = response.windows(4).position(|w| w == b"\r\n\r\n")?;
    let code_: u16 = String::from_utf8_lossy(&response[..separator]).split_whitespace().nth(1)?.parse().ok()?;
    Some((code_, response[separator + 4..].to_vec()))
}
/// GET; None if the status is not 2xx or the body is not JSON
pub fn get_json(url: &str) -> Option<Value> {
    let (code_, body) = request("GET", url, None, 5000)?;
    if (200..300).contains(&code_) { serde_json::from_slice(&body).ok() } else { None }
}
/// POST; the response's JSON body (whatever the status), None if the node cannot be reached
pub fn send_to(url: &str, body: &Value) -> Option<Value> {
    serde_json::from_slice(&request("POST", url, Some(&body.to_string()), 60000)?.1).ok()
}
