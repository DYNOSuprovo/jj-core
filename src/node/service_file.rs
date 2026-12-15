//! What can be left out of `hizmet.jsonl` at a start. The file grows with every record the node takes; most of them are replaced, removed or expired
//! later. The loader (`Node::load_services`) tells `Cleaning` what became of each line, and the lines that can never matter again are left out of the
//! next version of the file. The rest stays as it is, byte for byte and in its order:
//!  - site, mailbox, binding, signed removal: the line in force for its owner, name or removal key. An older one goes; a line that was refused for another
//!    reason stays (a site whose files are missing, a signature this program does not accept)
//!  - removal by the node itself: one line per name, with the latest time, for good: an older binding must not come back
//!  - mail: until it has expired. Then only its identity stays, in a `mail-gone` line, because a copy that a peer still has, or that somebody sends
//!    again with its old stamp, must not count as new mail
//!  - anything else: all of it
//! Older programs skip `mail-gone` lines; everything else is what they wrote themselves.
//!
//! Only at a start, where every line is read and checked anyway. A running node would have to read and check the whole file again in the thread that
//! takes the blocks, to save little: the mail of the probers grows the file by 0.44 MB a day, and a start that finds a whole year of it takes 1.3 seconds.
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap, HashSet};

/// Less than this is not worth a new file: reading 1 MB costs a start some milliseconds.
const LEAST: usize = 1 << 20;
/// ... and at least this part of the file, so that all rewriting together stays below three times what it takes out.
const PART: usize = 4;
/// identities in one `mail-gone` line
const IDS: usize = 1000;

