// The finality vote log across restarts and backups (src/votelog.rs): which log counts as continued, the quarantine after a
// missing or restored one, a new identity, the operator override, and what the supervisor's backup copies.
use jj_core::chain::sha;
use jj_core::finality::{Checkpoint, Link, Vote};
use jj_core::supervisor::{backup_to, copy_node_data, BACKUP_FILES};
use jj_core::votelog::*;
use std::fs;
use std::path::{Path, PathBuf};

const ME: &str = "me";
const E: i64 = 10;
struct Dir(PathBuf);
impl Dir {
    fn new(name: &str) -> Dir { let d = std::env::temp_dir().join(format!("jj-votelog-{}-{}", std::process::id(), name)); let _ = fs::remove_dir_all(&d); fs::create_dir_all(&d).unwrap(); Dir(d) }
}
impl Drop for Dir { fn drop(&mut self) { let _ = fs::remove_dir_all(&self.0); } }
impl std::ops::Deref for Dir { type Target = Path; fn deref(&self) -> &Path { &self.0 } }
fn link(s: i64, t: i64) -> Link { Link::new("0", Checkpoint::new(s, &sha(&s.to_string())), Checkpoint::new(t, &sha(&t.to_string()))) }
fn open(d: &Path) -> VoteLog { VoteLog::open(Some(d), ME, "0", false).0 }
/// a new identity's directory with votes 1..=n, each written as the node does
fn node_with(d: &Path, n: i64) -> VoteLog {
    mark_new_identity(d, ME).unwrap();
    let mut l = open(d);
    for t in 1..=n { assert!(l.append(&[link(t - 1, t)])); }
    l
}

#[test]
fn new_identity_votes_at_once_and_an_old_one_without_files_does_not() {
    let d = Dir::new("new");
    mark_new_identity(&d, ME).unwrap();
    assert!(open(&d).may_vote_from(0) && open(&d).text() == "ok");
    // the same directory later, with the marker gone: an identity without a marker is never taken for a new one
    let old = Dir::new("old");
    let l = open(&old);
    assert!(l.is_waiting() && !l.may_vote_from(1_000_000) && l.text().contains("not new"), "{}", l.text());
    // and another identity's marker is worth nothing
    assert!(VoteLog::open(Some(&d), "someone", "0", false).0.is_waiting());
}

#[test]
fn continued_log_votes_at_once() {
    let d = Dir::new("continued");
    drop(node_with(&d, 5));
    let mut l = open(&d);
    assert!(l.may_vote_from(0) && l.votes().len() == 5);
    assert!(l.append(&[link(5, 6)]));
    // stopped between the log and the marker: the log is one vote longer
    let marker = fs::read(d.join(MARKER_FILE)).unwrap();
    assert!(l.append(&[link(6, 7)]));
    fs::write(d.join(MARKER_FILE), &marker).unwrap();
    assert!(open(&d).may_vote_from(0));
    let mut l = open(&d);                                     // and the marker has caught up
    assert!(l.append(&[link(7, 8)]) && open(&d).may_vote_from(0));
}

#[test]
fn missing_log_waits_then_votes_above_the_floor_also_after_another_restart() {
    let d = Dir::new("missing");
    drop(node_with(&d, 5));
    fs::remove_file(d.join(LOG_FILE)).unwrap();
    let mut l = open(&d);
    assert!(l.is_waiting() && l.text().contains("has 0 votes"), "{}", l.text());
    assert!(open(&d).is_waiting(), "a second start does not end it");
    l.learned(vec![link(96, 97)], E);                         // an own vote returned by a peer
    assert!(l.votes() == [link(96, 97)] && l.is_waiting());
    l.synced(90, 0, E, false, 1);
    assert_eq!(*l.guard(), Guard::Floor(match l.guard() { Guard::Floor(w, _) => w.clone(), _ => panic!() }, 97 + 2 * E));
    let mut l = open(&d);                                     // the floor is kept, not computed again from a higher tip
    l.synced(500, 0, E, false, 1);
    assert!(!l.may_vote_from(117) && l.may_vote_from(118) && l.text().contains("117"));
    l.learned(vec![link(98, 99)], E);                         // a later find raises it
    assert!(!l.may_vote_from(119) && l.may_vote_from(120));
    assert!(l.append(&[link(120, 121)]) && !open(&d).may_vote_from(119) && open(&d).may_vote_from(120));
}

