//! Does an engine check the build when it starts? Added by the Baryon
//! project, 2026.
//!
//! One test, in a file of its own because it reads the peak memory of the
//! whole process: here no other test has made a cache before it.
//!
//! The measure is the memory that was resident, so the test can fail
//! although the engine checked: where part of the cache is swapped out while
//! it is filled (a memory limit below about half a cache, or a machine short
//! of memory that has free swap), or where the allocator puts the cache on
//! hugetlb pages, which are not counted as resident.

#![cfg(target_os = "linux")]

use std::fs;

use baryon_randomx::Engine;
use baryon_randomx::CACHE_MEMORY;

/// The most memory that this process has had resident at one time, in bytes
/// (`VmHWM`, which the kernel reports in kibibytes).
fn peak_memory() -> usize {
    let status = fs::read_to_string("/proc/self/status").unwrap();
    let kibibytes: usize = status
        .lines()
        .find_map(|line| line.strip_prefix("VmHWM:"))
        .expect("the kernel reports the peak memory of the process")
        .trim()
        .trim_end_matches("kB")
        .trim()
        .parse()
        .expect("a number of kibibytes");

    kibibytes * 1024
}

/// `Engine::start` must run the self-check, and that is the only thing in
/// it that fills a cache. A start that checked nothing would pass every
/// other test of this crate: seen here by the memory that the check fills.
#[test]
fn starting_an_engine_fills_a_cache() {
    let before = peak_memory();
    let engine = Engine::start().unwrap();
    let taken = peak_memory() - before;
    assert!(
        taken >= CACHE_MEMORY / 2,
        "starting an engine ({}) took {taken} bytes, less than half a cache: \
         nothing was checked",
        engine.flags()
    );
}
