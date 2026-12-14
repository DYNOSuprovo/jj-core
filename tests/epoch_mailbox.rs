// Epoch mailbox keys, daily mail tags and the manifest's `caps` field (DESIGN-GAPS 3b, step 1). No consensus change.
// Run: cargo test --release --test epoch_mailbox
//
// Honest note (also in src/wallet.rs and PROTOCOL.md): epoch keys are derived from the seed, so a seed restore opens old mail.
// There is no forward secrecy against a seed leak; deleting an epoch key protects only against a leak of the device's keys.
use jj_core::services::{mailbox_caps, verify_mailbox_manifest};
use jj_core::wallet::{self, EpochKeyring, Padding, RecipientBox, CAP_EPOCH, CAP_PAD, DAY_MS, EPOCH_MS, KEY_RETENTION_MS, OWN_CAPS};
use serde_json::{json, Value};

const T: i64 = 1_800_000_000_000;          // 2027-01-15, inside epoch 694

struct Person { seed: [u8; 64], account: wallet::Account }
fn person(n: u8) -> Person {
    let words = wallet::from_mnemonic(&[n; 32]).unwrap();
    let seed = wallet::seed(&words, "");
    Person { account: wallet::account(&seed, 0), seed }
}
fn day(t: i64) -> i64 { t.div_euclid(DAY_MS) }
fn body(m: &Value) -> Value { serde_json::from_str(m["govde"].as_str().unwrap()).unwrap() }

#[test]
fn epoch_keys_match_the_reference_helper_and_differ_from_the_old_key() {
    // the same vectors as tests/e2e/lib/mailbox.mjs deriveEpochMailbox / mailTagDay (computed there)
    let (_, p) = wallet::derive_epoch_mailbox(&[1u8; 64], 0, 680);
    assert_eq!(p, "302a300506032b656e03210032e81ae66a5cd22233f5b8ea6f94baad63d4c70f8dc86daf6de1386c2c7ec249");
    assert_eq!(wallet::mail_tag_day(&p, 20400), "43c2e1dee67b0cab7ae79694");
    assert_eq!(wallet::derive_epoch_mailbox(&[1u8; 64], 3, 681).1, "302a300506032b656e03210015f3e3e74a52f4ad65f7c17fefb28e9547af9a758ec6dc4702c05de1a8d4c714");
    let a = person(1);
    let old = wallet::derive_mailbox(&a.seed, 0).1;
    let e = wallet::epoch_of(T, EPOCH_MS);
    assert_eq!(e, 694);
    let keys: Vec<String> = (e - 2..=e + 2).map(|x| wallet::derive_epoch_mailbox(&a.seed, 0, x).1).collect();
    assert!(!keys.contains(&old), "the new label gives keys unrelated to the old mailbox key");
    assert_eq!(keys.iter().collect::<std::collections::HashSet<_>>().len(), 5, "one key per epoch");
    assert_eq!(wallet::derive_epoch_mailbox(&a.seed, 0, e).1, keys[2], "deterministic");
    assert_ne!(wallet::derive_epoch_mailbox(&a.seed, 1, e).1, keys[2], "per account");
}

