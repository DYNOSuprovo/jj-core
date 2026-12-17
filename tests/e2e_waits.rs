// The end-to-end scripts must not expect a newer block, or a newer final, after a fixed time: when the next block comes is chance. They wait for it with
// `waitUntil` (tests/e2e/lib/wait.mjs). This test reads the scripts: after `sleep(...)` of a second or more, a height that is compared upwards in the next
// lines is an error. A fixed wait that is right there all the same says so: `// fixed wait: <why>` on its line.
// Run: cargo test --release --test e2e_waits
use std::path::Path;

/// what heights and finals are called in the scripts
const NAMES: &[&str] = &["yukseklik", "kilitYuksekligi", "height", "Height", "fin(", "top(", "reached"];
const LINES: usize = 8;

/// text of templates and strings says nothing about what is compared
fn code(line: &str) -> String {
    let (mut out, mut open, mut before) = (String::new(), None, ' ');
    for c in line.chars() {
        match open {
            Some(q) => if c == q && before != '\\' { open = None; },
            None if c == '/' && before == '/' => { out.pop(); break }
            None if "'`\"".contains(c) => open = Some(c),
            None => out.push(c),
        }
        before = c;
    }
    out
}
/// `sleep(1500)`, `sleep(15_000)`, `sleep((W + 20) * 1000)`: a second or more. A race against the end of a program is no such wait.
fn fixed_wait(code: &str) -> Option<usize> {
    let at = code.find("await sleep(")? + "await sleep(".len();
    let inside = &code[at..at + code[at..].find(';').unwrap_or(code.len() - at)];
    let digits: String = inside.chars().filter(|c| *c != '_').take_while(|c| c.is_ascii_digit()).collect();
    let long = if digits.is_empty() { inside.contains("* 1000") } else { digits.parse::<u64>().unwrap() >= 1000 };
    long.then_some(at)
}
/// is a height on the left of a `>` or `>=`, in one condition?
fn grows(code: &str) -> bool {
    code.split("&&").flat_map(|x| x.split("||")).flat_map(|x| x.split([';', '?'])).any(|x| [" > ", " >= "].iter().any(|op| x.find(op).map_or(false, |i| NAMES.iter().any(|n| x[..i].contains(n)))))
}
fn faults(text: &str) -> Vec<usize> {
    let lines: Vec<&str> = text.lines().collect();
    let mut out = Vec::new();
    for (i, l) in lines.iter().enumerate() {
        let c = code(l);
        let Some(at) = fixed_wait(&c).filter(|_| !l.contains("// fixed wait: ")) else { continue };
        for (j, next) in std::iter::once(c[at..].to_string()).chain(lines[i + 1..].iter().take(LINES).map(|x| code(x))).enumerate() {
            // from here on it is waited for properly, or another fixed wait begins
            if next.contains("until(") || next.contains("waitUntil(") || (j > 0 && fixed_wait(&next).is_some()) { break; }
            if grows(&next) { out.push(i + 1); break; }
        }
    }
    out
}

#[test]
fn no_script_expects_a_block_after_a_fixed_time() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let (mut seen, mut bad) = (0, Vec::new());
    for dir in ["tests/e2e", "tests/e2e/lib", "scripts"] {
        for f in std::fs::read_dir(root.join(dir)).unwrap().flatten().map(|f| f.path()).filter(|f| f.extension().map_or(false, |e| e == "mjs")) {
            seen += 1;
            for n in faults(&std::fs::read_to_string(&f).unwrap()) { bad.push(format!("{}/{}:{}", dir, f.file_name().unwrap().to_string_lossy(), n)); }
        }
    }
    assert!(seen > 35, "only {} scripts found", seen);
    assert!(bad.is_empty(), "a height is expected to have grown after a fixed time; use waitUntil (tests/e2e/lib/wait.mjs): {:#?}", bad);
}
/// The four places that this test was written for, as they were
#[test]
fn the_pattern_is_found() {
    for (what, text) in [
        ("recovery drill", "await sleep(2000); const reached = await height(B); await stop(B);\nconst again = 1;\nmust(`kept (${again})`, reached > full && again >= reached);"),
        ("partition", "await sleep(15_000);\nconst during3 = await status(MEMBERS);\ncheck(`x -> y`, during3.slice(0, 3).every((s) => fin(s) >= f3 + 5));"),
        ("long partition", "await sleep(30_000);   // time enough\nst = await status(ALL);\ncheck(`merge`,\n  top(st[3]) > dBefore && fin(st[3]) <= c0);"),
        ("resync", "await sleep((W + 20) * 1000);\nst = await status(ALL);\nneed(`cut 2`, fin(st[0]) > c1 + DEPTH);"),
    ] { assert_eq!(faults(text), [1], "{}", what); }
    for (what, text) in [
        ("waited for", "await sleep(2000);\nawait until(async () => (await height(A)) > h, 60);\ncheck('x', (await height(A)) > h);"),
        ("nothing may happen", "await sleep(8000);\ncheck('does not mine', top(st[0]) === h && fin(st[0]) <= f + 1);"),
        ("only in a text", "await sleep(8000);\ncheck(`height ${a} > ${b}`, ok); // height > 3"),
        ("says why", "await sleep(1500); // fixed wait: a reading every 1.5 s\nif (x.yukseklik - y.yukseklik > 2) apart++;"),
        ("a short pause", "await sleep(300);\ncheck('x', height > 3);"),
        ("a race", "const k = await Promise.race([d.done, sleep(20000)]);\ncheck('x', height > 3);"),
    ] { assert!(faults(text).is_empty(), "{}", what); }
}
