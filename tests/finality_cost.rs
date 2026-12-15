// Finality v2 cost: the size of one copy of a branch state (one is kept in every block state, stateDepth of them) and the
// time per block, in the worst case after the `oy-final` rule: finality stalled for E blocks, every block carrying votes of
// the members that never reach a supermajority (exactly 2/3 vote), so members x blocks pending votes stay in the window.
//
// Run manually (release; it signs and checks n * 2/3 * E votes):
//   cargo test --release --test finality_cost -- --ignored --nocapture
// A small case runs in normal tests and bounds the copy size.
use jj_core::chain::sha;
use jj_core::finality::*;
use jj_core::wallet::{account_from_seed, Account};
use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicIsize, Ordering};
use std::time::Instant;

/// counts the bytes currently allocated by this test binary
struct Counting;
static LIVE: AtomicIsize = AtomicIsize::new(0);
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 { LIVE.fetch_add(l.size() as isize, Ordering::Relaxed); System.alloc(l) }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) { LIVE.fetch_sub(l.size() as isize, Ordering::Relaxed); System.dealloc(p, l) }
}
#[global_allocator]
static GLOBAL: Counting = Counting;
fn live() -> isize { LIVE.load(Ordering::Relaxed) }

struct Measure { per_block_us: f64, copy_bytes: isize, chain_copy_bytes: isize, pending_links: usize, retained_bytes: isize }

/// E blocks on a line; block i carries the votes (b0 -> b(i-1)) of floor(2n/3) of the n members (never more than 2/3)
fn worst_case(n: usize, e: i64) -> Measure {
    let m: Vec<Account> = (0..n).map(|i| account_from_seed([(i % 250) as u8 + 1, (i / 250) as u8, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7])).collect();
    let set = MemberSet::of(m.iter().map(|a| a.address.clone()));
    let voters = n * 2 / 3;
    assert!(voters * 3 <= n * 2);
    let mut tree = MapTree::new();
    let hash = |i: i64| sha(&format!("cost-{}", i));
    tree.add(&hash(0), None, 0);
    for i in 1..=e { tree.add(&hash(i), Some(&hash(i - 1)), i); }
    let rules = Rules { first: 0, epoch_blocks: e.max(2) + 1, every: 1, inactivity_blocks: 2 * e + 2, min_members: 3, change_bps: 2500, change_min: 1, span_epochs: 3, activity_per_block: 16, checks: Checks::ALL };
    // the votes, signed before timing
    let recs: Vec<Vec<Vote>> = (0..=e).map(|i| if i < 2 { vec![] } else {
        let l = Link::new("0", Checkpoint::new(0, &hash(0)), Checkpoint::new(i - 1, &hash(i - 1)));
        m[..voters].iter().map(|a| Vote { voter: a.address.clone(), sig: a.sign_(l.text().as_bytes()), link: l.clone() }).collect()
    }).collect();
    // a chain keeps the finality data of its last stateDepth (300) blocks: keep them here too and count what they hold
    let base_bytes = live();
    let mut f = ChainFinality::start("0", Checkpoint::new(0, &hash(0)), set);
    let mut kept: std::collections::VecDeque<ChainFinality> = std::collections::VecDeque::new();
    let t0 = Instant::now();
    for i in 1..=e {
        f = f.extend(&tree, &Checkpoint::new(i, &hash(i)), &recs[i as usize], &[], &rules, &MemberSet::default(), &MemberSet::default()).expect("valid");
        kept.push_back(f.clone());
        if kept.len() > 300 { kept.pop_front(); }
    }
    let per_block_us = t0.elapsed().as_secs_f64() * 1e6 / e as f64;
    let retained_bytes = live() - base_bytes;
    drop(kept);
    assert_eq!(f.branch.highest_final().height, 0, "stalled");
    let before = live();
    let copy = f.branch.clone();
    let copy_bytes = live() - before;
    let before = live();
    let chain_copy = f.clone();
    let chain_copy_bytes = live() - before;
    let pending_links = copy.tally().len();
    drop(copy);
    drop(chain_copy);
    Measure { per_block_us, copy_bytes, chain_copy_bytes, pending_links, retained_bytes }
}

fn report(n: usize, e: i64, x: &Measure, depth: usize) {
    println!("n = {:3}, E = {}: {} pending links; one copy: branch state {} KB, chain finality {} KB; the last {} copies kept together: {:.1} MB; {:.0} us per block",
        n, e, x.pending_links, x.copy_bytes / 1024, x.chain_copy_bytes / 1024, depth, x.retained_bytes as f64 / 1e6, x.per_block_us);
}

#[test]
#[ignore]
fn worst_case_cost_at_e_720() {
    for n in [30, 100] {
        let x = worst_case(n, 720);
        report(n, 720, &x, 300);
    }
}

#[test]
fn small_case_copy_is_bounded() {
    let x = worst_case(9, 60);
    report(9, 60, &x, 300);
    assert!(x.chain_copy_bytes < 16 * 1024, "one copy of the finality data stays small: {} bytes", x.chain_copy_bytes);
    assert!(x.retained_bytes < 8 * 1024 * 1024, "all kept copies together stay small: {} bytes", x.retained_bytes);
}
