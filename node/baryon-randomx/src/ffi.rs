//! The C interface of the shim, as `shim/baryon_randomx_shim.h` declares it.
//! Added by the Baryon project, 2026.
//!
//! Keep the two in step. The shim checks at compile time that RandomX's
//! flag values are the ones repeated here.

use std::ffi::c_int;
use std::marker::PhantomData;
use std::marker::PhantomPinned;

/// A RandomX cache. Only ever behind a pointer from the shim.
#[repr(C)]
pub(crate) struct RandomxCache {
    _data: [u8; 0],
    _marker: PhantomData<(*mut u8, PhantomPinned)>,
}

/// A RandomX virtual machine. Only ever behind a pointer from the shim.
#[repr(C)]
pub(crate) struct RandomxVm {
    _data: [u8; 0],
    _marker: PhantomData<(*mut u8, PhantomPinned)>,
}

// The wrapper never asks for large pages (1) or the full dataset (4), and
// the shim refuses both.
pub(crate) const FLAG_HARD_AES: c_int = 2;
pub(crate) const FLAG_JIT: c_int = 8;
pub(crate) const FLAG_SECURE: c_int = 16;
pub(crate) const FLAG_ARGON2_SSSE3: c_int = 32;
pub(crate) const FLAG_ARGON2_AVX2: c_int = 64;

pub(crate) const STATUS_OK: c_int = 0;

extern "C" {
    pub(crate) fn brx_recommended_flags() -> c_int;

    pub(crate) fn brx_cache_alloc(flags: c_int) -> *mut RandomxCache;

    pub(crate) fn brx_cache_init(
        cache: *mut RandomxCache,
        key: *const u8,
        key_length: usize,
    ) -> c_int;

    pub(crate) fn brx_cache_release(cache: *mut RandomxCache);

    pub(crate) fn brx_vm_create(flags: c_int, cache: *mut RandomxCache) -> *mut RandomxVm;

    pub(crate) fn brx_vm_destroy(vm: *mut RandomxVm);

    pub(crate) fn brx_hash(
        vm: *mut RandomxVm,
        input: *const u8,
        input_length: usize,
        output: *mut u8,
    ) -> c_int;
}
