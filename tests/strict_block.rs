// Strict block form from `strictBlockHeight` (issues #22, #23): a block has only the fields the block hash covers, with
// exact types. A fractional `zorluk` (more fork-choice work than its proof) and extra fields outside the hash (changeable
// in transit) are rejected. Without the key nothing changes (the running chain verifies exactly as before).
// Run: cargo test --release --test strict_block
use jj_core::chain::{find_work, payouts_sorted, Chain, Config};
use jj_core::wallet::account_from_seed;
use serde_json::{json, Map, Value};

const DIFF: i64 = 1;

fn chain(rules: Value) -> Chain { Chain::new_(Config::from_rules(&rules, DIFF)) }
/// an empty block on the tip; `edit` changes it before the proof of work is searched (so fields inside the hash stay valid)
fn block(z: &Chain, edit: impl Fn(&mut Value)) -> Value {
    let miner = account_from_seed([3; 32]).address;
    let parent = z.tip.clone();
    let height = z.height_at(&parent) + 1;
    let payouts: Map<String, Value> = payouts_sorted(&z.states[&parent], &z.config, height, &miner, 0).into_iter().map(|(k, v)| (k, json!(v))).collect();
    let mut b = json!({ "yukseklik": height, "onceki": parent, "kazan": miner, "zorluk": z.config.difficulty, "txler": [], "odeme": Value::Object(payouts), "nonce": 0 });
    edit(&mut b);
    find_work(&mut b, None, z.config.difficulty, 0, u64::MAX).expect("pow");
    b
}
fn plain(z: &Chain) -> Value { block(z, |_| {}) }

#[test]
fn ordinary_blocks_are_accepted() {
    let mut z = chain(json!({ "strictBlockHeight": 1 }));
    for _ in 0..3 { let b = plain(&z); assert_eq!(z.add_block(&b, i64::MAX), Ok(())); }
}

#[test]
fn a_field_outside_the_hash_is_rejected() {
    let mut z = chain(json!({ "strictBlockHeight": 1 }));
    let mut b = plain(&z);
    b["ek"] = json!("x".repeat(100_000));          // not covered by the hash: the hash stays valid
    assert_eq!(z.add_block(&b, i64::MAX), Err("format"));
    b.as_object_mut().unwrap().remove("ek");
    assert_eq!(z.add_block(&b, i64::MAX), Ok(()), "the same block without the extra field is fine");
}

#[test]
fn time_fields_are_not_allowed_on_an_untimed_block() {
    let mut z = chain(json!({ "strictBlockHeight": 1 }));
    let b = block(&z, |b| { b["zaman"] = json!(1) });
    assert!(z.add_block(&b, i64::MAX).is_err());
}

#[test]
fn a_timed_block_has_the_time_fields_and_no_others() {
    const T0: i64 = 1_800_000_000_000;
    let mut z = chain(json!({ "strictBlockHeight": 1, "timedHeight": 1, "initialWork": 4 }));
    let (mut b, work) = z.candidate(&account_from_seed([3; 32]).address, 10, T0);
    find_work(&mut b, work, DIFF, 0, u64::MAX).expect("pow");
    assert!(b.get("zaman").is_some() && b.get("is").is_some());
    let mut extra = b.clone();
    extra["ek"] = json!(1);                        // outside the hash
    assert_eq!(z.add_block(&extra, i64::MAX), Err("format"), "the timed form allows zaman and is, nothing else");
    assert_eq!(z.add_block(&b, i64::MAX), Ok(()), "zaman and is are part of the timed form");
}

#[test]
fn fractional_difficulty_is_rejected() {
    let mut z = chain(json!({ "strictBlockHeight": 1 }));
    let b = block(&z, |b| { b["zorluk"] = json!(1.99) });
    assert_eq!(z.add_block(&b, i64::MAX), Err("format"), "a fractional zorluk would be credited 2^zorluk work for a floor(zorluk)-bit proof");
}

#[test]
fn field_types_are_exact() {
    let mut z = chain(json!({ "strictBlockHeight": 1 }));
    for edit in [
        (|b: &mut Value| b["txler"] = json!({})) as fn(&mut Value),
        |b: &mut Value| b["txler"] = json!("x"),
        |b: &mut Value| b["kazan"] = json!(5),
        |b: &mut Value| b["zorluk"] = json!("1"),
    ] {
        let b = block(&z, edit);
        assert!(z.add_block(&b, i64::MAX).is_err(), "{} must be rejected", b);
    }
    // a non-integer nonce cannot be produced by the work search; set one after the search: the hash then breaks first,
    // so check the type rule directly through a block whose only problem is a string nonce of the same value
    let mut b = plain(&z);
    let n = b["nonce"].clone();
    b["nonce"] = json!(n.to_string());
    assert!(z.add_block(&b, i64::MAX).is_err());
}

#[test]
fn without_strict_block_height_the_old_forms_are_still_accepted() {
    let mut z = chain(json!({}));
    let mut b = plain(&z);
    b["ek"] = json!("outside the hash");
    assert_eq!(z.add_block(&b, i64::MAX), Ok(()), "no rule: unchanged behaviour");
    let f = block(&z, |b| { b["zorluk"] = json!(1.99) });
    assert_eq!(z.add_block(&f, i64::MAX), Ok(()), "no rule: unchanged behaviour (the gap is #22)");
}

#[test]
fn strict_form_starts_exactly_at_its_height() {
    let mut z = chain(json!({ "strictBlockHeight": 3 }));
    for _ in 0..2 {
        let mut b = plain(&z);
        b["ek"] = json!(1);
        assert_eq!(z.add_block(&b, i64::MAX), Ok(()), "below strictBlockHeight the old form is accepted");
    }
    let mut b = plain(&z);
    b["ek"] = json!(1);
    assert_eq!(z.add_block(&b, i64::MAX), Err("format"), "from strictBlockHeight on it is not");
}

#[test]
fn an_inflated_copy_arriving_first_does_not_block_the_original() {
    // strict form: a copy with an extra field is rejected and leaves no trace under the block hash
    let mut z = chain(json!({ "strictBlockHeight": 1 }));
    let original = plain(&z);
    let mut inflated = original.clone();
    inflated["ek"] = json!("x".repeat(10_000));
    assert_eq!(z.add_block(&inflated, i64::MAX), Err("format"));
    assert!(!z.blocks.contains_key(original["hash"].as_str().unwrap()), "the rejected copy is not stored under the hash");
    assert_eq!(z.add_block(&original, i64::MAX), Ok(()), "the honest copy is accepted afterwards");
    // size limit only (before the strict form): an over-1 MB copy is rejected the same way
    let mut z = chain(json!({ "blockLimitHeight": 1 }));
    let original = plain(&z);
    let mut inflated = original.clone();
    inflated["ek"] = json!("x".repeat(1_100_000));
    assert_eq!(z.add_block(&inflated, i64::MAX), Err("too-large"));
    assert_eq!(z.add_block(&original, i64::MAX), Ok(()), "the honest copy is accepted afterwards");
}
