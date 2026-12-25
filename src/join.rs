//! Joining a known network: the catalogue compiled into the program, signed checkpoints, and what a node requires before its first start.
//!
//! - **Catalogue** (`assets/networks.json`): name, label, state, rules hash, seeds, checkpoint. It is part of the program, so it is as
//!   trustworthy as the release; no option and no file adds an entry. No network in it is open yet: jj-fable-test-1 is planned.
//! - **Test networks**: an entry with `test` is a network whose coins have no value, and everything that shows it says so. Only such an entry
//!   may also say `startWithoutCheckpoint`; the program refuses its own list otherwise. It counts only while the entry has no checkpoint.
//! - **Signed checkpoint**: a small text naming one final block of one network, followed by its signature (`ssh-keygen -Y sign`,
//!   namespace `jj-checkpoint`). Accepted only from a key in `CHECKPOINT_KEYS`. There is none yet, so none is accepted.
//! - **Two roles**: release keys sign releases, checkpoint keys sign checkpoints. One key may have both, but only by standing in both lists.
//! - **First start** on a catalogue network (no chain file in the data directory): refused without a valid signed checkpoint, unless
//!   `--trust-peers-from-genesis` says that the node takes its first blocks on the word of its peers.
//! - The block of the checkpoint becomes the entry checkpoint (`pin` module): a chain without it is never followed.
//! - **join.json** in the data directory remembers the checkpoint, that decision, and the node options of a node made by the setup page.
//!
//! Networks that are not in the catalogue start exactly as before.
use crate::pin::Pin;
use crate::rules;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::Path;

