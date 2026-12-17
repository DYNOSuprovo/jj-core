// Nimiq as the other chain of a swap (src/nimiq.rs): bytes, addresses, locks, and what is believed of a node. The cases follow the tests of Nimiq's
// own node (core-rs-albatross at 7adda3d: primitives/transaction/tests/htlc_contract_verify.rs, transaction-builder/tests/htlc_contract.rs), with their keys.
// Run: cargo test --release --test nimiq_rules          on their test network: see the last test
use ed25519_dalek::{Signature, SigningKey, Verifier};
use jj_core::nimiq::*;
use jj_core::randomx::blake2b256;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::cell::RefCell;

fn key(hex_: &str) -> SigningKey { SigningKey::from_bytes(&hex::decode(hex_).unwrap().try_into().unwrap()) }
/// the two keys of their tests
fn sender() -> SigningKey { key("9d5bd02379e7e45cf515c788048f5cf3c454ffabd3e83bd1d7667716c325c3c0") }
fn recipient() -> SigningKey { key("bd1cfcd49a81048c8c8d22a25766bd01bfa0f6b2eb0030f65241189393af96a2") }
fn addr(k: &SigningKey) -> Address { address_of(k.verifying_key().as_bytes()) }
const SECRET: [u8; 32] = [1; 32];
fn hash() -> [u8; 32] { Sha256::digest(SECRET).into() }
fn lock() -> Tx { create(&sender(), addr(&recipient()), 1000, hash(), 1_900_000_000_000, 77, TEST) }

#[test]
fn blake2b_is_the_standard_one() {
    // the empty input, from RFC 7693's reference implementation with 32 bytes of output
    assert_eq!(hex::encode(blake2b256(b"")), "0e5751c026e543b2e8ab2eb06099daa1d1e5df47778f7787faab45cdf12fe3a8");
}
#[test]
fn addresses_have_their_check_digits() {
    // policy.rs of the node: "This is the address for the staking contract. Corresponds to 'NQ77 0000 0000 0000 0000 0000 0000 0000 0001'"
    let mut a = [0u8; 20];
    a[19] = 1;
    assert_eq!(write_address(&a), "NQ7700000000000000000000000000000001");
    assert_eq!(read_address("NQ77 0000 0000 0000 0000 0000 0000 0000 0001"), Some(a));
    for k in [sender(), recipient()] {
        let t = write_address(&addr(&k));
        assert_eq!(read_address(&t), Some(addr(&k)));
        // a wrong digit for a digit and a wrong letter for a letter are always noticed; a letter for a digit almost always (it changes two places of
        // the number that is checked), so a program has to show the address once more
        let mut missed = 0;
        for i in 4..t.len() {
            for c in "0123456789ABCDEFGHJKLMNPQRSTUVXY".chars() {
                let mut w: Vec<char> = t.chars().collect();
                let same_kind = w[i].is_ascii_digit() == c.is_ascii_digit();
                if w[i] == c { continue; }
                w[i] = c;
                if read_address(&w.into_iter().collect::<String>()).is_some() { assert!(!same_kind, "{} {}", i, c); missed += 1; }
            }
        }
        assert!(missed <= 15, "{} of 992", missed);
        assert_eq!((read_address(&t.to_lowercase()), read_address(&t[..35]), read_address(&format!("{}0", t))), (None, None, None));
    }
}

