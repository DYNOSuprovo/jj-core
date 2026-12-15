//! Bonds of finality members (rules key `bondHeight`; see "Bonded membership" in PROTOCOL.md). From `bondHeight` on an identity can lock a fixed
//! amount (`uye-ol`) and ask for it back (`uye-cik`). Every member still counts as one: a bond only decides who can be a member.
//! This module holds the bonds of one chain state and the rules' values; `chain` applies the transactions and the end of a
//! block, `finality` builds the epoch sets.
//!
//! Why a bond can always be reached by evidence (E = `finalityEpochBlocks`, W = 2E, the time evidence has to be recorded):
//! once the grace is over, a set holds only identities whose bond was locked at its snapshot. After `uye-cik` in block h the
//! identity is out of every set whose snapshot is at or above h, whatever the change limit. The worst h is the block right after a
//! snapshot, x*E + 1: S(x+1) was fixed one block earlier, so the identity is a member up to (x+2)*E - 1 = h + 2E - 2. The bond
//! comes back in block h + `bondUnbondBlocks` >= h + 4E, so it stays locked for at least W after the last height of membership.
use crate::chain::Config;
use std::collections::{BTreeMap, BTreeSet};

/// The bond of one identity.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Bond {
    /// what is locked now: `bondAmount` at the height of `uye-ol`, less what was slashed
    pub amount: i64,
    /// height of the `uye-ol`
    pub since: i64,
    /// unbonding: the height at whose block end the rest returns to the balance (None: locked)
    pub until: Option<i64>,
}
/// What a slash took from a bond: `burned` leaves the supply, `reward` goes to the miner of the block with the evidence.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Slash { pub burned: i64, pub reward: i64 }

/// Every bond of a chain state, locked and unbonding, by identity (one per identity).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Bonds(pub BTreeMap<String, Bond>);
impl Bonds {
    pub fn get(&self, a: &str) -> Option<&Bond> { self.0.get(a) }
    /// the identity has a bond, locked or unbonding: evidence against it can still slash
    pub fn holds(&self, a: &str) -> bool { self.0.contains_key(a) }
    /// the identity has a bond and has not asked to leave (nor been slashed)
    pub fn is_locked(&self, a: &str) -> bool { self.0.get(a).map_or(false, |b| b.until.is_none()) }
    /// the identities with a locked bond
    pub fn locked(&self) -> BTreeSet<String> { self.0.iter().filter(|(_, b)| b.until.is_none()).map(|(a, _)| a.clone()).collect() }
    /// the part of the supply held in bonds
    pub fn total(&self) -> i64 { self.0.values().map(|b| b.amount).sum() }
    /// `uye-ol`: locks `amount` for an identity that has no bond
    pub fn bond(&mut self, a: &str, amount: i64, height: i64) -> Result<(), &'static str> {
        if self.holds(a) { return Err("bond-exists"); }
        self.0.insert(a.to_string(), Bond { amount, since: height, until: None });
        Ok(())
    }
    /// `uye-cik`: starts unbonding. The end is fixed here, so a later change of `bondUnbondBlocks` does not move it.
    pub fn unbond(&mut self, a: &str, height: i64, rules: &BondRules) -> Result<(), &'static str> {
        let b = self.0.get_mut(a).ok_or("no-bond")?;
        if b.until.is_some() { return Err("bond-unbonding"); }
        b.until = Some(height + rules.unbond_blocks);
        Ok(())
    }
    /// A `kanit` against `a` in the block at `height`: takes `bondSlashBps` of the bond (rounded up), `bondSlashRewardBps` of that
    /// (rounded down) for the miner, the rest burned. A locked bond starts unbonding; an unbonding one keeps its end. None without
    /// a bond: the evidence only excludes. The caller slashes an identity once (a branch takes one `kanit` per identity).
    pub fn slash(&mut self, a: &str, height: i64, rules: &BondRules) -> Option<Slash> {
        let b = self.0.get_mut(a)?;
        let cut = (b.amount * rules.slash_bps + 9_999) / 10_000;
        let reward = cut * rules.reward_bps / 10_000;
        b.amount -= cut;
        b.until.get_or_insert(height + rules.unbond_blocks);
        Some(Slash { burned: cut - reward, reward })
    }
    /// End of the block at `height`: the bonds whose unbonding ends leave; returns what goes back to which balance.
    pub fn release(&mut self, height: i64) -> Vec<(String, i64)> {
        let done: Vec<String> = self.0.iter().filter(|(_, b)| b.until.map_or(false, |u| u <= height)).map(|(a, _)| a.clone()).collect();
        done.into_iter().map(|a| { let b = self.0.remove(&a).unwrap(); (a, b.amount) }).collect()
    }
}

/// The bond parameters for one block, from the parameter schedule (`chain::PARAMS`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BondRules {
    /// `bondHeight`
    pub height: i64,
    pub amount: i64,
    pub unbond_blocks: i64,
    pub slash_bps: i64,
    pub reward_bps: i64,
    pub grace_epochs: i64,
    pub grace_max: i64,
}
impl BondRules {
    /// None without `bondHeight` and below it: none of the bond rules applies there
    pub fn at(config: &Config, height: i64) -> Option<BondRules> {
        let start = config.bond_height.filter(|b| height >= *b)?;
        let p = |name: &str| config.param(name, height);
        Some(BondRules { height: start, amount: p("bondAmount"), unbond_blocks: p("bondUnbondBlocks"), slash_bps: p("bondSlashBps"), reward_bps: p("bondSlashRewardBps"), grace_epochs: p("bondGraceEpochs"), grace_max: p("bondGraceMax") })
    }
    /// Does the grace end at this snapshot? Never before `bondGraceEpochs` epochs after `bondHeight`; from then on at the first
    /// snapshot with at least `min_members` bonded candidates (`bonded`), and at the latest `bondGraceMax` epochs after `bondHeight`.
    pub fn grace_ends(&self, snapshot: i64, epoch_blocks: i64, bonded: usize, min_members: usize) -> bool {
        let passed = snapshot - self.height;
        passed >= self.grace_epochs * epoch_blocks && (bonded >= min_members || passed >= self.grace_max * epoch_blocks)
    }
}
/// What the finality rules need to know about bonds for one block.
#[derive(Clone, Copy)]
pub struct BondView<'a> {
    pub rules: BondRules,
    /// the bonds in the parent's state: a `kanit` against any of these identities is accepted
    pub before: &'a Bonds,
    /// the bonds after the block's transactions: who is locked at the block, for a snapshot
    pub after: &'a Bonds,
}