#[derive(Default)]
pub(super) struct Cleaning {
    /// lines (from 0) that go
    out: HashSet<usize>,
    /// the line in force: kind and key -> line
    held: HashMap<(&'static str, String), usize>,
    /// name -> the node's own removals of its binding
    removals: BTreeMap<String, Vec<usize>>,
    /// identities of expired mail, from the file and found now; the second are still to be written
    gone: HashSet<String>, found: Vec<String>,
}
impl Cleaning {
    /// Line `n` is a record that replaces the earlier one of its key, and the node answered `r`.
    pub fn newest(&mut self, n: usize, kind: &'static str, key: &str, r: Result<(), &str>) {
        match r {
            Ok(()) => if let Some(before) = self.held.insert((kind, key.to_string()), n) { self.out.insert(before); },
            Err("old-version") | Err("tombstone") => { self.out.insert(n); }
            Err(_) => {}
        }
    }
    /// the record in force for this key was removed
    pub fn removed(&mut self, kind: &'static str, key: &str) { if let Some(n) = self.held.remove(&(kind, key.to_string())) { self.out.insert(n); } }
    /// line `n` is a removal by the node itself
    pub fn removal(&mut self, n: usize, name_: &str) { self.removals.entry(name_.to_string()).or_default().push(n); }
    /// the identities in a `mail-gone` line
    pub fn known(&mut self, ids: &[String]) { self.gone.extend(ids.iter().cloned()); }
    /// Line `n` is a mail whose identity is in a `mail-gone` line: never shown again, whatever its time
    pub fn is_gone(&mut self, n: usize, identity: &str) -> bool { let g = self.gone.contains(identity); if g { self.out.insert(n); } g }
    /// the mail in these lines has expired
    pub fn expired(&mut self, lines: &[usize], identity: &str) { self.out.extend(lines); if self.gone.insert(identity.to_string()) { self.found.push(identity.to_string()); } }

    /// The next version of the file, if it is worth writing, and how many lines went. `removed`: the node's own removals, with the time that counts.
    pub fn cleaned(mut self, text: &str, removed: &BTreeMap<String, i64>) -> Option<(String, usize)> {
        let mut time = HashMap::new();                                        // line -> time of a removal that stands for all of its name
        for (name_, mut lines) in std::mem::take(&mut self.removals) {
            // the last one: a binding in force always comes after it
            if let Some(t) = removed.get(&name_) { time.insert(lines.pop()?, *t); self.out.extend(lines); }
        }
        let freed: usize = text.lines().enumerate().filter(|(n, _)| self.out.contains(n)).map(|(_, l)| l.len() + 1).sum();
        let freed = freed.saturating_sub(self.found.len() * 67 + (self.found.len() / IDS + 1) * 30);
        if freed < LEAST || freed < text.len() / PART { return None; }
        let mut new = String::with_capacity(text.len() - freed + 1024);
        // first in the file, so that no line of the same mail is read before its identity
        for ids in self.found.chunks(IDS) { new.push_str(&format!("{}\n", json!({ "t": "mail-gone", "ids": ids }))); }
        for (n, l) in text.lines().enumerate() {
            if self.out.contains(&n) { continue; }
            match time.get(&n) {
                Some(t) => { let mut v: Value = serde_json::from_str(l).ok()?; v["zaman"] = json!(t); new.push_str(&v.to_string()); }
                None => new.push_str(l),
            }
            new.push('\n');
        }
        Some((new, self.out.len()))
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{post, test_node};
    use super::super::*;
    use crate::bridge::{b58_encode, sol_sign, unbind_text, unbind_text_jj};
    use crate::services::base64_encode;

    const FILE: &str = "hizmet.jsonl";
    struct Dir(PathBuf);
    impl Dir {
        fn new(name: &str) -> Dir { let d = std::env::temp_dir().join(format!("jj-service-file-{}-{}", name, std::process::id())); let _ = std::fs::remove_dir_all(&d); std::fs::create_dir_all(d.join("dosya")).unwrap(); Dir(d) }
        fn file(&self) -> PathBuf { self.0.join(FILE) }
        fn text(&self) -> String { std::fs::read_to_string(self.file()).unwrap() }
        fn lines(&self) -> Vec<Value> { self.text().lines().map(|l| serde_json::from_str(l).unwrap()).collect() }
        fn write(&self, lines: &[Value]) { std::fs::write(self.file(), lines.iter().map(|l| format!("{l}\n")).collect::<String>()).unwrap(); }
        fn append(&self, lines: &[Value]) { let t = self.text() + &lines.iter().map(|l| format!("{l}\n")).collect::<String>(); std::fs::write(self.file(), t).unwrap(); }
        fn names(&self) -> Vec<String> { let mut l: Vec<String> = std::fs::read_dir(&self.0).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect(); l.sort(); l }
        /// a node whose chain has one block, `age` ms old, before and after it read the file
        fn node(&self, age: i64) -> Node {
            let mut d = test_node(mpsc::channel().0);
            d.z = Chain::new_(Config::from_rules(&json!({ "timedHeight": 1, "initialWork": 1 }), 1));
            let (mut b, work) = d.z.candidate(&d.reward, 200, local_time() - age);
            find_work(&mut b, work, 1, 0, u64::MAX).unwrap();
            d.z.add_block(&b, i64::MAX).unwrap();
            d.data = Some(self.0.clone());
            d
        }
        fn start(&self) -> Node { let mut d = self.node(0); d.load_service_file(); d }
    }
    impl Drop for Dir { fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); } }

