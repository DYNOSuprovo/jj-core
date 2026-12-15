// Files that only grow, on a disk that fails (src/appends.rs). Run: cargo test --release --test appends
use jj_core::appends::{Appends, InFile, Target, Waiting};
use std::io;

/// keeps its content in memory; holds at most `room` bytes, and `stuck` refuses to take anything back
struct Disk { content: Vec<u8>, room: usize, stuck: bool, cuts: usize }
impl Disk { fn new(room: usize) -> Disk { Disk { content: vec![], room, stuck: false, cuts: 0 } } fn text(&self) -> &str { std::str::from_utf8(&self.content).unwrap() } }
fn full() -> io::Error { io::Error::new(io::ErrorKind::Other, "no space left") }
impl Target for Disk {
    fn len(&self) -> io::Result<u64> { Ok(self.content.len() as u64) }
    fn append(&mut self, b: &[u8]) -> io::Result<()> {
        let fits = b.len().min(self.room.saturating_sub(self.content.len()));
        self.content.extend_from_slice(&b[..fits]);
        if fits < b.len() { Err(full()) } else { Ok(()) }
    }
    fn cut(&mut self, len: u64) -> io::Result<()> { self.cuts += 1; if self.stuck { return Err(full()); } self.content.truncate(len as usize); Ok(()) }
}

#[test]
fn a_half_line_is_taken_back_and_the_log_speaks_once() {
    let (mut a, mut d) = (Appends::default(), Disk::new(20));
    assert_eq!((a.add("f", &mut d, "{\"n\":1}"), a.add("f", &mut d, "{\"n\":2}")), (None, None));
    let said = a.add("f", &mut d, "{\"n\":3}").expect("the first failure is said");
    assert!(said.contains("WARNING: CANNOT WRITE f: no space left") && said.contains("Nothing of the line was left"), "{said}");
    for n in 4..100 { assert_eq!(a.add("f", &mut d, &format!("{{\"n\":{n}}}")), None, "not for every line"); }
    assert_eq!(d.text(), "{\"n\":1}\n{\"n\":2}\n", "whole lines only");
    assert_eq!(a.warnings(), ["cannot write f: no space left; 97 lines not stored"]);
    d.room = 1000;
    let said = a.add("f", &mut d, "{\"n\":100}").expect("and that it works again");
    assert!(said.contains("can be written again") && said.contains("97 lines are missing"), "{said}");
    assert!(d.text().ends_with("{\"n\":2}\n{\"n\":100}\n") && a.warnings().is_empty());
    d.room = 0;
    assert!(a.add("f", &mut d, "{}").is_some(), "a new failure is said again");
}

#[test]
fn nothing_is_written_behind_a_half_line_that_cannot_be_taken_back() {
    let (mut a, mut d) = (Appends::default(), Disk::new(12));
    a.add("f", &mut d, "{\"n\":1}");
    d.stuck = true;
    let said = a.add("f", &mut d, "{\"n\":2}").unwrap();
    assert!(said.contains("cannot be taken back"), "{said}");
    let half = "{\"n\":1}\n{\"n\"";
    assert_eq!(d.text(), half);
    d.room = 1000;                                                             // there is room again, but the half line still cannot go
    for _ in 0..50 { assert_eq!(a.add("f", &mut d, "{\"n\":3}"), None); assert_eq!(d.text(), half); }
    assert!(d.cuts >= 51, "tried again each time");
    assert_eq!(a.add("g", &mut Disk::new(99), "{}"), None, "another file is not affected");
    d.stuck = false;
    assert!(a.add("f", &mut d, "{\"n\":4}").unwrap().contains("51 lines are missing"));
    assert_eq!(d.text(), "{\"n\":1}\n{\"n\":4}\n");
}