#[test]
fn stale_restored_log_is_told_from_a_continued_one() {
    let d = Dir::new("stale");
    let mut l = node_with(&d, 5);
    let old = fs::read(d.join(LOG_FILE)).unwrap();
    for t in 6..=9 { assert!(l.append(&[link(t - 1, t)])); }
    // (1) the old log under this node's own newer marker
    fs::write(d.join(LOG_FILE), &old).unwrap();
    let l = open(&d);
    assert!(l.is_waiting() && l.text().contains("has 5 votes, this node had written 9"), "{}", l.text());
    // (2) into an empty directory, as a restore does: no marker
    let e = Dir::new("stale2");
    fs::write(e.join(LOG_FILE), &old).unwrap();
    assert!(open(&e).is_waiting());
    // (3) a log of the same length with other votes, and a longer one
    let f = Dir::new("stale3");
    drop(node_with(&f, 5));
    let text = fs::read_to_string(f.join(LOG_FILE)).unwrap();
    let other = text.replace(&link(2, 3).text(), &link(1, 3).text());
    assert_ne!(other, text);
    fs::write(f.join(LOG_FILE), other).unwrap();
    assert!(open(&f).is_waiting());
    // (4) log AND marker from one old copy (a disk image): the files cannot tell, but the first own vote seen that the log lacks does
    let g = Dir::new("stale4");
    let mut l = node_with(&g, 5);
    assert!(l.learned(vec![link(4, 5)], E).is_none() && l.may_vote_from(0), "a vote that is in the log proves nothing");
    assert!(l.learned(vec![link(5, 6)], E).is_some() && l.is_waiting());
    assert!(open(&g).is_waiting());
    // a vote for another network is nobody's evidence here
    let h = Dir::new("stale5");
    let mut l = node_with(&h, 2);
    let mut x = link(7, 8);
    x.root = sha("other").as_str().into();
    assert!(l.learned(vec![x], E).is_none() && l.may_vote_from(0));
}

#[test]
fn override_skips_the_quarantine_and_stays_skipped() {
    let d = Dir::new("override");
    let (l, say) = VoteLog::open(Some(&d), ME, "0", true);
    assert!(l.may_vote_from(0) && say.iter().any(|m| m.contains("SKIPPED")));
    assert!(open(&d).may_vote_from(0), "the next start without the flag continues this log");
    // a broken log is not repaired by it
    fs::write(d.join(LOG_FILE), "x\n").unwrap();
    let (mut l, _) = VoteLog::open(Some(&d), ME, "0", true);
    assert!(l.is_broken() && !l.may_vote_from(1000) && !l.append(&[link(1, 2)]));
}

#[test]
fn floor_bounds_a_lying_peer() {
    assert_eq!(floor_of(100, 0, 0, E), 120);
    assert_eq!(floor_of(100, 110, 0, E), 130);                // a reported height nobody delivered
    assert_eq!(floor_of(100, i64::MAX, 0, E), 140);           // however high the claim: at most 2E more
    assert_eq!(floor_of(100, 0, 300, E), 320);                // own signed votes are facts
}

#[test]
fn backup_has_the_vote_log_and_not_the_marker() {
    let (d, b) = (Dir::new("source"), Dir::new("backup"));
    drop(node_with(&d, 3));
    for f in ["zincir.jsonl", "kimlik.json"] { fs::write(d.join(f), "{}\n").unwrap(); }
    let whole = fs::read_to_string(d.join(LOG_FILE)).unwrap();
    fs::write(d.join(LOG_FILE), format!("{}{{\"oy\":\"kil", whole)).unwrap();      // copied while a line is being written
    copy_node_data(&d, &b).unwrap();
    assert_eq!(fs::read_to_string(b.join(LOG_FILE)).unwrap(), whole);
    assert!(b.join("kimlik.json").exists() && !b.join(MARKER_FILE).exists() && !BACKUP_FILES.contains(&MARKER_FILE));
    let l = open(&b);
    assert!(l.is_waiting() && l.votes().len() == 3, "a node on the backup knows that votes may be missing");
}