    /// everything the file gives the node
    fn state(d: &Node) -> Value {
        let mut seen: Vec<&String> = d.mail_seen.iter().collect();
        seen.sort();
        let mails: BTreeMap<&String, Vec<Value>> = d.mails.iter().map(|(t, l)| (t, l.iter().map(|x| json!([x.envelope, x.time_, x.stamp, x.who])).collect())).collect();
        json!({ "sites": d.sites.iter().map(|(o, s)| json!([o, s.manifest, s.version, s.height])).collect::<Vec<_>>(), "mailboxes": d.mailboxes.iter().map(|(o, m)| json!([o, m.manifest, m.version, m.stamp])).collect::<Vec<_>>(),
            "mails": mails, "bytes": d.mail_bytes, "seen": seen, "binds": d.binds.iter().map(|(n, b)| json!([n, b.log, b.address, b.time_, b.owner])).collect::<Vec<_>>(),
            "tombs": d.bind_tombs, "signed": d.bind_signed_tombs.iter().map(|(k, t)| json!([k, t.0, t.1])).collect::<Vec<_>>() })
    }
    fn signed(i: &Identity, body: Value) -> Value { let t = body.to_string(); json!({ "govde": t, "imza": i.sign_(t.as_bytes()) }) }
    fn site(i: &Identity, version: i64, content: &str) -> Value {
        signed(i, json!({ "tur": "site", "sahip": i.address, "surum": version, "dosyalar": { "index.html": { "ozet": file_hash(content.as_bytes()), "boy": content.len(), "tur": "text/html" } } }))
    }
    fn site_line(i: &Identity, version: i64, content: &str) -> Value { json!({ "t": "site", "beyan": site(i, version, content) }) }
    fn mailbox_line(i: &Identity, version: i64, stamp: i64) -> Value { json!({ "t": "kutu", "beyan": signed(i, json!({ "tur": "kutu", "sahip": i.address, "kutu": "ab".repeat(44), "surum": version })), "d": stamp }) }
    const SOL: [&str; 2] = ["0101010101010101010101010101010101010101010101010101010101010101", "0202020202020202020202020202020202020202020202020202020202020202"];
    fn sol_address(secret: &str) -> String { let t: [u8; 32] = hex::decode(secret).unwrap().try_into().unwrap(); b58_encode(&ed25519_dalek::SigningKey::from_bytes(&t).verifying_key().to_bytes()) }
    fn bind(name_: &str, to: &Identity, time_: i64, secret: &str) -> Value {
        let jj1 = write_address(&to.address).unwrap();
        json!({ "isim": name_, "adres": jj1, "zaman": time_, "imza": sol_sign(secret, &crate::bridge::bind_text(name_, &jj1, time_)).unwrap(), "imzalayan": sol_address(secret) })
    }
    fn bind_line(name_: &str, to: &Identity, time_: i64, secret: &str) -> Value { json!({ "t": "bag", "kayit": bind(name_, to, time_, secret), "sahip": sol_address(secret) }) }
    fn owner_tomb(name_: &str, time_: i64, secret: &str) -> Value {
        json!({ "t": "bag-sil", "isim": name_, "zaman": time_, "kayit": { "isim": name_, "zaman": time_, "imza": sol_sign(secret, &unbind_text(name_, time_)).unwrap(), "imzalayan": sol_address(secret) } })
    }
    fn jj_tomb(name_: &str, by: &Identity, time_: i64, secret: &str) -> Value {
        let jj1 = write_address(&by.address).unwrap();
        json!({ "t": "bag-sil", "isim": name_, "zaman": time_, "kayit": { "isim": name_, "adres": jj1, "zaman": time_, "imza": by.sign_(unbind_text_jj(name_, &jj1, time_).as_bytes()), "bag": bind(name_, by, time_, secret) } })
    }
    const TAGS: [&str; 3] = ["0123456789abcdef01234567", "1123456789abcdef01234567", "2123456789abcdef01234567"];
    const DAY: i64 = 86_400_000;
    fn envelope(n: u64, size: usize) -> Value { json!({ "iv": format!("{:024x}", n), "icerik": format!("{:016x}{}", n, "a".repeat(size)) }) }
    fn mail_line(n: u64, age: i64) -> Value { json!({ "t": "mail", "e": TAGS[(n % 3) as usize], "zarf": envelope(n, 50), "zaman": local_time() - age, "d": n }) }
    /// expired mail, large enough that its removal is worth a new file
    fn padding() -> Value { json!({ "t": "mail", "e": TAGS[0], "zarf": envelope(u64::MAX, 3_000_000), "zaman": local_time() - 40 * DAY }) }