/// The public keys that sign releases (`SHA256SUMS`), as in a .pub file (`ssh-ed25519 ...`). A signature by one of them does NOT count for a
/// checkpoint. The program verifies no release itself; it knows them to say so. EMPTY: there is no key yet (docs/RELEASING.md).
pub const RELEASE_KEYS: &[&str] = &[];
/// The public keys whose checkpoints this program accepts. EMPTY: there is no key yet, so no signed checkpoint can be accepted.
pub const CHECKPOINT_KEYS: &[&str] = &[];
pub const NAMESPACE: &str = "jj-checkpoint";
/// the explicit way to start on a catalogue network without a signed checkpoint
pub const FROM_GENESIS: &str = "trust-peers-from-genesis";
/// a checkpoint older than this is still used, with a warning
pub const OLD_AFTER_DAYS: i64 = 30;
const FILE: &str = "join.json";

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum NetworkState { Open, Planned, Closed }
impl NetworkState {
    pub fn text(self) -> &'static str { match self { NetworkState::Open => "open", NetworkState::Planned => "planned", NetworkState::Closed => "closed" } }
}
#[derive(Debug, Clone)]
pub struct Network {
    pub name: String,
    pub label: String,
    pub state: NetworkState,
    /// empty only while the network is planned
    pub rules_hash: String,
    pub seeds: Vec<String>,
    /// the checkpoint file's text
    pub checkpoint: Option<String>,
    /// a test network: its coins have no value
    pub test: bool,
    /// its first start needs no checkpoint and no consent (`parse`: only with `test`, and never with a checkpoint)
    pub free_start: bool,
}
/// what a node on a test network says in its log, in /status and in the setup
pub const TEST_NETWORK: &str = "test network, coins have no value";
/// What this program knows: its catalogue and the keys it accepts checkpoints from. The program uses `shipped`; tests make their own and
/// hand it to the same functions. Nothing on the command line, in the environment or in a file changes it.
#[derive(Debug, Clone, Default)]
pub struct Trust { pub networks: Vec<Network>, pub release_keys: Vec<String>, pub checkpoint_keys: Vec<String> }
impl Trust {
    pub fn shipped() -> Trust {
        Trust::parse(include_str!("../assets/networks.json"), RELEASE_KEYS, CHECKPOINT_KEYS).expect("assets/networks.json is checked by tests/join_rules.rs")
    }
    pub fn parse(text: &str, release_keys: &[&str], checkpoint_keys: &[&str]) -> Result<Trust, String> {
        let v: Value = serde_json::from_str(text).map_err(|e| e.to_string())?;
        let mut networks: Vec<Network> = Vec::new();
        for n in v["networks"].as_array().ok_or("no list of networks")? {
            const KEYS: [&str; 8] = ["name", "label", "state", "rulesHash", "seeds", "checkpoint", "test", "startWithoutCheckpoint"];
            let o = n.as_object().ok_or("an entry is not an object")?;
            if let Some(k) = o.keys().find(|k| !KEYS.contains(&k.as_str())) { return Err(format!("unknown key '{}'", k)); }
            let text = |k: &str| n[k].as_str().map(String::from).ok_or(format!("'{}' is missing", k));
            let name = text("name")?;
            if !name_ok(&name) { return Err(format!("bad network name '{}'", name)); }
            if networks.iter().any(|x| x.name == name) { return Err(format!("'{}' is listed twice", name)); }
            let state = match text("state")?.as_str() { "open" => NetworkState::Open, "planned" => NetworkState::Planned, "closed" => NetworkState::Closed, s => return Err(format!("{}: unknown state '{}'", name, s)) };
            let rules_hash = n["rulesHash"].as_str().unwrap_or("").to_string();
            if !hash_ok(&rules_hash) && !(rules_hash.is_empty() && state == NetworkState::Planned) { return Err(format!("{}: bad rulesHash", name)); }
            let seeds: Vec<String> = match n["seeds"].as_array() { Some(l) => l.iter().map(|s| s.as_str().map(String::from)).collect::<Option<_>>(), None => None }.ok_or(format!("{}: bad seeds", name))?;
            if crate::peers::seed_list(&json!({ "seeds": seeds }), None).len() != seeds.len() { return Err(format!("{}: a seed is not http://host:port, or is listed twice", name)); }
            let checkpoint = match &n["checkpoint"] { Value::Null => None, Value::String(s) => Some(s.clone()), _ => return Err(format!("{}: bad checkpoint", name)) };
            let flag = |k: &str| match &n[k] { Value::Null => Ok(false), Value::Bool(b) => Ok(*b), _ => Err(format!("{}: '{}' is not true or false", name, k)) };
            let (test, without) = (flag("test")?, flag("startWithoutCheckpoint")?);
            if without && !test { return Err(format!("{}: only a test network may start without a checkpoint", name)); }
            // an entry with a checkpoint always asks for it, also if it turns out not to be valid
            let free_start = without && checkpoint.is_none();
            networks.push(Network { label: text("label")?, name, state, rules_hash, seeds, checkpoint, test, free_start });
        }
        if let Some(k) = checkpoint_keys.iter().chain(release_keys).find(|k| crate::sshsig::public_key(k).is_none()) { return Err(format!("not an Ed25519 public key: {}", k)); }
        let own = |l: &[&str]| l.iter().map(|k| k.to_string()).collect();
        Ok(Trust { networks, release_keys: own(release_keys), checkpoint_keys: own(checkpoint_keys) })
    }
    /// the entry of an open network, for joining it by name
    pub fn open(&self, name: &str) -> Result<&Network, String> {
        let Some(n) = self.networks.iter().find(|n| n.name == name) else {
            let known: Vec<&str> = self.networks.iter().filter(|n| n.state == NetworkState::Open).map(|n| n.name.as_str()).collect();
            return Err(format!("UNKNOWN NETWORK: '{}' is not in the list of this program ({})", name, if known.is_empty() { "the list has no network to join yet: there is no public JJ network".into() } else { format!("it knows: {}", known.join(", ")) }));
        };
        if n.state != NetworkState::Open { return Err(format!("NETWORK NOT OPEN: '{}' is {}", name, n.state.text())); }
        Ok(n)
    }
}
/// a network name, by the rule of --network
pub fn name_ok(a: &str) -> bool { !a.is_empty() && a.len() <= 32 && a.bytes().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-') }
pub fn hash_ok(h: &str) -> bool { h.len() == 64 && h.bytes().all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c)) }

