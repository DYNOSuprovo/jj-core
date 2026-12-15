// Node-to-node transport parsers (src/p2p.rs): frame splitting, the responder's handshake on arbitrary bytes, the binding check
// and the upgrade answer classifier. Invariants: no panic; parse_frames never returns a frame over its limit and its frames
// re-encode to exactly the input; a handshake on random bytes never completes (no binding can verify).
#![no_main]
use jj_core::p2p::{self, Local};
use jj_core::services::Identity;
use libfuzzer_sys::fuzz_target;
use std::io::{Cursor, Read, Write};
use std::sync::OnceLock;

struct Rw(Cursor<Vec<u8>>, Vec<u8>);
impl Read for Rw { fn read(&mut self, b: &mut [u8]) -> std::io::Result<usize> { self.0.read(b) } }
impl Write for Rw { fn write(&mut self, b: &[u8]) -> std::io::Result<usize> { self.1.extend_from_slice(b); Ok(b.len()) } fn flush(&mut self) -> std::io::Result<()> { Ok(()) } }

fn local() -> &'static Local { static L: OnceLock<Local> = OnceLock::new(); L.get_or_init(|| Local::new(&Identity::new_(), [7; 32], "0")) }

fuzz_target!(|data: &[u8]| {
    for max in [p2p::MAX_FRAME, p2p::HANDSHAKE_MAX_MSG, 16] {
        if let Ok(frames) = p2p::parse_frames(data, max) {
            let mut again = Vec::new();
            for f in &frames { assert!(f.len() <= max); p2p::write_frame(&mut again, f).unwrap(); }
            assert_eq!(again, data);
        }
    }
    assert!(p2p::respond(&mut Rw(Cursor::new(data.to_vec()), Vec::new()), local()).is_err());
    let _ = p2p::check_binding(data, "0", &[9; 32]);
    let _ = p2p::classify_upgrade_answer(&String::from_utf8_lossy(data));
});