    struct Dice(u64);
    impl Dice { fn roll(&mut self, n: u64) -> u64 { self.0 ^= self.0 << 13; self.0 ^= self.0 >> 7; self.0 ^= self.0 << 17; (self.0 >> 11) % n } }
    const CONTENTS: [&str; 4] = ["<p>one</p>", "<p>two</p>", "<p>three</p>", "<p>this file is missing</p>"];
    fn unknown(l: &Value) -> bool { !["site", "kutu", "bag", "bag-sil", "mail", "mail-gone"].contains(&l["t"].as_str().unwrap_or("")) }
    fn history(r: &mut Dice, people: &[Identity], n: usize) -> Vec<Value> {
        let mut out = Vec::new();
        for _ in 0..n {
            let (p, name_, s, t) = (&people[r.roll(3) as usize], ["a.sol", "b.sol"][r.roll(2) as usize], SOL[r.roll(2) as usize], 1000 * (1 + r.roll(40) as i64));
            let mut line = match r.roll(12) {
                0 | 1 => site_line(p, 1 + r.roll(9) as i64, CONTENTS[r.roll(4) as usize]),
                2 => { let c = CONTENTS[r.roll(3) as usize]; let mut l = site_line(p, 1 + r.roll(9) as i64, c); l["icerik"] = base64_encode(c.as_bytes()).into(); l }
                3 | 4 => mailbox_line(p, 1 + r.roll(9) as i64, r.roll(1000) as i64),
                5 => bind_line(name_, p, t, s),
                6 => bind_line(name_, p, t + 40_000, s),
                7 => match r.roll(3) { 0 => json!({ "t": "bag-sil", "isim": name_ }), _ => json!({ "t": "bag-sil", "isim": name_, "zaman": t }) },
                8 => if r.roll(2) == 0 { owner_tomb(name_, t, s) } else { jj_tomb(name_, p, t + r.roll(2) as i64 * 40_000, s) },
                9 | 10 => {
                    let m = mail_line(r.roll(40), (r.roll(60) as i64) * DAY + DAY / 2);
                    // written by an earlier version with a time in the future, and corrected at the next start
                    if r.roll(6) == 0 { let mut first = m.clone(); first["zaman"] = json!(local_time() + 366 * DAY); out.push(first); }
                    m
                }
                _ => match r.roll(3) { 0 => json!({ "t": "later-kind", "x": r.roll(1000), "beyan": {} }), 1 => json!({ "x": r.roll(1000) }), _ => json!({ "t": 7, "x": r.roll(1000) }) },
            };
            // a signature that does not hold
            if r.roll(15) == 0 { for k in ["beyan", "kayit"] { if line.get(k).is_some() { line[k]["imza"] = json!("00".repeat(64)); } } }
            if r.roll(8) == 0 { out.push(line.clone()); }
            out.push(line);
        }
        out
    }
    #[test]
    fn a_start_after_the_cleaning_gives_the_same_state_for_random_histories() {
        let people: Vec<Identity> = (0..3).map(|_| Identity::new_()).collect();
        let (mut cleaned, mut dropped) = (0, 0);
        for seed in 1..=40u64 {
            let mut r = Dice(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15));
            let (d, all) = (Dir::new("random"), Dir::new("random-all"));
            for x in [&d, &all] { for c in &CONTENTS[..3] { std::fs::write(x.0.join("dosya").join(file_hash(c.as_bytes())), c).unwrap(); } }
            let mut first = history(&mut r, &people, 60);
            first.insert(r.roll(61) as usize, padding());
            d.write(&first);
            let before = state(&d.start());                                    // what the whole file gives
            let left = d.lines();
            if left.len() < first.len() { cleaned += 1; dropped += first.len() - left.len(); }
            assert!(d.text().len() < 1_000_000, "seed {seed}: the padding is gone");
            assert_eq!(state(&d.start()), before, "seed {seed}");
            assert_eq!(left.iter().filter(|l| unknown(l)).collect::<Vec<_>>(), first.iter().filter(|l| unknown(l)).collect::<Vec<_>>(), "seed {seed}: kinds this program does not know");
            // what comes later meets the same answers, with the cleaned file and with the whole one
            let more = history(&mut r, &people, 40);
            d.append(&more);
            all.write(&[first, more].concat());
            assert_eq!(state(&d.start()), state(&all.start()), "seed {seed}: after more records");
        }
        assert!(cleaned == 40 && dropped > 40 * 20, "{cleaned} cleaned, {dropped} lines");
    }