#[test]
fn a_backup_has_every_file_a_restored_node_needs() {
    let (d, b) = (Dir::new("all-files"), Dir::new("all-files-backup"));
    let lines = ["zincir.jsonl", "hizmet.jsonl", "zarflar.jsonl"];
    for f in BACKUP_FILES { fs::write(d.join(f), "{}\n").unwrap(); }
    for f in lines { fs::write(d.join(f), "{}\n{\"half\":").unwrap(); }
    copy_node_data(&d, &b).unwrap();
    for f in ["rules.json", "kimlik.json", "noise-key.json", "peer-ids.json", "finality-halt.json", LOG_FILE] { assert!(b.join(f).exists(), "{f}"); }
    for f in lines { assert_eq!(fs::read_to_string(b.join(f)).unwrap(), "{}\n", "{f}: a half-written last line is dropped"); }
}

#[test]
fn a_backup_that_fails_leaves_the_earlier_one_and_never_half_of_a_new_one() {
    let (d, b) = (Dir::new("fails"), Dir::new("fails-backup"));
    let (first, today) = (b.join("2026-12-14"), b.join("2026-12-15"));
    for f in BACKUP_FILES { fs::write(d.join(f), "{}\n").unwrap(); }
    backup_to(&d, &today).unwrap();
    fs::write(d.join("zincir.jsonl"), "{}\n{}\n").unwrap();
    fs::remove_file(d.join("kimlik.json")).unwrap(); fs::create_dir(d.join("kimlik.json")).unwrap();      // copying stops at this one
    assert!(backup_to(&d, &today).is_err() && backup_to(&d, &first).is_err());
    assert_eq!((fs::read_to_string(today.join("zincir.jsonl")).ok().as_deref(), today.join(LOG_FILE).exists()), (Some("{}\n"), true), "the earlier backup of the day is still there, whole");
    assert!(!first.exists(), "half a backup must not stand for a whole one");
    fs::remove_dir(d.join("kimlik.json")).unwrap(); fs::write(d.join("kimlik.json"), "{}").unwrap();
    backup_to(&d, &today).unwrap();
    assert_eq!((fs::read_to_string(today.join("zincir.jsonl")).unwrap().as_str(), fs::read_dir(&*b).unwrap().count()), ("{}\n{}\n", 1));
}

#[test]
fn the_floor_waits_for_two_peers_or_for_one_with_a_warning() {
    let has = |h: &str| h == "known";
    let mut g = SyncGate::default();
    assert_eq!(g.decide(0, 100, false, &has), Sync::Wait);
    g.answer("a", "known", 100);
    g.answer("a", "known", 100);
    assert_eq!(g.decide(0, 100, false, &has), Sync::Wait, "one peer twice is one peer");
    assert_eq!(g.decide(SYNC_WAIT - 1, 100, false, &has), Sync::Wait);
    assert_eq!(g.decide(SYNC_WAIT, 100, false, &has), Sync::Ready { reported: 0, single_peer: true });
    g.answer("b", "known", 99);
    assert_eq!(g.decide(5, 100, false, &has), Sync::Ready { reported: 0, single_peer: false });
    // a higher tip that is missing: waited for, then the highest claim counts; not while a sync runs
    g.answer("b", "x", 130);
    g.answer("c", "y", 140);
    assert_eq!(g.decide(10, 100, true, &has), Sync::Wait);
    assert_eq!(g.decide(20, 100, false, &has), Sync::Wait);
    assert_eq!(g.decide(20 + SYNC_WAIT, 100, true, &has), Sync::Wait);
    assert_eq!(g.decide(20 + SYNC_WAIT, 100, false, &has), Sync::Ready { reported: 140, single_peer: false });
    // nobody's tip is stored here yet: still downloading the chain
    let mut g = SyncGate::default();
    for p in ["a", "b"] { g.answer(p, "x", 500); }
    assert_eq!((g.decide(0, 100, false, &has), g.decide(10 * SYNC_WAIT, 100, false, &has)), (Sync::Wait, Sync::Wait));
    // the warning stays with the floor
    let d = Dir::new("single");
    let mut l = open(&d);
    l.synced(100, 0, E, true, 1);
    assert!(open(&d).text().contains(SINGLE_PEER) && open(&d).quarantine().unwrap().1 == Some(121));
}

