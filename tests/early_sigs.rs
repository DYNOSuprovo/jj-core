// Finality signatures that arrive before their block (src/early_sigs.rs): the limits, who can push out whom, and that the signature
// itself is checked last. What the node does with them is tested in src/node.rs.
//
// Run: cargo test --release --test early_sigs
use jj_core::early_sigs::{EarlySigs, BLOCKS_PER_MEMBER, OTHERS_BLOCKS, OTHERS_PER_BLOCK};

fn addresses(l: Vec<jj_core::early_sigs::Early>) -> Vec<String> { l.into_iter().map(|x| x.address).collect() }

#[test]
fn a_signature_is_kept_once_and_only_if_valid() {
    let mut e = EarlySigs::default();
    assert!(!e.offer("h", "a", "false", None, true, || false), "a false one");
    assert!(e.offer("h", "a", "s", Some("peer"), true, || true), "does not keep the real one out");
    assert!(!e.offer("h", "a", "s", None, true, || panic!("a repeated one is not checked again")));
    let l = e.take("h");
    assert_eq!((l.len(), l[0].sig.as_str(), l[0].sender.as_deref()), (1, "s", Some("peer")));
    assert!(e.take("h").is_empty());
    assert_eq!(e.size(), (0, 0));
}
#[test]
fn a_full_block_takes_members_only_and_checks_nothing_else() {
    let mut e = EarlySigs::default();
    for i in 0..OTHERS_PER_BLOCK { assert!(e.offer("h", &format!("o{i}"), "s", None, false, || true)); }
    assert!(!e.offer("h", "one more", "s", None, false, || panic!("no room: not checked")));
    for i in 0..500 { assert!(e.offer("h", &format!("m{i}"), "s", None, true, || true)); }
    assert_eq!(e.take("h").len(), OTHERS_PER_BLOCK + 500);
}
#[test]
fn others_push_out_only_others() {
    let mut e = EarlySigs::default();
    e.offer("first by a member", "m", "s", None, true, || true);
    e.offer("first by another", "o", "s", None, false, || true);
    e.offer("first by another", "m", "s", None, true, || true);
    for i in 0..10 * OTHERS_BLOCKS { e.offer(&format!("h{i}"), "o", "s", None, false, || true); }
    assert_eq!(e.size().0, OTHERS_BLOCKS + 2);
    assert_eq!(addresses(e.take("first by a member")), ["m"]);
    assert_eq!(addresses(e.take("first by another")), ["o", "m"]);
    assert!(e.take("h0").is_empty(), "the oldest went");
    assert_eq!(e.take(&format!("h{}", 10 * OTHERS_BLOCKS - 1)).len(), 1, "the newest stayed");
}
#[test]
fn a_member_signing_made_up_blocks_pushes_out_only_its_own() {
    let mut e = EarlySigs::default();
    e.offer("real", "honest", "s", None, true, || true);
    for i in 0..10 * BLOCKS_PER_MEMBER { e.offer(&format!("h{i}"), "bad", "s", None, true, || true); e.offer(&format!("h{i}"), "o", "s", None, false, || true); }
    // the blocks it no longer holds count as signed by others only, and are limited as such
    assert!(e.size().0 <= 1 + BLOCKS_PER_MEMBER + OTHERS_BLOCKS, "{:?}", e.size());
    assert_eq!(addresses(e.take("real")), ["honest"]);
    assert_eq!(e.take(&format!("h{}", 10 * BLOCKS_PER_MEMBER - 1)).len(), 2);
}
