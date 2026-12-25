//! Chain rules: transactions, blocks, reward sharing, difficulty. The block format follows the original JavaScript prototype of JJ.
//! Numbers are computed as in JavaScript (floating-point operations in the same order); otherwise payout lists and hashes would not match.
use ed25519_dalek::{Signature, VerifyingKey};
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};
use crate::blocks::{Blocks, Memory};
use crate::bond::{BondRules, BondView, Bonds};
use crate::swap::{self, Lock, SwapRules, Swaps};
use crate::finality::{self as fin, BlockTree};
pub use crate::headers::Block;
use crate::headers::{Headers, Id};
use crate::pmap::PMap;
use crate::probes;
use crate::randomx::{work_value, Light};
use std::borrow::Cow;
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::sync::Arc;

pub const UNIT: i64 = 100_000_000;
/// a name a site can have in the gateway: a name, or an address in the form jj1...; nothing that could end the line it stands on
pub fn is_site(s: &str) -> bool { (1..=62).contains(&s.len()) && s.bytes().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'.' || c == b'-') }
/// text of a signature a site requests through the wallet gateway. Tx and manifest signatures start with JSON, so they cannot collide with this text; the signature is bound to the site.
pub fn site_sig_message(site: &str, text: &str) -> String { format!("JJ site imzasi\nsite: {}\n{}", site, text) }
/// per ten thousand; the remaining half goes to the miner
pub const SHARE: [(&str, f64); 4] = [("mesaj", 2000.0), ("site", 1500.0), ("mail", 1000.0), ("isim", 500.0)];
pub const HALVING: i64 = 2_102_400;
pub const QUEUE: f64 = 50_000_000.0;
pub const THRESHOLD: f64 = 0.6;
pub const NAME_YEAR: i64 = 525_600;
pub const MIN_FEE: i64 = 100_000;
pub const TX_SIZE: usize = 700;
/// Defaults of the block limits (parameters `blockMaxTxs`, `blockMaxBytes`), applied from `blockLimitHeight` on
pub const BLOCK_TXS: usize = 1000;
pub const BLOCK_BYTES: usize = 1_000_000;
/// Tunable consensus values: (name, default, min, max). A rules file can change them from a height on with
/// `"params": [{ "height": H, "values": { "<name>": <integer>, ... } }]`. A value applies to blocks at heights >= H;
/// earlier blocks keep the value of their own height. Without a schedule the defaults apply (the same values the
/// code used as constants before). `Config::check_params` refuses unknown names and values outside [min, max]. The table is below.
pub const BIND_BITS: u32 = 20;
pub const BLOCK_TIME: f64 = 60_000.0;
pub const WINDOW: usize = 20;
pub const FUTURE_LIMIT: i64 = 2 * 3_600_000;
pub const FUTURE_TIGHT: i64 = 180_000;
/// RandomX rule (from config.randomx_height on). Key schedule as in Monero: the key changes every RX_EPOCH blocks,
/// a new key takes effect RX_LAG blocks later (so nodes can prepare in advance).
pub const RX_EPOCH: i64 = 2048;
pub const RX_LAG: i64 = 64;
pub const RX_INITIAL_WORK: f64 = 1000.0;
/// Mined blob: the format xmrig expects (nonce at byte 39, 4 bytes, little-endian)
pub const RX_BLOB_SIZE: usize = 76;
pub const RX_NONCE_OFFSET: usize = 39;
/// the most that `proberNodesMax` can be
pub const PROBER_NODES_MOST: i64 = 20_000;
/// Economic parameters, scheduled by height in the rules (`params`): (name, default, min, max). The default applies while no schedule entry sets it.
/// Name commit-reveal (from config.name_commit_height on): a reveal needs a commitment mined nameCommitMinAge..=nameCommitMaxAge blocks before
/// the reveal's block; a commitment locks a deposit, and registering a free name needs a deposit of at least nameDepositBps / 10000 of the price
/// (rounded up); a deposit not used within nameCommitMaxAge blocks is burned; a sender has at most nameCommitsPerSender open commitments.
/// A name that expires at or after nameCommitHeight stays taken for nameGraceBlocks more blocks (grace: it still resolves, only its owner can renew).
pub const PARAMS: &[(&str, i64, i64, i64)] = &[
    ("blockMaxTxs", BLOCK_TXS as i64, 1, 100_000),
    ("blockMaxBytes", BLOCK_BYTES as i64, 10_000, 100_000_000),
    ("nameCommitMinAge", 3, 1, 10_000),
    ("nameCommitMaxAge", 1440, 2, 1_000_000),
    ("nameDepositBps", 1000, 0, 10_000),
    ("nameCommitsPerSender", 20, 1, 1000),
    ("nameGraceBlocks", 10_080, 0, 1_000_000),
    // Finality v2 (`finality` module, version 4; read only from finalityV2Height H on).
    // finalityEpochBlocks E: the member set changes per epoch of E blocks counted from H (`finality::Rules::snapshot`).
    // finalityChangeBps / finalityChangeMin: per epoch at most delta = max(min, floor(n * bps / 10000)) members join and at most
    // delta leave (n = size of the previous epoch's set). finalityInactivityBlocks L: members with no `oy` record in the L blocks
    // ending at a snapshot leave at that snapshot. finalitySpanEpochs K: a link must reach 2/3 in every epoch it spans; beyond K
    // epochs only its target epoch's set counts (recovery path). When finalityV2Height is set, `check_params` requires
    // E > stateDepth, L >= E and K >= 2 at every height.
    // finalityActivityPerBlock N: the most activity records (votes of candidates that are not members) one block may carry.
    // finalityMinMembers: a member set smaller than this counts as empty (no supermajority at all).
    ("finalityEpochBlocks", 720, 2, 1_000_000),
    // C, votes only every C blocks (`finality::Rules::every`): only 1 is allowed until larger values have been validated
    ("finalityCheckpointEvery", 1, 1, 1),
    ("finalityChangeBps", 2500, 0, 10_000),
    ("finalityChangeMin", 1, 0, 1000),
    ("finalitySpanEpochs", 3, 1, 1000),
    ("finalityActivityPerBlock", 16, 0, 1000),
    ("finalityInactivityBlocks", 1440, 2, 1_000_000),
    ("finalityMinMembers", 3, 1, 1000),
    // Bonded membership (`bond` module; read only from bondHeight on). bondAmount: what `uye-ol` locks, in units, the same for
    // everyone. bondUnbondBlocks: from `uye-cik` (or a slash) to the return; `check_params` requires at least 4E (membership lasts up
    // to 2E - 2 blocks after the request, then W = 2E for evidence). bondSlashBps: the part of a bond a `kanit` takes;
    // bondSlashRewardBps: the part of that for the miner (at most half: a member that mines its own evidence must still lose).
    // bondGraceEpochs / bondGraceMax: epochs after bondHeight in which scores alone decide the sets, at least / at most.
    ("bondAmount", 10 * UNIT, 1, 1_000_000 * UNIT),
    ("bondUnbondBlocks", 2880, 8, 100_000_000),
    ("bondSlashBps", 5000, 1, 10_000),
    ("bondSlashRewardBps", 500, 0, 5000),
    ("bondGraceEpochs", 2, 0, 1000),
    ("bondGraceMax", 8, 0, 1000),
    // Compact prober records (`probes` module; read only from proberRecordHeight on). proberNodesMax: nodes a prober can have numbers
    // for; a record may have 2 bytes for each and probes::ROOM more. proberNodeIdle, proberNodeIdleRounds: a
    // prober's scores for a node are deleted once it has had no result of that prober for that many blocks and that many of its records.
    ("proberNodesMax", 5000, 1, PROBER_NODES_MOST),
    ("proberNodeIdle", 10_080, 1, 1_000_000),
    ("proberNodeIdleRounds", 50, 2, 100_000),
    // Locked swaps (`swap` module; read only from swapHeight on). swapMin: the least amount of a lock; addresses are free, so this is what bounds
    // the number of open locks. swapMinBlocks, swapMaxBlocks: how far ahead the end height may lie; swapMaxTime: the end time, in ms after the
    // parent's time. swapReturnsPerBlock: how many locks one block returns at most; the others follow in the next blocks.
    ("swapMin", UNIT, 1, 1_000_000 * UNIT),
    ("swapMinBlocks", 60, 1, 1_000_000),
    ("swapMaxBlocks", 10_080, 1, 1_000_000),
    ("swapMaxTime", 604_800_000, 60_000, 31_536_000_000),
    ("swapReturnsPerBlock", 1000, 1, 100_000),
];
const SAFE: f64 = 9_007_199_254_740_991.0;
const SPKI: &str = "302a300506032b6570032100";

pub fn sha(s: &str) -> String {
    hex::encode(Sha256::digest(s.as_bytes()))
}
pub fn reward(height_field: i64) -> f64 {
    let y = height_field / HALVING;
    if y >= 4 { QUEUE } else { (5 * UNIT) as f64 / 2f64.powi(y as i32) }
}
/// The one way to read a number of a block or transaction: its value, if that is a whole number of at most 2^53 - 1 (Number.isSafeInteger),
/// however it is written (below `strictBlockHeight` `5.0` is valid too). `as_i64` would not see such a number (tests/number_fields.rs).
pub fn full(v: Option<&Value>) -> Option<i64> {
    let x = v?.as_f64()?;
    if x.fract() == 0.0 && x.abs() <= SAFE { Some(x as i64) } else { None }
}
/// the height a block states (`full`)
pub fn height_of(b: &Value) -> Option<i64> { full(b.get("yukseklik")) }
/// Is every number in `v`, at any depth, written as a plain integer between -(2^53 - 1) and 2^53 - 1?
/// What is left of the spelling after reading is enough: serde_json keeps a number as an integer only if its text was digits with at most a minus
/// sign and it fits into i64 or u64. Everything with a point or an exponent, `-0`, and every larger integer became a double, which `as_i64`
/// does not give. Leading zeros and a plus sign are no JSON. Integers above i64 are not given either, the rest above 2^53 - 1 fails the range.
pub fn plain_numbers(v: &Value) -> bool {
    match v {
        Value::Number(n) => n.as_i64().map_or(false, |x| (-(SAFE as i64)..=SAFE as i64).contains(&x)),
        Value::Array(l) => l.iter().all(plain_numbers),
        Value::Object(o) => o.values().all(plain_numbers),
        _ => true,
    }
}
fn text(v: Option<&Value>) -> Option<&str> {
    v.and_then(|x| x.as_str())
}
/// the string a value becomes as an object key in JavaScript (only for loose txs before the strict rule activates)
fn js_key(v: Option<&Value>) -> String {
    match v {
        None => "undefined".into(),
        Some(Value::String(s)) => s.clone(),
        Some(Value::Null) => "null".into(),
        Some(x) => x.to_string(),
    }
}
fn js_valid(v: Option<&Value>) -> bool {
    match v {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => *b,
        Some(Value::Number(n)) => n.as_f64().map(|x| x != 0.0 && !x.is_nan()).unwrap_or(false),
        Some(Value::String(s)) => !s.is_empty(),
        Some(_) => true,
    }
}
fn is_address(s: &str) -> bool {
    s.len() == 88 && s.bytes().all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
}
fn is_name(s: &str) -> bool {
    let b = s.as_bytes();
    let letter = |c: u8| c.is_ascii_lowercase() || c.is_ascii_digit();
    !b.is_empty() && b.len() <= 32 && letter(b[0]) && letter(b[b.len() - 1]) && b.iter().all(|&c| letter(c) || c == b'-')
}
/// Commitment hash of a name registration: sha256_hex("JJ isim|" + name + "|" + salt + "|" + sender). `salt`: 32 lowercase hex chars (16 bytes).
pub fn name_commit_hash(name_: &str, salt: &str, from_: &str) -> String {
    sha(&format!("JJ isim|{}|{}|{}", name_, salt, from_))
}
fn is_salt(s: &str) -> bool { s.len() == 32 && lower_hex(s) }
pub fn name_price(name_: &str) -> i64 {
    [500, 100, 20, 5, 1][name_.chars().map(|c| c.len_utf16()).sum::<usize>().min(5) - 1] * UNIT
}
/// does the hash start with at least `difficulty` zero bits
pub fn work_ok(h: &str, difficulty: i64) -> bool {
    let mut bit = 0i64;
    for c in h.chars() {
        let v = match c.to_digit(16) { Some(v) => v, None => return false };
        if v == 0 { bit += 4; continue; }
        bit += (v.leading_zeros() - 28) as i64;
        break;
    }
    bit >= difficulty
}
/// hash * work < 2^256
pub fn work_enough(h: &str, work: i64) -> bool {
    if h.len() != 64 || work < 0 { return false; }
    let mut in_hand: u128 = 0;
    for i in (0..4).rev() {
        let part = match u64::from_str_radix(&h[i * 16..i * 16 + 16], 16) { Ok(v) => v, Err(_) => return false };
        in_hand = part as u128 * work as u128 + in_hand;
        in_hand >>= 64;
    }
    in_hand == 0
}

pub fn work_ok_bytes(o: &[u8; 32], difficulty: i64) -> bool {
    let mut bit = 0i64;
    for &x in o { if x == 0 { bit += 8; } else { bit += x.leading_zeros() as i64; break; } }
    bit >= difficulty
}
pub fn work_enough_bytes(o: &[u8; 32], work: i64) -> bool {
    if work < 0 { return false; }
    let mut in_hand: u128 = 0;
    for i in (0..4).rev() {
        let part = u64::from_be_bytes(o[i * 8..i * 8 + 8].try_into().unwrap());
        in_hand = part as u128 * work as u128 + in_hand;
        in_hand >>= 64;
    }
    in_hand == 0
}

#[derive(Clone, Debug, Default)]
pub struct Config {
    pub difficulty: i64,
    pub probers: Vec<String>,
    /// prober list changes by height (`proberSchedule`: [{ height, probers }]); the last entry at or below a height wins,
    /// before the first entry `probers` applies
    pub prober_schedule: Vec<(i64, Vec<String>)>,
    /// from this height on every prober has its own score column per (work kind, node) and the effective score is the median
    /// over the columns of the probers allowed at the height (`proberSetHeight`; see `scores`)
    pub prober_set_height: Option<i64>,
    /// from this height on a prober writes one record per round (`denemeler`, see `probes`) and single results (`deneme`) are refused
    pub prober_record_height: Option<i64>,
    pub timed_height: Option<i64>,
    pub block_time: Option<f64>,
    pub window: Option<usize>,
    pub initial_work: Option<f64>,
    pub score_height: Option<i64>,
    pub fee_height: Option<i64>,
    pub min_fee: Option<i64>,
    pub transfer_height: Option<i64>,
    pub time_height: Option<i64>,
    pub future_limit: Option<i64>,
    pub randomx_height: Option<i64>,
    /// 1 or 2 (any other value counts as 1)
    pub randomx_version: i64,
    pub randomx_epoch: Option<i64>,
    pub randomx_lag: Option<i64>,
    /// work required in the first blocks after switching to RandomX (the old method's work is meaninglessly large for RandomX)
    pub randomx_initial_work: Option<f64>,
    /// addresses allowed to sign block finality votes
    pub finality_members: Vec<String>,
    /// how many blocks back from the tip states are kept (default 300)
    pub state_depth: Option<i64>,
    /// network name (rules file "network"); none means the first (unnamed) network. The chain root depends on it: blocks of another network cannot join this chain.
    pub network: Option<String>,
    /// on a named network every tx from this height on must carry the network name (field `ag`, covered by the signature); 1 on a new named network
    pub network_sig_height: Option<i64>,
    /// from this height on, a new name registration needs a prior commitment (`isim-niyet`, commit-reveal); unset: the old one-step registration
    pub name_commit_height: Option<i64>,
    /// from this height on a block may hold at most blockMaxTxs txs and blockMaxBytes bytes of encoded JSON (whole block)
    pub block_limit_height: Option<i64>,
    /// from this height on a block has exactly the fields the block hash covers, with exact types (integer `zorluk`,
    /// array `txler`, string `kazan`, integer `nonce`) and only plain integers as numbers (`plain_numbers`): nothing outside the hash can be
    /// changed by whoever relays it
    pub strict_block_height: Option<i64>,
    /// finality version 4 (`finality` module) from this height H on
    pub finality_v2_height: Option<i64>,
    /// the start checkpoint (`finalityV2Start`: { height, hash }), a block below H that every chain must contain from H on. None with
    /// H = 1, where the network's root (height 0) is the start. A malformed entry reads as (-1, "") and `check_params` refuses it.
    pub finality_v2_start: Option<(i64, String)>,
    /// bonded finality membership (`bond` module) from this height on: the tx kinds `uye-ol` and `uye-cik`, slashing by `kanit`, and
    /// after a grace only bonded candidates in the epoch sets. Needs finalityV2Height at or below it.
    pub bond_height: Option<i64>,
    /// locked swaps (`swap` module) from this height on: the tx kinds `takas-kilit` and `takas-al`, and the return of locks that are over
    pub swap_height: Option<i64>,
    /// parameter schedule (rules `params`: [{ height, values: { name: value } }]), sorted by height; see PARAMS
    pub params: Vec<(i64, Map<String, Value>)>,
    /// first malformed value found while loading (`shape_error`, `params_of`); reported by `check_params`: such rules are refused
    pub rules_error: Option<String>,
}
/// Reads the `params` schedule. Every entry must be an object with an integer `height` >= 0 and a non-empty object
/// `values`; two entries may not share a height (which one wins would depend on file order). Anything else is reported as
/// an error instead of being skipped, so a typo can never silently leave an old value in force.
fn params_of(k: &Value) -> (Vec<(i64, Map<String, Value>)>, Option<String>) {
    let list = match k.get("params") {
        None | Some(Value::Null) => return (Vec::new(), None),
        Some(Value::Array(l)) => l,
        Some(_) => return (Vec::new(), Some("params must be a list".into())),
    };
    let mut out: Vec<(i64, Map<String, Value>)> = Vec::new();
    let mut error = None;
    for (i, e) in list.iter().enumerate() {
        let height = e.get("height").and_then(|v| v.as_i64()).filter(|h| *h >= 0);
        let values = e.get("values").and_then(|v| v.as_object()).filter(|m| !m.is_empty());
        let extra = e.as_object().map(|o| o.keys().any(|key| key != "height" && key != "values")).unwrap_or(true);
        match (height, values) {
            (Some(h), Some(m)) if !extra => {
                if out.iter().any(|(x, _)| *x == h) { error.get_or_insert(format!("params entry {}: a second entry at height {}", i, h)); }
                out.push((h, m.clone()));
            }
            _ => { error.get_or_insert(format!("params entry {} must be {{\"height\": <integer >= 0>, \"values\": {{ ... }}}} and nothing else", i)); }
        }
    }
    out.sort_by_key(|(h, _)| *h);
    (out, error)
}
/// The numbers of a rules file besides `params`: key, smallest and largest value. Heights: 0 is "never".
const INTEGERS: &[(&str, i64, i64)] = &[
    ("networkSigHeight", 0, MAX), ("timedHeight", 0, MAX), ("timeHeight", 0, MAX), ("scoreHeight", 0, MAX), ("feeHeight", 0, MAX), ("transferHeight", 0, MAX), ("nameCommitHeight", 0, MAX),
    ("proberSetHeight", 0, MAX), ("proberRecordHeight", 0, MAX), ("blockLimitHeight", 0, MAX), ("strictBlockHeight", 0, MAX), ("finalityV2Height", 0, MAX), ("bondHeight", 0, MAX), ("swapHeight", 0, MAX), ("randomxHeight", 0, MAX),
    // above 52 no block could state the first required work, 2^difficulty
    ("difficulty", 0, 52), ("initialWork", 1, MAX), ("randomxInitialWork", 1, MAX), ("blockTime", 1, MAX), ("window", 1, 1_000_000), ("futureLimit", 0, MAX), ("minFee", 0, MAX),
    ("randomxVersion", 1, 2), ("randomxEpoch", 0, MAX), ("randomxLag", 0, MAX), ("stateDepth", 0, MAX), ("finalityMin", 0, MAX),
];
const MAX: i64 = SAFE as i64;
/// The first value of a rules file that is not what its key needs. Such a value used to count as absent, so a typo could leave a rule off without
/// a word. `null` is absent; unknown keys are allowed. `params` has `params_of`, `finalityV2Start` its own message in `check_params`.
fn shape_error(k: &Value) -> Option<String> {
    let there = |name: &str| k.get(name).filter(|v| !v.is_null());
    let no = |name: &str, want: String, v: &Value| { let t = v.to_string(); Some(format!("rules: {} must be {}, not {}", name, want, if t.chars().count() > 80 { t.chars().take(80).collect::<String>() + "..." } else { t })) };
    for (name, lo, hi) in INTEGERS {
        if let Some(v) = there(name) { if !v.as_i64().map_or(false, |x| (*lo..=*hi).contains(&x)) { return no(name, format!("an integer from {} to {}", lo, hi), v); } }
    }
    let list = |v: &Value, ok: &dyn Fn(&str) -> bool| v.as_array().map_or(false, |l| l.iter().all(|x| x.as_str().map_or(false, |s| ok(s))));
    let key = |s: &str| is_address(s) && s.starts_with(SPKI);
    const KEYS: &str = "a list of addresses (88 lower-case hexadecimal characters, beginning with 302a300506032b6570032100)";
    if let Some(v) = there("network").filter(|v| !v.is_string()) { return no("network", "a text".into(), v); }
    if let Some(v) = there("probers").filter(|v| !list(v, &key)) { return no("probers", KEYS.into(), v); }
    if let Some(v) = there("seeds").filter(|v| !list(v, &|_| true)) { return no("seeds", "a list of texts".into(), v); }
    if let Some(v) = there("proberSchedule") {
        let Some(l) = v.as_array() else { return no("proberSchedule", "a list".into(), v) };
        let mut seen = HashSet::new();
        for (i, e) in l.iter().enumerate() {
            let height = e.get("height").and_then(|h| h.as_i64()).filter(|h| (0..=MAX).contains(h));
            match height {
                Some(h) if e.as_object().map_or(false, |o| o.len() == 2) && e.get("probers").map_or(false, |p| list(p, &key)) => if !seen.insert(h) { return Some(format!("rules: proberSchedule has two entries at height {}", h)); },
                _ => return no(&format!("proberSchedule entry {}", i), format!("{{\"height\": <integer >= 0>, \"probers\": <{}>}} and nothing else", KEYS), e),
            }
        }
    }
    None
}