/// The first test key of Nimiq's keyguard (nimiq/keyguard at c522920, tests/DummyData.spec.js and tests/lib/Key.spec.js, "can derive addresses (BIP39)"):
/// its 24 words lead to these addresses there. The wallet uses the same derivation at their default path (src/lib/Constants.js).
#[test]
fn the_24_words_lead_to_the_addresses_of_their_keyguard() {
    let words = "exotic discover sport hamster index puppy trip blood illness gadget mass hour tray catch color genre draft merit strong aim yellow system plug year";
    let seed = jj_core::wallet::seed(words, "");
    for (path, address) in [("m", "NQ46 2RM7 QE4T 82KR 61Q9 9B7E R38G LBVM N6KY"), ("m/0'", "NQ70 APBA 9GCC FL44 D82R UJCD DS4B Y824 3LYJ")] {
        assert_eq!(write_address(&addr(&SigningKey::from_bytes(&jj_core::wallet::derive_(&seed, path).unwrap()))), address.replace(' ', ""), "{}", path);
    }
}
/// offsets as in their test: the kind of hash at 40, the number of rounds at 73
#[test]
fn a_lock_has_the_terms_at_the_places_their_node_reads() {
    let t = lock();
    assert_eq!(t.data.len(), 20 * 2 + 1 + 32 + 1 + 8, "the length their node asks for");
    assert_eq!((t.data[40], t.data[73]), (3, 1), "SHA-256, one round");
    assert_eq!((&t.data[..20], &t.data[20..40], &t.data[41..73]), (&addr(&sender())[..], &addr(&recipient())[..], &hash()[..]));
    assert_eq!(t.data[74..], 1_900_000_000_000u64.to_be_bytes());
    assert_eq!((t.recipient, t.flags, t.recipient_type, t.network), (t.creates(), 1, 2, 5));
    let x = Terms::read(&t.data).unwrap();
    assert_eq!((x.sender, x.recipient, x.hash_kind, x.rounds, x.timeout), (addr(&sender()), addr(&recipient()), 3, 1, 1_900_000_000_000));
    for (i, v) in [(40, 200u8), (40, 4)] { let mut d = t.data.clone(); d[i] = v; assert_eq!(Terms::read(&d), None); }
    assert!(Terms::read(&t.data[..81]).is_none() && Terms::read(&[]).is_none());
    // any other term is another lock at another address
    let other = [create(&sender(), addr(&recipient()), 1001, hash(), 1_900_000_000_000, 77, TEST), create(&sender(), addr(&recipient()), 1000, hash(), 1_900_000_000_001, 77, TEST), create(&sender(), addr(&recipient()), 1000, hash(), 1_900_000_000_000, 78, TEST), create(&sender(), addr(&recipient()), 1000, hash(), 1_900_000_000_000, 77, MAIN)];
    for o in &other { assert!(o.recipient != t.recipient && o.hash() != t.hash()); }
}
#[test]
fn the_signatures_cover_the_content_with_the_network() {
    let (t, (s, r)) = (lock(), (sender(), recipient()));
    let of = |proof: &[u8], k: &SigningKey, x: &Tx| { assert_eq!((proof.len(), proof[0], &proof[1..33], proof[33]), (98, 0, &k.verifying_key().as_bytes()[..], 0)); k.verifying_key().verify(&x.content(), &Signature::from_bytes(proof[34..].try_into().unwrap())).is_ok() };
    assert!(of(&t.proof, &s, &t));
    assert!(!of(&t.proof, &s, &Tx { network: 24, ..t.clone() }), "a test transaction is worth nothing on the main network");
    let c = take(&r, t.recipient, 1000, hash(), SECRET, 80, TEST);
    assert_eq!((c.sender, c.sender_type, c.recipient, c.recipient_type, c.value, c.fee, c.flags), (t.recipient, 2, addr(&r), 0, 1000, 0, 0));
    // regular transfer: variant 0, depth 1, SHA-256 and the hash, a secret of 32 bytes, the signature
    assert_eq!((&c.proof[..3], &c.proof[3..35], c.proof[35], &c.proof[36..68]), (&[0u8, 1, 3][..], &hash()[..], 32, &SECRET[..]));
    assert!(of(&c.proof[68..], &r, &c));
    let b = refund(&s, t.recipient, 1000, 90, TEST);
    assert_eq!((b.proof[0], b.recipient), (2, addr(&s)));
    assert!(of(&b.proof[1..], &s, &b));
    // the length fields: 82 and 98 in one byte, 166 in two
    assert_eq!((t.bytes().len(), c.bytes().len()), (1 + 20 + 2 + 20 + 1 + 1 + 82 + 8 + 8 + 4 + 2 + 1 + 98, 1 + 20 + 2 + 20 + 1 + 1 + 8 + 8 + 4 + 2 + 2 + 166));
}
/// These bytes were read by a node of Nimiq's test network (`getRawTransactionInfo`, 17.12.2026): it named the same hash, addresses, terms, proof and size.
#[test]
fn the_bytes_are_the_ones_that_their_node_understood() {
    let l = lock();
    let c = take(&recipient(), l.recipient, 1000, hash(), SECRET, 80, TEST);
    let b = refund(&sender(), l.recipient, 1000, 90, TEST);
    for (t, hash, bytes) in [
        (l, "4803138d5db081b0a7bbc200c5eaf40239e3f841dd3457efc6784b0999dc251f", "01ea8a3e10c51b07d2775994cee069305966a4df380000c19ffd61dda05502ca51e7a4b52d9be1fa9bcd180252ea8a3e10c51b07d2775994cee069305966a4df38117640b8aee20ba1f3cd0285f207a089ef0712b60372cd6e8422c407fb6d098690f1130b7ded7ec2f7f5e1d30bd9d521f01536379301000001ba60d3380000000000000003e800000000000000000000004d05016200e5fa2c7a4186368d28ef4cd1f7f7bbb302d6ab2c244ffa689e0b2a617f10fa1e00769f6ef69b66d21f4897d3088f967694c2cfaa509ca8d88734dfb04e6ee8f0ee5f3ddc1b45eb0903128d23dc9a9fab4ce31355f08199892f61aee6e2ecce8b06"),
        (c, "43c12609eaea5fe854a2cd2ede1cc0aa7cd44e9902a91ce8d787f49463010953", "01c19ffd61dda05502ca51e7a4b52d9be1fa9bcd180200117640b8aee20ba1f3cd0285f207a089ef0712b6000000000000000003e80000000000000000000000500500a60100010372cd6e8422c407fb6d098690f1130b7ded7ec2f7f5e1d30bd9d521f01536379320010101010101010101010101010101010101010101010101010101010101010100188a94c5fec0f29fbb6d051d5b62dd05e0bd8bc2685c441e60b6e7e1680bdc6300caccdb3843d46ee24b7c9cccfa2b69493369ee6be513268ce12ed4d7d9a5f53174e8cb42f49a648d7efc008bc07b8133fe1aca66954579301bbe6a2adad12c02"),
        (b, "3a67d6c3384618dfb47b97797db70cbcd99ee253311b00c17b1ffcab0b05af2e", "01c19ffd61dda05502ca51e7a4b52d9be1fa9bcd180200ea8a3e10c51b07d2775994cee069305966a4df38000000000000000003e800000000000000000000005a0500630200e5fa2c7a4186368d28ef4cd1f7f7bbb302d6ab2c244ffa689e0b2a617f10fa1e00c8db68f1849e0b002eba3cc4d7b924d46636aac91543b492196f26af47023082d338a0af1c6b5f80a3d2e1badd7b4da64e9e1dc4ef5eb550591340b047b1e10d"),
    ] { assert_eq!((t.hash().as_str(), hex::encode(t.bytes()).as_str()), (hash, bytes)); }
}
#[test]
fn the_secret_is_found_in_every_form_that_their_node_accepts() {
    let h = hash();
    let c = take(&recipient(), [9; 20], 1, h, SECRET, 1, TEST);
    assert_eq!(secret_in(&c.proof, &h), Some(SECRET.to_vec()));
    let form = |rounds: u8, hash: &[u8], secret: &[u8]| [&[0, rounds, 3][..], hash, &[secret.len() as u8], secret, &[0; 98]].concat();
    // 64 bytes: JJ takes such a secret too
    let long = [7u8; 64];
    let hl: [u8; 32] = Sha256::digest(long).into();
    assert_eq!(secret_in(&form(1, &hl, &long), &hl), Some(long.to_vec()));
    // shown one round earlier: what opens the JJ lock is the hash before the last
    let two: [u8; 32] = Sha256::digest(h).into();
    assert_eq!(secret_in(&form(2, &two, &SECRET), &two), Some(h.to_vec()));
    assert_eq!((secret_in(&form(1, &h, &[2; 32]), &h), secret_in(&form(0, &h, &h), &h), secret_in(&form(1, &h, &SECRET), &hl)), (None, None, None));
    for bad in [&[][..], &[1], &[2; 99], &c.proof[..50]] { assert_eq!(secret_in(bad, &h), None); }
}