#[test]
fn an_old_disk_image_is_noticed_by_the_tip() {
    let d = Dir::new("image");
    let mut l = node_with(&d, 5);
    assert_eq!(l.at_tip(100, true, E), AtTip::Go);
    // switched off and on: nothing on old tips, at once on a recent one within 2E
    let mut l = open(&d);
    assert_eq!((l.at_tip(100, false, E), l.at_tip(120, true, E)), (AtTip::CatchingUp, AtTip::Go));
    assert!(l.may_vote_from(0));
    // running on past 2E is no jump, and an old-looking tip no longer matters
    assert_eq!((l.at_tip(121, true, E), l.at_tip(400, true, E), l.at_tip(401, false, E)), (AtTip::Go, AtTip::Go, AtTip::Go));
    let mut l = open(&d);
    assert_eq!(l.at_tip(420, true, E), AtTip::Go);
    // the image: the chain is more than 2E further
    let mut l = open(&d);
    assert_eq!((l.at_tip(425, false, E), l.at_tip(440, false, E)), (AtTip::CatchingUp, AtTip::CatchingUp));
    assert!(matches!(l.at_tip(441, false, E), AtTip::Restored(_)) && l.is_waiting());
    assert!(open(&d).is_waiting());
    // the operator override skips this too; a new identity has nothing to compare with, also while it downloads the chain
    let f = Dir::new("image2");
    let mut l = node_with(&f, 2);
    l.at_tip(10, true, E);
    assert_eq!(VoteLog::open(Some(&f), ME, "0", true).0.at_tip(1000, true, E), AtTip::Go);
    let n = Dir::new("image3");
    mark_new_identity(&n, ME).unwrap();
    for h in [1, 500] { assert_eq!(open(&n).at_tip(h, false, E), AtTip::Go); }
}

#[test]
fn strangers_cannot_push_out_the_votes_of_voters_that_matter() {
    let vote = |who: &str, l: Link| Vote { link: l, voter: who.into(), sig: String::new() };
    let known = |a: &str| a.starts_with("member");
    let mut m = VoteMemory::default();
    m.add(&vote("member1", link(1, 2)), &known);
    m.add(&vote("late", link(3, 4)), &known);
    let late = |a: &str| known(a) || a == "late";
    assert_eq!(m.add(&vote("late", link(4, 5)), &late), Some(None));             // a stranger that became a candidate keeps its votes
    for i in 0..20_000 { m.add(&vote(&format!("x{}", i), link(1, 2)), &known); }
    assert_eq!((m.of("member1").count(), m.of("late").count()), (1, 2));
    assert_eq!((0..20_000).filter(|i| m.of(&format!("x{}", i)).count() > 0).count(), VoteMemory::STRANGERS);
    assert!(m.of("x19999").count() == 1 && m.of("x0").count() == 0, "the oldest stranger goes first");
    for t in 2..1000 { m.add(&vote("x19999", link(t, t + 1)), &known); m.add(&vote("member1", link(t, t + 1)), &known); }
    assert_eq!((m.of("x19999").count(), m.of("member1").count()), (VoteMemory::PER_STRANGER, VoteMemory::PER_KNOWN));
    // repeats and evidence
    assert_eq!(m.add(&vote("member1", link(999, 1000)), &known), None);
    assert_eq!(m.add(&vote("member1", link(998, 1000)), &known), Some(Some(vote("member1", link(999, 1000)))));
    // the bound on voters that matter: those that no longer do go first
    let mut m = VoteMemory::default();
    for i in 0..VoteMemory::KNOWN { m.add(&vote(&format!("member{}", i), link(1, 2)), &known); }
    let only = |a: &str| a == "member7" || a == "member_new";
    m.add(&vote("member_new", link(1, 2)), &only);
    assert!(m.of("member7").count() == 1 && m.of("member_new").count() == 1 && m.of("member8").count() == 0);
}

/// Planned restart of every member, first to switch finality on at a future height, then while voting: nobody is quarantined.
#[test]
fn a_planned_restart_of_all_members_quarantines_nobody() {
    for i in 0..4 {
        let d = Dir::new(&format!("planned{}", i));
        // the identity is made under rules without v2 (the node does not open its vote log there); at tip 60 the rules get H = 75
        mark_new_identity(&d, ME).unwrap();
        let (mut l, say) = VoteLog::open(Some(&d), ME, "0", false);
        assert!(say.is_empty() && l.may_vote_from(0));
        for t in 75..=90 { assert_eq!(l.at_tip(t, true, 40), AtTip::Go); assert!(l.append(&[link(t - 1, t)])); }
        // all stopped for a long time, so the chain did not go on: nothing to do with the old tip, votes from the next block
        let (mut l, say) = VoteLog::open(Some(&d), ME, "0", false);
        assert_eq!((say.len(), l.at_tip(90, false, 40), l.at_tip(91, true, 40)), (0, AtTip::CatchingUp, AtTip::Go));
        assert!(l.may_vote_from(89) && l.quarantine().is_none());
    }
}