impl Config {
    /// The start difficulty: the rules key `difficulty`, otherwise what the command line says, otherwise 16. Err: the two contradict each other.
    pub fn start_difficulty(k: &Value, given: Option<i64>) -> Result<i64, String> {
        match (k.get("difficulty").and_then(|v| v.as_i64()), given) {
            (Some(r), Some(g)) if r != g => Err(format!("the rules say difficulty {}, the command line {}", r, g)),
            (r, g) => Ok(r.or(g).unwrap_or(16)),
        }
    }
    /// From the rules file. Heights of 0 count as unset, because JavaScript treats 0 as "none". `difficulty` is for rules without that key.
    pub fn from_rules(k: &Value, difficulty: i64) -> Config {
        let height = |name: &str| k.get(name).and_then(|v| v.as_i64()).filter(|&v| v != 0);
        Config {
            difficulty: k.get("difficulty").and_then(|v| v.as_i64()).unwrap_or(difficulty),
            probers: k.get("probers").and_then(|v| v.as_array()).map(|l| l.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default(),
            timed_height: height("timedHeight"),
            block_time: k.get("blockTime").and_then(|v| v.as_f64()),
            window: k.get("window").and_then(|v| v.as_u64()).map(|v| v as usize),
            initial_work: k.get("initialWork").and_then(|v| v.as_f64()),
            score_height: height("scoreHeight"),
            fee_height: height("feeHeight"),
            min_fee: k.get("minFee").and_then(|v| v.as_i64()),
            transfer_height: height("transferHeight"),
            time_height: height("timeHeight"),
            future_limit: k.get("futureLimit").and_then(|v| v.as_i64()),
            randomx_height: height("randomxHeight"),
            randomx_version: k.get("randomxVersion").and_then(|v| v.as_i64()).unwrap_or(1),
            randomx_epoch: height("randomxEpoch"),
            randomx_lag: k.get("randomxLag").and_then(|v| v.as_i64()),
            randomx_initial_work: k.get("randomxInitialWork").and_then(|v| v.as_f64()),
            finality_members: k.get("finalityMembers").and_then(|v| v.as_array()).map(|l| l.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default(),
            state_depth: k.get("stateDepth").and_then(|v| v.as_f64()).map(|x| x as i64),
            network: k.get("network").and_then(|v| v.as_str()).filter(|a| !a.is_empty()).map(String::from),
            network_sig_height: height("networkSigHeight"),
            prober_schedule: {
                let mut l: Vec<(i64, Vec<String>)> = k.get("proberSchedule").and_then(|v| v.as_array()).map(|l| l.iter().filter_map(|e| {
                    let h = e.get("height").and_then(|v| v.as_i64())?;
                    let p = e.get("probers").and_then(|v| v.as_array())?.iter().filter_map(|x| x.as_str().map(String::from)).collect();
                    Some((h, p))
                }).collect()).unwrap_or_default();
                l.sort_by_key(|(h, _)| *h);
                l
            },
            prober_set_height: height("proberSetHeight"),
            prober_record_height: height("proberRecordHeight"),
            name_commit_height: height("nameCommitHeight"),
            block_limit_height: height("blockLimitHeight"),
            strict_block_height: height("strictBlockHeight"),
            finality_v2_height: height("finalityV2Height"),
            finality_v2_start: k.get("finalityV2Start").filter(|v| !v.is_null()).map(|v| match (v.as_object().map(|o| o.len()), v["height"].as_i64(), v["hash"].as_str()) {
                (Some(2), Some(h), Some(x)) => (h, x.to_string()),
                _ => (-1, String::new()),
            }),
            bond_height: height("bondHeight"),
            swap_height: height("swapHeight"),
            params: params_of(k).0,
            rules_error: shape_error(k).or(params_of(k).1),
        }
    }
    /// height and hash of the start checkpoint on the chain with root `root`
    fn v2_start(&self, root: &str) -> Option<(i64, String)> {
        self.finality_v2_height?;
        Some(self.finality_v2_start.clone().unwrap_or_else(|| (0, root.to_string())))
    }
    /// finality v2 is on for a block at `height` (finalityV2Height set and reached)
    pub fn v2_on(&self, height: i64) -> bool { self.finality_v2_height.map(|h| height >= h).unwrap_or(false) }
    /// Value of a parameter for a block at `height`: from the last schedule entry at or below the height that sets it, otherwise the default.
    pub fn param(&self, name: &str, height: i64) -> i64 {
        self.params.iter().rev().filter(|(h, _)| *h <= height).find_map(|(_, m)| m.get(name).and_then(|v| v.as_i64()))
            .or_else(|| PARAMS.iter().find(|p| p.0 == name).map(|p| p.1))
            .unwrap_or_else(|| panic!("unknown parameter {}", name))
    }
    /// Rejects a schedule with an unknown name, a bad height, a value that is not an integer in [min, max], nameCommitMinAge >= nameCommitMaxAge
    /// or nameGraceBlocks <= nameCommitMaxAge at any height, or a largest nameCommitMaxAge (default and every entry) not below the smallest
    /// nameGraceBlocks (default and every entry). The last rule is what keeps `name_free_at` complete (see there) across schedule changes.
    pub fn check_params(&self) -> Result<(), String> {
        if let Some(e) = &self.rules_error { return Err(e.clone()); }
        // the old forms of blocks and transactions exist only on the first, unnamed chain: a network with a name has times, the strict
        // block form and the fee rule (with it the limits of the queue) from its first block on
        if self.network.is_some() {
            for (key, from) in [("timedHeight", self.timed_height), ("strictBlockHeight", self.strict_block_height), ("feeHeight", self.fee_height)] {
                if from != Some(1) { return Err(format!("a network with a name needs {} 1 (it is {})", key, from.map_or("not set".into(), |h| h.to_string()))); }
            }
        }
        for (h, m) in &self.params {
            if *h < 0 { return Err("params: every entry needs a non-negative integer height".into()); }
            for (name, v) in m {
                let (_, _, lo, hi) = PARAMS.iter().find(|p| p.0 == name).ok_or_else(|| format!("params: unknown parameter '{}' at height {}", name, h))?;
                if name == "finalityCheckpointEvery" && v.as_i64() != Some(1) { return Err(format!("params: finalityCheckpointEvery at height {} must be 1: other values are not validated", h)); }
                match v.as_i64() { Some(x) if (*lo..=*hi).contains(&x) => {} _ => return Err(format!("params: {} at height {} must be an integer in [{}, {}]", name, h, lo, hi)) }
            }
        }
        for h in std::iter::once(0).chain(self.params.iter().map(|(h, _)| *h)) {
            if self.param("nameCommitMinAge", h) >= self.param("nameCommitMaxAge", h) { return Err(format!("params: nameCommitMinAge must be below nameCommitMaxAge (height {})", h)); }
            if self.param("nameGraceBlocks", h) <= self.param("nameCommitMaxAge", h) { return Err(format!("params: nameGraceBlocks must be above nameCommitMaxAge (height {})", h)); }
        }
        let all = |name: &'static str| -> Vec<i64> { std::iter::once(PARAMS.iter().find(|p| p.0 == name).unwrap().1).chain(self.params.iter().filter_map(|(_, m)| m.get(name).and_then(|v| v.as_i64()))).collect() };
        let (n_max, g_min) = (all("nameCommitMaxAge").into_iter().max().unwrap(), all("nameGraceBlocks").into_iter().min().unwrap());
        if n_max >= g_min { return Err(format!("params: every nameCommitMaxAge (largest {}) must be below every nameGraceBlocks (smallest {})", n_max, g_min)); }
        // finality v2: a running node switches only to forks whose blocks it still has states for, which reach stateDepth blocks
        // below its tip (see the finality module); every epoch must be longer, so that two branches a node can switch between
        // share the snapshot blocks of the epochs they count with. The start checkpoint must be one block for every chain: the root, or a
        // block the rules name.
        if self.finality_v2_height.is_none() && self.finality_v2_start.is_some() { return Err("finalityV2Start needs finalityV2Height".into()); }
        if let Some(f) = self.finality_v2_height {
            match &self.finality_v2_start {
                _ if f < 1 => return Err(format!("finalityV2Height {} must be at least 1", f)),
                None if f > 1 => return Err(format!("finalityV2Height {} needs finalityV2Start {{\"height\": S, \"hash\": ...}}, a block below it that is already on the chain (only a new network starts at height 1 without it)", f)),
                Some(_) if f == 1 => return Err("finalityV2Start must not be set with finalityV2Height 1: the start is the network's root".into()),
                Some((s, x)) if *s < 1 || *s >= f || x.len() != 64 || !lower_hex(x) => return Err(format!("finalityV2Start must be {{\"height\": S, \"hash\": <64 lower-case hex>}} with 1 <= S < finalityV2Height {}", f)),
                _ => {}
            }
            // without the strict form one proof of work has several block hashes (RandomX covers the value of the nonce, the hash its
            // spelling: 5 and 5.0), and the hash decides who may join a member set (`finality::change_rank`)
            if !self.strict_block_height.map_or(false, |s| s <= f) {
                return Err(format!("finalityV2Height {} needs strictBlockHeight at or below it (it is {}); on a running chain set both to the same future height", f, self.strict_block_height.map_or("not set".into(), |s| s.to_string())));
            }
            let depth = self.state_depth.unwrap_or(300);
            if let Some(e) = all("finalityEpochBlocks").into_iter().find(|e| *e <= depth) { return Err(format!("params: finalityEpochBlocks {} must be above stateDepth {}", e, depth)); }
            // epochs are numbered floor(h / E) from the start block on: E (and K, which decides which epoch sets are kept) cannot
            // change after activation
            for name in ["finalityEpochBlocks", "finalitySpanEpochs"] {
                let base = self.param(name, f - 1);
                if self.params.iter().any(|(h, m)| *h > f - 1 && m.get(name).map(|v| v.as_i64() != Some(base)).unwrap_or(false)) {
                    return Err(format!("params: {} cannot change after finalityV2Height - 1", name));
                }
            }
            for h in std::iter::once(0).chain(self.params.iter().map(|(h, _)| *h)) {
                if self.param("finalitySpanEpochs", h) < 2 { return Err(format!("params: finalitySpanEpochs must be at least 2 (height {}): a normal link spans up to two epochs", h)); }
                if self.param("finalityInactivityBlocks", h) < self.param("finalityEpochBlocks", h) { return Err(format!("params: finalityInactivityBlocks must be at least finalityEpochBlocks (height {})", h)); }
            }
        }
        // bonds: the bond must outlast membership by W = 2E wherever it can start unbonding (see the `bond` module)
        if let Some(b) = self.bond_height {
            if !self.finality_v2_height.map(|f| f <= b).unwrap_or(false) { return Err(format!("bondHeight {} needs finalityV2Height at or below it", b)); }
            for h in std::iter::once(b).chain(self.params.iter().map(|(h, _)| *h).filter(|h| *h > b)) {
                let (u, e) = (self.param("bondUnbondBlocks", h), self.param("finalityEpochBlocks", h));
                if u < 4 * e { return Err(format!("params: bondUnbondBlocks {} must be at least 4 times finalityEpochBlocks {} (height {})", u, e, h)); }
                if self.param("bondGraceEpochs", h) > self.param("bondGraceMax", h) { return Err(format!("params: bondGraceEpochs must not be above bondGraceMax (height {})", h)); }
            }
        }
        // locks: an end time needs block times; the id of a lock covers the text of its transaction, so it needs the strict forms; and a
        // return that gives back less than the fee of `takas-al` must not exist
        if let Some(s) = self.swap_height {
            for (key, from) in [("timedHeight", self.timed_height), ("feeHeight", self.fee_height), ("strictBlockHeight", self.strict_block_height)] {
                if !from.map_or(false, |x| x <= s) { return Err(format!("swapHeight {} needs {} at or below it", s, key)); }
            }
            // the longest claim has to fit into a transaction (`swap::SECRET_MAX`)
            if self.network.as_ref().map_or(false, |n| n.encode_utf16().count() > 32) { return Err("swapHeight needs a network name of at most 32 characters".into()); }
            for h in std::iter::once(s).chain(self.params.iter().map(|(h, _)| *h).filter(|h| *h > s)) {
                if self.param("swapMinBlocks", h) > self.param("swapMaxBlocks", h) { return Err(format!("params: swapMinBlocks must not be above swapMaxBlocks (height {})", h)); }
                if self.param("swapMin", h) < self.min_fee.unwrap_or(MIN_FEE) { return Err(format!("params: swapMin must be at least minFee (height {})", h)); }
            }
        }
        // per-prober columns need a start value below THRESHOLD: before `scoreHeight` it is 0.7, and the probers that have not
        // reported a node would alone count it as a member (see `scores`)
        if let Some(p) = self.prober_set_height {
            if !self.score_height.map(|s| s <= p).unwrap_or(false) { return Err(format!("proberSetHeight {} needs scoreHeight at or below it", p)); }
        }
        // a record writes all its results into its prober's own columns, so the order of records in a block cannot change a score. Every
        // prober can write a full record into the same block, and block builders do not count bytes: together at most a quarter of a block
        if let Some(r) = self.prober_record_height {
            if !self.prober_set_height.map_or(false, |p| p <= r) { return Err(format!("proberRecordHeight {} needs proberSetHeight at or below it", r)); }
            let changes = self.params.iter().map(|(h, _)| *h).chain(self.prober_schedule.iter().map(|(h, _)| *h)).chain(self.block_limit_height);
            for h in std::iter::once(r).chain(changes.filter(|h| *h > r)).filter(|h| self.block_limit_height.map_or(false, |b| *h >= b)) {
                let (bytes, block) = (prober_set(self, h).len() as i64 * probes::size_limit(self.param("proberNodesMax", h)), self.param("blockMaxBytes", h));
                if bytes > block / 4 { return Err(format!("params: the records of all probers together ({} bytes: 2 x proberNodesMax + {} each) must fit into a quarter of blockMaxBytes {} (height {})", bytes, probes::ROOM, block, h)); }
            }
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Name {
    pub owner: String,
    pub expiry: i64,
    /// height of the registration that started the current ownership (transfer and renewal keep it); -1 for records from before nameCommitHeight
    pub reg: i64,
    /// last height covered by the previous ownership (its expiry, plus its grace if it had one, as computed at `reg`); -1 if none or before nameCommitHeight
    pub prev_end: i64,
}
/// A name record gets grace (nameGraceBlocks after its expiry) if it expires at or after nameCommitHeight; earlier expiries get none.
fn has_grace(k: &Name, config: &Config) -> bool {
    config.name_commit_height.map(|b| k.expiry >= b).unwrap_or(false)
}
/// Last height the record's current ownership covers, read at height `h`: the expiry, plus the grace if it has one.
pub fn name_end(k: &Name, config: &Config, h: i64) -> i64 {
    if has_grace(k, config) { k.expiry + config.param("nameGraceBlocks", h) } else { k.expiry }
}
/// Is the name taken at height `h` (live, or in grace): the one test of whether a name resolves and who holds it. Without nameCommitHeight: expiry >= h.
pub fn name_taken(k: &Name, config: &Config, h: i64) -> bool {
    h <= name_end(k, config, h)
}
/// Was the name free at commitment height `c`, judged at reveal height `h` (h - N_max <= c < h) from the current record `k` alone?
/// Free if c lies in the gap before the current ownership (prev_end < c < reg) or after its end (c > name_end). Strict: a commitment mined in the
/// same block as the registration (c == reg) counts as not free.
/// Why the current record is enough: every ownership started at r covers at least r + NAME_YEAR + G_min (expiry is at least a year after the
/// registration, and a registration after nameCommitHeight gets grace). A second registration can only start after the previous ownership has
/// ended, so two registrations after c would need h - c > NAME_YEAR + G_min, while h - c <= N_max < G_min (check_params). So at most the current
/// registration starts after c; if c < reg, the only ownership that could cover c is the previous one, which ends at prev_end.
/// Transfers and renewals do not start an ownership, so they do not change reg.
pub fn name_free_at(k: Option<&Name>, config: &Config, c: i64, h: i64) -> bool {
    match k { None => true, Some(k) => (k.prev_end < c && c < k.reg) || c > name_end(k, config, h) }
}
/// A name commitment (`isim-niyet`), keyed by (sender, hash) in State::commits
#[derive(Clone, Debug, PartialEq)]
pub struct Commit {
    /// height of the block holding the commitment
    pub height: i64,
    /// locked deposit: taken from the balance, still part of the supply; 0 once used
    pub deposit: i64,
    pub used: bool,
}
/// The state after a block. The last `stateDepth` blocks keep theirs, also those on side branches, and the next block on any of them starts from a
/// copy. What grows is in `PMap`s (see there): a copy costs some pointers, and a block adds only the parts it changed.
///
/// Why not one full state and, per block, the old values of what it changed. Measured for 301 states (one payment and 5 paid nodes a block, or 5 payments and
/// 100 nodes; a block checks signatures for 0.05 ms each on top):
///
/// | addresses, nodes | a full copy per block | shared parts | one state and old values |
/// |---|---|---|---|
/// | 1,000, 5 | 69 MB, 0.11 ms | 1.8 MB, 0.008 ms | 0.4 MB, 0.002 ms |
/// | 1,000, 100 | 177 MB, 0.31 ms | 9.3 MB, 0.09 ms | 2.9 MB, 0.02 ms |
/// | 100,000, 100 | about 8 GB, 26 ms | 43 MB, 0.3 ms | 18 MB, 0.06 ms |
///
/// Both do. But the one state would have to be moved whenever a block extends another branch, a transaction in the middle of a block is refused, or somebody asks
/// for another block's state (finality votes, `/confirmed`, a deep resync that hands states over). Each move takes back every kind of change, in the right
/// order, and a mistake there splits the network. Here nothing is ever taken back.
#[derive(Clone, Debug, Default)]
pub struct State {
    pub balance: PMap<str, i64>,
    pub seq: PMap<str, i64>,
    /// work kind -> node -> score
    pub score: PMap<str, PMap<str, f64>>,
    pub supply: i64,
    pub reward_address: PMap<str, String>,
    pub names: PMap<str, Name>,
    pub height: i64,
    /// from `proberSetHeight` on: one score column per prober, work kind -> node -> prober -> score. Each probe tx updates only the
    /// column of its own prober. `score` then keeps only its work-kind keys (its values are moved here by `begin_block`).
    /// Never read directly: the effective score comes from `scores`.
    pub prober_score: PMap<str, PMap<str, PMap<str, f64>>>,
    /// from `proberRecordHeight` on: per prober the nodes its records name by number
    pub probe_lists: PMap<str, probes::ProbeList>,
    /// name commitments by (sender, hash); only filled from config.name_commit_height on. Supply = sum of balances + sum of locked deposits.
    /// Keyed by sender too: the hash covers the sender, so another sender's copy of a hash can never be revealed and must not block the owner's commitment.
    pub commits: PMap<(String, String), Commit>,
    /// bonds of finality members, locked and unbonding; only filled from config.bond_height on.
    /// Supply = sum of balances + locked name deposits + bonds + locked swaps.
    pub bonds: Bonds,
    /// coins locked for swaps; only filled from config.swap_height on
    pub swaps: Swaps,
    /// `zaman` of the block this state belongs to (0 without one). While the transactions of the next block are applied it is still the parent's.
    pub time: i64,
    /// finality v2 data of this block's branch (`finality::ChainFinality`): Some from the start checkpoint on, None before it, on a chain
    /// without it, and whenever finalityV2Height is not set. It holds the first member set, so the state of the start block need not be kept. Kept here so that it belongs to a block like the rest of the
    /// state, follows reorgs and is pruned with the state by `prune_tree`.
    pub finality: Option<Arc<fin::ChainFinality>>,
}
impl State {
    pub fn empty() -> State {
        let mut d = State::default();
        for (work, _) in SHARE { d.score.insert(work, PMap::new()); }
        d
    }
}

/// signed body of a tx: the `imza` field is removed, the remaining fields are written in the same order
pub(crate) fn body(t: &Map<String, Value>) -> String {
    let mut g = t.clone();
    g.shift_remove("imza");
    Value::Object(g).to_string()
}
fn lower_hex(s: &str) -> bool {
    s.bytes().all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
}
/// The only accepted format: address = ed25519 public key (88 chars, lowercase hex), signature = 128 chars lowercase hex.
/// Is the public key canonical: y (without the sign bit in the last byte) must be less than p = 2^255 - 19.
fn canonical_key(b: &[u8; 32]) -> bool {
    let mut y = *b; y[31] &= 0x7f;
    let p: [u8; 32] = [0xed, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0x7f];
    for i in (0..32).rev() { if y[i] != p[i] { return y[i] < p[i]; } }
    false
}
pub fn sig_valid(address: &str, sig: &str, message: &[u8]) -> bool {
    if address.len() != 88 || !address.starts_with(SPKI) || !lower_hex(address) || sig.len() != 128 || !lower_hex(sig) { return false; }
    let (key, sig) = match (hex::decode(&address[24..]), hex::decode(sig)) { (Ok(a), Ok(i)) => (a, i), _ => return false };
    let (key, sig): ([u8; 32], [u8; 64]) = match (key.try_into(), sig.try_into()) { (Ok(a), Ok(i)) => (a, i), _ => return false };
    // verify_strict: rejects small-order (weak) keys and R; with plain verify, the identity-point address had a "valid signature" for every message (tests/signature_edge_cases.rs)
    if !canonical_key(&key) { return false; }
    match VerifyingKey::from_bytes(&key) { Ok(k) => k.verify_strict(message, &Signature::from_bytes(&sig)).is_ok(), Err(_) => false }
}
fn sig_ok(t: &Map<String, Value>, address: Option<&str>) -> bool {
    match (address, text(t.get("imza"))) { (Some(a), Some(i)) => sig_valid(a, i, body(t).as_bytes()), _ => false }
}
/// Is this transaction signed by the address it names as its sender?
pub fn signed_by_sender(t: &Value) -> bool { t.as_object().map_or(false, |o| sig_ok(o, text(t.get("gon")))) }
pub fn fee_on(d: &State, config: &Config) -> bool {
    config.fee_height.map(|b| d.height >= b).unwrap_or(false)
}
pub fn name_commit_on(d: &State, config: &Config) -> bool {
    config.name_commit_height.map(|b| d.height >= b).unwrap_or(false)
}
/// Under the commit-reveal rule `isim` may carry `tuz` and the `isim-niyet` kind exists; before it the field lists are unchanged.
/// `uye-ol` and `uye-cik` exist from `bondHeight` on.
/// `takas-kilit` and `takas-al` from `swapHeight` on.
fn allowed_fields(kind: &str, commit_on: bool, bond_on: bool, swap_on: bool) -> Option<&'static [&'static str]> {
    Some(match kind {
        "takas-kilit" if swap_on => &["tur", "gon", "al", "miktar", "ozet", "son", "vakit", "sira", "ucret", "imza"],
        "takas-al" if swap_on => &["tur", "gon", "kilit", "acar", "sira", "ucret", "imza"],
        "isim" if commit_on => &["tur", "gon", "isim", "sira", "tuz", "imza"],
        "isim-niyet" if commit_on => &["tur", "gon", "ozet", "depozito", "sira", "ucret", "imza"],
        "uye-ol" | "uye-cik" if bond_on => &["tur", "gon", "sira", "ucret", "imza"],
        "para" => &["tur", "gon", "al", "miktar", "ucret", "sira", "imza"],
        "deneme" => &["tur", "gon", "dugum", "is", "basari", "sira", "imza"],
        "bag" => &["tur", "gon", "odul", "sira", "damga", "imza"],
        "isim" => &["tur", "gon", "isim", "sira", "imza"],
        "devir" => &["tur", "gon", "isim", "al", "ucret", "sira", "imza"],
        _ => return None,
    })
}
/// fee that goes to the block's miner
/// Fee-free system tx: node probes (deneme, denemeler) and reward address binding (bag)
pub fn system_call(t: &Value) -> bool { matches!(text(t.get("tur")), Some("deneme") | Some(probes::KIND) | Some("bag")) }
/// Free record: a fee-free system tx other than a node probe (today: `bag`, the reward address binding). Anyone can send these for nothing,
/// so the pending queue (relay policy only, not a consensus rule) caps them: FREE_PER_SENDER per sender, FREE_TOTAL in all, oldest evicted first.
/// Probes (`deneme`, `denemeler`) come only from configured probers and keep their old treatment (never evicted, not counted).
pub fn free_record(t: &Value) -> bool { text(t.get("tur")) == Some("bag") }
/// Queue policy: at most this many free records per sender in the pending queue
pub const FREE_PER_SENDER: usize = 2;
/// Queue policy: at most this many free records in the whole pending queue (when full, the oldest one leaves for a new one)
pub const FREE_TOTAL: usize = 500;
/// At most this many system txs are moved to the front of a block: node probes must not starve when the network is busy, but must not fill the block either.
pub const SYSTEM_DIR: usize = 20;
/// Order in which the queue enters a block: higher fee first (the miner takes the fees; when the network is busy, paying more jumps the queue).
/// Txs of the same sender keep their own order (so sequence numbers stay valid). The first SYSTEM_DIR system txs go to the very front.
/// Block validity does not depend on this order: it is only the block builder's choice, not a rule change.
pub fn fee_order(pending: &[Value]) -> Vec<&Value> {
    use std::cmp::Reverse;
    use std::collections::{BinaryHeap, VecDeque};
    let mut person: BTreeMap<String, VecDeque<usize>> = BTreeMap::new();
    for (i, t) in pending.iter().enumerate() { person.entry(js_key(t.get("gon"))).or_default().push_back(i); }
    let priority = |i: usize| if system_call(&pending[i]) { i64::MAX } else { tx_fee(&pending[i]) };
    let mut heap: BinaryHeap<(i64, Reverse<usize>, String)> = BinaryHeap::new();      // (priority, earliest first, sender)
    for (g, l) in person.iter() { if let Some(&i) = l.front() { heap.push((priority(i), Reverse(i), g.clone())); } }
    let (mut seq, mut system_left) = (Vec::with_capacity(pending.len()), SYSTEM_DIR);
    while let Some((prior, Reverse(i), g)) = heap.pop() {
        if prior == i64::MAX { if system_left == 0 { heap.push((tx_fee(&pending[i]), Reverse(i), g)); continue; } system_left -= 1; }
        seq.push(&pending[i]);
        let l = person.get_mut(&g).unwrap();
        l.pop_front();
        if let Some(&n) = l.front() { heap.push((priority(n), Reverse(n), g)); }
    }
    seq
}
pub fn tx_fee(t: &Value) -> i64 {
    // `isim-niyet` exists only under the commit-reveal rule, `uye-ol` and `uye-cik` only from bondHeight on, `takas-kilit` and `takas-al` from swapHeight on; before it such a tx is invalid and never reaches a block or the queue
    match text(t.get("tur")) { Some("para") | Some("devir") | Some("isim-niyet") | Some("uye-ol") | Some("uye-cik") | Some("takas-kilit") | Some("takas-al") => full(t.get("ucret")).unwrap_or(0), _ => 0 }
}

/// The least fee with which a waiting tx that pays `fee` can be replaced (node policy, see `Chain::replace_tx`): a quarter more, and at
/// least the minimum fee more. The quarter bounds how often one tx can be replaced, whatever the sender owns: see `tests/replace_tx.rs`.
pub fn replacement_fee(fee: i64, min_fee: i64) -> i64 { fee.saturating_add((fee / 4 + i64::from(fee % 4 != 0)).max(min_fee).max(1)) }
/// The most a tx takes from its sender's balance (what it brings back, such as a deposit, is left out). `takas-al` takes its fee from the lock.
fn most_spent(t: &Value, config: &Config, height: i64) -> i64 {
    let n = |k: &str| full(t.get(k)).unwrap_or(0).max(0);
    let other = match text(t.get("tur")) {
        Some("takas-al") => return 0,
        Some("para") | Some("takas-kilit") => n("miktar"),
        Some("isim-niyet") => n("depozito"),
        Some("isim") => text(t.get("isim")).map_or(0, name_price),
        Some("uye-ol") => config.param("bondAmount", height),
        _ => 0,
    };
    other.saturating_add(tx_fee(t).max(0))
}

/// Applies a tx to the state. None if ok, otherwise the error name.
/// the probers allowed at a height: the last `proberSchedule` entry at or below it, otherwise `probers`
pub fn probers_at(config: &Config, height: i64) -> &[String] {
    config.prober_schedule.iter().rev().find(|(h, _)| *h <= height).map(|(_, p)| p.as_slice()).unwrap_or(&config.probers)
}
fn prober_columns(config: &Config, height: i64) -> bool { config.prober_set_height.map(|h| height >= h).unwrap_or(false) }
/// probers write compact records (`denemeler`) at this height, and no single results
pub fn probe_records(config: &Config, height: i64) -> bool { config.prober_record_height.map(|h| height >= h).unwrap_or(false) }
/// score of a node no prober has reported yet: 0.5 from `scoreHeight` on, 0.7 before
fn start_score(config: &Config, height: i64) -> f64 { if config.score_height.map(|b| height >= b).unwrap_or(false) { 0.5 } else { 0.7 } }
/// the probers allowed at a height, sorted, each once (a key listed twice in the rules still counts once)
fn prober_set(config: &Config, height: i64) -> std::collections::BTreeSet<&str> { probers_at(config, height).iter().map(|s| s.as_str()).collect() }

/// The effective score of every node for a work kind, at the state's own height. This is the ONLY reader of scores: membership
/// (finality members, reward split) and every API that shows a score go through it.
/// - Before `proberSetHeight`: the single score map, as before.
/// - From `proberSetHeight` on: for each node with a column of at least one prober allowed at the height, the median over the
///   columns of ALL allowed probers; a prober that has not reported the node counts with the start value. With an even count the
///   lower of the two middle values is taken. So fewer than half of the allowed probers can neither lift a node whose other
///   columns are below THRESHOLD over it, nor pull a node whose other columns are at or above THRESHOLD under it.
///   This needs a start value below THRESHOLD: with the old start value 0.7 the silent probers alone would count a node as a
///   member, so `check_params` refuses `proberSetHeight` below `scoreHeight`.
///   A prober that joins through `proberSchedule` starts from the effective score, not the start value (`begin_block`).
///   With one prober the median of one value is that value itself: the result is bit for bit the old score.
pub fn scores(d: &State, config: &Config, work: &str) -> BTreeMap<String, f64> {
    if !prober_columns(config, d.height) { return d.score.get(work).map(|m| m.iter().map(|(n, p)| (n.to_string(), *p)).collect()).unwrap_or_default(); }
    median_scores(d, config, work, d.height)
}
/// the median rule of `scores`, with the prober set and start value of `height`
fn median_scores(d: &State, config: &Config, work: &str, height: i64) -> BTreeMap<String, f64> {
    let (probers, start) = (prober_set(config, height), start_score(config, height));
    d.prober_score.get(work).map(|m| m.iter().filter_map(|(node, columns)| {
        if !probers.iter().any(|q| columns.contains_key(*q)) { return None; }
        let mut v: Vec<f64> = probers.iter().map(|q| columns.get(*q).copied().unwrap_or(start)).collect();
        v.sort_by(|a, b| a.total_cmp(b));
        Some((node.to_string(), v[(v.len() - 1) / 2]))
    }).collect()).unwrap_or_default()
}
/// `scores` for every work kind (for APIs and state dumps)
pub fn all_scores(d: &State, config: &Config) -> BTreeMap<String, BTreeMap<String, f64>> {
    d.score.keys().map(|work| (work.to_string(), scores(d, config, work))).collect()
}
/// Start of a block, after `d.height` is set and before its txs: probers that join at this height get a column.
/// A joining prober's column, for every (work kind, node) that has a column, is the EFFECTIVE score of the previous height (all
/// computed from the state before any joiner is added, so the order of joiners does not matter). Adding copies of the lower median
/// to a list keeps its lower median, so at a join block no effective score and no membership changes; the new prober then moves
/// only its own column through its own reports. (A prober that leaves is dropped from the count and pruned by `end_block`.)
/// The first block from `proberSetHeight` on is the same rule with every allowed prober joining: the effective score of the
/// previous height is the old single score, which then leaves `score` (only its work-kind keys stay).
pub fn begin_block(d: &mut State, config: &Config) {
    if !prober_columns(config, d.height) { return; }
    let now = prober_set(config, d.height);
    if !prober_columns(config, d.height - 1) {
        if now.is_empty() { return; }
        let old = d.score.clone();
        for (work, m) in &old {
            for (node, p) in m {
                let columns = d.prober_score.entry(work).or_default().entry(node).or_default();
                for q in &now { columns.insert(*q, *p); }
            }
            d.score.insert(work, PMap::new());
        }
        return;
    }
    let before = prober_set(config, d.height - 1);
    let joined: Vec<&str> = now.difference(&before).copied().collect();
    if joined.is_empty() { return; }
    let works: Vec<String> = d.prober_score.keys().map(String::from).collect();
    let seeds: Vec<(String, BTreeMap<String, f64>)> = works.into_iter().map(|w| { let e = median_scores(d, config, &w, d.height - 1); (w, e) }).collect();
    for (work, effective) in seeds {
        let m = d.prober_score.get_mut(&work).unwrap();
        for (node, p) in effective {
            let columns = m.get_mut(&node).unwrap();
            for q in &joined { columns.insert(*q, p); }
        }
    }
}
/// End of a block (from `proberSetHeight` on): pruning. Columns of probers not allowed at this height are removed, and a node left
/// without columns is removed. Both are invisible to `scores` at this height (it ignores such columns and such nodes); they keep the
/// state from growing with every prober that ever existed (a prober that rejoins gets a fresh column from `begin_block`). Nodes are not pruned here otherwise: before `proberRecordHeight` every probed
/// node stays in the state; growth is (nodes probed) x (work kinds) x (allowed probers), and only allowed probers add entries. From
/// `proberRecordHeight` on a prober's own records take out the nodes it has given up (`apply_record`).
/// Deterministic: it depends only on the state, the height and the rules; every block has its own state, so a reorg replays it.
pub fn end_block(d: &mut State, config: &Config) {
    if !prober_columns(config, d.height) { return; }
    let probers = prober_set(config, d.height);
    let old = columns(d, |_, q| !probers.contains(q));
    drop_columns(d, &old);
    d.probe_lists.retain(|q, _| probers.contains(q));
}
/// the score columns for which `which(node, prober)` holds, as (work kind, node, prober). Found first and written after, because a place that is only looked at
/// stays shared with the states before.
fn columns(d: &State, which: impl Fn(&str, &str) -> bool) -> Vec<(String, String, String)> {
    let mut l = Vec::new();
    for (work, m) in &d.prober_score { for (node, c) in m { for q in c.keys() { if which(node, q) { l.push((work.into(), node.into(), q.into())); } } } }
    l
}
/// Takes columns out, and a node that has none left. (A node never has none otherwise: it comes in with a column.)
fn drop_columns(d: &mut State, l: &[(String, String, String)]) {
    for (work, node, q) in l {
        let Some(m) = d.prober_score.get_mut(work) else { continue };
        let Some(c) = m.get_mut(node) else { continue };
        c.remove(q);
        if c.is_empty() { m.remove(node); }
    }
}
/// strict block form (from `strictBlockHeight`): only the fields the block hash covers, with exact types, and plain integers for all numbers
/// (a walk over the block that allocates nothing, after the size check and before signatures and proof of work). `records`: finality v2
/// is on at the block's height, so the records field (`oylar`, hashed as `v`) is allowed too, as an array.
fn strict_block_ok(b: &Value, timed: bool, records: bool) -> bool {
    const UNTIMED: [&str; 8] = ["hash", "yukseklik", "onceki", "kazan", "zorluk", "txler", "odeme", "nonce"];
    let o = match b.as_object() { Some(o) => o, None => return false };
    let allowed = |k: &str| UNTIMED.contains(&k) || (timed && (k == "zaman" || k == "is")) || (records && k == fin::RECORDS_FIELD);
    o.keys().all(|k| allowed(k))
        && b.get(fin::RECORDS_FIELD).map(|v| v.is_array()).unwrap_or(true)
        && b["zorluk"].as_i64().is_some()
        && b["nonce"].as_u64().is_some()
        && b["kazan"].is_string()
        && b["txler"].is_array()
        && b["odeme"].is_object()
        && plain_numbers(b)
}
pub fn apply_tx(d: &mut State, t: &Value, config: &Config) -> Option<&'static str> {
    let t = match t.as_object() { Some(t) => t, None => return Some("sig") };
    let strict = fee_on(d, config);
    let commit_on = name_commit_on(d, config);
    let bonds = BondRules::at(config, d.height);
    let swaps = SwapRules::at(config, d.height);
    let kind = text(t.get("tur"));
    if probe_records(config, d.height) {
        match kind { Some(probes::KIND) => return apply_record(d, t, config), Some("deneme") => return Some("kind"), _ => {} }
    }
    if strict {
        let permission = match kind.and_then(|k| allowed_fields(k, commit_on, bonds.is_some(), swaps.is_some())) { Some(i) => i, None => return Some("kind") };
        if t.keys().any(|k| !permission.contains(&k.as_str()) && !(k == "ag" && config.network.is_some())) || Value::Object(t.clone()).to_string().encode_utf16().count() > TX_SIZE { return Some("format"); }
    }
    // Network name: on a named network a tx carries the network name (field `ag`; the signature covers the whole body, so it covers this too).
    // A tx carrying another network's name never passes; a tx without a name does not pass after `networkSigHeight`. On the unnamed (first)
    // network a tx carrying an `ag` field never passes (with the fee rule on it was already rejected as "format"; now "network" at every height).
    // So a tx of one network cannot be replayed on another.
    match (config.network.as_deref(), t.get("ag")) {
        (Some(a), Some(v)) => if v.as_str() != Some(a) { return Some("network"); },
        (Some(_), None) => if config.network_sig_height.map(|b| d.height >= b).unwrap_or(false) { return Some("network"); },
        (None, Some(_)) => return Some("network"),          // on the unnamed network a tx carrying a network name (another network's tx) never passes
        (None, None) => {}
    }
    let from_ = text(t.get("gon"));
    if !sig_ok(t, from_) { return Some("sig"); }
    let from_ = from_.unwrap().to_string();
    let seq = *d.seq.get(&from_).unwrap_or(&0);
    if t.get("sira").and_then(|v| v.as_f64()) != Some(seq as f64) { return Some("seq"); }
    let at_least = config.min_fee.unwrap_or(MIN_FEE);
    match kind {
        Some("para") => {
            let (amount, fee) = match (full(t.get("miktar")), full(t.get("ucret"))) { (Some(m), Some(u)) if m > 0 && u >= 0 => (m, u), _ => return Some("amount") };
            if strict && !text(t.get("al")).map(is_address).unwrap_or(false) { return Some("recipient"); }
            if strict && fee < at_least { return Some("fee"); }
            if *d.balance.get(&from_).unwrap_or(&0) < amount + fee { return Some("balance"); }
            *d.balance.entry(from_.clone()).or_insert(0) -= amount + fee;
            *d.balance.entry(js_key(t.get("al"))).or_insert(0) += amount;
        }
        Some("deneme") => {
            if !probers_at(config, d.height).contains(&from_) { return Some("unauthorized"); }
            let work = match text(t.get("is")) { Some(i) if d.score.contains_key(i) => i.to_string(), _ => return Some("work") };
            if strict && (!text(t.get("dugum")).map(is_address).unwrap_or(false) || !t.get("basari").map(|v| v.is_boolean()).unwrap_or(false)) { return Some("format"); }
            let first_ = start_score(config, d.height);
            // the same update in both cases (same operations in the same order); from `proberSetHeight` on it goes to the prober's own column
            let p = if prober_columns(config, d.height) {
                d.prober_score.entry(work).or_default().entry(js_key(t.get("dugum"))).or_default().entry(from_.clone()).or_insert(first_)
            } else {
                d.score.get_mut(&work).unwrap().entry(js_key(t.get("dugum"))).or_insert(first_)
            };
            count_result(p, js_valid(t.get("basari")));
        }
        Some("bag") => {
            let reward = match text(t.get("odul")) { Some(o) if is_address(o) => o.to_string(), _ => return Some("reward") };
            if strict && !(full(t.get("damga")).map(|x| x >= 0).unwrap_or(false) && work_ok(&sha(&body(t)), BIND_BITS as i64)) { return Some("stamp"); }
            d.reward_address.insert(from_.clone(), reward);
        }
        Some("isim") => {
            let name_ = match text(t.get("isim")) { Some(i) if is_name(i) => i.to_string(), _ => return Some("name-format") };
            let log = d.names.get(&name_).cloned();
            let price = name_price(&name_);
            if commit_on { return name_reveal(d, t, config, &from_, seq, name_, log, price); }
            let valid = log.as_ref().map(|k| k.expiry >= d.height).unwrap_or(false);
            if valid && log.as_ref().unwrap().owner != from_ { return Some("name-taken"); }
            if *d.balance.get(&from_).unwrap_or(&0) < price { return Some("balance"); }
            *d.balance.entry(from_.clone()).or_insert(0) -= price;
            d.supply -= price;
            let floor_ = if valid { log.unwrap().expiry } else { d.height };
            d.names.insert(name_, Name { owner: from_.clone(), expiry: floor_ + NAME_YEAR, reg: -1, prev_end: -1 });
        }
        Some("devir") => {
            if !config.transfer_height.map(|b| d.height >= b).unwrap_or(false) { return Some("kind"); }
            let (name_, get_json) = match (text(t.get("isim")), text(t.get("al"))) { (Some(i), Some(a)) if is_name(i) && is_address(a) => (i.to_string(), a.to_string()), _ => return Some("format") };
            let fee = match full(t.get("ucret")) { Some(u) if u >= at_least => u, _ => return Some("fee") };
            let log = match d.names.get(&name_) { Some(k) if k.expiry >= d.height && k.owner == from_ => k.clone(), _ => return Some("name-owner") };
            if *d.balance.get(&from_).unwrap_or(&0) < fee { return Some("balance"); }
            *d.balance.entry(from_.clone()).or_insert(0) -= fee;
            d.names.insert(name_, Name { owner: get_json, ..log });
        }
        Some("isim-niyet") if commit_on => {
            let hash = match text(t.get("ozet")) { Some(o) if o.len() == 64 && lower_hex(o) => o.to_string(), _ => return Some("format") };
            let deposit = match full(t.get("depozito")) { Some(m) if m >= 0 => m, _ => return Some("amount") };
            let fee = match full(t.get("ucret")) { Some(u) if u >= at_least => u, _ => return Some("fee") };
            let key = (from_.clone(), hash);
            if d.commits.contains_key(&key) { return Some("commit-exists"); }
            let oldest_usable = d.height - config.param("nameCommitMaxAge", d.height);
            let open = d.commits.from(&(from_.clone(), String::new())).take_while(|((g, _), _)| *g == from_).filter(|(_, c)| !c.used && c.height >= oldest_usable).count();
            if open as i64 >= config.param("nameCommitsPerSender", d.height) { return Some("too-many-commits"); }
            if *d.balance.get(&from_).unwrap_or(&0) < fee + deposit { return Some("balance"); }
            *d.balance.entry(from_.clone()).or_insert(0) -= fee + deposit;
            d.commits.insert(key, Commit { height: d.height, deposit, used: false });
        }
        // bonded membership: the sender is the node identity that votes. `uye-ol` locks exactly bondAmount; `uye-cik` starts unbonding
        // (the bond returns by itself, `bond_block_end`). An identity with a `kanit` on the chain never bonds (again).
        Some(k @ ("uye-ol" | "uye-cik")) if bonds.is_some() => {
            let rules = bonds.unwrap();
            let fee = match full(t.get("ucret")) { Some(u) if u >= at_least => u, _ => return Some("fee") };
            let have = *d.balance.get(&from_).unwrap_or(&0);
            let height = d.height;
            let cost = if k == "uye-ol" {
                if d.finality.as_ref().map_or(false, |f| f.branch.excluded().contains(&from_)) { return Some("bond-excluded"); }
                if d.bonds.holds(&from_) { return Some("bond-exists"); }
                if have < rules.amount + fee { return Some("balance"); }
                if let Err(e) = d.bonds.bond(&from_, rules.amount, height) { return Some(e); }
                rules.amount + fee
            } else {
                if have < fee { return Some("balance"); }
                if let Err(e) = d.bonds.unbond(&from_, height, &rules) { return Some(e); }
                fee
            };
            *d.balance.entry(from_.clone()).or_insert(0) -= cost;
        }
        Some("takas-kilit") if swaps.is_some() => {
            let rules = swaps.unwrap();
            let to = match text(t.get("al")) { Some(a) if is_address(a) && a != from_ => a.to_string(), _ => return Some("recipient") };
            let amount = match full(t.get("miktar")) { Some(m) if m >= rules.min => m, _ => return Some("amount") };
            let hash = match text(t.get("ozet")) { Some(o) if o.len() == 64 && lower_hex(o) => o.to_string(), _ => return Some("format") };
            let fee = match full(t.get("ucret")) { Some(u) if u >= at_least => u, _ => return Some("fee") };
            let height = match full(t.get("son")) { Some(s) if (d.height + rules.min_blocks..=d.height + rules.max_blocks).contains(&s) => s, _ => return Some("swap-end") };
            let time = match full(t.get("vakit")) { Some(z) if (0..=d.time.saturating_add(rules.max_time)).contains(&z) => z, _ => return Some("swap-end") };
            if *d.balance.get(&from_).unwrap_or(&0) < amount + fee { return Some("balance"); }
            *d.balance.entry(from_.clone()).or_insert(0) -= amount + fee;
            d.swaps.lock(sha(&body(t)), Lock { from: from_.clone(), to, amount, hash, height, time, returns: None });
        }
        Some("takas-al") if swaps.is_some() => {
            let id = match text(t.get("kilit")) { Some(k) if k.len() == 64 && lower_hex(k) => k, _ => return Some("format") };
            let secret = match t.get("acar") { None => None, Some(v) => match v.as_str() { Some(s) if swap::is_secret(s) => Some(s), _ => return Some("format") } };
            let lock = match d.swaps.get(id) { Some(l) => l, None => return Some("no-swap") };
            if lock.to != from_ { return Some("swap-recipient"); }
            let fee = match full(t.get("ucret")) { Some(u) if u >= at_least && u <= lock.amount => u, _ => return Some("fee") };
            match secret {
                Some(s) => if !swap::opens(s, &lock.hash) { return Some("swap-secret"); },
                // giving back costs the one who locked the coins as little as possible
                None => if fee != at_least { return Some("fee"); },
            }
            let lock = d.swaps.take(id).unwrap();
            let gets = if secret.is_some() { from_.clone() } else { lock.from };
            *d.balance.entry(gets).or_insert(0) += lock.amount - fee;
        }
        _ => return Some("kind"),
    }
    d.seq.insert(from_, seq + 1);
    None
}
/// One result in a score. Both forms of a prober's results go through here: the same operations in the same order, so the same results
/// give the same bits.
fn count_result(p: &mut f64, good: bool) { *p = *p * 0.9 + if good { 0.1 } else { 0.0 }; }
/// A compact record: the same as single results of its prober, in this order: the numbered nodes by number, then the new ones; for each
/// node the kinds in the order of `probes::WORKS`. (Each result has a column of its own, so no other order would change a score.)
/// The new nodes get the next numbers. Everything is checked before anything is written.
/// Last, the nodes this prober has given up lose its scores of all kinds and their number (`ProbeList::give_up`). For `scores` it is then a
/// prober that never reported them: the start value, or no score at all once no allowed prober has one. Only a prober's own record does
/// this, so a silent prober deletes nothing and a block without records costs nothing.
fn apply_record(d: &mut State, t: &Map<String, Value>, config: &Config) -> Option<&'static str> {
    let nodes_max = config.param("proberNodesMax", d.height);
    let r = match probes::parse(t, config.network.is_some(), probes::size_limit(nodes_max)) { Some(r) => r, None => return Some("format") };
    if r.network != config.network.as_deref() { return Some("network"); }
    if !probers_at(config, d.height).iter().any(|p| p == r.from) { return Some("unauthorized"); }
    if !sig_ok(t, Some(r.from)) { return Some("sig"); }
    if r.seq != *d.seq.get(r.from).unwrap_or(&0) { return Some("seq"); }
    let from: Arc<str> = r.from.into();
    let mut list = d.probe_lists.get(r.from).cloned().unwrap_or_default();
    if list.last == d.height { return Some("probe-twice"); }
    if r.numbered.len() > list.nodes.len() || list.digest() != r.list || list.nodes.iter().any(|x| r.new.binary_search_by(|n| n.0.cmp(&*x.node)).is_ok()) { return Some("probe-list"); }
    if !r.new.is_empty() && (list.nodes.len() + r.new.len()) as i64 > nodes_max { return Some("probe-full"); }
    let results: Vec<(Arc<str>, u8)> = r.numbered.iter().enumerate().filter(|(_, b)| **b != 0).map(|(i, b)| (list.nodes[i].node.clone(), *b)).chain(r.new.iter().map(|(n, b)| (Arc::from(*n), *b))).collect();
    (list.last, list.records) = (d.height, list.records + 1);
    if list.records == 1 { list.first = d.height; }
    let (nodes, record) = (Arc::make_mut(&mut list.nodes), list.records);
    for (i, _) in r.numbered.iter().enumerate().filter(|(_, b)| **b != 0) { (nodes[i].height, nodes[i].record) = (d.height, record); }
    nodes.extend(results[results.len() - r.new.len()..].iter().map(|(n, _)| probes::Seen { node: n.clone(), height: d.height, record }));
    let first_ = start_score(config, d.height);
    for (w, work) in probes::WORKS.into_iter().enumerate() {
        for (node, good) in results.iter().filter_map(|(n, b)| probes::result(*b, w).map(|g| (n, g))) {
            count_result(d.prober_score.entry(work).or_default().entry(node.clone()).or_default().entry(from.clone()).or_insert(first_), good);
        }
    }
    let (idle, rounds) = (config.param("proberNodeIdle", d.height), config.param("proberNodeIdleRounds", d.height));
    let (gone, rest) = (list.give_up(idle, rounds), list.give_up_the_rest(idle, rounds));
    let old: Vec<(String, String, String)> = if rest {
        // the nodes just given up are not in the list any more either
        let listed: HashSet<&str> = list.nodes.iter().map(|x| &*x.node).collect();
        columns(d, |node, q| q == r.from && !listed.contains(node))
    } else {
        gone.iter().flat_map(|node| probes::WORKS.iter().map(|w| (w.to_string(), node.to_string(), r.from.to_string()))).collect()
    };
    drop_columns(d, &old);
    d.probe_lists.insert(from.clone(), list);
    d.seq.insert(from, r.seq + 1);
    None
}

/// `isim` under the commit-reveal rule. "Taken" means live or in grace (`name_taken`).
/// - Plain renewal (taken and the sender's, no `tuz`): as before, no commitment; the year is added to the old expiry (also in grace).
/// - Otherwise `tuz` is required, with a matching unused commitment of the same sender nameCommitMinAge..=nameCommitMaxAge blocks older
///   than this block (at height c). Then, with price P and deposit D (the commitment is used in every valid case):
///   - taken by the sender: a renewal paid from the deposit (shortfall from the balance, excess refunded), from the old expiry;
///   - taken by someone else: valid, the name does not change. D is refunded only for an honestly lost race: the current ownership was
///     registered after the commitment while the name was free at it (prev_end < c < reg) and D >= ceil(P * nameDepositBps / 10000);
///     otherwise D is burned;
///   - free now, but not free at c (`name_free_at`): valid, nothing is registered, D is burned (no pre-committing to a name that is taken);
///   - free now and at c: D >= ceil(P * nameDepositBps / 10000) (else `deposit-low`, commitment stays unused); D counts toward P, P - D is paid
///     from the balance, excess refunded, P burned; reg = this height, prev_end = end of the previous ownership (-1 if none).
#[allow(clippy::too_many_arguments)]
fn name_reveal(d: &mut State, t: &Map<String, Value>, config: &Config, from_: &str, seq: i64, name_: String, log: Option<Name>, price: i64) -> Option<&'static str> {
    let h = d.height;
    let taken = log.as_ref().map(|k| name_taken(k, config, h)).unwrap_or(false);
    let mine = taken && log.as_ref().unwrap().owner == from_;
    if mine && !t.contains_key("tuz") {
        if *d.balance.get(from_).unwrap_or(&0) < price { return Some("balance"); }
        *d.balance.entry(from_.to_string()).or_insert(0) -= price;
        d.supply -= price;
        let k = log.unwrap();
        d.names.insert(name_, Name { expiry: k.expiry + NAME_YEAR, ..k });
        d.seq.insert(from_.to_string(), seq + 1);
        return None;
    }
    let salt = match t.get("tuz") { None => return Some("name-commit"), Some(v) => match v.as_str() { Some(s) if is_salt(s) => s, _ => return Some("format") } };
    let key = (from_.to_string(), name_commit_hash(&name_, salt, from_));
    let ages = config.param("nameCommitMinAge", h)..=config.param("nameCommitMaxAge", h);
    let (c, deposit) = match d.commits.get(&key) { Some(x) if !x.used && ages.contains(&(h - x.height)) => (x.height, x.deposit), _ => return Some("name-commit") };
    let least = min_name_deposit(price, config.param("nameDepositBps", h));
    if taken && !mine {
        // honestly lost: the name was free at the commitment (the previous ownership had ended, prev_end < c) and someone else
        // registered it afterwards (c < reg). A commitment written while the name was owned is an ambush and burns, even when the
        // name later changed hands.
        let k = log.as_ref().unwrap();
        let lost_race = k.prev_end < c && c < k.reg && deposit >= least;
        if lost_race { *d.balance.entry(from_.to_string()).or_insert(0) += deposit; } else { d.supply -= deposit; }
    } else if !taken && !name_free_at(log.as_ref(), config, c, h) {
        d.supply -= deposit;
    } else {
        if !taken && deposit < least { return Some("deposit-low"); }
        if *d.balance.get(from_).unwrap_or(&0) + deposit < price { return Some("balance"); }
        *d.balance.entry(from_.to_string()).or_insert(0) += deposit - price;
        d.supply -= price;
        let record = match log {
            Some(k) if taken => Name { expiry: k.expiry + NAME_YEAR, ..k },
            previous => Name { owner: from_.to_string(), expiry: h + NAME_YEAR, reg: h, prev_end: previous.map(|k| name_end(&k, config, h)).unwrap_or(-1) },
        };
        d.names.insert(name_, record);
    }
    let x = d.commits.get_mut(&key).unwrap();
    x.used = true;
    x.deposit = 0;
    d.seq.insert(from_.to_string(), seq + 1);
    None
}
/// Smallest deposit that registers a free name of price `price`: ceil(price * bps / 10000)
pub fn min_name_deposit(price: i64, bps: i64) -> i64 {
    (price * bps + 9999) / 10000
}
/// End of a block under the commit-reveal rule: commitments older than `max_age` (no longer usable) are dropped; an unused one's deposit is burned.
fn name_commit_block_end(d: &mut State, max_age: i64) {
    let h = d.height;
    let mut burned = 0i64;
    d.commits.retain(|_, c| { let keep = h - c.height <= max_age; if !keep { burned += c.deposit; } keep });
    d.supply -= burned;
}

/// End of a block from `bondHeight` on, after its finality records were accepted: every `kanit` slashes its identity's bond (the burned
/// part leaves the supply, the reward goes to the miner's balance, outside `odeme`), then the bonds whose unbonding ends in this
/// block return. In this order, evidence in the block of the return still slashes.
fn bond_block_end(d: &mut State, rules: &BondRules, evidence: &[fin::Evidence], miner: &str) {
    for e in evidence {
        if let Some(s) = d.bonds.slash(e.voter(), d.height, rules) {
            d.supply -= s.burned;
            if s.reward > 0 { *d.balance.entry(miner.to_string()).or_insert(0) += s.reward; }
        }
    }
    for (a, m) in d.bonds.release(d.height) { *d.balance.entry(a).or_insert(0) += m; }
}

/// The block's payout list, in the order the original JavaScript prototype writes it (work kinds in order, addresses in order within each kind, miner last).
/// The block hash includes the list in written order; this order is used when building a block.
pub fn payouts_sorted(d: &State, config: &Config, height_field: i64, miner: &str, fees: i64) -> Vec<(String, i64)> {
    fn add(paid: &mut Vec<(String, i64)>, to: &str, m: i64) {
        match paid.iter_mut().find(|(k, _)| k == to) { Some(x) => x.1 += m, None => paid.push((to.to_string(), m)) }
    }
    let total = reward(height_field);
    let mut paid: Vec<(String, i64)> = Vec::new();
    let mut given = 0f64;
    for (work, per_ten_thousand) in SHARE {
        let quota: Vec<(String, f64)> = scores(d, config, work).into_iter().filter(|(_, p)| *p >= THRESHOLD).collect();
        let p_sum = quota.iter().fold(0f64, |s, (_, p)| s + p);
        let pool = (total * per_ten_thousand / 10000.0).floor();
        if p_sum == 0.0 { continue; }
        for (address, p) in quota {
            let m = (pool * p / p_sum).floor();
            if m != 0.0 {
                let to = d.reward_address.get(&address).filter(|s| !s.is_empty()).unwrap_or(&address);
                add(&mut paid, to, m as i64);
                given += m;
            }
        }
    }
    add(&mut paid, miner, (total - given) as i64 + fees);
    paid
}
/// The same list, sorted by address (for verification: order does not matter)
pub fn compute_payouts(d: &State, config: &Config, height_field: i64, miner: &str, fees: i64) -> BTreeMap<String, i64> {
    payouts_sorted(d, config, height_field, miner, fees).into_iter().collect()
}

/// The hashed text of a block: JSON.stringify({ y, o, k, n, z, t: signatures, d: payouts, s: time, i: work, v: records }); missing
/// fields are not written. Without `with_nonce`, `n` is not written (in the RandomX blob the nonce sits separately). `records`:
/// write `v`, the finality records field (`oylar`) as it stands, when the block has one. Blocks without that field hash exactly as
/// before; `Chain::add_block` hashes with records only where finality v2 is on (elsewhere the field stays outside the hash, as
/// before).
fn hash_preimage(b: &Value, with_nonce: bool, records: bool) -> String {
    let mut m = Map::new();
    let mut put = |name: &str, source: &str| { if let Some(v) = b.get(source) { m.insert(name.to_string(), v.clone()); } };
    put("y", "yukseklik"); put("o", "onceki"); put("k", "kazan");
    if with_nonce { put("n", "nonce"); }
    put("z", "zorluk");
    let sigs: Vec<Value> = b.get("txler").and_then(|t| t.as_array()).map(|l| l.iter().map(|x| x.get("imza").cloned().unwrap_or(Value::Null)).collect()).unwrap_or_default();
    m.insert("t".into(), Value::Array(sigs));
    if let Some(v) = b.get("odeme") { m.insert("d".into(), v.clone()); }
    if let Some(v) = b.get("zaman") { m.insert("s".into(), v.clone()); }
    if let Some(v) = b.get("is") { m.insert("i".into(), v.clone()); }
    if records { if let Some(v) = b.get(fin::RECORDS_FIELD) { m.insert("v".into(), v.clone()); } }
    Value::Object(m).to_string()
}
/// Block hash (the block's identity): sha256(hash preimage, nonce included)
/// A block with a records field (finality v2) is hashed with it; any other block exactly as before.
pub fn block_hash(b: &Value) -> String {
    sha(&hash_preimage(b, true, true))
}
/// The block hash as it was before finality v2: a records field, if any, is not covered (used where v2 is off)
pub fn block_hash_legacy(b: &Value) -> String {
    sha(&hash_preimage(b, true, false))
}
/// Blob mined with RandomX (76 bytes): "JJRX" · version (1 byte) · 2 zero bytes · sha256(hash preimage without nonce) (32 bytes) ·
/// nonce (4 bytes, little-endian, at byte 39) · 33 zero bytes. xmrig mines this blob as is.
pub fn rx_blob(b: &Value, v2: bool, nonce: u32) -> [u8; RX_BLOB_SIZE] { rx_blob_with(b, v2, nonce, true) }
/// `rx_blob` with the records field covered or not (see `hash_preimage`)
pub fn rx_blob_with(b: &Value, v2: bool, nonce: u32, records: bool) -> [u8; RX_BLOB_SIZE] {
    let mut v = [0u8; RX_BLOB_SIZE];
    v[..4].copy_from_slice(b"JJRX");
    v[4] = if v2 { 2 } else { 1 };
    v[7..39].copy_from_slice(&Sha256::digest(hash_preimage(b, false, records).as_bytes()));
    v[RX_NONCE_OFFSET..RX_NONCE_OFFSET + 4].copy_from_slice(&nonce.to_le_bytes());
    v
}
/// RandomX proof of work: the value is read as a little-endian 256-bit number (as in Monero); value * work < 2^256
pub fn rx_enough(value: &[u8; 32], work: i64) -> bool {
    let mut reversed = *value;
    reversed.reverse();
    work_enough_bytes(&reversed, work)
}

/// Name of a tx error inside a block, with the "tx-" prefix
fn tx_name(r: &'static str) -> &'static str {
    match r {
        "sig" => "tx-sig", "kind" => "tx-kind", "format" => "tx-format", "seq" => "tx-seq", "amount" => "tx-amount", "recipient" => "tx-recipient", "fee" => "tx-fee", "balance" => "tx-balance",
        "unauthorized" => "tx-auth", "work" => "tx-work", "reward" => "tx-reward", "stamp" => "tx-stamp", "name-format" => "tx-name-format", "name-taken" => "tx-name-taken", "name-owner" => "tx-name-owner",
        "name-commit" => "tx-name-commit", "commit-exists" => "tx-commit-exists", "too-many-commits" => "tx-too-many-commits", "deposit-low" => "tx-deposit-low",
        "probe-twice" => "tx-probe-twice", "probe-list" => "tx-probe-list", "probe-full" => "tx-probe-full",
        "bond-exists" => "tx-bond-exists", "bond-excluded" => "tx-bond-excluded", "no-bond" => "tx-no-bond", "bond-unbonding" => "tx-bond-unbonding",
        "swap-end" => "tx-swap-end", "no-swap" => "tx-no-swap", "swap-recipient" => "tx-swap-recipient", "swap-secret" => "tx-swap-secret",
        _ => "tx",
    }
}

pub struct Chain {
    pub config: Config,
    /// chain root: the `onceki` field of the first block. "0" on the unnamed network, `root_hash(name)` on a named one.
    pub root: String,
    /// of every known block its parent, height, time, work and total work. Its contents: `Chain::block`.
    pub blocks: Headers,
    /// the contents of the blocks (`blocks` module); read through `Chain::block`
    pub contents: Box<dyn Blocks>,
    pub states: HashMap<String, Arc<State>>,
    pub tip: String,
    /// finalized blocks; the chain never reorganizes below the highest finalized block
    pub finality_votes: HashSet<Id>,
    pub finalized_height: i64,
    pub finality_tip: Option<String>,
    /// insertion order of states (pruning follows this order)
    pub state_order: VecDeque<(i64, String)>,
    /// txs waiting to enter a block
    pub pending: Vec<Value>,
    /// how many waiting txs were replaced by one with a higher fee since the start
    pub replaced: usize,
    /// queue state: (for which tip, with how many pending txs, the state with those txs applied)
    queue: Option<(String, usize, State)>,
    /// built RandomX machines (at most two keys: the current and the previous one); 256 MB each
    rx: RefCell<Vec<([u8; 32], bool, Light)>>,
    /// operator override of the finality v2 depth rule (`--allow-deep-reorg`, off by default): switch to any heavier chain
    pub allow_deep_reorg: bool,
    /// operator decision after a CONFLICTING FINALITY halt (`--finality-checkpoint <hash>`): from that block's height on, only
    /// chains containing it are considered at all (by the fork choice and by the conflict check). None: no checkpoint.
    pub checkpoint: Option<String>,
    /// the entry checkpoint (`pin` module): up to its height only that block and its ancestors are taken. None: no such rule.
    pub pin: Option<crate::pin::Pin>,
    /// the branch `pin_reached` gave up, for the node to report; taken with `take_left`
    left: Option<crate::pin::Left>,
    /// TESTS ONLY (tests/finality_v2_chain.rs): the tip rule before review #47 (most work, limited by the depth rule) instead of
    /// `v2_choice`, to show that it stalls finality. Nothing in the node, the CLI or the rules file sets it; it is a public field
    /// only because integration tests cannot see `cfg(test)` items. Never set it anywhere else.
    #[doc(hidden)]
    pub old_tip_rule: bool,
    /// finality v2 records waiting to enter a block (`add_vote`, `add_evidence`); checked against the tip when added and again
    /// when a block is built
    pub pending_votes: Vec<fin::Vote>,
    pub pending_evidence: Vec<fin::Evidence>,
    /// branches ignored by the halt rule (`finality::resolve_conflicts`): the blocks that decided their first final above the fork, oldest
    /// first, at most IGNORED_BRANCHES. In memory only: a restart judges the stored blocks again.
    pub ignored: VecDeque<String>,
    /// blocks of ignored branches whose state is still kept (bounded by the kept states); a child of one is refused unvalidated
    ignored_blocks: HashSet<String>,
    /// conflicts that newly ignored a branch, for the node to report (and submit evidence for); taken with `take_ignored`
    ignored_new: Vec<fin::Conflict>,
    /// branches refused as older than W that were reported already (the blocks that decided their first final)
    settled_seen: VecDeque<String>,
    /// how many RandomX values of blocks were computed to check them (the log of the start, tests)
    pub rx_checks: std::cell::Cell<u64>,
    /// the network clock as of the last block (None when a past chain is verified with i64::MAX): the age of a final is measured with it too
    clock: Option<i64>,
}
/// at most this many ignored branches are remembered
pub const IGNORED_BRANCHES: usize = 1_000;
/// A verified branch that leaves this chain at the parent of its first block: its blocks, lowest first, and the states of the last ones
/// (the tip's included).
pub struct Branch { pub blocks: Vec<Value>, pub states: Vec<(String, Arc<State>)> }
/// at most this many votes / evidence records wait in the pools (a node's memory bound; more are refused with "pool-full")
pub const VOTE_POOL: usize = 20_000;
pub const EVIDENCE_POOL: usize = 1_000;
/// A block being checked by `add_block`, before it joins the maps: the finality module sees it as a child of its parent.
struct WithBlock<'a> { z: &'a Chain, hash: &'a str, prev: &'a str, height: i64 }
impl BlockTree for WithBlock<'_> {
    fn parent(&self, h: &str) -> Option<String> { if h == self.hash { Some(self.prev.to_string()) } else { self.z.parent(h) } }
    fn height(&self, h: &str) -> Option<i64> { if h == self.hash { Some(self.height) } else { self.z.height(h) } }
    fn ancestor_at(&self, h: &str, height: i64) -> Option<String> {
        if h != self.hash { return self.z.ancestor_at(h, height); }
        match height - self.height { 0 => Some(h.to_string()), x if x < 0 => self.z.ancestor_at(self.prev, height), _ => None }
    }
}
/// The chain as the finality module sees it: every known block (and the root) with its parent and height.
impl BlockTree for Chain {
    fn parent(&self, h: &str) -> Option<String> { self.blocks.get(h).map(|b| b.prev.text()) }
    fn height(&self, h: &str) -> Option<i64> { self.height_of(h) }
    fn ancestor_at(&self, h: &str, height: i64) -> Option<String> { self.blocks.ancestor(Id::of(h)?, height).map(|x| x.text()) }
}
fn txs(b: &Value) -> &[Value] {
    b.get("txler").and_then(|t| t.as_array()).map(|v| v.as_slice()).unwrap_or(&[])
}
fn signing_key_of(t: &Value) -> String {
    t.get("imza").map(|v| v.to_string()).unwrap_or_else(|| "undefined".into())
}
/// Root of a network. "0" on the unnamed (first) network; the hash of the name on a named one. Since the first block's `onceki` field
/// is part of the block hash, the chains of two networks never meet: a block of one is rejected on the other with "unknown-parent".
pub fn root_hash(network: Option<&str>) -> String {
    match network { Some(a) => sha(&format!("JJ ag {}", a)), None => "0".into() }
}
impl Chain {
    pub fn new_(config: Config) -> Chain {
        let root = root_hash(config.network.as_deref());
        let mut z = Chain { config, root: root.clone(), blocks: Headers::new(&root), contents: Box::<Memory>::default(), states: HashMap::new(), tip: root.clone(), finality_votes: HashSet::new(), finalized_height: 0, finality_tip: None, state_order: VecDeque::new(), pending: Vec::new(), replaced: 0, queue: None, rx: RefCell::new(Vec::new()), allow_deep_reorg: false, checkpoint: None, pin: None, left: None, old_tip_rule: false, pending_votes: Vec::new(), pending_evidence: Vec::new(), ignored: VecDeque::new(), ignored_blocks: HashSet::new(), ignored_new: Vec::new(), settled_seen: VecDeque::new(), clock: None, rx_checks: Default::default() };
        let mut d = State::empty();
        // a new network with finality v2 from block 1: its root is the start checkpoint
        if z.config.v2_start(&root).map_or(false, |s| s.0 == 0) { d.finality = Some(Arc::new(fin::ChainFinality::start(&root, fin::Checkpoint::new(0, &root), fin::candidates(&d, &z.config)))); }
        z.states.insert(root, Arc::new(d));
        z
    }
    /// The one way to the contents of a stored block. None: the block is not known, or its contents cannot be read back.
    pub fn block(&self, hash: &str) -> Option<Cow<'_, Value>> { self.contents.get(hash) }
    /// height of a block or of the root. None: not known
    pub fn height_of(&self, hash: &str) -> Option<i64> { self.blocks.height(&Id::of(hash)?) }
    /// the same for one that is known
    pub fn height_at(&self, hash: &str) -> i64 { self.height_of(hash).expect("a known block") }
    /// total work of the chain up to a block; 0 at the root. None: not known
    pub fn work_of(&self, hash: &str) -> Option<f64> { if hash == self.root { Some(0.0) } else { self.blocks.get(hash).map(|b| b.total) } }
    /// the same for one that is known
    pub fn work_at(&self, hash: &str) -> f64 { self.work_of(hash).expect("a known block") }
    /// was this block made final by the votes of the rule before finality v2 (`finality`)
    pub fn voted_final(&self, hash: &str) -> bool { Id::of(hash).map_or(false, |x| self.finality_votes.contains(&x)) }
    pub fn state(&self) -> &State {
        &self.states[&self.tip]
    }
    pub fn timed(&self, height_field: i64) -> bool {
        self.config.timed_height.map(|b| height_field >= b).unwrap_or(false)
    }
    /// work required for a block whose parent is `prev`: total work of the recent intervals, scaled by the time those intervals took
    pub fn next_work(&self, prev: &str) -> f64 {
        let rx_height = self.config.randomx_height.filter(|_| self.rx_on(self.height_of(prev).unwrap_or(0) + 1));
        let first_ = if rx_height.is_some() { self.config.randomx_initial_work.unwrap_or(RX_INITIAL_WORK) } else { self.config.initial_work.unwrap_or_else(|| 2f64.powi(self.config.difficulty as i32)) };
        let target = self.config.block_time.unwrap_or(BLOCK_TIME);
        let window = self.config.window.unwrap_or(WINDOW);
        let mut l: Vec<(i64, i64)> = Vec::new();
        let mut next = self.blocks.get(prev);
        while let Some(b) = next.filter(|_| l.len() <= window) {
            if rx_height.map(|r| b.height_field < r).unwrap_or(false) { break; }       // work of blocks mined with the old method does not count toward RandomX
            match (b.time_(), b.work()) { (Some(z), i) => l.push((z, i.unwrap_or(0))), _ => break }
            next = self.blocks.at(&b.prev);
        }
        if l.len() < 4 { return first_; }
        let n = l.len() - 1;
        let duration = (n as f64 * target / 4.0).max((n as f64 * target * 4.0).min((l[0].0 - l[n].0) as f64));
        let total: f64 = l[..n].iter().map(|x| x.1 as f64).sum();
        16f64.max((total * target / duration + 0.5).floor())
    }
    /// What a block says by itself, without its parent: hash, form, size, records, and the proof of work of an untimed block. Returns its
    /// hash, height, parent and finality records.
    #[allow(clippy::type_complexity)]
    fn check_form(&self, b: &Value) -> Result<(String, i64, String, Option<(Vec<fin::Vote>, Vec<fin::Evidence>)>), &'static str> {
        let hash = text(b.get("hash")).ok_or("hash")?.to_string();
        if self.blocks.contains_key(&hash) { return Err("exists"); }
        // finality v2 on at this height: the records field is part of the block (hashed, allowed in the strict form). Off (and
        // always without finalityV2Height): the hash, the RandomX blob and the strict form are exactly the old ones.
        let v2_here = full(b.get("yukseklik")).map(|h| self.config.v2_on(h)).unwrap_or(false);
        if (if v2_here { block_hash(b) } else { block_hash_legacy(b) }) != hash { return Err("hash"); }
        let height_field = full(b.get("yukseklik")).ok_or("height")?;
        if !self.pin_allows(height_field, &hash) { return Err("checkpoint"); }          // the entry checkpoint only (`pin` module)
        if self.config.block_limit_height.map(|h| height_field >= h).unwrap_or(false)
            && (txs(b).len() as i64 > self.config.param("blockMaxTxs", height_field) || b.to_string().len() as i64 > self.config.param("blockMaxBytes", height_field)) { return Err("too-large"); }
        let timed = self.timed(height_field);
        if self.config.strict_block_height.map(|h| height_field >= h).unwrap_or(false) && !strict_block_ok(b, timed, v2_here) { return Err("format"); }
        // with finalityV2Height set, records before it are refused (without the key the field is ignored, as before)
        if self.config.finality_v2_height.is_some() && !v2_here && b.get(fin::RECORDS_FIELD).is_some() { return Err("oylar-height"); }
        let records = match b.get(fin::RECORDS_FIELD) { Some(v) if v2_here => Some(fin::parse_records(v)?), _ => None };
        if !timed {
            if b.get("zaman").is_some() || b.get("is").is_some() { return Err("rules"); }
            let z = b.get("zorluk").and_then(|v| v.as_f64()).unwrap_or(f64::NAN);
            if !(z >= self.config.difficulty as f64) || !work_ok(&hash, z as i64) { return Err("bad-pow"); }
        }
        Ok((hash, height_field, text(b.get("onceki")).ok_or("unknown-parent")?.to_string(), records))
    }
    /// How far the time of a block at this height may be ahead of the clock
    pub(crate) fn ahead_limit(&self, height_field: i64) -> i64 {
        if self.config.time_height.map(|zero_height| height_field >= zero_height).unwrap_or(false) { self.config.future_limit.unwrap_or(FUTURE_TIGHT) } else { FUTURE_LIMIT }
    }
    /// What a block says about its place after `prev` (a known block): height, time, required work and the proof of work. `known`: the
    /// proof of work was checked before (our own stored blocks), so the RandomX value is not computed again. Returns time and work.
    fn check_place(&self, b: &Value, hash: &str, height_field: i64, prev: &str, now_: i64, known: bool) -> Result<(Option<i64>, Option<i64>), &'static str> {
        if height_field != self.height_at(prev) + 1 { return Err("height"); }
        if !self.timed(height_field) { return Ok((None, None)); }
        let (z, i) = match (full(b.get("zaman")), full(b.get("is"))) { (Some(z), Some(i)) => (z, i), _ => return Err("rules") };
        if let Some(parent_) = self.blocks.get(prev) { if let Some(parent_time) = parent_.time_() { if z <= parent_time { return Err("time-behind"); } } }
        if z > now_.saturating_add(self.ahead_limit(height_field)) { return Err("time-ahead"); }
        if i as f64 != self.next_work(prev) { return Err("bad-pow"); }
        if self.rx_on(height_field) {
            let nonce = match full(b.get("nonce")) { Some(n) if (0..=u32::MAX as i64).contains(&n) => n as u32, _ => return Err("rules") };
            if !known {
                let key = self.rx_key(prev, height_field).ok_or("unknown-parent")?;
                self.rx_checks.set(self.rx_checks.get() + 1);
                let v2 = self.config.randomx_version == 2;
                if !rx_enough(&self.rx_value(&key, &rx_blob_with(b, v2, nonce, self.config.v2_on(height_field)), v2), i) { return Err("bad-pow"); }
            }
        } else if !work_enough(hash, i) { return Err("bad-pow"); }
        Ok((Some(z), Some(i)))
    }
    /// the work a block states for itself
    pub(crate) fn own_work(&self, b: &Value) -> f64 { self.total_work(b, "", full(b.get("is")).filter(|_| self.timed(full(b.get("yukseklik")).unwrap_or(0)))) }
    fn total_work(&self, b: &Value, prev: &str, work: Option<i64>) -> f64 {
        self.work_of(prev).unwrap_or(0.0) + match work { Some(i) => i as f64, None => 2f64.powf(b.get("zorluk").and_then(|v| v.as_f64()).unwrap_or(0.0)) }
    }
    /// Takes a block without checking it and without a state: the blocks a header check starts from (`resync`)
    pub(crate) fn put_header(&mut self, b: &Value) {
        let (hash, prev, h) = (text(b.get("hash")).unwrap_or("").to_string(), text(b.get("onceki")).unwrap_or("").to_string(), full(b.get("yukseklik")).unwrap_or(0));
        let (time_, work) = if self.timed(h) { (full(b.get("zaman")), full(b.get("is"))) } else { (None, None) };
        let total = self.total_work(b, &prev, work);
        let (Some(_), Some(prev)) = (Id::of(&hash), Id::of(&prev)) else { return };
        self.contents.put(&hash, b);
        self.blocks.insert(&hash, Block::new(h, prev, time_, work, total));
    }
    /// Checks everything a block shows without its parent's state (form, place in the chain, proof of work) and takes it, stateless
    pub(crate) fn add_header(&mut self, b: &Value, now_: i64) -> Result<(), &'static str> {
        let (hash, height_field, prev, _) = self.check_form(b)?;
        if !self.blocks.contains_key(&prev) && prev != self.root { return Err("unknown-parent"); }
        self.check_place(b, &hash, height_field, &prev, now_, false)?;
        self.put_header(b);
        Ok(())
    }
    /// Verifies and adds a block. `now_`: network clock (ms); i64::MAX when verifying a past chain.
    pub fn add_block(&mut self, b: &Value, now_: i64) -> Result<(), &'static str> { self.add_block_with(b, now_, false) }
    /// `add_block` for a block whose proof of work was checked before; everything else is checked as always
    pub(crate) fn add_known_block(&mut self, b: &Value, now_: i64) -> Result<(), &'static str> { self.add_block_with(b, now_, true) }
    fn add_block_with(&mut self, b: &Value, now_: i64, known: bool) -> Result<(), &'static str> {
        if now_ != i64::MAX { self.clock = Some(now_); }
        let (hash, height_field, prev, records) = self.check_form(b)?;
        if self.is_ignored(&prev) { return Err("ignored-branch"); }          // finality v2 only: the halt rule ignored this branch
        if prev != self.tip && !self.leads_to_pin(height_field) && self.settled_fork(&prev).is_some() { return Err("settled"); }          // finality v2 only: older than W
        let before = self.states.get(&prev).ok_or("unknown-parent")?.clone();
        let (time_, work) = self.check_place(b, &hash, height_field, &prev, now_, known)?;
        let mut d = (*before).clone();
        d.height = height_field;
        begin_block(&mut d, &self.config);
        let mut fees = 0i64;
        let empty = Vec::new();
        for t in b.get("txler").and_then(|t| t.as_array()).unwrap_or(&empty) {
            if let Some(r) = apply_tx(&mut d, t, &self.config) { return Err(tx_name(r)); }
            fees += tx_fee(t);
        }
        end_block(&mut d, &self.config);
        let miner = js_key(b.get("kazan"));
        let correct = compute_payouts(&before, &self.config, height_field, &miner, fees);
        let written: Option<BTreeMap<String, i64>> = b.get("odeme").and_then(|o| o.as_object()).map(|o| o.iter().filter_map(|(k, v)| full(Some(v)).map(|m| (k.clone(), m))).collect());
        if written.as_ref() != Some(&correct) || b.get("odeme").and_then(|o| o.as_object()).map(|o| o.len()) != Some(correct.len()) { return Err("payouts"); }
        let mut printing = 0i64;
        for (a, m) in &correct { *d.balance.entry(a.clone()).or_insert(0) += m; printing += m; }
        d.supply += printing - fees;
        if name_commit_on(&d, &self.config) { name_commit_block_end(&mut d, self.config.param("nameCommitMaxAge", height_field)); }
        let (votes, evidence) = records.unwrap_or_default();
        let finality = self.finality_after(&before, &d, &hash, &prev, height_field, &votes, &evidence)?;
        d.finality = finality;
        if let Some(r) = BondRules::at(&self.config, height_field) { bond_block_end(&mut d, &r, &evidence, &miner); }
        d.time = time_.unwrap_or(0);
        if let Some(r) = SwapRules::at(&self.config, height_field) {
            for l in d.swaps.release(height_field, d.time, r.returns) { *d.balance.entry(l.from).or_insert(0) += l.amount; }
        }
        let total_work = self.total_work(b, &prev, work);
        self.contents.put(&hash, b);
        self.blocks.insert(&hash, Block::new(height_field, Id::of(&prev).ok_or("unknown-parent")?, time_, work, total_work));
        self.states.insert(hash.clone(), Arc::new(d));
        self.state_order.push_back((height_field, hash.clone()));
        if self.pin.as_ref().map_or(false, |p| p.hash == hash) { self.pin_reached(&hash); }
        self.choose_after(&hash, total_work);
        self.prune_tree();
        Ok(())
    }
    /// the fork choice after the block `hash` joined the tree
    fn choose_after(&mut self, hash: &str, total_work: f64) {
        if self.config.finality_v2_height.is_some() && !self.old_tip_rule && (self.finality_v2(hash).is_some() || self.finality_v2(&self.tip).is_some()) {
            self.ignore_branches();
            self.v2_retip(hash, total_work);
        } else if self.off_start(hash) && !self.off_start(&self.tip) {
            // below H: a chain that has another block at the start checkpoint's height is never taken, whatever its work ...
        } else if self.off_start(&self.tip) && self.states[hash].finality.is_some() && self.is_finalized(hash) {
            self.switch_tip(hash);          // ... and is left for one that has the checkpoint
        } else if total_work > self.work_at(&self.tip) && self.is_finalized(hash) && self.v2_switch_allowed(hash) { self.switch_tip(hash); }
    }
    /// Takes a branch that was verified elsewhere, block by block, with this chain's rules (`resync::attempt`), and then chooses as after
    /// any block: `resolve_conflicts`, the depth rule, the tip. Err: its first block's parent is not known here (nothing changed).
    /// Err("settled"): the fork lies below a final of ours older than W, unless the branch holds the operator's checkpoint.
    /// Err("checkpoint"): the branch does not contain the entry checkpoint (`pin` module).
    pub fn attach(&mut self, branch: Branch) -> Result<(), &'static str> {
        let Some(last) = branch.blocks.last().and_then(|b| text(b.get("hash"))).map(String::from) else { return Err("empty") };
        let first = text(branch.blocks[0].get("onceki")).unwrap_or("");
        if self.height_of(first).is_none() || !branch.states.iter().any(|(h, _)| *h == last) { return Err("unknown-parent"); }
        if self.is_ignored(first) { return Err("ignored-branch"); }
        let chosen = |c: &String| self.height_of(c).is_some() || branch.blocks.iter().any(|b| text(b.get("hash")) == Some(c.as_str()));
        // the entry checkpoint (`pin` module) holds for a whole branch as for single blocks: the branch brings that block, or goes on above it
        let (fork, brings) = (self.height_at(first), self.awaits_pin() && self.pin.as_ref().map_or(false, |p| branch.blocks.iter().any(|b| text(b.get("hash")) == Some(p.hash.as_str()) && full(b.get("yukseklik")) == Some(p.height))));
        if !brings && self.pin.as_ref().map_or(false, |p| self.awaits_pin() || fork < p.height) { return Err("checkpoint"); }
        if !brings && !self.checkpoint.as_ref().map_or(false, chosen) && self.settled_fork(first).is_some() { return Err("settled"); }
        for b in &branch.blocks { if !self.blocks.contains_key(text(b.get("hash")).unwrap_or("")) { self.put_header(b); } }
        for (h, d) in branch.states {
            if self.states.contains_key(&h) { continue; }
            self.state_order.push_back((self.height_at(&h), h.clone()));
            self.states.insert(h, d);
        }
        let total = self.work_at(&last);
        if brings { self.pin_reached(&last); }
        self.choose_after(&last, total);
        self.prune_tree();
        Ok(())
    }
    /// The tip from finality v2 on: the one fork choice `v2_choice` (also the vote choice and so the base of the next block).
    /// While the tip itself is still below H - 1, the chosen branch must also be heavier (the old rule's condition), so the hand-over
    /// to v2 cannot jump to a lighter branch; a tip on a chain without the start checkpoint is left in any case.
    fn v2_retip(&mut self, hash: &str, total_work: f64) {
        let chosen = match self.v2_choice() { Some(Ok((tip, _))) => tip, _ => return };     // conflicting finals: keep the tip
        if chosen == self.tip { return; }
        if self.finality_v2(&self.tip).is_none() && !self.off_start(&self.tip) && !(total_work > self.work_at(&self.tip) && chosen == hash) { return; }
        self.switch_tip(&chosen);
    }

    // ---- finality v2 (`finality` module); everything here is inert without finalityV2Height
    /// The finality data of a new block (state `d`, parent state `before`): None without finalityV2Height, below the start checkpoint and
    /// (below H) on a chain without it; fresh data at the start checkpoint; otherwise the parent's data extended with the block's
    /// records (`ChainFinality::extend`: `BranchState::extend_with` and the epoch sets; no records below H).
    /// Err: a record breaks a rule, or "v2-start": from H on the chain must contain the start checkpoint.
    #[allow(clippy::too_many_arguments)]
    fn finality_after(&self, before: &State, d: &State, hash: &str, prev: &str, height: i64, votes: &[fin::Vote], evidence: &[fin::Evidence]) -> Result<Option<Arc<fin::ChainFinality>>, &'static str> {
        let (first, (start, start_hash)) = match (self.config.finality_v2_height, self.config.v2_start(&self.root)) { (Some(h), Some(s)) => (h, s), _ => return Ok(None) };
        if height < start { return Ok(None); }
        if height == start && hash == start_hash { return Ok(Some(Arc::new(fin::ChainFinality::start(&self.root, fin::Checkpoint::new(height, hash), fin::candidates(d, &self.config))))); }
        let parent = match before.finality.as_ref() { Some(p) => p, None if height < first => return Ok(None), None => return Err("v2-start") };
        let tree = WithBlock { z: self, hash, prev, height };
        let rules = fin::Rules::at(&self.config, height);
        let bonds = BondRules::at(&self.config, height).map(|rules| BondView { rules, before: &before.bonds, after: &d.bonds });
        let next = parent.extend_with_bonds(&tree, &fin::Checkpoint::new(height, hash), votes, evidence, &rules, &fin::candidates(before, &self.config), &fin::candidates(d, &self.config), bonds.as_ref())?;
        Ok(Some(Arc::new(next)))
    }
    /// The depth rule (`finality::reorg_allowed`) for switching the tip to `hash`. Always true without finalityV2Height, while the
    /// tip is below the start block, and when the block simply extends the tip.
    fn v2_switch_allowed(&self, hash: &str) -> bool {
        if self.config.finality_v2_height.is_none() || Some(self.blocks[hash].prev) == Id::of(&self.tip) { return true; }
        let current = match self.finality_v2_tip() { Some(f) => f, None => return true };
        let candidate = match self.finality_v2(hash) { Some(f) => f, None => return self.allow_deep_reorg };
        let rules = fin::Rules::at(&self.config, self.height_at(&self.tip));
        fin::reorg_allowed(self, &current.branch, &fin::Checkpoint::new(self.height_at(hash), hash), &candidate.branch, &rules, self.allow_deep_reorg)
    }
    /// finality v2 data of a block (None if the block is unknown, its state pruned, or v2 not active there: it is active from H - 1 on,
    /// the first block whose child can be finalized by votes)
    pub fn finality_v2(&self, hash: &str) -> Option<&fin::ChainFinality> {
        let first = self.config.finality_v2_height?;
        if self.height_of(hash)? < first - 1 { return None; }
        self.states.get(hash).and_then(|d| d.finality.as_deref())
    }
    /// What an operator should know about the start of finality v2 on this chain (log and /status): a network that starts at its root, or a
    /// start checkpoint whose state has too few members. None if there is nothing to say, or the start block is not loaded yet.
    pub fn v2_start_warning(&self) -> Option<String> {
        let first = self.config.finality_v2_height?;
        if first == 1 {
            let e = self.config.param("finalityEpochBlocks", first);
            return Some(format!("finalityV2Height is 1: the network's root has no members, so the first final comes only after about 4 epochs (around block {}) and is always RECOVERY, and forks before it can stop the network (CONFLICTING FINALITY). For a real network: start without finality v2 and, once enough members are scored, set finalityV2Start to a block of the chain and finalityV2Height to a future height", first + 4 * e));
        }
        let members = self.states.get(&self.tip)?.finality.as_ref()?.sets.init.len();
        let min = self.config.param("finalityMinMembers", first);
        ((members as i64) < min).then(|| format!("the finality start block {} has {} members, fewer than finalityMinMembers {}: no block can become final in the first two epochs after finalityV2Height {}, and the first final after that is RECOVERY. Use a start block at which at least {} members are scored", self.config.finality_v2_start.as_ref().map_or(0, |s| s.0), members, min, first, min))
    }
    /// this block is at or above the start checkpoint's height on a chain that does not contain it (false below it and without v2)
    fn off_start(&self, hash: &str) -> bool {
        match &self.config.finality_v2_start { Some((h, _)) if self.config.finality_v2_height.is_some() => self.height_at(hash) >= *h && self.states.get(hash).map_or(false, |d| d.finality.is_none()), _ => false }
    }
    /// finality v2 data of the tip
    pub fn finality_v2_tip(&self) -> Option<&fin::ChainFinality> { self.finality_v2(&self.tip) }
    /// leaf blocks whose state is kept (candidates for the honest fork choice)
    pub fn leaves(&self) -> Vec<String> {
        let parents: HashSet<String> = self.states.keys().filter_map(|h| self.blocks.get(h)).map(|b| b.prev.text()).collect();
        let mut l: Vec<String> = self.states.keys().filter(|h| self.blocks.contains_key(*h) && !parents.contains(h.as_str())).cloned().collect();
        l.sort();
        l
    }
    /// The vote choice: `v2_choice` (the same function that sets the tip).
    pub fn vote_choice(&self) -> Option<Result<(String, fin::Checkpoint), Box<fin::Conflict>>> { self.v2_choice() }
    /// THE fork choice from finalityV2Height on (one function for the tip, so for the base of the next block, and for votes):
    /// `finality::honest_fork_choice` over the kept leaves that have v2 data, that keep the V1 final block (`is_finalized`) and
    /// that the depth rule allows from the current tip (`v2_switch_allowed`; the tip itself always takes part):
    /// 1. the branches containing the highest final block;
    /// 2. among them, those whose OWN state has the highest justified block justified;
    /// 3. among those, the most total work.
    /// Conflicting finals are settled before that by the halt rule (`finality::resolve_conflicts`): ignored branches take no part.
    /// Ok((tip, source)), or Err(conflict) when the rule halts the node (CONFLICTING FINALITY). None without v2 data.
    /// Side effect, by design: votes of more than 2/3 of the members can make a branch with LESS work the tip, when only that
    /// branch has the highest justified block justified. A finality layer ranks justification above work; work decides only
    /// between branches equal in finality.
    pub fn v2_choice(&self) -> Option<Result<(String, fin::Checkpoint), Box<fin::Conflict>>> {
        if self.config.finality_v2_height.is_none() { return None; }
        let leaves = self.v2_leaves();
        if leaves.is_empty() { return None; }
        let input = self.branches_of(&leaves);
        let work = |c: &fin::Checkpoint| self.work_of(&c.hash).unwrap_or(0.0);
        // a tip that is not on the operator's checkpoint chain no longer limits the switch (the operator decided)
        let tip_off_checkpoint = !self.keeps_checkpoint(&self.tip);
        let eligible = |i: usize| leaves[i] == self.tip || (self.is_finalized(&leaves[i]) && (tip_off_checkpoint || self.v2_switch_allowed(&leaves[i])));
        fin::honest_fork_choice_among(self, &input, &work, &eligible, self.ours(&self.settled()).as_ref()).map(|x| x.map(|(i, j)| (leaves[i].clone(), j))).transpose()
    }
    /// the leaves that take part in the fork choice: with v2 data, on the operator's checkpoint chain, not ignored; and the tip
    fn v2_leaves(&self) -> Vec<String> {
        let mut leaves: Vec<String> = self.leaves().into_iter().filter(|h| self.finality_v2(h).is_some() && !self.ignored_blocks.contains(h) && self.keeps_checkpoint(h)).collect();
        if self.finality_v2(&self.tip).is_some() && !leaves.contains(&self.tip) && self.keeps_checkpoint(&self.tip) { leaves.push(self.tip.clone()); }
        leaves
    }
    fn branches_of(&self, leaves: &[String]) -> Vec<(fin::Checkpoint, &fin::BranchState)> {
        leaves.iter().map(|h| (fin::Checkpoint::new(self.height_at(h), h), &self.finality_v2(h).unwrap().branch)).collect()
    }
    /// the tip's branch, the one the halt rule calls ours (None once an operator's checkpoint excludes it)
    fn own_branch(&self) -> Option<&fin::BranchState> { self.finality_v2(&self.tip).filter(|_| self.keeps_checkpoint(&self.tip)).map(|f| &f.branch) }
    fn ours<'a>(&'a self, settled: &'a Option<fin::Checkpoint>) -> Option<fin::Ours<'a>> { self.own_branch().map(|branch| fin::Ours { branch, settled: settled.as_ref() }) }
    /// W = 2E at the tip
    fn window_w(&self) -> i64 { 2 * self.config.param("finalityEpochBlocks", self.height_at(&self.tip)) }
    /// Our highest final that was decided more than W = 2E ago: its deciding block lies more than W blocks below our tip, or is older than W
    /// block times by the clock. A node never revisits it: no branch that forks below it is judged, followed or loaded.
    pub fn settled(&self) -> Option<fin::Checkpoint> {
        let ours = self.own_branch()?;
        let w = self.window_w();
        let mut by = self.height_at(&self.tip) - w - 1;
        if let Some(now) = self.clock {
            let old = now.saturating_sub((w as f64 * self.config.block_time.unwrap_or(BLOCK_TIME)) as i64);
            let mut next = self.blocks.get(&self.tip);
            while let Some(b) = next.filter(|b| b.height_field > by) {
                match b.time_() { Some(t) if t < old => { by = b.height_field; break; } Some(_) => next = self.blocks.at(&b.prev), None => break }
            }
        }
        ours.final_decided_by(by)
    }
    /// The one test for a fork that is too old, for single blocks (`add_block`) and for whole branches (`resync`, `attach`): the settled final
    /// that the chain of the known block `parent` does not contain. None: the fork may be looked at.
    pub fn settled_fork(&self, parent: &str) -> Option<fin::Checkpoint> {
        if self.height_of(parent).is_none() { return None; }
        self.settled().filter(|f| !self.is_ancestor(&f.hash, parent))
    }
    /// The age of our highest final for a branch that goes on above it (`resync::final_age`), and W
    pub fn own_final_age(&self, peer_tip: i64) -> Option<(i64, i64)> {
        let f = self.own_branch()?.highest_final();
        let time = self.blocks.get(&f.hash).and_then(|b| b.time_()).filter(|_| self.clock.is_some());
        Some((crate::resync::final_age(f.height, time, self.height_at(&self.tip), peer_tip, self.clock.unwrap_or(0), self.config.block_time.unwrap_or(BLOCK_TIME)), self.window_w()))
    }
    /// Remembers the branches the halt rule ignores now, so that they leave the fork choice and no further block on them is validated.
    fn ignore_branches(&mut self) {
        let leaves = self.v2_leaves();
        if leaves.len() < 2 { return; }
        let found = match fin::resolve_conflicts(self, &self.branches_of(&leaves), self.ours(&self.settled()).as_ref()) { Ok(l) => l, Err(_) => return };          // `v2_choice` reports a halt
        for (i, c) in found {
            if c.case == fin::ConflictCase::Settled {
                // refused for its age, not found wrong: nothing is remembered against it; it is only reported once
                if self.settled_seen.contains(&c.theirs.decided.hash) { continue; }
                self.settled_seen.push_back(c.theirs.decided.hash.clone());
                if self.settled_seen.len() > IGNORED_BRANCHES { self.settled_seen.pop_front(); }
                self.ignored_new.push(c);
                continue;
            }
            let mut x = leaves[i].clone();
            while self.states.contains_key(&x) && self.height_at(&x) >= c.theirs.decided.height && self.ignored_blocks.insert(x.clone()) { x = self.blocks[&x].prev.text(); }
            if self.ignored.contains(&c.theirs.decided.hash) { continue; }
            self.ignored.push_back(c.theirs.decided.hash.clone());
            if self.ignored.len() > IGNORED_BRANCHES { self.ignored.pop_front(); }
            self.ignored_new.push(c);
        }
    }
    /// Is this block on a branch the halt rule ignored (as far as its blocks are remembered)
    pub fn is_ignored(&self, h: &str) -> bool { !self.ignored.is_empty() && (self.ignored_blocks.contains(h) || self.ignored.iter().any(|x| x == h)) }
    /// the conflicts that newly ignored a branch since the last call
    pub fn take_ignored(&mut self) -> Vec<fin::Conflict> { std::mem::take(&mut self.ignored_new) }
    /// What the log and /status say about a conflict. The total work of both branches is shown for the reader; nothing is decided by it.
    pub fn conflict_text(&self, c: &fin::Conflict) -> String {
        let side = |s: &fin::Side| format!("final {} {}{}, tip {} {}, total work {:.0}", s.first_final.height, &s.first_final.hash[..10], if s.mark.recovery { " (RECOVERY)" } else { "" },
            s.tip.height, &s.tip.hash[..10], self.work_of(&s.tip.hash).unwrap_or(0.0));
        format!("conflicting finals above the fork at {}: this node's branch has {}; the other branch has {}; {}", c.fork, side(&c.ours), side(&c.theirs), c.case.text())
    }
    /// Slashing evidence from the votes in the blocks of both branches above the fork: at most one per voter.
    pub fn conflict_evidence(&self, c: &fin::Conflict) -> Vec<fin::Evidence> {
        let mut votes: Vec<fin::Vote> = Vec::new();
        for s in [&c.ours, &c.theirs] {
            let mut x = s.tip.hash.clone();
            while let Some(b) = self.blocks.get(&x).filter(|b| b.height_field > c.fork) {
                if let Some(r) = self.block(&x).as_ref().and_then(|v| v.get(fin::RECORDS_FIELD)) { if let Ok((v, _)) = fin::parse_records(r) { votes.extend(v); } }
                x = b.prev.text();
            }
        }
        fin::evidence_per_voter(&votes)
    }
    /// the entry checkpoint is set and its block is not in the chain yet: the node has nothing to mine on
    pub fn awaits_pin(&self) -> bool { self.pin.as_ref().map_or(false, |p| !self.blocks.contains_key(&p.hash)) }
    /// the entry checkpoint, once its block is in the chain
    pub fn pinned(&self) -> Option<fin::Checkpoint> { self.pin.as_ref().filter(|_| !self.awaits_pin()).map(|p| fin::Checkpoint::new(p.height, &p.hash)) }
    /// may a block that is not stored yet enter the chain? Once the checkpoint block is stored, so are all its ancestors: no other block
    /// up to its height is needed
    fn pin_allows(&self, height: i64, hash: &str) -> bool {
        self.pin.as_ref().map_or(true, |p| height > p.height || (self.awaits_pin() && p.allows(height, hash)))
    }
    /// a block at this height that `pin_allows` took lies on the way to a checkpoint that is not reached yet: our own finals do not judge its age
    fn leads_to_pin(&self, height: i64) -> bool { self.awaits_pin() && self.pin.as_ref().map_or(false, |p| height <= p.height) }
    /// The checkpoint block is stored now, and `tip` is the highest new block of its chain. A chain file from before the checkpoint can have left
    /// the tip on another branch: that branch ends here. Without its states nothing can be built on it or choose it. The node says so, and moves its
    /// blocks out of the chain file (`take_left`).
    fn pin_reached(&mut self, tip: &str) {
        let Some(p) = self.pin.as_mut() else { return };
        let (from, pin) = (p.reached(), p.hash.clone());
        let on_chain = self.is_ancestor(&self.tip, &pin);
        // the branch it followed when the checkpoint was set (perhaps left by work on the way here), or the one it is on
        let old = from.filter(|h| self.blocks.contains_key(h)).unwrap_or(self.tip.clone());
        if self.is_ancestor(&old, &pin) && on_chain { return; }
        let old = if self.is_ancestor(&old, &pin) { self.tip.clone() } else { old };
        let chain: HashSet<String> = self.path_(&pin).into_iter().collect();
        let blocks: Vec<String> = self.path_(&old).into_iter().take_while(|h| !chain.contains(h)).collect();
        let height = self.height_at(&old);
        self.left = Some(crate::pin::Left { tip: old, height, after: height - blocks.len() as i64, blocks });
        if on_chain { return; }
        let other: Vec<String> = self.states.keys().filter(|h| !self.is_ancestor(h, &pin) && !self.is_ancestor(&pin, h)).cloned().collect();
        self.switch_tip(tip);
        for h in other { self.states.remove(&h); self.ignored_blocks.remove(&h); }
        self.state_order.retain(|(_, h)| self.states.contains_key(h));
        // a final of the old rule on that branch no longer holds the fork choice
        if self.finality_tip.as_ref().map_or(false, |f| !self.is_ancestor(f, &pin)) { self.finality_tip = None; self.finalized_height = 0; }
    }
    /// the branch given up for the entry checkpoint since the last call
    pub fn take_left(&mut self) -> Option<crate::pin::Left> { self.left.take() }
    /// with an operator checkpoint: a block below the checkpoint's height, or a block whose chain contains the checkpoint
    fn keeps_checkpoint(&self, h: &str) -> bool {
        let c = match &self.checkpoint { Some(c) => c, None => return true };
        match (self.height_of(c), self.height_of(h)) {
            (Some(ch), Some(hh)) => hh < ch || self.is_ancestor(c, h),
            (None, _) => true,                                             // not loaded yet: nothing to compare with
            _ => false,
        }
    }
    /// May `address` vote for the tip now: it is in the target epoch's set of the tip's chain, or a candidate in the tip's state
    /// (then its vote is an activity record). False without v2 data at the tip.
    pub fn v2_may_vote(&self, address: &str) -> bool {
        let f = match self.finality_v2_tip() { Some(f) => f, None => return false };
        let rules = fin::Rules::at(&self.config, self.height_at(&self.tip) + 1);
        let tip = fin::Checkpoint::new(self.height_at(&self.tip), &self.tip);
        f.epoch_set_for(self, &tip, &rules).contains(address) || (fin::candidates(self.state(), &self.config).contains(address) && !f.branch.excluded().contains(address))
    }
    /// Adds a vote to the pool, checked against the tip (`ChainFinality::check_vote`). Ok(true): an activity record.
    pub fn add_vote(&mut self, v: fin::Vote) -> Result<bool, &'static str> {
        let height = self.height_at(&self.tip) + 1;
        if !self.config.v2_on(height) { return Err("v2-off"); }
        let f = self.finality_v2_tip().ok_or("v2-off")?;
        if self.pending_votes.contains(&v) { return Err("exists"); }
        if self.pending_votes.len() >= VOTE_POOL { return Err("pool-full"); }
        let activity = f.check_vote(self, &v, &fin::Rules::at(&self.config, height), &fin::candidates(self.state(), &self.config))?;
        self.pending_votes.push(v);
        Ok(activity)
    }
    /// Adds evidence to the pool, checked against the tip (`ChainFinality::check_evidence`).
    pub fn add_evidence(&mut self, e: fin::Evidence) -> Result<(), &'static str> {
        let height = self.height_at(&self.tip) + 1;
        if !self.config.v2_on(height) { return Err("v2-off"); }
        let f = self.finality_v2_tip().ok_or("v2-off")?;
        if self.pending_evidence.contains(&e) { return Err("exists"); }
        if self.pending_evidence.len() >= EVIDENCE_POOL { return Err("pool-full"); }
        f.check_evidence(self, &e, &fin::Rules::at(&self.config, height), &|a| self.state().bonds.holds(a))?;
        self.pending_evidence.push(e);
        Ok(())
    }
    /// Pool upkeep (relay policy, not a rule): drops votes that can no longer enter the tip's branch (target at or below its
    /// highest final, or the voter already has a record at that height there) and evidence of identities already excluded there.
    pub fn prune_pools(&mut self) {
        let f = match self.finality_v2_tip() { Some(f) => f.branch.clone(), None => return };
        let hf = f.highest_final().height;
        self.pending_votes.retain(|v| v.link.target.height > hf && !f.has_voted(&v.voter, v.link.target.height));
        self.pending_evidence.retain(|e| !f.excluded().contains(e.voter()));
    }
    /// The records field for the next block on the tip: the pools in a fixed order (votes sorted, then evidence sorted by voter),
    /// what `ChainFinality::select` keeps (valid on the tip, per-block activity limit), cut to a byte budget of blockMaxBytes / 16
    /// (62 500 bytes at 1 MB: about 130 vote records; txs keep the rest).
    /// From `bondHeight` on evidence takes the budget first: it has only until the bond returns, while a vote left out can enter a later
    /// block. This is the block builder's choice, not a validity rule.
    fn records_for_next(&self, height: i64) -> Vec<Value> {
        let f = match self.finality_v2_tip() { Some(f) if self.config.v2_on(height) => f, _ => return Vec::new() };
        let mut votes = self.pending_votes.clone();
        votes.sort();
        let mut evidence = self.pending_evidence.clone();
        evidence.sort_by(|a, b| (a.voter(), a.first.text(), a.second.text()).cmp(&(b.voter(), b.first.text(), b.second.text())));
        let (v, e) = f.select(self, &votes, &evidence, &fin::Rules::at(&self.config, height), &fin::candidates(self.state(), &self.config), &|a| self.state().bonds.holds(a));
        let budget = (self.config.param("blockMaxBytes", height) / 16).max(0) as usize;
        let mut used = 0usize;
        let mut out = Vec::new();
        let (votes, evidence) = (v.iter().map(fin::vote_record), e.iter().map(fin::evidence_record));
        let records: Vec<Value> = if BondRules::at(&self.config, height).is_some() { evidence.chain(votes).collect() } else { votes.chain(evidence).collect() };
        for r in records {
            let n = r.to_string().len() + 1;
            if used + n > budget { continue; }
            used += n;
            out.push(r);
        }
        out
    }

    /// States behind old blocks are not kept: the chain cannot go back below the highest finalized block anyway;
    /// without finality, states are kept back to state_depth (300) blocks from the tip. The blocks themselves are not deleted.
    fn prune_tree(&mut self) {
        let threshold = (self.height_at(&self.tip) - self.config.state_depth.unwrap_or(300)).max(self.finalized_height);
        while self.state_order.front().map(|(y, _)| *y < threshold).unwrap_or(false) {
            let (_, h) = self.state_order.pop_front().unwrap();
            self.states.remove(&h);
            self.ignored_blocks.remove(&h);
        }
        if threshold > 0 { self.states.remove(&self.root); }
    }
    /// block hashes from h back to the start (tip first)
    pub fn path_(&self, h: &str) -> Vec<String> {
        let mut o = Vec::new();
        let mut x = h.to_string();
        while x != self.root { let prev = self.blocks[&x].prev.text(); o.push(x); x = prev; }
        o
    }
    pub fn is_ancestor(&self, a: &str, descendant: &str) -> bool {
        let (Some(height), Some(mut x)) = (self.height_of(a), Id::of(descendant)) else { return descendant == a };
        while let Some(b) = self.blocks.at(&x).filter(|b| b.height_field > height) { x = b.prev; }
        Some(x) == Id::of(a)
    }
    /// No fork that does not contain the finalized block is accepted
    pub fn is_finalized(&self, h: &str) -> bool {
        match &self.finality_tip { None => true, Some(k) => self.is_ancestor(k, h) }
    }
    fn switch_tip(&mut self, h: &str) {
        if self.config.finality_v2_height.is_some() { self.switch_tip_inner(h); self.prune_pools(); } else { self.switch_tip_inner(h); }
    }
    /// the blocks of the tip's chain and of `h`'s chain above their last common block, highest first
    fn branches_to(&self, h: &str) -> (Vec<String>, Vec<String>) {
        let (mut a, mut b, mut left, mut entered) = (self.tip.clone(), h.to_string(), Vec::new(), Vec::new());
        while a != b {
            let down = if self.height_at(&a) >= self.height_at(&b) { (&mut a, &mut left) } else { (&mut b, &mut entered) };
            let prev = self.blocks[&*down.0].prev.text();
            down.1.push(std::mem::replace(down.0, prev));
        }
        (left, entered)
    }
    fn switch_tip_inner(&mut self, h: &str) {
        let (prev, entered): (String, HashSet<String>) = (self.blocks[h].prev.text(), self.block(h).map_or_else(HashSet::new, |b| txs(&b).iter().map(signing_key_of).collect()));
        if prev == self.tip {                         // common case: the chain grew by one block
            self.tip = h.to_string();
            if !entered.is_empty() { self.pending.retain(|t| !entered.contains(&signing_key_of(t))); }
            return;
        }
        // only the two branches above their last common block: a transaction below it can be neither in the queue nor in the branch that is left
        // (its sequence number is used up there)
        let (old, new_) = self.branches_to(h);
        let mut list: Vec<Value> = old.iter().rev().flat_map(|x| self.block(x).map_or_else(Vec::new, |b| txs(&b).to_vec())).collect();   // txs left on the abandoned fork go back to the queue, lowest block first, so that a sender's sequence numbers stay in order
        let input: HashSet<String> = new_.iter().flat_map(|x| self.block(x).map_or_else(Vec::new, |b| txs(&b).iter().map(signing_key_of).collect())).collect();
        list.append(&mut self.pending);
        list.retain(|t| !input.contains(&signing_key_of(t)) && plain_numbers(t));          // as in `add_tx`
        self.tip = h.to_string();
        self.pending = list;
    }
    /// Block finality: a block is finalized once more than two thirds of the members have signed. `sigs`: [{ adres, imza }]
    pub fn finality(&mut self, h: &str, sigs: &Value) -> bool {
        // handover: with finalityV2Height = H set, V1 votes count only for blocks below H (an earlier V1 final stays respected
        // through `is_finalized`); from H on, finality is v2's. Without the key nothing changes.
        // From the moment the tip itself has v2 data (it reached the start block H - 1), V1 votes change nothing at all: no final,
        // no tip switch; only v2's fork choice moves the tip.
        if let Some(v2) = self.config.finality_v2_height {
            if self.height_of(h).map(|y| y >= v2).unwrap_or(true) || self.finality_v2(&self.tip).is_some() { return false; }
        }
        let my_hash = format!("kilit|{}", h);
        let mut valid: HashSet<&str> = HashSet::new();
        for x in sigs.as_array().map(|v| v.as_slice()).unwrap_or(&[]) {
            let (address, sig) = match (text(x.get("adres")), text(x.get("imza"))) { (Some(a), Some(i)) => (a, i), _ => continue };
            if !self.config.finality_members.iter().any(|u| u == address) { continue; }
            if sig_valid(address, sig, my_hash.as_bytes()) { valid.insert(address); }
        }
        if valid.len() * 3 <= self.config.finality_members.len() * 2 || !self.blocks.contains_key(h) { return false; }
        self.finality_votes.extend(Id::of(h));
        if self.height_at(h) > self.finalized_height { self.finalized_height = self.height_at(h); self.finality_tip = Some(h.to_string()); }
        if !self.is_ancestor(h, &self.tip) { self.switch_tip(h); }
        true
    }
    /// Adds a tx to the queue. None if ok, otherwise the error name. The queue state is kept while the tip does not change.
    /// Only plain integers (`plain_numbers`), at every height: a node's own rule below `strictBlockHeight`, where a block may still carry others.
    pub fn add_tx(&mut self, t: &Value) -> Option<&'static str> {
        if !plain_numbers(t) { return Some("format"); }
        self.check_queue();
        let (_, height, d) = self.queue.as_mut().unwrap();
        let r = apply_tx(d, t, &self.config);
        if r.is_none() { self.pending.push(t.clone()); *height += 1; }
        r
    }
    /// Raises the fee of a waiting tx (node policy). `t` takes the place of the waiting tx with the same sender and sequence number when it
    /// says the same in everything but `ucret` (and so the signature) and pays at least `replacement_fee`.
    /// None: there is no such waiting tx, or it is the same one, or one of the two pays no fee; `t` then goes the usual way.
    ///
    /// Only the fee can change, so nobody who sees a waiting payment can have it redirected or lowered, and no tx that waits behind it
    /// can become invalid through the new terms. The raise itself could make one invalid, by leaving its sender too little. So the
    /// sender's balance on the chain has to cover everything it has waiting; nobody's tx ever leaves the queue because of a replacement.
    /// This also keeps it cheap: the rest of the queue does not have to be checked again. Nothing is touched before the signature is checked.
    fn replace_tx(&mut self, t: &Value) -> Option<Result<(), &'static str>> {
        let same_place = |x: &Value| x.get("gon") == t.get("gon") && x.get("sira") == t.get("sira") && x.get("imza") != t.get("imza");
        if tx_fee(t) <= 0 || !self.pending.iter().any(same_place) { return None; }
        self.check_queue();
        let i = self.pending.iter().position(same_place)?;
        let (old, fee) = (tx_fee(&self.pending[i]), tx_fee(t));
        if old <= 0 { return None; }
        let terms = |x: &Value| x.as_object().map(|o| o.iter().filter(|(k, _)| *k != "ucret" && *k != "imza").map(|(k, v)| (k.clone(), v.clone())).collect::<BTreeMap<_, _>>());
        if terms(t) != terms(&self.pending[i]) { return Some(Err("replace-terms")); }
        if !plain_numbers(t) || t.to_string().encode_utf16().count() > TX_SIZE { return Some(Err("format")); }
        if fee < replacement_fee(old, self.config.min_fee.unwrap_or(MIN_FEE)) { return Some(Err("replace-fee")); }
        let from_ = js_key(t.get("gon"));
        let next = self.height_at(&self.tip) + 1;
        let waiting = self.pending.iter().enumerate().filter(|(_, x)| x.get("gon") == t.get("gon"))
            .fold(0i64, |sum, (j, x)| sum.saturating_add(most_spent(if j == i { t } else { x }, &self.config, next)));
        if self.state().balance.get(&from_).copied().unwrap_or(0) < waiting { return Some(Err("replace-balance")); }
        if text(t.get("tur")) == Some("takas-al") {
            // the fee comes out of the lock, which has to be on the chain; giving back has one fixed fee
            if !t.get("acar").is_some() { return Some(Err("fee")); }
            if text(t.get("kilit")).and_then(|k| self.state().swaps.get(k)).map_or(true, |l| l.amount < fee) { return Some(Err("replace-balance")); }
        }
        if !signed_by_sender(t) { return Some(Err("sig")); }
        self.pending[i] = t.clone();
        self.replaced += 1;
        // the queue state differs from a fresh run over the queue only by the raise
        if let Some((_, _, d)) = &mut self.queue { *d.balance.entry(from_).or_insert(0) -= fee - old; }
        Some(Ok(()))
    }
    /// Changes whenever a block built from the queue could change: a tx came or left, or one was replaced.
    pub fn queue_mark(&self) -> (usize, usize) { (self.pending.len(), self.replaced) }
    /// Brings the queue to the tip: txs that cannot enter the next block leave. Prober records of several blocks that a reorg took back
    /// stay, although the next block takes only the first one of each prober: the others follow in the blocks after it.
    fn check_queue(&mut self) {
        let stale = match &self.queue { Some((tip, height, _)) => tip != &self.tip || *height != self.pending.len(), None => true };
        if !stale { return; }
        let mut d = self.state().clone();
        d.height = self.height_at(&self.tip) + 1;
        let config = &self.config;
        begin_block(&mut d, config);
        let mut later: HashSet<String> = HashSet::new();
        self.pending.retain(|x| match apply_tx(&mut d, x, config) {
            None => true,
            Some("probe-twice") => { later.insert(js_key(x.get("gon"))); true }
            Some(_) => probes::is_record(x) && later.contains(&js_key(x.get("gon"))),
        });
        self.queue = Some((self.tip.clone(), self.pending.len(), d));
    }
    /// What a prober needs to know for its next record: the form the next block takes, its sequence number, what of it waits in the
    /// queue, and its nodes by number.
    pub fn probe_view(&mut self, address: &str) -> probes::View {
        self.check_queue();
        let d = &self.queue.as_ref().unwrap().2;
        probes::View {
            height: d.height,
            compact: probe_records(&self.config, d.height),
            mined: self.state().seq.get(address).copied().unwrap_or(0),
            waiting: self.pending.iter().filter(|t| text(t.get("gon")) == Some(address)).count() as i64,
            nodes_max: self.config.param("proberNodesMax", d.height),
            nodes: d.probe_lists.get(address).map(|l| l.nodes.iter().map(|x| x.node.to_string()).collect()).unwrap_or_default(),
        }
    }
    /// Makes room when the queue is full: removes and returns the tx with the lowest fee. Only a sender's LAST tx can be removed
    /// (removing one from the middle would break the sequence numbers of the rest). Fee-free system txs (deneme, bag) are never removed here
    /// (free `bag` records leave only through `admit_tx`'s free-record policy).
    pub fn remove_cheapest(&mut self) -> Option<Value> {
        let mut last_: BTreeMap<String, usize> = BTreeMap::new();
        for (i, t) in self.pending.iter().enumerate() { last_.insert(js_key(t.get("gon")), i); }
        let lowest = last_.values().filter(|&&i| !system_call(&self.pending[i])).map(|&i| (tx_fee(&self.pending[i]), std::cmp::Reverse(i))).min()?;      // lowest fee; on a tie, the latest arrival
        self.queue = None;
        Some(self.pending.remove(lowest.1 .0))
    }
    /// Index of the oldest free record (see `free_record`) that can leave the queue without breaking anyone's sequence numbers,
    /// i.e. one that is its sender's LAST pending tx. `skip`: an index that must not be chosen (the tx just added).
    fn oldest_evictable_free(&self, skip: Option<usize>) -> Option<usize> {
        let mut last_: BTreeMap<String, usize> = BTreeMap::new();
        for (i, t) in self.pending.iter().enumerate() { last_.insert(js_key(t.get("gon")), i); }
        last_.values().copied().filter(|&i| Some(i) != skip && free_record(&self.pending[i])).min()
    }
    /// Queue admission policy for a node (relay policy; consensus is untouched: every admitted tx still passes `add_tx` / `apply_tx`).
    /// `limit`: whole queue size (QUEUE_LIMIT), `per_sender`: txs per sender (QUEUE_PER_SENDER). None if admitted, otherwise the code:
    /// - "queue-per-sender": the sender already has `per_sender` txs queued
    /// - "free-limit": a free record (bag) from a sender who already has FREE_PER_SENDER free records queued
    /// - "free-full": FREE_TOTAL free records are queued and none of them can leave (each is followed by a later tx of its sender)
    /// - "queue-full": the queue is full and the tx cannot take anyone's place (a free record never pushes out a queued tx;
    ///   a paying tx first replaces the oldest free record, and only if there is none must it pay more than the cheapest paying tx)
    /// - "replace-terms", "replace-fee", "replace-balance": a tx of this sender with this sequence number waits already and `t` cannot take
    ///   its place (`replace_tx`). A replacement adds nothing to the queue, so the limits above do not apply to it.
    /// - any `apply_tx` error (validity is checked before anyone is pushed out)
    /// Probes (`deneme`) are neither counted nor evicted. A compact record (`denemeler`) is a whole round of a prober: it is taken even when
    /// the queue is full. That cannot fill a queue, because only the probers of the rules can send one and one per prober can wait.
    pub fn admit_tx(&mut self, t: &Value, limit: usize, per_sender: usize) -> Option<&'static str> {
        if probes::is_record(t) { return self.add_tx(t); }
        if let Some(r) = self.replace_tx(t) { return r.err(); }
        let from_ = t.get("gon");
        if self.pending.iter().filter(|x| x.get("gon") == from_).count() >= per_sender { return Some("queue-per-sender"); }
        let free = free_record(t);
        if free && self.pending.iter().filter(|x| free_record(x) && x.get("gon") == from_).count() >= FREE_PER_SENDER { return Some("free-limit"); }
        if self.pending.len() >= limit {
            if free { return Some("queue-full"); }
            // a free record of the same sender stops being removable once this tx follows it, so it does not count here
            let mut last_: BTreeMap<String, usize> = BTreeMap::new();
            for (i, x) in self.pending.iter().enumerate() { last_.insert(js_key(x.get("gon")), i); }
            let sender = js_key(from_);
            let free_room = last_.iter().any(|(g, &i)| g != &sender && free_record(&self.pending[i]));
            if !free_room && self.cheapest_fee().map(|u| tx_fee(t) <= u).unwrap_or(true) { return Some("queue-full"); }
        }
        if let Some(r) = self.add_tx(t) { return Some(r); }
        let new_ = self.pending.len() - 1;                       // add_tx appends
        let over_free = free && self.pending.iter().filter(|x| free_record(x)).count() > FREE_TOTAL;
        if !over_free && self.pending.len() <= limit { return None; }
        if let Some(i) = self.oldest_evictable_free(Some(new_)) {
            self.pending.remove(i);
            self.queue = None;
            return None;
        }
        if over_free {                                           // no free record can leave: the new one does not stay
            self.pending.pop();
            self.queue = None;
            return Some("free-full");
        }
        let leaving = self.remove_cheapest();                    // paying tx into a full queue without free records: the old rule
        if leaving.as_ref().map(|c| c.get("imza") == t.get("imza")).unwrap_or(false) { return Some("queue-full"); }
        None
    }
    /// Lowest fee among removable queued txs (when the queue is full, a new tx must pay more than this)
    pub fn cheapest_fee(&self) -> Option<i64> {
        let mut last_: BTreeMap<String, usize> = BTreeMap::new();
        for (i, t) in self.pending.iter().enumerate() { last_.insert(js_key(t.get("gon")), i); }
        last_.values().filter(|&&i| !system_call(&self.pending[i])).map(|&i| tx_fee(&self.pending[i])).min()
    }
    pub fn next_time(&self, prev: &str, now_: i64) -> i64 {
        now_.max(self.blocks.get(prev).and_then(|b| b.time_()).map(|z| z + 1).unwrap_or(0))
    }
    /// Builds the next block from queued txs (no proof of work searched, nonce 0, no hash)
    pub fn candidate(&self, miner: &str, limit_tx: usize, now_: i64) -> (Value, Option<i64>) {
        let height_field = self.height_at(&self.tip) + 1;
        let mut d = self.state().clone();
        d.height = height_field;
        begin_block(&mut d, &self.config);
        let (mut picked, mut fees) = (Vec::new(), 0i64);
        for t in fee_order(&self.pending) {
            if picked.len() >= limit_tx { break; }
            if plain_numbers(t) && apply_tx(&mut d, t, &self.config).is_none() { fees += tx_fee(t); picked.push(t.clone()); }
        }
        let payouts: Map<String, Value> = payouts_sorted(self.state(), &self.config, height_field, miner, fees).into_iter().map(|(k, v)| (k, Value::from(v))).collect();
        let mut b = Map::new();
        b.insert("yukseklik".into(), height_field.into());
        b.insert("onceki".into(), self.tip.clone().into());
        b.insert("kazan".into(), miner.into());
        b.insert("zorluk".into(), self.config.difficulty.into());
        b.insert("txler".into(), Value::Array(picked));
        b.insert("odeme".into(), Value::Object(payouts));
        b.insert("nonce".into(), 0.into());
        let records = self.records_for_next(height_field);
        if !records.is_empty() { b.insert(fin::RECORDS_FIELD.into(), Value::Array(records)); }
        let mut work = None;
        if self.timed(height_field) {
            let i = self.next_work(&self.tip) as i64;
            b.insert("zaman".into(), self.next_time(&self.tip, now_).into());
            b.insert("is".into(), i.into());
            work = Some(i);
        }
        (Value::Object(b), work)
    }
    /// Builds the next block and finds its proof of work (whichever rule applies: old SHA-256 or RandomX)
    pub fn decode_(&self, miner: &str, limit_tx: usize, now_: i64) -> Value {
        let (mut b, work) = self.candidate(miner, limit_tx, now_);
        if self.rx_on(full(b.get("yukseklik")).unwrap_or(0)) { self.rx_find(&mut b, work.unwrap_or(1), 0, 1 << 32); } else { find_work(&mut b, work, self.config.difficulty, 0, u64::MAX); }
        b
    }

    // ---- RandomX
    pub fn rx_on(&self, height_field: i64) -> bool {
        self.config.randomx_height.map(|b| height_field >= b).unwrap_or(false) && self.timed(height_field)
    }
    /// Height of the block whose hash is the key for a block at this height (0: fixed initial key)
    pub fn rx_seed_height(&self, height_field: i64) -> i64 {
        let (epoch, lag) = (self.config.randomx_epoch.unwrap_or(RX_EPOCH).max(1), self.config.randomx_lag.unwrap_or(RX_LAG).max(0));
        if height_field <= epoch + lag { 0 } else { (height_field - lag - 1) / epoch * epoch }
    }
    /// RandomX key of a block at `height_field` whose parent is `prev`: the hash of the seed block on its own chain (32 bytes)
    pub fn rx_key(&self, prev: &str, height_field: i64) -> Option<[u8; 32]> {
        let seed = self.rx_seed_height(height_field);
        if seed == 0 { return Some(Sha256::digest(b"JJ RandomX tohum 0").into()); }
        self.blocks.ancestor(Id::of(prev)?, seed).filter(|x| self.blocks.at(x).is_some()).map(|x| x.bytes())
    }
    /// Proof-of-work value of a blob; the machine is built per key and cached (at most two keys)
    pub fn rx_value(&self, key: &[u8; 32], data: &[u8], v2: bool) -> [u8; 32] {
        let mut keystore = self.rx.borrow_mut();
        match keystore.iter().position(|(a, s, _)| a == key && *s == v2) {
            Some(i) => { let m = keystore.remove(i); keystore.push(m); }
            None => {
                if keystore.len() >= 2 { keystore.remove(0); }
                keystore.push((*key, v2, Light::new_(key, v2).expect("could not build RandomX machine (needs 256 MB of memory)")));
            }
        }
        let last_ = keystore.len() - 1;
        work_value(&mut keystore[last_].2, data, v2)
    }
    /// Releases the built RandomX machines (memory is freed)
    pub fn rx_release(&self) {
        self.rx.borrow_mut().clear();
    }
    /// Searches for a RandomX proof of work: starts at `nonce`, tries at most `probe` times; on success writes the nonce and hash fields.
    pub fn rx_find(&self, b: &mut Value, work: i64, nonce: u32, probe: u64) -> Option<u64> {
        let (prev, height_field) = (text(b.get("onceki"))?.to_string(), full(b.get("yukseklik"))?);
        let key = self.rx_key(&prev, height_field)?;
        let v2 = self.config.randomx_version == 2;
        let mut data = rx_blob(b, v2, 0);
        let mut n = nonce;
        for counter in 0..probe {
            data[RX_NONCE_OFFSET..RX_NONCE_OFFSET + 4].copy_from_slice(&n.to_le_bytes());
            if rx_enough(&self.rx_value(&key, &data, v2), work) {
                b["nonce"] = n.into();
                let h = block_hash(b);
                b["hash"] = h.into();
                return Some(counter + 1);
            }
            n = n.checked_add(1)?;
        }
        None
    }
}