// ---------------------------------------------------------------- a node that says what the test wants
fn as_node(t: &Tx, block: u64) -> Value {
    json!({ "hash": t.hash(), "blockNumber": block, "from": write_address(&t.sender), "fromType": t.sender_type, "to": write_address(&t.recipient), "toType": t.recipient_type, "value": t.value, "fee": t.fee, "senderData": "",
        "recipientData": hex::encode(&t.data), "flags": t.flags, "validityStartHeight": t.start, "proof": hex::encode(&t.proof), "networkId": t.network })
}
struct Fake { network: &'static str, tx: Value, newest: u64, account: Value }
impl Fake {
    fn new(t: &Tx) -> Fake { Fake { network: "TestAlbatross", tx: as_node(t, 130), newest: 200, account: json!({ "type": "htlc", "balance": t.value }) } }
    fn say(&self, m: &str, p: &Value) -> Option<Value> {
        let batch = |n: u64| json!({ "batch": n.div_ceil(60) });
        Some(match m { "getNetworkId" => json!(self.network), "getTransactionByHash" => if self.tx.is_null() { return None } else { self.tx.clone() }, "getBlockByNumber" => batch(p[0].as_u64()?), "getLatestBlock" => batch(self.newest), "getAccountByAddress" => self.account.clone(), _ => panic!("{}", m) })
    }
}
fn read(nodes: &[Fake], net: Net, hash: &str) -> Result<(Address, jj_core::deal::OtherLock), Unsure> {
    let urls: Vec<String> = (0..nodes.len()).map(|i| i.to_string()).collect();
    read_lock(&urls, net, hash, &|u, m, p| nodes[u.parse::<usize>().unwrap()].say(m, &p))
}
#[test]
fn a_lock_is_read_from_its_own_bytes() {
    let t = lock();
    let (a, l) = read(&[Fake::new(&t)], TEST, &t.hash()).unwrap();
    assert_eq!(a, t.recipient);
    assert_eq!((l.coin.as_str(), l.amount, l.hash, l.plain_sha256, l.end, l.is_final), ("NIM-test", 1000, hex::encode(hash()), true, 1_900_000_000_000, true));
    assert_eq!(l.to, write_address(&addr(&recipient())));
    // in the newest batch: not final
    assert!(!read(&[Fake { newest: 179, ..Fake::new(&t) }], TEST, &t.hash()).unwrap().1.is_final);
    assert!(read(&[Fake { newest: 181, ..Fake::new(&t) }], TEST, &t.hash()).unwrap().1.is_final);
    // a node cannot change a term: the hash would not fit
    for (k, v) in [("value", json!(2000)), ("recipientData", json!(hex::encode(&create(&sender(), addr(&sender()), 1000, hash(), 1, 77, TEST).data))), ("networkId", json!(24)), ("flags", json!(0)), ("from", json!(write_address(&[3; 20]))), ("senderData", json!("00")), ("value", json!("1000"))] {
        let mut f = Fake::new(&t);
        f.tx[k] = v;
        assert_eq!(read(&[f], TEST, &t.hash()), Err(Unsure::NoLock("the transaction does not fit its hash")), "{}", k);
    }
    for f in [Fake { tx: json!(null), ..Fake::new(&t) }, Fake { tx: { let mut x = as_node(&t, 1); x["blockNumber"] = json!(null); x }, ..Fake::new(&t) }] { assert_eq!(read(&[f], TEST, &t.hash()), Err(Unsure::NotThere)); }
    for account in [json!({ "type": "basic", "balance": 0 }), json!({ "type": "htlc", "balance": 999 })] { assert_eq!(read(&[Fake { account, ..Fake::new(&t) }], TEST, &t.hash()), Err(Unsure::Gone)); }
    // an ordinary payment, and a claim, are no locks
    let pay = Tx { recipient_type: 0, flags: 0, data: vec![], ..t.clone() };
    assert_eq!(read(&[Fake::new(&pay)], TEST, &pay.hash()), Err(Unsure::NoLock("the transaction creates no lock")));
    let elsewhere = Tx { recipient: [8; 20], ..t.clone() };
    assert_eq!(read(&[Fake::new(&elsewhere)], TEST, &elsewhere.hash()), Err(Unsure::NoLock("the transaction creates no lock")));
}
/// Their lock can ask for another kind of hash or for several rounds. The seller would show the secret and get nothing, or a part.
#[test]
fn another_kind_of_hash_and_several_rounds_are_seen() {
    for (at, v) in [(40, 1u8), (73, 2), (73, 0)] {
        let mut t = lock();
        t.data[at] = v;
        t.recipient = t.creates();
        assert!(!read(&[Fake::new(&t)], TEST, &t.hash()).unwrap().1.plain_sha256, "{} {}", at, v);
    }
}
/// The coin of a deal belongs to one network. Real coins cannot be called test coins to get around the wait for a final, and test coins cannot be
/// passed off as real ones.
#[test]
fn the_coin_is_bound_to_the_network_that_the_node_names() {
    let main = create(&sender(), addr(&recipient()), 1000, hash(), 1_900_000_000_000, 77, MAIN);
    let one = || Fake { network: "MainAlbatross", ..Fake::new(&main) };
    let all = || [one(), one(), one()];
    assert_eq!(read(&all(), MAIN, &main.hash()).unwrap().1.coin, "NIM");
    let wrong = |r: Result<(Address, jj_core::deal::OtherLock), Unsure>| matches!(r, Err(Unsure::WrongNetwork(_)));
    assert!(wrong(read(&all(), TEST, &main.hash())), "real coins under the name of test coins");
    assert!(wrong(read(&[one(), one(), Fake::new(&main)], MAIN, &main.hash())), "one of the three nodes runs the test network");
    let t = lock();
    assert!(wrong(read(&[Fake::new(&t), Fake::new(&t), Fake::new(&t)], MAIN, &t.hash())));
    for name in ["DevAlbatross", "UnitAlbatross", "Main", "testalbatross", ""] { assert!(wrong(read(&[Fake { network: name, ..Fake::new(&t) }], TEST, &t.hash())), "{}", name); }
    // a node that lies about its network does not help: the number is in the bytes of the transaction
    assert!(wrong(read(&[Fake::new(&main)], TEST, &main.hash())));
    assert!(wrong(read(&[0; 3].map(|_| Fake { network: "MainAlbatross", ..Fake::new(&t) }), MAIN, &t.hash())));
    // every coin on the list of the deals that is Nimiq's has exactly one network
    for c in jj_core::deal::COUNTERPARTS.iter().filter(|c| c.coin.starts_with("NIM")) { assert_eq!(net(c.coin).unwrap().about().nodes_needed > 1, !c.test, "{}", c.coin); }
    assert!(net("nim").is_none() && net("NIM-TEST").is_none());
}
#[test]
fn real_coins_need_three_nodes_that_agree() {
    let t = create(&sender(), addr(&recipient()), 1000, hash(), 1_900_000_000_000, 77, MAIN);
    let f = |newest: u64| Fake { network: "MainAlbatross", newest, ..Fake::new(&t) };
    for few in [&[f(200)][..], &[f(200), f(200)]] { assert_eq!(read(few, MAIN, &t.hash()), Err(Unsure::TooFewNodes(3))); }
    assert_eq!(read_lock(&["0".into(), "1".into(), "0".into()], MAIN, &t.hash(), &|_, m, p| f(200).say(m, &p)), Err(Unsure::TooFewNodes(3)), "one node named twice");
    assert!(read(&[f(200), f(200), f(200)], MAIN, &t.hash()).unwrap().1.is_final);
    for odd in 0..3 {
        // two say the one thing, the third the other
        let with = |x: Fake| { let mut l = vec![f(200), f(200)]; l.insert(odd, x); read(&l, MAIN, &t.hash()) };
        assert!(!with(f(150)).unwrap().1.is_final, "final only if all say so");
        assert_eq!(with(Fake { tx: json!(null), ..f(200) }), Err(Unsure::NotThere));
        assert_eq!(with(Fake { account: json!({ "type": "basic", "balance": 0 }), ..f(200) }), Err(Unsure::Gone));
    }
}

// ---------------------------------------------------------------- on their test network
/// CI runs the ignored tests too, and must not talk to anybody's server: these run only with JJ_NIMIQ_NET=1
fn asked_for_the_network() -> bool { let y = std::env::var("JJ_NIMIQ_NET").as_deref() == Ok("1"); if !y { println!("not run: JJ_NIMIQ_NET=1 is needed"); } y }
/// Creates locks with throwaway keys on Nimiq's test network and takes one, and gets one back. Coins there have no value.
/// Run: JJ_NIMIQ_NET=1 JJ_NIMIQ_TEST_BUYER=<any text> cargo test --release --test nimiq_rules on_their -- --ignored --nocapture
#[test]
#[ignore]
fn on_their_test_network() {
    if !asked_for_the_network() { return; }
    const NODE: &str = "https://rpc.testnet.nimiqwatch.com/";
    let nodes = vec![NODE.to_string()];
    let ask = |m: &str, p: Value| ask_node(NODE, m, p);
    right_network(&nodes, TEST, &|u, m, p| ask_node(u, m, p)).expect("the test network");
    let now = || std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as u64;
    let fresh = |n: u8| SigningKey::from_bytes(&Sha256::digest([&now().to_be_bytes()[..], &[n], &std::process::id().to_be_bytes()].concat()).into());
    // a throwaway key that can be used again: test coins may take a while to come
    let buyer = SigningKey::from_bytes(&Sha256::digest(std::env::var("JJ_NIMIQ_TEST_BUYER").expect("JJ_NIMIQ_TEST_BUYER: any text, the buyer's key is made from it")).into());
    let seller = fresh(2);
    let head = || ask("getBlockNumber", json!([])).and_then(|v| v.as_u64()).expect("height") as u32;
    let balance = |a: &Address| ask("getAccountByAddress", json!([write_address(a)])).and_then(|v| v["balance"].as_u64()).unwrap_or(0);
    let until = |what: &str, done: &dyn Fn() -> bool| { for _ in 0..90 { if done() { println!("{}: ok", what); return; } std::thread::sleep(std::time::Duration::from_secs(2)); } panic!("{}: not within three minutes", what) };
    println!("buyer {}  seller {}", write_address(&addr(&buyer)), write_address(&addr(&seller)));
    assert!(balance(&addr(&buyer)) >= 300_000, "the buyer needs 3 test coins: https://faucet.pos.nimiq-testnet.com");
    let secret: [u8; 32] = Sha256::digest(fresh(3).to_bytes()).into();
    let h: [u8; 32] = Sha256::digest(secret).into();
    let seen: RefCell<Vec<(String, String)>> = RefCell::default();
    let send = |what: &str, t: &Tx| {
        println!("{} {} {}", what, t.hash(), hex::encode(t.bytes()));
        let r = ask("sendRawTransaction", json!([hex::encode(t.bytes())]));
        assert_eq!(r, Some(json!(t.hash())), "{}", what);
        seen.borrow_mut().push((what.into(), t.hash()));
        until(what, &|| ask("getTransactionByHash", json!([t.hash()])).map_or(false, |v| v["blockNumber"].as_u64().is_some() && v["executionResult"] == true));
    };
    let (one, two) = (create(&buyer, addr(&seller), 100_000, h, now() + 3_600_000, head(), TEST), create(&buyer, addr(&seller), 200_000, h, now() + 45_000, head(), TEST));
    send("lock", &one);
    send("second lock, 45 seconds", &two);
    until("the lock is final", &|| read_lock(&nodes, TEST, &one.hash(), &|u, m, p| ask_node(u, m, p)).map_or(false, |l| l.1.is_final));
    let (at, l) = read_lock(&nodes, TEST, &one.hash(), &|u, m, p| ask_node(u, m, p)).unwrap();
    assert_eq!((at, l.amount, l.plain_sha256, &l.to, &l.hash), (one.recipient, 100_000, true, &write_address(&addr(&seller)), &hex::encode(h)));
    // too early back, and with a wrong secret. The node answers with the hash all the same: its answer says nothing, only the chain does
    for (what, t) in [("refund before the end", refund(&buyer, one.recipient, 100_000, head(), TEST)), ("a wrong secret", take(&seller, one.recipient, 100_000, h, [0; 32], head(), TEST))] {
        let answer = ask("sendRawTransaction", json!([hex::encode(t.bytes())]));
        std::thread::sleep(std::time::Duration::from_secs(8));
        let there = ask("getTransactionByHash", json!([t.hash()]));
        println!("{}: answer {:?}; in the chain: {:?}", what, answer, there.as_ref().map(|v| v["executionResult"].clone()));
        assert!(there.map_or(true, |v| v["executionResult"] == false), "{}", what);
    }
    assert!(read_lock(&nodes, TEST, &one.hash(), &|u, m, p| ask_node(u, m, p)).is_ok(), "the lock is untouched");
    let claim = take(&seller, one.recipient, 100_000, h, secret, head(), TEST);
    send("claim", &claim);
    until("the seller has the coins", &|| balance(&addr(&seller)) == 100_000);
    let proof = hex::decode(ask("getTransactionByHash", json!([claim.hash()])).unwrap()["proof"].as_str().unwrap()).unwrap();
    assert_eq!(secret_in(&proof, &h), Some(secret.to_vec()), "the buyer reads the secret from the chain");
    assert_eq!(read_lock(&nodes, TEST, &one.hash(), &|u, m, p| ask_node(u, m, p)), Err(Unsure::Gone));
    while now() < Terms::read(&two.data).unwrap().timeout + 5_000 { std::thread::sleep(std::time::Duration::from_secs(2)); }
    let before = balance(&addr(&buyer));
    send("refund after the end", &refund(&buyer, two.recipient, 200_000, head(), TEST));
    until("the buyer has the coins back", &|| balance(&addr(&buyer)) == before + 200_000);
    println!("{:#?}", seen.borrow());
}
/// Their node reads our bytes and says what it understands; nothing is sent and no coins are needed
#[test]
#[ignore]
fn their_node_understands_our_bytes() {
    if !asked_for_the_network() { return; }
    const NODE: &str = "https://rpc.testnet.nimiqwatch.com/";
    let l = lock();
    for (what, t) in [("lock", l.clone()), ("claim", take(&recipient(), l.recipient, 1000, hash(), SECRET, 80, TEST)), ("refund", refund(&sender(), l.recipient, 1000, 90, TEST))] {
        let v = ask_node(NODE, "getRawTransactionInfo", json!([hex::encode(t.bytes())])).unwrap_or_else(|| panic!("{}: not understood", what));
        println!("{} {}\n{}", what, hex::encode(t.bytes()), v);
        assert_eq!((&v["hash"], v["value"].as_u64(), v["networkId"].as_u64(), v["flags"].as_u64()), (&json!(t.hash()), Some(1000), Some(5), Some(u64::from(t.flags))), "{}", what);
        assert_eq!((read_address(v["from"].as_str().unwrap()), read_address(v["to"].as_str().unwrap())), (Some(t.sender), Some(t.recipient)));
        assert_eq!((&v["recipientData"], &v["proof"]), (&json!(hex::encode(&t.data)), &json!(hex::encode(&t.proof))));
        assert_eq!((v["fromType"].as_u64(), v["toType"].as_u64(), v["size"].as_u64()), (Some(u64::from(t.sender_type)), Some(u64::from(t.recipient_type)), Some(t.bytes().len() as u64)));
    }
    let mut bad = l.bytes();
    bad.truncate(bad.len() - 1);
    assert_eq!(ask_node(NODE, "getRawTransactionInfo", json!([hex::encode(bad)])), None);
}