#[test]
fn the_old_mailbox_and_its_tags_still_work() {
    let (a, b) = (person(1), person(2));
    let (old_secret, old_public) = wallet::derive_mailbox(&b.seed, 0);
    // an old manifest (no caps) still verifies; a sender sees no capabilities and behaves as before
    let m = wallet::mailbox_manifest(&b.account, &old_public, 3);
    assert_eq!(verify_mailbox_manifest(&m), Ok((b.account.address.clone(), 3)));
    assert!(mailbox_caps(&m).is_empty());
    let r = RecipientBox::from_manifest(&m, &b.account.address).unwrap();
    assert_eq!((r.mailbox.as_str(), r.epochs(), r.pads()), (old_public.as_str(), false, false));
    assert_eq!(r.mail_tag(day(T)), wallet::mail_tag(&old_public), "the constant tag");
    assert_eq!(r.mail_tag(day(T) + 5), wallet::mail_tag(&old_public));
    assert!(r.padding(Padding::mail(), false).is_none(), "no padding unless the sender turns it on");
    // mail to the old key opens with the old key (the reader always also reads the old tag with it)
    let z = wallet::write_mail_padded(&a.account, &r.mailbox, "s", "old-key mail", T, None).unwrap();
    assert_eq!(wallet::open_mail(&z, &old_secret).unwrap().text, "old-key mail");
    // the epoch keyring does not hold the old key: that one is read separately, from the old derivation
    let ring = EpochKeyring::from_seed(&b.seed, 0, T, EPOCH_MS, KEY_RETENTION_MS);
    assert!(ring.open_mail(&z).is_none());
    // a mail from an older sender to an EPOCH key goes under the constant tag of that key: still read
    let current = ring.current(T).unwrap().2;
    assert!(ring.tags_to_read(T, 30).iter().any(|(t, _)| *t == wallet::mail_tag(&current)));
    // the message tag is unchanged (daily, from whatever key is announced)
    assert_eq!(wallet::message_tag(&old_public, 20000), jj_core::chain::sha(&format!("jj-mesaj|{}|{}", old_public, 20000))[..24]);
}

#[test]
fn caps_field_is_optional_and_checked_when_present() {
    let b = person(2);
    let (_, p) = wallet::derive_epoch_mailbox(&b.seed, 0, 694);
    let m = wallet::mailbox_manifest_caps(&b.account, &p, 5, &OWN_CAPS);
    assert_eq!(verify_mailbox_manifest(&m), Ok((b.account.address.clone(), 5)));
    assert_eq!(mailbox_caps(&m), [CAP_EPOCH, CAP_PAD]);
    assert_eq!(body(&m)["caps"], json!(["epoch1", "pad1"]));
    let signed = |caps: Value| { let g = json!({ "tur": "kutu", "sahip": b.account.address, "kutu": p, "surum": 6, "caps": caps }).to_string(); json!({ "govde": g, "imza": b.account.sign_(g.as_bytes()) }) };
    assert!(verify_mailbox_manifest(&signed(json!([]))).is_ok(), "an empty list is fine");
    assert!(verify_mailbox_manifest(&signed(json!(["future9"]))).is_ok(), "an unknown capability is ignored by senders, not refused");
    for bad in [json!("epoch1"), json!([1]), json!(["EPOCH1"]), json!([""]), json!(["x".repeat(17)]), json!(["a", "b", "c", "d", "e", "f", "g", "h", "i"]), Value::Null] {
        assert_eq!(verify_mailbox_manifest(&signed(bad.clone())), Err("broken"), "caps {bad}");
    }
    // the field is inside the signed body: it cannot be added or removed in transit
    let mut tampered = m.clone();
    tampered["govde"] = json!(body(&m).to_string().replace("\"pad1\"", "\"pad2\""));
    assert_eq!(verify_mailbox_manifest(&tampered), Err("not-owner"));
}

