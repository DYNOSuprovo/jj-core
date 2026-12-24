//! Some libraries of Windows are loaded at their first use (build.rs says why). Each such call goes through a slot, and the first call of a slot asks
//! the table of its library for the function's name. The linker can put a slot beside every table: the program builds, starts, and ends with an access
//! violation at that call. So the finished file is read here: every slot belongs to a table.
#![cfg(all(windows, target_env = "msvc", target_arch = "x86_64"))]
use std::collections::BTreeMap;

fn u32_at(b: &[u8], i: usize) -> usize { u32::from_le_bytes(b[i..i + 4].try_into().unwrap()) as usize }
fn u64_at(b: &[u8], i: usize) -> u64 { u64::from_le_bytes(b[i..i + 8].try_into().unwrap()) }

/// the program that cargo has just built; with JJ_FINISHED_FILE the one at that path, as people get it: that one was linked on its own
fn program() -> Vec<u8> {
    let at = std::env::var("JJ_FINISHED_FILE").unwrap_or(env!("CARGO_BIN_EXE_jjnet").into());
    println!("reads {at}");
    std::fs::read(&at).unwrap_or_else(|e| panic!("{at}: {e}"))
}
struct Program { image: Vec<u8>, slots: std::ops::Range<usize>, tables: usize }
/// the file as it lies in memory, the section of the slots and the place of the tables
fn read(file: &[u8]) -> Program {
    let head = u32_at(file, 0x3c);
    assert_eq!(&file[head..head + 4], b"PE\0\0");
    let (count, optional) = (u16::from_le_bytes([file[head + 6], file[head + 7]]) as usize, head + 24);
    assert_eq!(&file[optional..optional + 2], &[0x0b, 0x02], "not a 64-bit program");
    let sections = optional + u16::from_le_bytes([file[head + 20], file[head + 21]]) as usize;
    let mut p = Program { image: vec![0; u32_at(file, optional + 56)], slots: 0..0, tables: u32_at(file, optional + 112 + 8 * 13) };
    for s in (0..count).map(|i| sections + 40 * i) {
        let (size, at, stored, from) = (u32_at(file, s + 8), u32_at(file, s + 12), u32_at(file, s + 16), u32_at(file, s + 20));
        let n = size.min(stored);
        p.image[at..at + n].copy_from_slice(&file[from..from + n]);
        if file[s..s + 8].starts_with(b".didat") { p.slots = at..at + size; }
    }
    p
}
/// library -> its functions with the places of their slots; and the slots that are in no table
fn tables(p: &Program) -> (BTreeMap<String, Vec<(usize, String)>>, Vec<usize>) {
    let text = |at: usize| String::from_utf8_lossy(p.image[at..].split(|c| *c == 0).next().unwrap()).into_owned();
    let mut out = BTreeMap::new();
    for t in (0..).map(|i| p.tables + 32 * i).take_while(|t| u32_at(&p.image, t + 4) != 0) {
        let (slots, names) = (u32_at(&p.image, t + 12), u32_at(&p.image, t + 16));
        let of: Vec<_> = (0..).map(|i| 8 * i).take_while(|i| u64_at(&p.image, names + i) != 0).map(|i| (slots + i, text(u64_at(&p.image, names + i) as usize + 2))).collect();
        out.entry(text(u32_at(&p.image, t + 4)).to_lowercase()).or_insert_with(Vec::new).extend(of);
    }
    let known: Vec<usize> = out.values().flatten().map(|(at, _)| *at).collect();
    let lost = p.slots.clone().step_by(8).filter(|at| at + 8 <= p.slots.end && u64_at(&p.image, *at) != 0 && !known.contains(at)).collect();
    (out, lost)
}

#[test]
fn every_call_that_loads_a_library_finds_its_table() {
    let p = read(&program());
    let (tables, lost) = tables(&p);
    assert!(!p.slots.is_empty() && tables.contains_key("advapi32.dll") && tables.contains_key("secur32.dll"), "the libraries that build.rs names are not loaded late: {:?}", tables.keys());
    assert!(tables.values().all(|f| !f.is_empty() && f.iter().all(|(at, _)| p.slots.contains(at))), "{:?}", tables);
    assert!(lost.is_empty(), "{} calls would end the program: their slots {:x?} are in no table. The tables: {:x?}", lost.len(), lost, tables);
}
#[test]
fn a_slot_beside_the_tables_is_found() {
    let mut p = read(&program());
    let before = tables(&p).1.len();
    // the first function of the first table is taken out of it
    let (slots, names) = (u32_at(&p.image, p.tables + 12), u32_at(&p.image, p.tables + 16));
    p.image[p.tables + 12..p.tables + 16].copy_from_slice(&(slots as u32 + 8).to_le_bytes());
    p.image[p.tables + 16..p.tables + 20].copy_from_slice(&(names as u32 + 8).to_le_bytes());
    assert_eq!(tables(&p).1.len(), before + 1);
}