/// Identities from a version without the marker, all restarted together to switch finality on: H = `first`, the start checkpoint S = 50
/// is the first source of everybody. With H above B + 2E no vote can exist yet, so the quarantine ends at the sync. A floor that stayed
/// would never be passed: S is below it, and nothing above S gets justified while all wait.
#[test]
fn no_quarantine_while_finality_starts_more_than_2e_above_everything_seen() {
    let s = 50;
    for (first, own, reported, free) in [(141, None, 0, true), (140, None, 0, false), (141, None, 70, false), (200, Some(130), 0, false), (1, None, 0, false)] {
        let d = Dir::new(&format!("first{}-{}-{}", first, reported, own.unwrap_or(0)));
        let mut l = open(&d);
        assert!(l.is_waiting() && !l.may_vote_from(s));
        if let Some(t) = own { l.learned(vec![link(s, t)], 40); }
        l.synced(60, reported, 40, false, first);                    // B + 2E = 140, 150 with the reported 70, 210 with the own vote
        assert_eq!((l.may_vote_from(s), l.quarantine().is_none()), (free, free), "H {}, reported {}, own {:?}", first, reported, own);
        assert_eq!(open(&d).may_vote_from(s), free, "kept over a restart");
    }
}

fn torn_files(d: &Path) -> Vec<String> {
    let mut l: Vec<String> = fs::read_dir(d).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).filter(|n| n.contains(".torn-")).collect();
    l.sort();
    l
}

/// A crash during step 1 of the write order: at every possible length of the half-written line the node goes on, and the bytes are kept.
#[test]
fn a_torn_last_line_is_cut_off_and_kept_and_the_node_goes_on() {
    let d = Dir::new("torn");
    drop(node_with(&d, 3));
    let whole = fs::read(d.join(LOG_FILE)).unwrap();
    let line = jj_core::finality::vote_log_line(&link(3, 4));
    for n in (1..line.len()).step_by(7) {
        fs::write(d.join(LOG_FILE), [&whole[..], &line.as_bytes()[..n]].concat()).unwrap();
        let (l, say) = VoteLog::open(Some(&d), ME, "0", false);
        assert!(l.may_vote_from(0) && l.votes().len() == 3 && l.quarantine().is_none(), "{} bytes: {}", n, l.text());
        let name = format!("{}.torn-{}", LOG_FILE, whole.len());
        assert!(say.len() == 1 && say[0].contains(&name) && say[0].contains(&format!("offset {}", whole.len())), "{:?}", say);
        assert_eq!((fs::read(d.join(&name)).unwrap(), fs::read(d.join(LOG_FILE)).unwrap()), (line.as_bytes()[..n].to_vec(), whole.clone()));
        fs::remove_file(d.join(&name)).unwrap();
    }
    // bytes that are no text (a block the file system never filled), twice at the same offset: both are kept; then the log goes on clean
    for _ in 0..2 {
        fs::write(d.join(LOG_FILE), [&whole[..], &[0, 0, 0xff, 0]].concat()).unwrap();
        assert!(open(&d).may_vote_from(0));
    }
    assert_eq!(torn_files(&d).len(), 2);
    let mut l = open(&d);
    assert!(l.append(&[link(3, 4)]) && open(&d).votes().len() == 4 && open(&d).may_vote_from(0));
    // only the line end is missing: the vote is kept, nothing is cut
    let text = fs::read(d.join(LOG_FILE)).unwrap();
    fs::write(d.join(LOG_FILE), &text[..text.len() - 1]).unwrap();
    assert!(open(&d).votes().len() == 4 && fs::read(d.join(LOG_FILE)).unwrap() == text && torn_files(&d).len() == 2);
    // a vote the marker already counts was complete and may have been sent: cut all the same, but the log is behind, so quarantine
    fs::write(d.join(LOG_FILE), &text[..text.len() - 9]).unwrap();
    let l = open(&d);
    assert!(l.is_waiting() && l.text().contains("has 3 votes, this node had written 4"), "{}", l.text());
}

