// Builds the RandomX library (third_party/RandomX, BSD-3, tevador) from source and links it into the crate.
// The file list is taken from the library's own CMakeLists.txt (x86-64, Windows/MSVC and Linux/gcc).
use std::path::Path;

/// The commit for src/version.rs: JJ_COMMIT and JJ_BUILD. JJ_BUILD_COMMIT is set by scripts/repro-build.sh, which builds an export of
/// exactly that commit; otherwise git is asked, but only if this directory is itself the top of a checkout (a source archive
/// unpacked inside another repository must not show that repository's commit). An ordinary build does not look for local changes.
fn commit() {
    println!("cargo:rerun-if-env-changed=JJ_BUILD_COMMIT");
    let hash_ok = |h: &str| h.len() == 40 && h.bytes().all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c));
    let git = |a: &[&str]| std::process::Command::new("git").args(a).output().ok().filter(|o| o.status.success()).map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string());
    let (commit, build) = match std::env::var("JJ_BUILD_COMMIT").ok().filter(|h| !h.is_empty()) {
        Some(h) => { if !hash_ok(&h) { panic!("JJ_BUILD_COMMIT must be a full lower-case commit hash"); } (h, "export") }
        None => match git(&["rev-parse", "--show-prefix"]).filter(|p| p.is_empty()).and_then(|_| git(&["rev-parse", "HEAD"])).filter(|h| hash_ok(h)) {
            Some(h) => {
                // a commit or a checkout appends to the reflog of HEAD; without one HEAD itself is watched
                let watched = ["logs/HEAD", "HEAD"].iter().filter_map(|f| git(&["rev-parse", "--git-path", f])).find(|p| Path::new(p).exists());
                if let Some(p) = watched { println!("cargo:rerun-if-changed={}", p); }
                (h, "working-tree")
            }
            None => (String::new(), "no-git"),
        },
    };
    println!("cargo:rustc-env=JJ_COMMIT={}", commit);
    println!("cargo:rustc-env=JJ_BUILD={}", build);
}

fn main() {
    commit();
    let root = Path::new("third_party/RandomX/src");
    if !root.exists() { panic!("RandomX source not found: git clone https://github.com/tevador/RandomX third_party/RandomX"); }
    let msvc = std::env::var("CARGO_CFG_TARGET_ENV").map(|e| e == "msvc").unwrap_or(false);
    let c = ["argon2_ref.c", "argon2_ssse3.c", "argon2_core.c", "reciprocal.c", "virtual_memory.c", "blake2/blake2b.c"];
    let cpp = ["aes_hash.cpp", "bytecode_machine.cpp", "cpu.cpp", "dataset.cpp", "soft_aes.cpp", "vm_interpreted.cpp", "allocator.cpp", "assembly_generator_x86.cpp", "instruction.cpp", "randomx.cpp", "superscalar.cpp", "vm_compiled.cpp", "vm_interpreted_light.cpp", "blake2_generator.cpp", "instructions_portable.cpp", "virtual_machine.cpp", "vm_compiled_light.cpp", "jit_compiler_x86.cpp"];

    let mut b = cc::Build::new();
    b.include(root).opt_level(2).warnings(false);
    if !msvc { b.flag("-maes").flag("-mssse3"); }
    for f in c { b.file(root.join(f)); }
    b.compile("randomx_c");

    let mut b = cc::Build::new();
    b.include(root).opt_level(2).warnings(false).file(root.join("argon2_avx2.c"));
    if msvc { b.flag("/arch:AVX2"); } else { b.flag("-mavx2"); }
    b.compile("randomx_avx2");

    let mut b = cc::Build::new();
    b.cpp(true).include(root).opt_level(2).warnings(false);
    if msvc { b.flag("/EHsc"); } else { b.flag("-maes").flag("-std=c++11"); }
    for f in cpp { b.file(root.join(f)); }
    b.compile("randomx_cpp");

    let mut b = cc::Build::new();
    b.include(root).include(root.join("asm")).warnings(false);
    b.file(root.join(if msvc { "jit_compiler_x86_static.asm" } else { "jit_compiler_x86_static.S" }));
    b.compile("randomx_asm");

    if msvc { println!("cargo:rustc-link-lib=advapi32"); }
    println!("cargo:rerun-if-changed=build.rs");
}