#[test]
fn a_half_line_found_later_is_said_even_if_the_failure_was_known() {
    let (mut a, mut d) = (Appends::default(), Disk::new(4));
    assert!(a.add("f", &mut d, "{\"n\":1}").unwrap().contains("Nothing of the line"));
    d.stuck = true;
    assert!(a.add("f", &mut d, "{\"n\":2}").unwrap().contains("cannot be taken back"));
    // the file was replaced (deep resync): the old length must not be applied to the new version
    d = Disk::new(1000); d.content = b"{\"new\":1}\n{\"new\":2}\n".to_vec();
    a.replaced("f");
    assert_eq!((a.add("f", &mut d, "{\"new\":3}"), d.text(), d.cuts), (None, "{\"new\":1}\n{\"new\":2}\n{\"new\":3}\n", 0));
}

/// A new version of a file that could not be written costs no lines: the earlier version has them all. A line that is lost after that is something new.
#[test]
fn a_version_that_could_not_be_written_is_not_a_missing_line() {
    let (mut a, mut d) = (Appends::default(), Disk::new(8));
    assert!(a.whole("f", &Err(full())).unwrap().contains("The earlier version of the file stays in force"));
    assert_eq!(a.warnings(), ["cannot write f: no space left"]);
    assert_eq!(a.add("f", &mut d, "{\"n\":1}").unwrap(), "f can be written again");
    assert!(a.warnings().is_empty());
    a.whole("f", &Err(full()));
    let said = a.add("f", &mut d, "{\"n\":2}").expect("the first lost line is said");
    assert!(said.contains("is not stored"), "{said}");
    assert_eq!(a.warnings(), ["cannot write f: no space left; 1 lines not stored"]);
    d.room = 1000;
    assert!(a.add("f", &mut d, "{\"n\":3}").unwrap().contains("1 lines are missing"));
}

#[test]
fn what_waits_is_written_first_in_order_and_in_portions() {
    let (mut a, mut q, mut d) = (Appends::default(), Waiting::default(), Disk::new(6));
    let line = |k: &str| if k == "gone" { None } else { Some(format!("<{k}>")) };
    let mut said = Vec::new();
    for k in ["1", "2", "3", "gone", "4"] { q.push(k); said.extend(q.flush(&mut a, "chain", &mut d, &line, 500)); }
    assert_eq!(d.text(), "<1>\n", "half of <2> was taken back");
    assert!(said.len() == 1 && said[0].contains("CANNOT WRITE chain") && said[0].contains("wait in memory"), "{said:?}");
    assert_eq!(a.warnings(), ["cannot write chain: no space left; 4 blocks wait in memory"]);
    d.stuck = true;
    assert!(q.flush(&mut a, "chain", &mut d, &line, 500).unwrap().contains("cannot be taken back"));
    assert_eq!((q.flush(&mut a, "chain", &mut d, &line, 500), d.text()), (None, "<1>\n<2"), "nothing behind the half line");
    (d.room, d.stuck) = (1000, false);
    let said = q.flush(&mut a, "chain", &mut d, &line, 2).expect("it works again");
    assert!(said.contains("can be written again") && a.warnings().is_empty(), "{said}");
    assert_eq!(d.text(), "<1>\n<2>\n<3>\n", "two in one go");
    q.push("5");
    assert_eq!(q.flush(&mut a, "chain", &mut d, &line, 500), None);
    assert!(q.is_empty() && d.text() == "<1>\n<2>\n<3>\n<4>\n<5>\n");
}

#[test]
fn a_real_file() {
    let dir = std::env::temp_dir().join(format!("jj-appends-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("folder")).unwrap();
    let (mut a, mut f) = (Appends::default(), InFile(dir.join("f")));
    assert_eq!((f.len().unwrap(), a.add("f", &mut f, "{}"), a.add("f", &mut f, "[]")), (0, None, None));
    f.cut(3).unwrap();
    assert_eq!(std::fs::read_to_string(dir.join("f")).unwrap(), "{}\n");
    assert!(a.add("folder", &mut InFile(dir.join("folder")), "{}").unwrap().contains("CANNOT WRITE folder"), "a file that cannot be opened");
    assert_eq!(a.add("folder", &mut InFile(dir.join("folder")), "{}"), None);
    std::fs::remove_dir_all(&dir).unwrap();
}