/// One final block of one network, as a checkpoint key signed it
#[derive(Debug, Clone, PartialEq)]
pub struct Checkpoint { pub network: String, pub rules: String, pub height: i64, pub hash: String, pub date: String }
impl Checkpoint {
    /// the signed text, byte for byte
    pub fn text(&self) -> String { format!("jj-checkpoint 1\nnetwork {}\nrules {}\nheight {}\nblock {}\ndate {}\n", self.network, self.rules, self.height, self.hash, self.date) }
    fn parse(text: &str) -> Option<Checkpoint> {
        let l: Vec<&str> = text.lines().collect();
        let value = |i: usize, name: &str| l.get(i)?.strip_prefix(name)?.strip_prefix(' ').map(String::from);
        let c = Checkpoint { network: value(1, "network")?, rules: value(2, "rules")?, height: value(3, "height")?.parse().ok()?, hash: value(4, "block")?, date: value(5, "date")? };
        // one spelling only: the text must be exactly the one these fields give
        (c.text() == text && name_ok(&c.network) && hash_ok(&c.rules) && hash_ok(&c.hash) && c.height > 0 && day_number(&c.date).is_some()).then_some(c)
    }
    /// A checkpoint file: the text, then the SSH signature block. Err: why it is not accepted.
    pub fn verify(file: &str, trust: &Trust) -> Result<Checkpoint, String> {
        use crate::sshsig::{public_key, Refusal};
        if trust.checkpoint_keys.is_empty() { return Err("CHECKPOINT REFUSED: this program has no checkpoint key built in, so it cannot accept any checkpoint".into()); }
        if file.len() > 8192 { return Err("CHECKPOINT REFUSED: the file is too large to be a checkpoint".into()); }
        let (text, signature) = file.split_at(file.find(crate::sshsig::BEGIN).ok_or("CHECKPOINT REFUSED: it has no signature")?);
        crate::sshsig::verify(signature, text.as_bytes(), NAMESPACE, &trust.checkpoint_keys).map_err(|e| format!("CHECKPOINT REFUSED: {}", match e {
            Refusal::Broken => "the signature is damaged, or it is not an Ed25519 signature made with ssh-keygen -Y sign".to_string(),
            Refusal::OtherKey(k) if trust.release_keys.iter().any(|r| public_key(r) == Some(k)) => "it is signed with a release key, and release keys do not sign checkpoints".into(),
            Refusal::OtherKey(_) => "it is signed with a key that is not a checkpoint key of this program".into(),
            Refusal::OtherPurpose(n) => format!("the signature was made for another purpose (namespace '{}', expected '{}')", n, NAMESPACE),
            Refusal::Changed => "the signature does not fit the text it stands under: one of them was changed".into(),
        }))?;
        Checkpoint::parse(text).ok_or("CHECKPOINT REFUSED: the signed text is not a checkpoint this program understands".into())
    }
    pub fn age_days(&self, now_ms: i64) -> i64 { (now_ms.div_euclid(86_400_000) - day_number(&self.date).unwrap_or(0)).max(0) }
}
/// YYYY-MM-DD as days since 1970-01-01; None if there is no such day
fn day_number(s: &str) -> Option<i64> {
    let b = s.as_bytes();
    if b.len() != 10 || b[4] != b'-' || b[7] != b'-' || !b.iter().enumerate().all(|(i, c)| i == 4 || i == 7 || c.is_ascii_digit()) { return None; }
    let (y, m, d): (i64, i64, i64) = (s[..4].parse().ok()?, s[5..7].parse().ok()?, s[8..].parse().ok()?);
    let leap = (y % 4 == 0 && y % 100 != 0) || y % 400 == 0;
    let last = match m { 2 => 28 + leap as i64, 4 | 6 | 9 | 11 => 30, 1..=12 => 31, _ => return None };
    if y < 1970 || d < 1 || d > last { return None; }
    let (y2, m2) = if m <= 2 { (y - 1, m + 9) } else { (y, m - 3) };
    Some(365 * y2 + y2 / 4 - y2 / 100 + y2 / 400 + (153 * m2 + 2) / 5 + d - 1 - 719_468)
}

