//! Measures how many block attempts per second the Rust core makes with the current rule (SHA-256). Usage: mine-bench [seconds=5]
use jj_core::chain::{find_work, Config, Chain};
use std::time::Instant;

fn main() {
    let duration: u64 = std::env::args().nth(1).and_then(|x| x.parse().ok()).unwrap_or(5);
    let z = Chain::new_(Config { difficulty: 16, ..Default::default() });
    let (mut b, _) = z.candidate("302a300506032b65700321000000000000000000000000000000000000000000000000000000000000000000", 50, 0);
    let (t0, mut n) = (Instant::now(), 0u64);
    while t0.elapsed().as_secs() < duration { find_work(&mut b, None, 255, n, 200_000); n += 200_000; }       // 255 bits: never found, only the speed is measured
    println!("single core: {:.0} attempts per second", n as f64 / t0.elapsed().as_secs_f64());
}