    #[test]
    fn expired_mail_leaves_the_file_and_does_not_come_back_from_a_peer() {
        let d = Dir::new("expired");
        let lines: Vec<Value> = (0..2500).map(|n| { let mut l = mail_line(n, 31 * DAY); l["zarf"] = envelope(n, 600); l }).chain([mail_line(9000, DAY)]).collect();
        d.write(&lines);
        let size = d.text().len();
        assert_eq!(d.start().mail_count(), 1);
        assert!(d.text().len() < size / 5, "{} of {size} bytes", d.text().len());
        assert!(!d.text().contains(lines[7]["zarf"]["icerik"].as_str().unwrap()));
        let mut n = d.start();
        for l in &lines { post(&mut n, "/mail", json!({ "etiket": l["e"], "zarf": l["zarf"], "zaman": local_time() - 5000, "damga": l["d"], "kimden": "http://127.0.0.1:9" })); }
        assert_eq!((n.mail_count(), d.start().mail_count()), (1, 1));
    }

    /// The corrected time of a mail that an earlier version stored with a time in the future stays what it is, and the mail goes when that has expired.
    #[test]
    fn a_corrected_time_survives_the_cleaning() {
        let d = Dir::new("corrected");
        let mut ahead = mail_line(1, 0); ahead["zaman"] = json!(local_time() + 366 * DAY);
        let fixed = mail_line(1, 3 * DAY);
        let mut gone = mail_line(2, 0); gone["zaman"] = json!(local_time() + 366 * DAY);
        d.write(&[ahead.clone(), gone, padding(), fixed.clone(), mail_line(2, 31 * DAY)]);
        for _ in 0..2 {
            let n = d.start();
            assert_eq!((n.mail_count(), n.mails[TAGS[1]][0].time_), (1, fixed["zaman"].as_i64().unwrap()));
            assert_eq!(d.lines().iter().filter(|l| l["t"] == "mail").collect::<Vec<_>>(), [&ahead, &fixed]);
        }
    }

    /// A clock that is far ahead must not cost mail: what counts as expired in the file is also measured by the chain's newest block.
    #[test]
    fn a_wrong_clock_takes_no_mail_out_of_the_file() {
        let d = Dir::new("clock");
        d.write(&[mail_line(1, 35 * DAY), padding(), mailbox(1), mailbox(2)]);
        let before = d.text();
        let mut n = d.node(20 * DAY);                                         // the chain says it is 20 days earlier
        n.load_service_file();
        assert_eq!((n.mail_count(), d.text() == before), (0, true), "refused, but still in the file");
        assert_eq!(d.start().mail_count(), 0);
        assert!(d.text().len() < 10_000, "cleaned once the chain is there");
        fn mailbox(n: i64) -> Value { json!({ "t": "later-kind", "n": n }) }
    }