#[test]
fn a_new_mailbox_rolls_epochs() {
    let b = person(2);
    let e = wallet::epoch_of(T, EPOCH_MS);
    let ring = EpochKeyring::from_seed(&b.seed, 0, T, EPOCH_MS, KEY_RETENTION_MS);
    // about 13 days into epoch e: the previous epoch ended 13 days ago, within the 30-day retention, so both keys are held
    assert!(T - e * EPOCH_MS < KEY_RETENTION_MS);
    assert_eq!(ring.epochs(), [e - 1, e]);
    assert_eq!(ring.current(T).unwrap().2, wallet::derive_epoch_mailbox(&b.seed, 0, e).1);
    // the next epoch: a new current key; the old current key is still held (its retention has not passed)
    let t2 = (e + 1) * EPOCH_MS + DAY_MS;
    let ring2 = EpochKeyring::from_seed(&b.seed, 0, t2, EPOCH_MS, KEY_RETENTION_MS);
    assert_eq!(ring2.epochs(), [e, e + 1]);
    assert_ne!(ring2.current(t2).unwrap().2, ring.current(T).unwrap().2);
    // with the default retention (= one epoch) the previous key is always still held; with a shorter retention (setting) it
    // goes once its retention has passed
    let t3 = (e + 2) * EPOCH_MS + 20 * DAY_MS;
    assert_eq!(EpochKeyring::from_seed(&b.seed, 0, t3, EPOCH_MS, KEY_RETENTION_MS).epochs(), [e + 1, e + 2]);
    assert_eq!(EpochKeyring::from_seed(&b.seed, 0, t3, EPOCH_MS, 10 * DAY_MS).epochs(), [e + 2]);
    // daily tags: today's tag of the current key is read, it changes every day, and yesterday's is read too
    let cur = ring.current(T).unwrap().2;
    let tags: Vec<String> = ring.tags_to_read(T, 30).into_iter().map(|(t, _)| t).collect();
    assert!(tags.contains(&wallet::mail_tag_day(&cur, day(T))) && tags.contains(&wallet::mail_tag_day(&cur, day(T) - 1)));
    assert_ne!(wallet::mail_tag_day(&cur, day(T)), wallet::mail_tag_day(&cur, day(T) + 1));
    assert!(!tags.contains(&wallet::mail_tag_day(&cur, day(T) + 1)), "no future days");
    assert!(!tags.contains(&wallet::mail_tag_day(&cur, day(T) - 31)), "nothing the nodes no longer keep");
    // the previous key's days run from its start through its retention, within the nodes' 30 days
    let prev = ring.public(e - 1).unwrap();
    assert!(tags.contains(&wallet::mail_tag_day(&prev, day(T) - 20)));
    // a short test epoch (setting): 1 day epochs, 1 day retention
    let small = EpochKeyring::from_seed(&b.seed, 0, T, DAY_MS, DAY_MS);
    assert_eq!(small.epochs(), [day(T) - 1, day(T)]);
}

#[test]
fn a_sender_takes_the_current_epoch_key_and_daily_tag_from_the_manifest() {
    let (a, b) = (person(1), person(2));
    let ring = EpochKeyring::from_seed(&b.seed, 0, T, EPOCH_MS, KEY_RETENTION_MS);
    let (_, _, current) = ring.current(T).unwrap();
    let manifest = wallet::mailbox_manifest_caps(&b.account, &current, T, &OWN_CAPS);
    let to = RecipientBox::from_manifest(&manifest, &b.account.address).unwrap();
    assert_eq!(to.mailbox, current, "the key announced now");
    assert!(RecipientBox::from_manifest(&manifest, &a.account.address).is_none(), "a manifest of someone else is not taken");
    let tag = to.mail_tag(day(T));
    assert_eq!(tag, wallet::mail_tag_day(&current, day(T)));
    assert_ne!(tag, wallet::mail_tag(&current));
    let z = wallet::write_mail_padded(&a.account, &to.mailbox, "subject", "to the epoch key", T, to.padding(Padding::mail(), false).as_ref()).unwrap();
    assert!(ring.tags_to_read(T, 30).iter().any(|(t, _)| *t == tag), "the reader polls the tag the sender used");
    let m = ring.open_mail(&z).unwrap();
    assert!(m.sig_ok && m.to_me && m.text == "to the epoch key");
    // a sender still holding last epoch's manifest: the reader still has that key
    let prev = ring.public(ring.epochs()[0]).unwrap();
    let late = wallet::write_mail_padded(&a.account, &prev, "s", "stale manifest", T, None).unwrap();
    assert_eq!(ring.open_mail(&late).unwrap().text, "stale manifest");
}

