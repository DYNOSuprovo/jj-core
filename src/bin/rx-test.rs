//! Test of the RandomX bindings: compares ALL official sample values from the library's own test file (src/tests/tests.cpp, "Hash test" a-f)
//! in three different execution modes, then measures single-core speed in light mode.
//! Usage: rx-test [seconds=5]
use jj_core::randomx::{recommended_flags, Light, FLAG_HARD_AES, FLAG_JIT, FLAG_V2};
use std::time::Instant;

const SECONDS_PER_DAY: &str = "sed do eiusmod tempor incididunt ut labore et dolore magna aliqua";
const E_INPUT: &str = "0b0b98bea7e805e0010a2126d287a2a0cc833d312cb786385a7c2f9de69d25537f584a9bc9977b00000000666fd8753bf61a8631f12984e3fd44f4014eca629276817b56f32e9b68bd82f416";
const F_KEY: &str = "7797373ea4633194640bf8d8c3b66724d6aa7bd2dc20e009df2f8f1710abe8";
const F_INPUT: &str = "1010e1eaf8cf067b37b5f0ee031ab23ed1755e090a3af4415830145853e2be3e1f6821fed84dae58d00e00da5214d6c1f2d0622e0abd51f9373d04e0b0f8e6d6514d90689721c4aac5a9bb0d";

struct Sample { name: &'static str, key: Vec<u8>, input: Vec<u8>, v1: &'static str, v2: Option<&'static str> }

fn main() {
    let duration: u64 = std::env::args().nth(1).and_then(|x| x.parse().ok()).unwrap_or(5);
    let b = recommended_flags();
    println!("CPU flags: {} (hardware AES {}, JIT {})", b, if b & FLAG_HARD_AES != 0 { "yes" } else { "no" }, if b & FLAG_JIT != 0 { "yes" } else { "no" });
    let m = |s: &str| s.as_bytes().to_vec();
    let samples = vec![
        Sample { name: "a", key: m("test key 000"), input: m("This is a test"), v1: "639183aae1bf4c9a35884cb46b09cad9175f04efd7684e7262a0ac1c2f0b4e3f", v2: Some("22ec6b861b3eb23686b2efbad69513c967ecfce80983df66c9c5b4fbfb4cdb6f") },
        Sample { name: "b", key: m("test key 000"), input: m("Lorem ipsum dolor sit amet"), v1: "300a0adb47603dedb42228ccb2b211104f4da45af709cd7547cd049e9489c969", v2: Some("9e2c772c12fd48f93c14c97fdc89d556264d9100597023f44d9163e279012ecf") },
        Sample { name: "c", key: m("test key 000"), input: m(SECONDS_PER_DAY), v1: "c36d4ed4191e617309867ed66a443be4075014e2b061bcdaf9ce7b721d2b77a8", v2: Some("4d6b063a1a603751d525f18a171336a4002f2f06df6c17e4b25fe17e17796e42") },
        Sample { name: "d", key: m("test key 001"), input: m(SECONDS_PER_DAY), v1: "e9ff4503201c0c2cca26d285c93ae883f9b1d30c9eb240b820756f2d5a7905fc", v2: Some("97024134686ce27d362ea8d86d8ef16483ac272abdabd46ef13359400777fe5e") },
        Sample { name: "e", key: m("test key 001"), input: hex::decode(E_INPUT).unwrap(), v1: "c56414121acda1713c2f2a819d8ae38aed7c80c35c2a769298d34f03833cd5f1", v2: Some("c8e92c5f7c1946fecf06bc382b92e3111da38ee3e6a5ad90704e1a9d8aaf6e76") },
        Sample { name: "f", key: hex::decode(F_KEY).unwrap(), input: hex::decode(F_INPUT).unwrap(), v1: "78af2a1864c42abce36d2e8983e13df99b2af0ce1362999af09fab004d4435a8", v2: None },
    ];
    let formats = [("compiled (JIT), hardware AES", b), ("interpreter, hardware AES", b & !FLAG_JIT), ("interpreter, portable (no acceleration)", 0)];
    let (mut ok_, mut remaining) = (0, 0);
    for (name, flag_) in formats {
        for v2 in [false, true] {
            let mut line_ = String::new();
            let mut last_key: Option<(Vec<u8>, Light)> = None;
            for o in &samples {
                let expected = match if v2 { o.v2 } else { Some(o.v1) } { Some(x) => x, None => continue };
                if last_key.as_ref().map(|(a, _)| a != &o.key).unwrap_or(true) {
                    drop(last_key.take());       // release the old one first: two caches must not sit in memory at once
                    last_key = Some((o.key.clone(), Light::flagged(&o.key, flag_ | if v2 { FLAG_V2 } else { 0 }).expect("could not build machine")));
                }
                let found = hex::encode(last_key.as_mut().unwrap().1.hash_(&o.input));
                if found == expected { ok_ += 1; line_.push_str(&format!(" {}", o.name)); } else { remaining += 1; line_.push_str(&format!(" {}:FAIL", o.name)); println!("    FAIL {} {}: expected {} got {}", name, o.name, expected, found); }
            }
            println!("  RandomX {}  {:<44} samples:{}", if v2 { "v2" } else { "v1" }, name, line_);
        }
    }
    println!("\n{} ok, {} failed", ok_, remaining);
    if duration > 0 {
        for v2 in [false, true] {
            let t0 = Instant::now();
            let mut machine_ = Light::new_(b"jj speed test", v2).expect("could not build machine");
            let setup = t0.elapsed().as_millis();
            let (t1, mut n) = (Instant::now(), 0u64);
            while t1.elapsed().as_secs() < duration { machine_.hash_(format!("jj speed test {}", n).as_bytes()); n += 1; }
            println!("  speed {}: light mode, single core {:.1} hashes per second, setup {} ms", if v2 { "v2" } else { "v1" }, n as f64 / t1.elapsed().as_secs_f64(), setup);
        }
    }
    std::process::exit(if remaining > 0 { 1 } else { 0 });
}