#[test]
fn damage_before_the_last_line_stops_voting_with_line_and_offset() {
    let d = Dir::new("damage");
    drop(node_with(&d, 4));
    let good = fs::read(d.join(LOG_FILE)).unwrap();
    let second = good.iter().position(|c| *c == b'\n').unwrap() + 1;
    let last = good[..good.len() - 1].iter().rposition(|c| *c == b'\n').unwrap() + 1;
    // in line 2: an unreadable letter, then bytes that are no text; a complete last line that is no vote is damage, not a torn line
    for (at, byte, line, offset) in [(second, b'x', 2, second), (second + 5, 0xff, 2, second), (last, b'x', 4, last)] {
        let mut b = good.clone();
        b[at] = byte;
        for torn in [false, true] {                           // also together with a torn last line
            if torn { b.extend(b"{\"oy"); }
            fs::write(d.join(LOG_FILE), &b).unwrap();
            let (mut l, say) = VoteLog::open(Some(&d), ME, "0", false);
            let want = format!("{} damaged at line {}, offset {}", LOG_FILE, line, offset);
            assert!(l.is_broken() && !l.may_vote_from(1_000_000) && l.text().contains(&want), "{}", l.text());
            assert!(say.last().unwrap().contains(&want) && say.last().unwrap().contains("does NOT vote"));
            assert!(!l.append(&[link(8, 9)]) && l.learned(vec![link(8, 9)], E).is_none());
            assert!(fs::read(d.join(LOG_FILE)).unwrap().starts_with(&b[..good.len()]), "the damaged log is left as it is");
        }
    }
    fs::write(d.join(LOG_FILE), &good).unwrap();              // repaired: as before
    assert!(open(&d).may_vote_from(0));
}

/// A crash between the steps of the write order: the log one complete vote ahead goes on, two ahead or one behind does not.
#[test]
fn the_log_may_be_one_vote_ahead_of_the_marker_and_never_behind() {
    let d = Dir::new("ahead");
    drop(node_with(&d, 5));
    let marker = fs::read(d.join(MARKER_FILE)).unwrap();
    let text = fs::read_to_string(d.join(LOG_FILE)).unwrap();
    let line = |t: i64| jj_core::finality::vote_log_line(&link(t - 1, t)) + "\n";
    let behind: String = text.lines().take(4).map(|l| format!("{}\n", l)).collect();
    for (log, votes, goes_on) in [(text.clone() + &line(6), 6, true), (text.clone() + &line(6) + "{\"oy", 6, true), (text.clone() + &line(6) + &line(7), 7, false), (behind.clone(), 4, false), (behind + "{\"oy", 4, false)] {
        fs::write(d.join(LOG_FILE), log).unwrap();
        fs::write(d.join(MARKER_FILE), &marker).unwrap();
        let l = open(&d);
        assert_eq!((l.votes().len(), l.may_vote_from(0), l.is_waiting()), (votes, goes_on, !goes_on), "{}", l.text());
    }
}

/// Votes learned from elsewhere did leave the node: a crash while they are appended must not look like an unsent vote.
#[test]
fn a_crash_while_learned_votes_are_appended_keeps_the_quarantine() {
    let d = Dir::new("learned");
    let mut l = node_with(&d, 3);
    let whole = fs::read(d.join(LOG_FILE)).unwrap();
    // the log cannot be written (a directory in its place): the state on disk is that between the two writes
    fs::remove_file(d.join(LOG_FILE)).unwrap();
    fs::create_dir(d.join(LOG_FILE)).unwrap();
    assert!(l.learned(vec![link(6, 7)], E).is_some() && l.is_broken());
    fs::remove_dir(d.join(LOG_FILE)).unwrap();
    fs::write(d.join(LOG_FILE), [&whole[..], b"{\"oy\":\"kil"].concat()).unwrap();
    let l = open(&d);
    assert!(l.is_waiting() && l.votes().len() == 3, "{}", l.text());
}

/// A marker that could not be written is written before the next vote: the log never gets two votes ahead.
#[test]
fn votes_stop_while_the_marker_cannot_be_written() {
    let d = Dir::new("marker");
    let mut l = node_with(&d, 2);
    let tmp = d.join(MARKER_FILE).with_extension("tmp");
    fs::create_dir(&tmp).unwrap();
    assert!(!l.append(&[link(2, 3)]) && !l.append(&[link(3, 4)]), "neither may be sent");
    assert_eq!(fs::read_to_string(d.join(LOG_FILE)).unwrap().lines().count(), 3, "the second was not even logged");
    assert!(l.votes().len() == 3);
    fs::remove_dir(&tmp).unwrap();
    assert!(open(&d).may_vote_from(0), "one ahead: continued");
    assert!(l.append(&[link(3, 4)]) && open(&d).votes().len() == 4);
}
