//! Which program this is: the version in Cargo.toml and the commit it was built from (found by build.rs).
//! Everyone can see the version number: `/status` (`version`) and the answer to `/time`, which is how peers learn it. The commit and
//! the kind of build are for the operator only: `jjnet --version` and the start log (`line`). They are never sent.
//! For operators only. Nothing here reaches a block, the rules, the rules hash or the choice of peers (tests/version.rs).
use serde_json::{json, Map, Value};
use std::collections::BTreeMap;
use std::sync::Mutex;

pub const PROGRAM: &str = env!("CARGO_PKG_VERSION");
/// full commit hash; empty if the build had no git metadata
pub const COMMIT: &str = env!("JJ_COMMIT");
/// what the commit is worth: "export" (scripts/repro-build.sh built exactly that commit), "working-tree" (an ordinary build in a
/// git checkout at that commit; local changes are NOT detected) or "no-git"
pub const BUILD: &str = env!("JJ_BUILD");

/// the `jjnet --version` line, also in the start log
pub fn line() -> String {
    match BUILD {
        "export" => format!("jjnet {} (commit {})", PROGRAM, COMMIT),
        "working-tree" => format!("jjnet {} (built in a working tree at commit {}; local changes are not detected)", PROGRAM, COMMIT),
        _ => format!("jjnet {} (built without git metadata: commit unknown)", PROGRAM),
    }
}

/// What the peers say they run. A CLAIM: any node can answer anything, so it is shown and never used for a decision.
#[derive(Default)]
pub struct Claims(BTreeMap<String, Option<String>>);
impl Claims {
    const MOST: usize = 1000;
    /// `answer`: the peer's answer to GET /time. None is kept for a peer that states no version (a release before this field) or
    /// something that is not one: three numbers with dots, at most 32 characters, so a peer cannot put other text in front of an
    /// operator (nor a commit, which this node would then pass on in its /status).
    pub fn heard(&mut self, peer: &str, answer: &Value) {
        if self.0.len() >= Self::MOST && !self.0.contains_key(peer) { self.0.clear(); }
        let ok = |v: &&str| v.len() <= 32 && v.split('.').count() == 3 && v.split('.').all(|n| !n.is_empty() && n.bytes().all(|c| c.is_ascii_digit()));
        self.0.insert(peer.to_string(), answer["version"].as_str().filter(ok).map(String::from));
    }
    /// the current peers that answered: URL -> version, or null where none was stated
    pub fn of(&self, peers: &[String]) -> Value {
        Value::Object(peers.iter().filter_map(|p| Some((p.clone(), json!(self.0.get(p)?)))).collect::<Map<_, _>>())
    }
}
pub static PEERS: Mutex<Claims> = Mutex::new(Claims(BTreeMap::new()));