#[test]
fn padding_is_used_only_when_the_recipient_advertises_it() {
    let (a, b) = (person(1), person(2));
    let (secret, p) = wallet::derive_epoch_mailbox(&b.seed, 0, 694);
    let sizes = |caps: &[&str], local: bool| -> usize {
        let to = RecipientBox::from_manifest(&wallet::mailbox_manifest_caps(&b.account, &p, 1, caps), &b.account.address).unwrap();
        let z = wallet::write_mail_padded(&a.account, &to.mailbox, "s", "short text", T, to.padding(Padding::mail(), local).as_ref()).unwrap();
        assert_eq!(wallet::open_mail(&z, &secret).unwrap().text, "short text");
        z["icerik"].as_str().unwrap().len() / 2
    };
    let bucket = |n: usize| wallet::PAD_BUCKETS.contains(&n);
    let unpadded = sizes(&[CAP_EPOCH], false);
    assert!(!bucket(unpadded), "no pad1: the older unpadded form ({unpadded} bytes)");
    let padded = sizes(&[CAP_EPOCH, CAP_PAD], false);
    assert!(bucket(padded) && padded > unpadded, "pad1: padded ({padded} bytes) even though the local default is off");
    assert_eq!(sizes(&[CAP_PAD], false), padded);
    assert_eq!(sizes(&[], false), unpadded, "an older manifest (no caps): not padded");
    assert_eq!(sizes(&[CAP_EPOCH], true), padded, "the sender's own setting can still turn it on");
    let to = RecipientBox { mailbox: p.clone(), caps: vec![CAP_PAD.into()] };
    assert_eq!(to.padding(Padding::message(), false).map(|x| x.max), Some(wallet::MESSAGE_ENVELOPE_MAX), "a message keeps the message limit");
}

#[test]
fn an_old_epoch_key_is_deleted_after_retention_and_only_a_seed_restore_opens_its_mail() {
    let (a, b) = (person(1), person(2));
    let e = wallet::epoch_of(T, EPOCH_MS);
    let mut ring = EpochKeyring::from_seed(&b.seed, 0, T, EPOCH_MS, KEY_RETENTION_MS);
    let key_e = ring.public(e).unwrap();
    let z = wallet::write_mail_padded(&a.account, &key_e, "s", "epoch e mail", T, None).unwrap();
    assert!(ring.open_mail(&z).is_some());
    let end_e = (e + 1) * EPOCH_MS;
    // later epochs arrive (the device adds each current key as it comes)
    for x in e + 1..=e + 2 { ring.add_from_seed(&b.seed, x); }
    // retention not passed yet: kept, even after a fetch
    let before = end_e + KEY_RETENTION_MS - 1;
    ring.mark_fetched(before);
    assert!(!ring.retire(before).contains(&e));
    assert!(ring.open_mail(&z).is_some());
    // retention passed but nothing fetched since: kept (its mail may not have been read)
    let after = end_e + KEY_RETENTION_MS + DAY_MS;
    assert!(!ring.retire(after).contains(&e), "not deleted before its mail was fetched");
    // fetched after the retention point: deleted
    ring.mark_fetched(after);
    let gone = ring.retire(after);
    assert!(gone.contains(&e), "{gone:?}");
    assert!(ring.secret(e).is_none());
    assert!(ring.open_mail(&z).is_none(), "the device copy can no longer open epoch e's mail");
    assert!(ring.current(after).is_some(), "the current key is never deleted");
    // a wallet restored from the 24 words re-derives epoch e's key and opens the mail: NO forward secrecy against a seed leak
    let (restored, _) = wallet::derive_epoch_mailbox(&b.seed, 0, e);
    assert_eq!(wallet::open_mail(&z, &restored).unwrap().text, "epoch e mail");
    let mut again = EpochKeyring::empty(0, EPOCH_MS, KEY_RETENTION_MS);
    again.add_from_seed(&b.seed, e);
    assert_eq!(again.open_mail(&z).unwrap().text, "epoch e mail");
}
