//! RandomX: CPU-mined proof of work (tevador/RandomX library, C++; only the bindings live here).
//! Light mode: about 256 MB of memory, used for verification. Fast mode (2 GB dataset) is for mining; not wired up yet.
use std::os::raw::{c_int, c_ulong, c_void};
use std::sync::{Arc, Mutex, Weak};

pub const FLAG_LARGE_PAGES: c_int = 1;
pub const FLAG_HARD_AES: c_int = 2;
pub const FLAG_FULL_MEM: c_int = 4;
pub const FLAG_JIT: c_int = 8;
pub const FLAG_V2: c_int = 128;

#[repr(C)] struct Cache { _a: [u8; 0] }
#[repr(C)] struct Dataset { _a: [u8; 0] }
#[repr(C)] struct Machine { _a: [u8; 0] }

extern "C" {
    fn randomx_get_flags() -> c_int;
    fn randomx_alloc_cache(flag_: c_int) -> *mut Cache;
    fn randomx_init_cache(o: *mut Cache, key: *const c_void, height: usize);
    fn randomx_release_cache(o: *mut Cache);
    fn randomx_create_vm(flag_: c_int, o: *mut Cache, v: *mut Dataset) -> *mut Machine;
    fn randomx_destroy_vm(m: *mut Machine);
    fn randomx_calculate_hash(m: *mut Machine, input: *const c_void, height: usize, output: *mut c_void);
    #[allow(dead_code)]
    fn randomx_dataset_item_count() -> c_ulong;
    fn randomx_blake2b(output: *mut c_void, output_length: usize, input: *const c_void, length: usize, key: *const c_void, key_length: usize) -> c_int;
    fn randomx_calculate_commitment(input: *const c_void, height: usize, hash_: *const c_void, output: *mut c_void);
}

/// Flags supported by this CPU (hardware AES, JIT, Argon2 acceleration)
pub fn recommended_flags() -> c_int {
    unsafe { randomx_get_flags() }
}

/// BLAKE2b with 32 bytes of output, without a key: the hash function that RandomX brings along (used for Nimiq, `nimiq` module)
pub fn blake2b256(input: &[u8]) -> [u8; 32] {
    let mut output = [0u8; 32];
    let r = unsafe { randomx_blake2b(output.as_mut_ptr() as *mut c_void, 32, input.as_ptr() as *const c_void, input.len(), std::ptr::null(), 0) };
    assert_eq!(r, 0, "blake2b");
    output
}
/// Commitment: blake2b(input || hash). In RandomX v2 this is the proof-of-work value (xmrig `Tweak_V2_COMMITMENT`).
pub fn commitment(input: &[u8], hash_: &[u8; 32]) -> [u8; 32] {
    let mut output = [0u8; 32];
    unsafe { randomx_calculate_commitment(input.as_ptr() as *const c_void, input.len(), hash_.as_ptr() as *const c_void, output.as_mut_ptr() as *mut c_void) };
    output
}
/// Proof-of-work value of a block blob: the RandomX hash in v1, the commitment of that hash in v2
pub fn work_value(m: &mut Light, input: &[u8], v2: bool) -> [u8; 32] {
    let o = m.hash_(input);
    if v2 { commitment(input, &o) } else { o }
}

/// The cache of one key (256 MB). Read-only once built, so every machine using the same key
/// (the verifying main thread, the mining threads) shares it. Memory is freed when the last user releases it.
struct SharedCache(*mut Cache);
unsafe impl Send for SharedCache {}
unsafe impl Sync for SharedCache {}
impl Drop for SharedCache {
    fn drop(&mut self) { unsafe { randomx_release_cache(self.0) } }
}
/// live caches: (key, flags) -> cache
static POOL: Mutex<Vec<(Vec<u8>, c_int, Weak<SharedCache>)>> = Mutex::new(Vec::new());

/// A light-mode RandomX machine: built for one key, computes hashes for that key.
/// A machine is used by one thread; its cache is shared with other machines of the same key.
pub struct Light {
    machine: *mut Machine,
    _cache: Arc<SharedCache>,
    pub flag_: c_int,
}
impl Light {
    /// `v2`: the second version of RandomX. Per the library's doc/design_v2.md, four changes: the rounding mode changes less often,
    /// AES is added to the main loop, programs grow from 256 to 384 instructions, data is prefetched two iterations ahead. The aim is to fit newer CPUs and narrow the edge of custom hardware.
    pub fn new_(key: &[u8], v2: bool) -> Option<Light> {
        Light::flagged(key, recommended_flags() | if v2 { FLAG_V2 } else { 0 })
    }
    /// Builds with explicit flags (for testing: without JIT, without hardware AES)
    pub fn flagged(key: &[u8], flag_: c_int) -> Option<Light> {
        let cache = {
            let mut pool = POOL.lock().unwrap_or_else(|e| e.into_inner());        // setup (about half a second) runs under the lock: the same key is never built twice
            pool.retain(|(_, _, w)| w.strong_count() > 0);
            match pool.iter().find(|(a, b, _)| a.as_slice() == key && *b == flag_).and_then(|(_, _, w)| w.upgrade()) {
                Some(o) => o,
                None => unsafe {
                    let raw_ = randomx_alloc_cache(flag_);
                    if raw_.is_null() { return None; }
                    randomx_init_cache(raw_, key.as_ptr() as *const c_void, key.len());
                    let o = Arc::new(SharedCache(raw_));
                    pool.push((key.to_vec(), flag_, Arc::downgrade(&o)));
                    o
                },
            }
        };
        let machine = unsafe { randomx_create_vm(flag_, cache.0, std::ptr::null_mut()) };
        if machine.is_null() { return None; }
        Some(Light { machine, _cache: cache, flag_ })
    }
    pub fn hash_(&mut self, input: &[u8]) -> [u8; 32] {
        let mut output = [0u8; 32];
        unsafe { randomx_calculate_hash(self.machine, input.as_ptr() as *const c_void, input.len(), output.as_mut_ptr() as *mut c_void) };
        output
    }
}
impl Drop for Light {
    fn drop(&mut self) {
        unsafe { randomx_destroy_vm(self.machine); }       // the cache is released together with the last machine using it (SharedCache)
    }
}