/// Text of the block hash preimage before and after the nonce: while mining only the number in between changes
fn hash_template(b: &Value) -> (String, String) {
    let sigs: Vec<Value> = txs(b).iter().map(|x| x.get("imza").cloned().unwrap_or(Value::Null)).collect();
    let pre = format!("{{\"y\":{},\"o\":{},\"k\":{},\"n\":", b["yukseklik"], b["onceki"], b["kazan"]);
    let mut last_ = format!(",\"z\":{},\"t\":{},\"d\":{}", b["zorluk"], Value::Array(sigs), b["odeme"]);
    if let Some(v) = b.get("zaman") { last_.push_str(&format!(",\"s\":{}", v)); }
    if let Some(v) = b.get("is") { last_.push_str(&format!(",\"i\":{}", v)); }
    if let Some(v) = b.get(fin::RECORDS_FIELD) { last_.push_str(&format!(",\"v\":{}", v)); }
    last_.push('}');
    (pre, last_)
}
/// Starting at `nonce`, tries at most `probe` times; on success writes the block's nonce and hash fields and returns the number of tries.
/// With `work`, the timed rule (hash * work < 2^256); otherwise the old rule (`difficulty` zero bits).
pub fn find_work(b: &mut Value, work: Option<i64>, difficulty: i64, nonce: u64, probe: u64) -> Option<u64> {
    let (pre, last_) = hash_template(b);
    let mut n = nonce;
    for counter in 0..probe {
        let mut h = Sha256::new();
        h.update(pre.as_bytes());
        h.update(n.to_string().as_bytes());
        h.update(last_.as_bytes());
        let o: [u8; 32] = h.finalize().into();
        if match work { Some(i) => work_enough_bytes(&o, i), None => work_ok_bytes(&o, difficulty) } {
            b["nonce"] = n.into();
            b["hash"] = hex::encode(o).into();
            debug_assert_eq!(block_hash(b), hex::encode(o));
            return Some(counter + 1);
        }
        n += 1;
    }
    None
}