    /// The same for messages (`zarflar.jsonl`), whose file is cleaned at every start that finds something to take out.
    #[test]
    fn a_wrong_clock_takes_no_message_out_of_the_file() {
        let d = Dir::new("clock-messages");
        let file = d.0.join("zarflar.jsonl");
        let text = || std::fs::read_to_string(&file).unwrap();
        let line = |n: u64, age: i64| format!("{}\n", json!({ "e": TAGS[0], "z": envelope(n, 50), "t": local_time() - age, "d": n }));
        let (long_gone, of_this_week, fresh) = (line(1, 30 * DAY), line(2, 9 * DAY), line(3, DAY));
        std::fs::write(&file, format!("{long_gone}{of_this_week}{fresh}")).unwrap();
        let start = |age: i64| { let mut n = d.node(age); n.load_envelopes(); n };
        let mut n = start(5 * DAY);                                           // the chain says it is 5 days earlier: 25, 4 and -4 days old
        assert_eq!(text(), format!("{of_this_week}{fresh}"), "only what has expired by both clocks is gone");
        let served: Value = serde_json::from_slice(&n.request("GET", &format!("/envelope/{}", TAGS[0]), b"").body).unwrap();
        assert_eq!((n.envelope_count(), served.as_array().unwrap().len(), n.envelope_seen.len()), (1, 1, 1), "expired by this computer's clock: in the file, but not served");
        std::fs::hard_link(&file, d.0.join("second-name")).unwrap();
        start(5 * DAY).add("zarflar.jsonl", &json!({ "e": "x" }));
        assert!(std::fs::read_to_string(d.0.join("second-name")).unwrap().ends_with("{\"e\":\"x\"}\n"), "nothing to take out: the file is not written again");
        assert_eq!(start(0).envelope_count(), 1);
        assert_eq!(text(), fresh, "once the chain is there the rest goes");
    }

    /// Two nodes' worth of rewriting for nothing: the second start finds nothing to do, and a little waste is left alone.
    #[test]
    fn it_rewrites_only_when_it_is_worth_it() {
        let d = Dir::new("worth");
        let people = Identity::new_();
        let small: Vec<Value> = (1..=50).map(|v| mailbox_line(&people, v, v)).chain([mail_line(1, 40 * DAY)]).collect();
        d.write(&small);
        let before = d.text();
        d.start();
        assert_eq!(d.text(), before, "some KB are not worth a new file");
        d.append(&[padding()]);
        d.start();
        let after = d.text();
        assert_eq!(after.lines().count(), 2, "one mailbox and the ids of the expired mail: {}", &after[..after.len().min(500)]);
        // the same file, not another one with the same content: a second name still shows what is added
        std::fs::hard_link(d.file(), d.0.join("second-name")).unwrap();
        d.start();
        d.start().add(FILE, &json!({ "t": "later-kind" }));
        assert_eq!(std::fs::read_to_string(d.0.join("second-name")).unwrap(), format!("{after}{}\n", json!({ "t": "later-kind" })));
        // large, but less than a quarter of the file
        let mut live: Vec<Value> = (0..40).map(|n| json!({ "t": "mail", "e": TAGS[0], "zarf": envelope(n, 400_000), "zaman": local_time() - DAY })).collect();
        live.push(padding());
        d.write(&live);
        let before = d.text().len();
        d.start();
        assert_eq!(d.text().len(), before);
    }

    #[test]
    fn a_disk_that_refuses_the_new_file_leaves_the_old_one() {
        let d = Dir::new("full");
        let i = Identity::new_();
        d.write(&[mailbox_line(&i, 1, 1), padding(), mailbox_line(&i, 2, 2), mail_line(1, DAY)]);
        let before = d.text();
        std::fs::create_dir(d.0.join("hizmet.jsonl.new")).unwrap();           // the place of the new version is taken: it cannot be written
        let status = |n: &mut Node| serde_json::from_slice::<Value>(&n.request("GET", "/status", b"").body).unwrap()["diskWarnings"].clone();
        let mut n = d.start();
        assert_eq!((n.mail_count(), n.mailboxes[&i.address].version, d.text() == before), (1, 2, true));
        let w = status(&mut n);
        assert!(w.as_array().map_or(false, |l| l.len() == 1 && l[0].as_str().unwrap().starts_with("cannot write hizmet.jsonl: ")) && !w.to_string().contains("not stored"), "{w}");
        // the next record goes into the old file, and then there is nothing left to warn about
        n.add(FILE, &mail_line(2, 0));
        assert_eq!((status(&mut n), d.text().len() > before.len() && d.text().starts_with(&before)), (Value::Null, true));
        std::fs::remove_dir(d.0.join("hizmet.jsonl.new")).unwrap();
        let mut n = d.start();
        assert_eq!((n.mail_count(), status(&mut n), d.lines().len()), (2, Value::Null, 4), "two mails, one mailbox, the ids");
        n.add(FILE, &mail_line(3, 0));
        assert_eq!((d.start().mail_count(), status(&mut n)), (3, Value::Null), "what comes after the cleaning goes into the new file");
    }