/// join.json. It is the operator's own file, like the chain file beside it, so nothing in it is signed.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Record {
    /// height and hash of the entry checkpoint this node started with, or a higher one it took later
    pub checkpoint: Option<(i64, String)>,
    /// the operator chose to start without one
    pub from_genesis: bool,
    /// node options of a node made by `jjnet setup`, used where the command line does not say otherwise (only those in `KEPT`)
    pub node: Vec<(String, String)>,
    /// the branch this node gave up for the checkpoint, as /status shows it (`Left::json`)
    pub left: Option<Value>,
}
/// the node options join.json may carry. `network` and `block-time` are for the first start of a new network; from then on rules.json holds
pub const KEPT: [&str; 8] = ["port", "peers", "mine", "reward", "mining-thread", "mine-only-idle", "network", "block-time"];
impl Record {
    /// Ok(None): no such file
    pub fn load(dir: &Path) -> Result<Option<Record>, String> {
        let text = match std::fs::read_to_string(dir.join(FILE)) { Ok(t) => t, Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None), Err(e) => return Err(format!("JOIN FILE BROKEN: cannot read {}: {}", FILE, e)) };
        Record::parse(&text).map(Some).ok_or(format!("JOIN FILE BROKEN: {} in the data directory is not readable; it names the checkpoint of this node. Restore it", FILE))
    }
    fn parse(text: &str) -> Option<Record> {
        let v: Value = serde_json::from_str(text).ok().filter(|v: &Value| v.is_object())?;
        let checkpoint = match &v["checkpoint"] {
            Value::Null => None,
            c => Some((c["height"].as_i64().filter(|h| *h > 0)?, c["hash"].as_str().filter(|h| hash_ok(h))?.to_string())),
        };
        let node = KEPT.iter().filter_map(|k| v["node"][*k].as_str().map(|x| (k.to_string(), x.to_string()))).collect();
        Some(Record { checkpoint, from_genesis: v["fromGenesis"].as_bool().unwrap_or(false), node, left: Some(v["left"].clone()).filter(|l| l.is_object()) })
    }
    pub fn save(&self, dir: &Path) -> Result<(), String> {
        let node: serde_json::Map<String, Value> = self.node.iter().map(|(k, v)| (k.clone(), json!(v))).collect();
        let mut v = json!({ "checkpoint": self.checkpoint.as_ref().map(|(h, x)| json!({ "height": h, "hash": x })), "fromGenesis": self.from_genesis, "node": node });
        if let Some(l) = &self.left { v["left"] = l.clone(); }
        crate::chain_file::replace(&dir.join(FILE), (serde_json::to_string_pretty(&v).unwrap() + "\n").as_bytes()).map_err(|e| format!("cannot write {}: {}", FILE, e))
    }
    /// writes a node option (one of `KEPT`) into the directory's join.json, which is made if there is none
    pub fn keep(dir: &Path, options: &[(&str, &str)]) -> Result<(), String> {
        let mut r = Record::load(dir)?.unwrap_or_default();
        for (k, v) in options { r.node.retain(|x| x.0 != *k); r.node.push((k.to_string(), v.to_string())); }
        r.save(dir)
    }
    /// The record of a folder that somebody else made: its options, and nothing about where the chain begins. Neither a checkpoint nor the decision to
    /// start without one counts from there: nobody signed them, and whoever made the folder can have written anything
    pub fn of_somebody_else(self) -> Record { Record { node: self.node, ..Record::default() } }
    /// fills in the options the command line does not give
    pub fn fill(&self, o: &mut HashMap<String, String>) {
        for (k, v) in &self.node { if !o.contains_key(k) { o.insert(k.clone(), v.clone()); } }
    }
}

