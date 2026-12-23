//! The network of one run of the wallet program. The node is asked for its rules once, and the answer is held: what was checked is what is used. A node that
//! says something else a moment later changes nothing. What a run signs carries the name that the keystore names itself, never one from an answer.
//! Whoever starts the program can say which network it is meant for: `--expect-network <name>`, or `UNNAMED` for the chain without a name.
use super::Outcome;
use crate::client::get_json;
use serde_json::Value;
use std::cell::OnceCell;

/// No network can have this name (`join::name_ok`: small letters only)
pub(super) const UNNAMED: &str = "UNNAMED";
fn called(name: Option<&str>) -> String { name.map_or("one without a name".into(), |n| format!("'{}'", n)) }

pub(super) struct Net { node: String, expected: Option<Option<String>>, held: OnceCell<(Value, Option<String>)>, signs: OnceCell<Option<String>> }
impl Net {
    pub fn new(node: &str, expected: Option<&String>) -> Outcome<Net> {
        let expected = match expected.map(|e| e.as_str()) {
            None => None,
            Some(UNNAMED) => Some(None),
            Some(n) if crate::join::name_ok(n) => Some(Some(n.to_string())),
            Some(_) => return Err(format!("--expect-network needs the name of a network, or {} for the chain without a name. Nothing was sent.", UNNAMED)),
        };
        Ok(Net { node: node.into(), expected, held: OnceCell::new(), signs: OnceCell::new() })
    }
    fn held(&self) -> Outcome<&(Value, Option<String>)> {
        if let Some(h) = self.held.get() { return Ok(h); }
        let rules = get_json(&format!("{}/rules", self.node)).filter(|r| r.is_object()).ok_or_else(|| format!("cannot reach node: {}", self.node))?;
        let name = match rules.get("network") {
            None | Some(Value::Null) => None,
            Some(Value::String(n)) if n.is_empty() => None,
            Some(Value::String(n)) if crate::join::name_ok(n) => Some(n.clone()),
            _ => return Err("OTHER NETWORK: the name that the node gives for its network is none. Nothing was sent".into()),
        };
        if let Some(e) = self.expected.as_ref().filter(|e| **e != name) { return Err(format!("OTHER NETWORK: this was meant for {}, the node runs {}. Nothing was sent", called(e.as_deref()), called(name.as_deref()))); }
        Ok(self.held.get_or_init(|| (rules, name)))
    }
    /// the node's rules, as it gave them the first time
    pub fn rules(&self) -> Outcome<&Value> { Ok(&self.held()?.0) }
    /// the name of the node's network. None: the chain without a name
    pub fn name(&self) -> Outcome<Option<&str>> { Ok(self.held()?.1.as_deref()) }
    /// Does this keystore belong to the node's network? One that names a network (`create --network`) works with that one only, one that names none with the chain
    /// without a name only: so its keys and another network never meet by mistake. Asked before the password.
    pub fn keystore(&self, k: &Value) -> Outcome<()> {
        let own = Self::mark(k)?;
        let there = self.name()?;
        match own {
            Some(own) if there != Some(own) => return Err(format!("OTHER NETWORK: this keystore belongs to the network '{}', the node runs {}. Nothing was sent", own, called(there))),
            None => if let Some(n) = there { return Err(format!("OTHER NETWORK: this keystore names no network, but the node runs '{}'. A wallet for that network: create --network {} --keystore <another file>. Let it make new words: the words of another wallet would give the same addresses there. Nothing was sent", n, n)); },
            _ => {}
        }
        let _ = self.signs.set(own.map(String::from));
        Ok(())
    }
    /// For a command that talks to no node: is the keystore the one that the caller means?
    pub fn offline(&self, k: &Value) -> Outcome<()> {
        let own = Self::mark(k)?;
        match &self.expected { Some(e) if e.as_deref() != own => Err(format!("OTHER NETWORK: this was meant for {}, the keystore is for {}", called(e.as_deref()), called(own))), _ => Ok(()) }
    }
    fn mark(k: &Value) -> Outcome<Option<&str>> {
        match k.get("network") { None | Some(Value::Null) => Ok(None), Some(Value::String(n)) if crate::join::name_ok(n) => Ok(Some(n)), _ => Err("the keystore names a network that has no valid name".into()) }
    }
    /// A node's identity key names no network. What it signs is for the network that this run has read
    pub fn identity(&self) -> Outcome<()> { let n = self.name()?.map(String::from); let _ = self.signs.set(n); Ok(()) }
    /// For offers and new swaps: the name of the network, which has to have one (`swap_run::named`). Asked before the password.
    pub fn for_swaps(&self) -> Outcome<&str> { crate::swap_run::named(self.name()?.unwrap_or("")) }
    /// The name that goes into what is signed. An error if no key was checked against the network before.
    pub fn signs(&self) -> Outcome<Option<&str>> { self.signs.get().map(|n| n.as_deref()).ok_or_else(|| "no key was checked for this network. Nothing was sent".into()) }
}
