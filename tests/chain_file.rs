// The chain file at start (src/chain_file.rs): what a crash leaves at its end is cut off and kept; damage anywhere else stops the start and names
// the way back. Run: cargo test --release --test chain_file
use jj_core::chain_file::{check, create, recover, replace, Checked, TORN_KEPT};
use std::path::{Path, PathBuf};

struct Dir(PathBuf);
impl Dir { fn new(name: &str) -> Dir { let d = std::env::temp_dir().join(format!("jj-chain-file-{}-{}", name, std::process::id())); let _ = std::fs::remove_dir_all(&d); std::fs::create_dir_all(&d).unwrap(); Dir(d) } fn file(&self) -> PathBuf { self.0.join("zincir.jsonl") } }
impl Drop for Dir { fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); } }
fn names(d: &Path) -> Vec<String> { let mut l: Vec<String> = std::fs::read_dir(d).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect(); l.sort(); l }
fn lines(n: usize) -> String { (1..=n).map(|i| format!("{{\"yukseklik\":{i},\"not\":\"\u{e7}\"}}\n")).collect() }

#[test]
fn a_whole_file_is_left_alone() {
    let d = Dir::new("whole");
    assert_eq!(check(&d.file()), Ok(Checked::Fine), "no file yet");
    for text in [String::new(), lines(5), format!("{}\n \n{}", lines(2), lines(1))] {
        std::fs::write(d.file(), &text).unwrap();
        assert_eq!(check(&d.file()), Ok(Checked::Fine));
        assert_eq!(std::fs::read_to_string(d.file()).unwrap(), text);
        assert!(recover(&d.file()).unwrap().contains("not damaged") && names(&d.0) == ["zincir.jsonl"]);
    }
}
#[test]
fn a_torn_last_line_is_cut_at_every_length_and_its_bytes_are_kept() {
    let (good, last) = (lines(4), lines(5)[lines(4).len()..].to_string());
    for cut in 1..last.len() {
        let d = Dir::new("torn");
        let torn = &last.as_bytes()[..cut];
        std::fs::write(d.file(), [good.as_bytes(), torn].concat()).unwrap();
        let r = check(&d.file()).unwrap();
        if cut == last.len() - 1 {
            assert_eq!(r, Checked::Ended, "only the line end is missing: the block is kept");
            assert_eq!(std::fs::read_to_string(d.file()).unwrap(), lines(5));
            continue;
        }
        let kept = d.0.join(format!("zincir.jsonl.torn-{}", good.len()));
        assert_eq!(r, Checked::Cut { offset: good.len() as u64, bytes: cut, kept: kept.clone() });
        assert_eq!((std::fs::read_to_string(d.file()).unwrap(), std::fs::read(kept).unwrap()), (good.clone(), torn.to_vec()));
        assert_eq!(check(&d.file()), Ok(Checked::Fine), "the next start finds nothing to do");
    }
    // what some file systems leave after a power cut: zeros, or bytes that are no text, with or without a line end
    for tail in [&[0u8; 40][..], b"{\"yukseklik\":\xff\xfe", b"{\"yukseklik\":5,\xff}\n", b"garbage\n"] {
        let d = Dir::new("tail");
        std::fs::write(d.file(), [good.as_bytes(), tail].concat()).unwrap();
        assert!(matches!(check(&d.file()), Ok(Checked::Cut { offset, bytes, .. }) if offset == good.len() as u64 && bytes == tail.len()));
        assert_eq!(std::fs::read_to_string(d.file()).unwrap(), good);
    }
}
#[test]
fn small_files_are_replaced_or_made_whole_or_not_at_all() {
    let d = Dir::new("small");
    let (key, next) = (d.0.join("key.json"), d.0.join("key.json.new"));
    create(&key, b"one").unwrap();
    assert_eq!(create(&key, b"two").unwrap_err().kind(), std::io::ErrorKind::AlreadyExists, "a key is never overwritten");
    assert_eq!((std::fs::read(&key).unwrap().as_slice(), names(&d.0).len()), (&b"one"[..], 1));
    replace(&key, b"three").unwrap();
    std::fs::create_dir(&next).unwrap();                                       // the new version cannot be written
    assert!(replace(&key, b"four").is_err() && create(&d.0.join("other"), b"x").is_ok());
    assert_eq!(std::fs::read(&key).unwrap(), b"three", "the earlier version stays");
    std::fs::remove_dir(&next).unwrap();
    std::fs::write(&next, b"half").unwrap();                                   // left by a crash
    replace(&key, b"five").unwrap();
    assert!(std::fs::read(&key).unwrap() == b"five" && names(&d.0) == ["key.json", "other"]);
}
#[test]
fn only_the_newest_cut_off_ends_are_kept() {
    let d = Dir::new("cap");
    let mut last = PathBuf::new();
    for i in 0..TORN_KEPT + 4 {
        std::fs::write(d.file(), format!("{}{{\"torn\":{i}", lines(3))).unwrap();
        let Checked::Cut { kept, .. } = check(&d.file()).unwrap() else { panic!() };
        assert_eq!(std::fs::read_to_string(&kept).unwrap(), format!("{{\"torn\":{i}"));
        last = kept;
        std::thread::sleep(std::time::Duration::from_millis(15));
    }
    let l: Vec<String> = names(&d.0).into_iter().filter(|n| n.contains(".torn-")).collect();
    assert!(l.len() == TORN_KEPT && last.exists(), "{l:?}");
}
#[test]
fn damage_anywhere_else_stops_the_start_names_the_place_and_the_command_brings_the_good_part_back() {
    let l: Vec<String> = lines(6).lines().map(String::from).collect();
    let before = l[..2].iter().map(|x| x.len() + 1).sum::<usize>();
    let cases: Vec<(&str, Vec<u8>, &str)> = vec![
        ("a broken line", l[2].replacen('}', "", 1).into_bytes(), "not whole JSON"),
        ("two blocks in one line, as an append to a torn line left them", format!("{}{}", &l[2][..9], l[2]).into_bytes(), "not whole JSON"),
        ("a byte that is no text", l[2].bytes().map(|c| if c == b'3' { 0xff } else { c }).collect(), "not UTF-8 at byte"),
        ("a line that is no block", b"[1]".to_vec(), "not a block"),
    ];
    for (name, bad, why) in cases {
        let d = Dir::new("middle");
        let mut all: Vec<u8> = Vec::new();
        for (i, x) in l.iter().enumerate() { all.extend_from_slice(if i == 2 { &bad } else { x.as_bytes() }); all.push(b'\n'); }
        std::fs::write(d.file(), &all).unwrap();
        for _ in 0..2 {
            let e = check(&d.file()).unwrap_err();
            assert!((e.line, e.offset) == (3, before as u64) && e.why.contains(why), "{name}: {e:?}");
            let t = e.to_string();
            assert!(t.contains("zincir.jsonl") && t.contains(&format!("at byte {before}")) && t.contains("jjnet repair-chain --data") && t.contains(&d.0.display().to_string()), "{t}");
            assert!(std::fs::read(d.file()).unwrap() == all && names(&d.0) == ["zincir.jsonl"], "{name}: nothing was changed");
        }
        let said = recover(&d.file()).unwrap();
        assert!(said.contains("Lines 1 to 2 are kept") && said.contains("zincir.jsonl.damaged"), "{said}");
        assert_eq!(std::fs::read_to_string(d.file()).unwrap(), lines(2));
        assert_eq!(std::fs::read(d.0.join("zincir.jsonl.damaged")).unwrap(), all, "the damaged file is kept as it was");
        assert_eq!(check(&d.file()), Ok(Checked::Fine));
        // blocks appended later do not reach the file that was put aside, and a second damage gets another name
        std::fs::write(d.file(), &all).unwrap();
        recover(&d.file()).unwrap();
        assert_eq!(names(&d.0), ["zincir.jsonl", "zincir.jsonl.damaged", "zincir.jsonl.damaged-2"]);
    }
    assert!(recover(Path::new("no-such-folder/zincir.jsonl")).is_err());
}