    /// The machine stops while the new version is written, before it is in force; after the rename there is only the new one.
    #[test]
    fn a_crash_between_the_steps_loses_nothing() {
        let d = Dir::new("crash");
        let i = Identity::new_();
        d.write(&[mailbox_line(&i, 1, 1), padding(), mailbox_line(&i, 2, 2), mail_line(1, DAY)]);
        let whole = d.text();
        let expected = state(&d.start());
        let new = d.text();
        assert!(new.len() < 10_000);
        for part in [0, 1, new.len() / 2, new.len()] {
            std::fs::write(d.file(), &whole).unwrap();
            std::fs::write(d.0.join("hizmet.jsonl.new"), &new[..part]).unwrap();
            assert_eq!(state(&d.start()), expected, "{part} bytes of the new version");
            assert_eq!((d.text() == new, d.names()), (true, vec!["dosya".to_string(), FILE.to_string()]));
        }
    }

    /// A newer site whose file is missing is not served, but its line stays: once the file is back, the next start has that site.
    #[test]
    fn a_site_that_waits_for_its_file_stays_in_the_file() {
        let d = Dir::new("missing");
        let i = Identity::new_();
        let put = |c: &str| std::fs::write(d.0.join("dosya").join(file_hash(c.as_bytes())), c).unwrap();
        put(CONTENTS[0]);
        d.write(&[site_line(&i, 1, CONTENTS[0]), site_line(&i, 2, CONTENTS[0]), padding(), site_line(&i, 3, CONTENTS[3])]);
        assert_eq!((d.start().sites[&i.address].version, d.lines().len()), (2, 3), "versions 2 and 3, and the ids");
        put(CONTENTS[3]);
        assert_eq!(d.start().sites[&i.address].version, 3);
    }

    /// What an older program reads in a cleaned file: it skips the ids, and the rest is as before.
    #[test]
    fn an_older_program_reads_the_cleaned_file() {
        let d = Dir::new("older");
        let (i, k) = (Identity::new_(), Identity::new_());
        std::fs::write(d.0.join("dosya").join(file_hash(b"<p>one</p>")), "<p>one</p>").unwrap();
        d.write(&[site_line(&i, 1, "<p>one</p>"), padding(), site_line(&i, 2, "<p>one</p>"), bind_line("a.sol", &i, 5000, SOL[0]), json!({ "t": "bag-sil", "isim": "a.sol" }), bind_line("a.sol", &k, 6000, SOL[0]), bind_line("b.sol", &k, 7000, SOL[0]), owner_tomb("b.sol", 7000, SOL[0]), mail_line(1, DAY),
            bind_line("c.sol", &k, 8000, SOL[0]), json!({ "t": "bag-sil", "isim": "c.sol", "zaman": 9000 })]);
        let now = state(&d.start());
        assert_eq!(d.lines().iter().map(|l| l["t"].as_str().unwrap().to_string()).collect::<Vec<_>>(), ["mail-gone", "site", "bag-sil", "bag", "bag-sil", "mail", "bag-sil"]);
        assert_eq!(d.lines()[2], json!({ "t": "bag-sil", "isim": "a.sol", "zaman": 5000 }), "a removal without a time took it from the record it removed");
        // without the lines an older program does not know
        let old: Vec<Value> = d.lines().into_iter().filter(|l| l["t"] != "mail-gone").collect();
        d.write(&old);
        let mut then = state(&d.start());
        then["seen"] = now["seen"].clone();
        assert_eq!(then, now);
    }
}
