//! Test tool for the name bridge (not part of the node).
//!   bridge-tool selftest                              checks keccak, ENS namehash and signature recovery against known example values
//!   bridge-tool gen                                   random Ethereum key for testing: "secret address"
//!   bridge-tool sign <secret> <name> <jj1> <time>     prints a binding record (JSON)
//!   bridge-tool node <name>                           ENS namehash
//!   bridge-tool label <label>                         keccak of one label (base registrar token id)
//!   bridge-tool unsign <secret> <name> <time>         prints a signed tombstone of the name's owner (JSON); unsign-sol: Solana key
//!   bridge-tool read <rpc url> <name>                 reads a .eth name's address from Ethereum (read only; several URLs comma-separated: majority)
use jj_core::services::random32;
use jj_core::bridge::{unbind_text, endpoints, b58_decode, b58_encode, sol_address, sol_sig_valid, sol_sign, sol_name_account, is_sol_name, sol_owner, bind_text, base_address, is_base_name, ens_address, ens_namehash, eth_address, eth_sign, eth_signer, is_eth_name, kaia_address, is_kaia_name, keccak, is_bridge_name, is_ud_name, ud_owner};
use serde_json::json;

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let p = |i: usize| a.get(i).map(|s| s.as_str()).unwrap_or("");
    match p(1) {
        "selftest" => {
            let (mut ok_, mut remaining) = (0, 0);
            let mut check = |name: &str, k: bool| { if k { ok_ += 1; println!("  ok     {}", name); } else { remaining += 1; println!("  FAIL   {}", name); } };
            check("keccak256 of empty input (known value)", hex::encode(keccak(b"")) == "c5d2460186f7233c927e7db2dcc703c0e500b653ca82273b7bfad8045d85a470");
            check("ENS namehash: eth (EIP-137 example)", hex::encode(ens_namehash("eth")) == "93cdeb708b7545dc668eb9280176169d1c33cfd8ed6f04690a0bcc88a93fc4ae");
            check("ENS namehash: foo.eth (EIP-137 example)", hex::encode(ens_namehash("foo.eth")) == "de9b09fd7c5f901e23a3f19fecc54828e9c848539801e86591bd9801b019f84f");
            // example from the web3.js docs: key 0x4c08...2318, message "Some data"
            let (secret, address) = ("4c0883a69102937d6231471b5dbb6204fe5129617082792ae468d01a3f362318", "0x2c7536e3605d9c16a7a3d7b1898e529396a65c23");
            let sig = "0xb91467e570a6466aa9e9876cbcd013baba02900b8979d43fe208a4a4f339f5fd6007e74cd82e037b800186422fc2da167c747ef045e5d18a5f5d4300f8e1a0291c";
            check("Ethereum address from secret key (web3.js docs example)", eth_address(secret).as_deref() == Some(address));
            check("known signature recovers the signer address (web3.js docs example)", eth_signer("Some data", sig).as_deref() == Some(address));
            check("our own signature equals the known signature", eth_sign(secret, "Some data").as_deref() == Some(sig));
            check("changed message recovers a different address", eth_signer("Some datb", sig).as_deref() != Some(address));
            // examples from the UD docs (docs.unstoppabledomains.com, namehashing and uns-architecture-overview pages)
            check("UD namehash: example.crypto (UD docs example)", hex::encode(ens_namehash("example.crypto")) == "d584c5509c6788ad9d9491be8ba8b4422d05caf62674a98fbf8a9988eeadfb7e");
            check("UD namehash: a.b.c.crypto and example.wallet (UD docs examples)", hex::encode(ens_namehash("a.b.c.crypto")) == "353ea3e0449067382e0ea7934767470170dcfa9c49b1be0fe708adc4b1f9cf13" && hex::encode(ens_namehash("example.wallet")) == "bb71ef26b78e4f38d71c609a577bf259ee5dfd9bd242928598f094c4ad1ebe70");
            check("name rule: UD name accepted, reserved suffixes and bad format rejected", is_ud_name("example.polygon") && is_ud_name("a.b.crypto") && !is_ud_name("example.eth") && !is_ud_name("alice.jj") && !is_ud_name("example.sol") && !is_ud_name("Example.polygon") && !is_ud_name("polygon") && !is_ud_name("a..x"));
            check("name rule: .base.eth goes only to the Base reader, .kaia only to the Kaia reader", is_base_name("example.base.eth") && !is_eth_name("example.base.eth") && !is_ud_name("example.base.eth") && !is_base_name("base.eth") && !is_base_name("example.eth") && is_kaia_name("example.kaia") && !is_ud_name("example.kaia") && !is_ud_name("example.klay"));
            check("name rule: .klay spelling rejected (single spelling .kaia), bad format rejected", !is_bridge_name("example.klay") && !is_kaia_name("Example.kaia") && !is_kaia_name("kaia") && !is_base_name("a..base.eth") && is_bridge_name("example.kaia") && is_bridge_name("example.base.eth"));
            // Solana: address encoding (base58), name account (SNS docs example), signature
            check("base58: 32 zero bytes = system program address; encode-decode round trip", b58_encode(&[0u8; 32]) == "11111111111111111111111111111111" && b58_decode("namesLPneVptA9Z5rqUDD9tMTWEJwofgaYwp8cawRkX").map(|b| b.len() == 32 && b58_encode(&b) == "namesLPneVptA9Z5rqUDD9tMTWEJwofgaYwp8cawRkX").unwrap_or(false) && b58_decode("0OIl").is_none());
            check("SNS name account: bonfida.sol (SNS docs example)", sol_name_account("bonfida.sol").as_deref() == Some("Crf8hzfthWGbGbLTVCiqRqV5MVnbpHB1L9KQMd6gsinb"));
            let sol_secret = "9d61b19deffd5a60ba844af492ec2cc44449c5697b326919703bac031cae7f60";      // RFC 8032 example key
            let (sol_addr, sol_sig) = (sol_address(sol_secret).unwrap_or_default(), sol_sign(sol_secret, "JJ baglama").unwrap_or_default());
            check("ed25519: public key of the RFC 8032 example key", b58_decode(&sol_addr).map(hex::encode).as_deref() == Some("d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a"));
            check("Solana signature: valid signature passes; changed message, other address, broken signature fail", sol_sig_valid(&sol_addr, "JJ baglama", &sol_sig) && !sol_sig_valid(&sol_addr, "JJ baglamb", &sol_sig) && !sol_sig_valid("11111111111111111111111111111111", "JJ baglama", &sol_sig) && !sol_sig_valid(&sol_addr, "JJ baglama", "00"));
            check("name rule: single-label .sol accepted; subdomain, uppercase and other suffix rejected", is_sol_name("example.sol") && is_bridge_name("example.sol") && !is_sol_name("a.b.sol") && !is_sol_name("Example.sol") && !is_sol_name("sol") && !is_ud_name("example.sol"));
            println!("\n{} ok, {} failed", ok_, remaining);
            std::process::exit(if remaining > 0 { 1 } else { 0 });
        }
        "gen" => { let g = hex::encode(random32()); println!("{} {}", g, eth_address(&g).unwrap_or_default()); }
        "sign" => {
            let time_: i64 = p(5).parse().unwrap_or(0);
            println!("{}", json!({ "isim": p(3), "adres": p(4), "zaman": time_, "imza": eth_sign(p(2), &bind_text(p(3), p(4), time_)).unwrap_or_default() }));
        }
        // unsign <secret> <name> <time>: a signed tombstone of the name's owner (Ethereum-style key), JSON
        "unsign" => {
            let time_: i64 = p(4).parse().unwrap_or(0);
            println!("{}", json!({ "isim": p(3), "zaman": time_, "imza": eth_sign(p(2), &unbind_text(p(3), time_)).unwrap_or_default() }));
        }
        // unsign-sol <secret> <name> <time> [address to write as signer]: the same with a Solana key
        "unsign-sol" => {
            let time_: i64 = p(4).parse().unwrap_or(0);
            let signer = if p(5).is_empty() { sol_address(p(2)).unwrap_or_default() } else { p(5).to_string() };
            println!("{}", json!({ "isim": p(3), "zaman": time_, "imza": sol_sign(p(2), &unbind_text(p(3), time_)).unwrap_or_default(), "imzalayan": signer }));
        }
        "node" => println!("{}", hex::encode(ens_namehash(p(2)))),
        // label <label>: keccak of one label (the token id at an ENS-style base registrar, e.g. for nameExpires)
        "label" => println!("{}", hex::encode(keccak(p(2).as_bytes()))),
        "read" => match ens_address(&endpoints(p(2)), p(3)) { Ok(Some(x)) => println!("{}", x), Ok(None) => println!("none"), Err(n) => { println!("ERROR {}", n); std::process::exit(1); } },
        // read-ud <polygon rpc> <ethereum rpc or -> <name>: reads the owner of an Unstoppable Domains name (read only)
        "read-ud" => {
            if !is_ud_name(p(4)) { println!("ERROR name"); std::process::exit(1); }
            match ud_owner(&endpoints(p(2)), &endpoints(p(3)), p(4)) { Ok(Some(x)) => println!("{}", x), Ok(None) => println!("none"), Err(n) => { println!("ERROR {}", n); std::process::exit(1); } }
        }
        // read-base <base rpc> <name> · read-kaia <kaia rpc> <name>: reads the address the name points to from that network (read only)
        "read-base" | "read-kaia" => {
            let (valid, result) = if p(1) == "read-base" { (is_base_name(p(3)), base_address(&endpoints(p(2)), p(3))) } else { (is_kaia_name(p(3)), kaia_address(&endpoints(p(2)), p(3))) };
            if !valid { println!("ERROR name"); std::process::exit(1); }
            match result { Ok(Some(x)) => println!("{}", x), Ok(None) => println!("none"), Err(n) => { println!("ERROR {}", n); std::process::exit(1); } }
        }
        // Solana (.sol): gen-sol · sign-sol <secret> <name> <jj1> <time> [address to write as signer] · sol-account <name> · read-sol <rpc> <name> · b58-hex <address>
        "gen-sol" => { let g = hex::encode(random32()); println!("{} {}", g, sol_address(&g).unwrap_or_default()); }
        "sign-sol" => {
            let time_: i64 = p(5).parse().unwrap_or(0);
            let signer = if p(6).is_empty() { sol_address(p(2)).unwrap_or_default() } else { p(6).to_string() };
            println!("{}", json!({ "isim": p(3), "adres": p(4), "zaman": time_, "imza": sol_sign(p(2), &bind_text(p(3), p(4), time_)).unwrap_or_default(), "imzalayan": signer }));
        }
        "sol-account" => println!("{}", sol_name_account(p(2)).unwrap_or_else(|| "ERROR name".into())),
        "b58-hex" => println!("{}", b58_decode(p(2)).map(hex::encode).unwrap_or_else(|| "ERROR".into())),
        "read-sol" => {
            if !is_sol_name(p(3)) { println!("ERROR name"); std::process::exit(1); }
            match sol_owner(&endpoints(p(2)), p(3)) { Ok(Some(x)) => println!("{}", x), Ok(None) => println!("none"), Err(n) => { println!("ERROR {}", n); std::process::exit(1); } }
        }
        _ => eprintln!("usage: bridge-tool selftest | gen | sign <secret> <name> <jj1> <time> | node <name> | label <label> | unsign <secret> <name> <time> | unsign-sol <secret> <name> <time> | read <rpc> <name> | read-ud <polygon rpc> <eth rpc|-> <name> | read-base <rpc> <name> | read-kaia <rpc> <name> | gen-sol | sign-sol <secret> <name> <jj1> <time> | sol-account <name> | read-sol <rpc> <name>"),
    }
}