/// Does a node with these options mine? One rule for the node and for whoever says beforehand what it will do: it mines unless it is told not to
pub fn mines(o: &HashMap<String, String>) -> bool { o.get("mine").map(|k| k != "0").unwrap_or(true) }
/// What in a folder decides what its node will do, read once: the rules, join.json, the address of the key in it, and the decision about a halt
pub struct Decides { record: Record, rules: Option<Value>, own: Option<String>, halt: Option<String> }
impl Decides {
    pub fn read(dir: &Path) -> Result<Decides, String> {
        // whoever made the folder may let a name in it lead to any other place
        if let Some(f) = ["rules.json", FILE, "kimlik.json", crate::node::HALT_FILE].iter().find(|f| crate::own_folders::link(&dir.join(f))) { return Err(format!("{f} is a link to another place; a node's folder has the file itself")); }
        let record = Record::load(dir)?.unwrap_or_default();
        let rules = match std::fs::read(dir.join("rules.json")) {
            Ok(t) => Some(serde_json::from_slice::<Value>(&t).ok().filter(|v| v.is_object()).ok_or("rules.json cannot be read")?),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => return Err(e.to_string()),
        };
        let key = dir.join("kimlik.json");
        let own = if key.exists() { Some(crate::services::Identity::from_file(&key)?.address) } else { None };
        let halt = crate::chain_file::Halt::load(&dir.join(crate::node::HALT_FILE)).map_or_else(|_| Some("cannot be read".into()), |h| h.and_then(|h| h.resolved)); // the node says what is wrong with it
        Ok(Decides { record, rules, own, halt })
    }
    /// What the folder has to be after a node has started in it, if nobody else wrote there: what the node read or wrote, `record` and `rules`, and its key. `None`: what the node
    /// read (`read_record`, `read_rules`) is not what stood there when the folder was compared with the list
    pub fn started(self, read_record: &Option<Record>, read_rules: &Option<Value>, record: Option<Record>, rules: Option<Value>, own: &str) -> Option<Decides> {
        if self.record != read_record.clone().unwrap_or_default() || self.rules != *read_rules || self.own.as_ref().map_or(false, |o| o != own) { return None; }
        Some(Decides { record: record.unwrap_or_default(), rules, own: Some(own.into()), halt: self.halt })
    }
    /// The same as long as nothing of it changes. A yes to a folder, and the note that a folder is ours, count for this only (`own_folders`)
    pub fn digest(&self) -> String { self.digest_with(self.own.as_deref()) }
    /// The digest of the same folder once this is the address of the key in it
    pub fn digest_with(&self, own: Option<&str>) -> String {
        let mut node = self.record.node.clone();
        node.sort();
        crate::chain::sha(&json!([self.record.checkpoint, self.record.from_genesis, node, self.rules, own, self.halt]).to_string())
    }
}
/// What a folder may bring that somebody else made
const BROUGHT: [&str; 3] = ["rules.json", FILE, "zincir.jsonl"];
/// What else is in this folder. A node has its key there, the peers it knows, what it has verified and voted, names and mail: its own files, which it believes at the next start.
/// In a folder from somebody else none of them may be. A link counts as such a file too, whatever it is called
pub fn more_than_brought(dir: &Path) -> Result<Vec<String>, String> {
    let mut l = Vec::new();
    for e in std::fs::read_dir(dir).map_err(|e| e.to_string())? {
        let e = e.map_err(|e| e.to_string())?;
        let plain = e.file_type().map_or(false, |t| t.is_file()) && !crate::own_folders::link(&e.path());
        if !e.file_name().to_str().map_or(false, |n| plain && BROUGHT.contains(&n)) { l.push(e.file_name().to_string_lossy().into_owned()); }
    }
    l.sort();
    Ok(l)
}
/// Is one of these files a link? Then somebody else's folder leads out of itself, and is not looked into
pub fn brings_link(dir: &Path) -> bool { BROUGHT.iter().any(|f| crate::own_folders::link(&dir.join(f))) }
/// What the node in this folder will do when it is started from the folder alone (`jjnet folder --data <dir>`), for somebody who did not make the folder. Reads only.
/// `rewardKey`: `named` (an address stands in join.json) · `folder` (the key of the address lies in the folder: whoever made the folder has it too) · `new` (made at the first start)
/// `seeds` and `peers`: whom it calls; `seedsInvalid`: seeds that are no address · `checkpoint`, `fromGenesis`: where its chain begins, or whether it believes those peers from the first block on
/// `peers`: the addresses that the node will call (`node::peer_entries`, the same for both); `peersInvalid`: how many entries are none, and nobody is called for them. An entry is
/// shown to somebody who is asked for a yes, and could be any sentence; so could what stands before an address
/// `chainBlocks`: how many blocks the folder brings along; `null`: none. A node that is started with `--check-entry 1` puts such a folder through the checks of a first start,
/// and `checkpoint` and `fromGenesis` of the folder count for nothing there
/// `digest`: of all that decides this (`Decides`): a yes is given for it
/// `more`: the names of what is in the folder besides rules, options and a chain (`more_than_brought`)
/// `otherRules`: it carries the name of a network of the catalogue, with rules that are not that network's
pub fn describe(dir: &Path, trust: &Trust) -> Result<Value, String> {
    let mut o = HashMap::from([("data".to_string(), dir.to_string_lossy().into_owned())]);
    let decides = Decides::read(dir)?;
    let digest = decides.digest();
    let Decides { record, rules, own, .. } = decides;
    record.fill(&mut o);
    let named = match o.get("reward") { None => None, Some(a) => Some(crate::node::reward_address(a).ok_or("the reward in join.json is no JJ address; the node does not start")?) };
    let (reward, whose) = match (named, own) { (Some(a), own) if own.as_deref() != Some(a.as_str()) => (Some(a), "named"), (_, Some(a)) => (Some(a), "folder"), _ => (None, "new") };
    let network = rules.as_ref().map(|r| r["network"].clone()).unwrap_or_else(|| json!(o.get("network")));
    let hash = rules.as_ref().map(rules::hash);
    let other_rules = hash.as_ref().map_or(false, |h| trust.networks.iter().any(|n| network == n.name.as_str() && !n.rules_hash.is_empty() && n.rules_hash != *h));
    // the node asks the same of a seed before it calls it (peers::next_round)
    let (seeds, no_seeds): (Vec<String>, Vec<String>) = rules.as_ref().map(|r| crate::peers::seed_list(r, None)).unwrap_or_default().into_iter().partition(|s| crate::node::is_peer_address(s));
    let (peers, no_address) = crate::node::peer_entries(o.get("peers").map_or("", |p| p));
    // a chain that is a link is not opened here; it stands in `more`
    let chain = match if crate::own_folders::link(&dir.join("zincir.jsonl")) { Ok(0) } else { crate::chain_file::blocks_in(&dir.join("zincir.jsonl")) } { Ok(n) => (n > 0).then_some(n), Err(e) if e.kind() == std::io::ErrorKind::NotFound => None, Err(e) => return Err(e.to_string()) };
    Ok(json!({ "digest": digest, "more": more_than_brought(dir)?, "network": network, "rulesHash": hash, "otherRules": other_rules, "seeds": seeds, "seedsInvalid": no_seeds.len(), "checkpoint": record.checkpoint.as_ref().map(|(h, x)| json!({ "height": h, "hash": x })), "fromGenesis": record.from_genesis, "chainBlocks": chain, "mines": mines(&o),
        "reward": reward.and_then(|a| crate::services::write_address(&a)), "rewardKey": whose, "peers": o.get("peers").map(|_| peers.iter().map(|(_, url)| url.as_str()).collect::<Vec<_>>().join(", ")), "peersInvalid": no_address.len(), "port": o.get("port") }))
}

/// what a starting node knows, once it has its rules
pub struct Given<'a> {
    pub rules: &'a Value,
    /// content of the --checkpoint-file
    pub file: Option<&'a str>,
    /// --trust-peers-from-genesis
    pub from_genesis: bool,
    pub record: Option<&'a Record>,
    /// the data directory has a chain already: not a first start. False also with `--check-entry 1`: whoever starts the node did not make the folder
    pub chain_exists: bool,
    pub now_ms: i64,
}
/// what follows from it
#[derive(Debug, Default, PartialEq)]
pub struct Entry {
    pub pin: Option<Pin>,
    /// no checkpoint: the operator trusts the peers for the first blocks
    pub from_genesis: bool,
    /// seeds of the catalogue entry
    pub seeds: Vec<String>,
    /// the entry's name
    pub network: Option<String>,
    /// the entry is a test network
    pub test: bool,
    /// the checkpoint is older than `OLD_AFTER_DAYS`: its age
    pub old_days: Option<i64>,
    /// for the start log and the setup page
    pub notes: Vec<String>,
}
/// Decides whether the node may start, and with which entry checkpoint. Err: it must not start.
pub fn entry(trust: &Trust, g: &Given) -> Result<Entry, String> {
    let hash = rules::hash(g.rules);
    let known = trust.networks.iter().find(|n| n.rules_hash == hash);
    let named = rules::network(g.rules);
    if known.is_none() && !g.chain_exists {
        if let Some(n) = trust.networks.iter().find(|n| n.name == named) {
            return Err(format!("OTHER RULES: these rules name the network '{}', but their hash is {} and the known network of that name has {}; use its rules, or another name for a network of your own", n.name, hash, if n.rules_hash.is_empty() { "none yet" } else { &n.rules_hash }));
        }
    }
    let mut e = Entry { seeds: known.map(|n| n.seeds.clone()).unwrap_or_default(), network: known.map(|n| n.name.clone()), test: known.map_or(false, |n| n.test), ..Entry::default() };
    if e.test { e.notes.push(TEST_NETWORK.to_uppercase()); }
    let check = |text: &str| -> Result<Checkpoint, String> {
        let c = Checkpoint::verify(text, trust)?;
        let name = known.map(|n| n.name.as_str()).unwrap_or(if named.is_empty() { &c.network } else { named });
        if c.rules != hash || c.network != name { return Err(format!("CHECKPOINT REFUSED: it is for the network '{}' with rules hash {}; this node's rules have {}", c.network, c.rules, hash)); }
        Ok(c)
    };
    let mut found: Vec<(i64, String, String, Option<i64>)> = Vec::new();
    let mut add = |c: Checkpoint, from: &str| {
        let age = c.age_days(g.now_ms);
        found.push((c.height, c.hash.clone(), format!("entry checkpoint {} {}, signed {} ({}): only chains with this block are followed", c.height, &c.hash[..12], c.date, from), Some(age).filter(|a| *a > OLD_AFTER_DAYS)));
    };
    // a file the operator names must be good; a bad entry in the catalogue is a missing one
    if let Some(text) = g.file { add(check(text)?, "from the checkpoint file"); }
    let mut missing = "the network's entry in this program has none".to_string();
    if let Some(text) = known.and_then(|n| n.checkpoint.as_ref()) { match check(text) { Ok(c) => add(c, "built into this program"), Err(why) => missing = why } }
    if let Some((h, x)) = g.record.and_then(|r| r.checkpoint.clone()) { let note = format!("entry checkpoint {} {} (from {}): only chains with this block are followed", h, &x[..12], FILE); found.push((h, x, note, None)); }
    // the highest one counts: an older checkpoint never replaces a newer one
    found.sort_by_key(|x| -x.0);
    if let Some((h, x, note, old)) = found.first().cloned() {
        if let Some(other) = found.iter().find(|y| y.0 == h && y.1 != x) { return Err(format!("CHECKPOINT CONFLICT: two checkpoints name different blocks at height {}: {} and {}. Ask the people who run the network before starting", h, x, other.1)); }
        e.pin = Some(Pin::new(h, &x));
        e.notes.push(note);
        if let Some(days) = old { e.notes.push(format!("WARNING: this checkpoint is {} days old. It counts, but only your peers vouch for the blocks after it. Get a newer release of the program, or a newer checkpoint from the people who run the network (--checkpoint-file)", days)); }
        e.old_days = old;
        return Ok(e);
    }
    let chosen = g.from_genesis || g.record.map_or(false, |r| r.from_genesis);
    if known.is_some() && !g.chain_exists {
        let free = known.map_or(false, |n| n.free_start);
        if !chosen && !free { return Err(format!("CHECKPOINT MISSING: the first start on '{}' needs a signed checkpoint ({}). Give one with --checkpoint-file <file>, or start from the first block and trust your peers with --{}", e.network.as_deref().unwrap_or(""), missing, FROM_GENESIS)); }
        e.notes.push(format!("NO CHECKPOINT ({}): this node trusts its peers to show it the right chain", if chosen { format!("--{}", FROM_GENESIS) } else { "this test network starts without one".into() }));
    }
    e.from_genesis = chosen;
    Ok(e)
}
/// The text of the refusal when the stored chain is another one than the checkpoint's
pub fn conflict(pin: &Pin, tip: i64) -> String {
    format!("CHECKPOINT CONFLICT: the chain in this data directory reaches height {} and does not contain the checkpoint block {} {}. It is another chain. Ask the people who run the network; to follow the checkpoint, move zincir.jsonl out of the directory (keep kimlik.json and oy-kaydi.jsonl)", tip, pin.height, pin.hash)
}
