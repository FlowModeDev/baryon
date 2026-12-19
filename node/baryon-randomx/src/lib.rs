//! RandomX proof-of-work hashing for the Baryon networks. Added by the
//! Baryon project, 2026.
//!
//! This is RandomX version 1 with the default configuration: the reference
//! implementation, vendored unmodified at the commit that
//! [`vendored_commit`] names, behind a C++ shim that lets no exception out,
//! and this wrapper.
//!
//! Light mode only. A [`Cache`] holds the 256 MiB that all hashes of one key
//! share; it is read-only once made. A [`Vm`] computes hashes on one cache,
//! one thread at a time; any number of them may share a cache.
//!
//! [`Flags`] choose between implementations of the same function: the hash
//! of a key and an input is the same under all of them. [`Engine::start`]
//! picks the flags for this machine and checks the build against the
//! official test vectors before anything relies on it.
//!
//! What the wrapper never does: allocate the 2 GiB dataset, ask for large
//! pages, re-key a cache or a machine, or use the JIT compiler in a way that
//! leaves memory writable and executable at the same time. (On macOS RandomX
//! maps its code pages both ways, so there the wrapper uses the interpreter.)

mod ffi;

use std::ffi::c_int;
use std::fmt;
use std::ptr::NonNull;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::PoisonError;

/// The length of a RandomX hash in bytes.
pub const HASH_LENGTH: usize = 32;

/// The longest key, in bytes, that the RandomX specification allows.
pub const MAX_KEY_LENGTH: usize = 60;

/// The memory of one [`Cache`] in bytes, by RandomX's default configuration.
pub const CACHE_MEMORY: usize = 256 * 1024 * 1024;

/// A RandomX hash.
pub type Hash = [u8; HASH_LENGTH];

/// The commit of `github.com/tevador/RandomX` that the vendored tree is.
pub fn vendored_commit() -> &'static str {
    include_str!("../vendor/RandomX.COMMIT").trim()
}

/// Which implementation of RandomX to run. Never changes a hash.
///
/// There are two starting points, [`Flags::PORTABLE`] and
/// [`Flags::recommended`], and methods that take features away. So a value
/// never asks for a processor feature that the processor lacks or that the
/// operating system has not enabled. Whether the system allows generated
/// code is known only once a machine with the JIT compiler is made:
/// [`Engine::start`] finds that out.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct Flags(c_int);

impl Flags {
    /// The portable implementation: interpreter, software AES, reference
    /// Argon2. Runs everywhere and is the slowest.
    pub const PORTABLE: Self = Self(0);

    const KNOWN: c_int = ffi::FLAG_JIT
        | ffi::FLAG_SECURE
        | ffi::FLAG_HARD_AES
        | ffi::FLAG_ARGON2_SSSE3
        | ffi::FLAG_ARGON2_AVX2;

    /// What RandomX recommends for this machine, less what this wrapper
    /// will not use: the JIT compiler where the platform has one, and
    /// hardware AES and vectorised Argon2 where the processor has them.
    ///
    /// With the JIT compiler comes RandomX's secure mode: its code pages are
    /// switched between writable and executable and are never both. RandomX
    /// cannot do that on macOS, where it maps them both ways (`MAP_JIT`), so
    /// there the JIT compiler is left out.
    ///
    /// RandomX takes AVX2 from the processor's own report. Left out here
    /// when the operating system has not enabled the registers it needs.
    pub fn recommended() -> Self {
        // SAFETY: the function takes no arguments, and the shim lets no
        // exception out.
        let reported = unsafe { ffi::brx_recommended_flags() };

        // On macOS RandomX maps the pages of generated code writable and
        // executable at once (`MAP_JIT` in `virtual_memory.c`).
        let jit_is_usable = !cfg!(target_os = "macos");

        #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
        let avx2_is_enabled = std::arch::is_x86_feature_detected!("avx2");
        #[cfg(not(any(target_arch = "x86", target_arch = "x86_64")))]
        let avx2_is_enabled = false;

        Self::from_reported(reported, jit_is_usable, avx2_is_enabled)
    }

    /// The rule of [`Flags::recommended`]: `reported` is what the shim gave
    /// for RandomX's own recommendation, negative when it failed.
    fn from_reported(reported: c_int, jit_is_usable: bool, avx2_is_enabled: bool) -> Self {
        if reported < 0 {
            return Self::PORTABLE;
        }

        let mut flags = reported & Self::KNOWN & !ffi::FLAG_SECURE;
        if !jit_is_usable {
            flags &= !ffi::FLAG_JIT;
        }
        if !avx2_is_enabled {
            flags &= !ffi::FLAG_ARGON2_AVX2;
        }
        if flags & ffi::FLAG_JIT != 0 {
            flags |= ffi::FLAG_SECURE;
        }
        Self(flags)
    }

    /// The same, with the interpreter in place of the JIT compiler.
    #[must_use]
    pub fn without_jit(self) -> Self {
        Self(self.0 & !(ffi::FLAG_JIT | ffi::FLAG_SECURE))
    }

    /// The same, with software AES.
    #[must_use]
    pub fn without_hardware_aes(self) -> Self {
        Self(self.0 & !ffi::FLAG_HARD_AES)
    }

    /// The same, with Argon2 at most as wide as SSSE3.
    #[must_use]
    pub fn without_avx2(self) -> Self {
        Self(self.0 & !ffi::FLAG_ARGON2_AVX2)
    }

    /// The same, with the reference implementation of Argon2.
    #[must_use]
    pub fn without_vector_argon2(self) -> Self {
        Self(self.0 & !(ffi::FLAG_ARGON2_AVX2 | ffi::FLAG_ARGON2_SSSE3))
    }

    pub fn uses_jit(self) -> bool {
        self.0 & ffi::FLAG_JIT != 0
    }

    pub fn uses_hardware_aes(self) -> bool {
        self.0 & ffi::FLAG_HARD_AES != 0
    }

    /// The Argon2 implementation that fills a cache: RandomX prefers AVX2.
    pub fn argon2(self) -> &'static str {
        if self.0 & ffi::FLAG_ARGON2_AVX2 != 0 {
            "AVX2"
        } else if self.0 & ffi::FLAG_ARGON2_SSSE3 != 0 {
            "SSSE3"
        } else {
            "reference"
        }
    }

    /// The flags as RandomX numbers them, for diagnostics.
    pub fn bits(self) -> i32 {
        self.0
    }
}

impl fmt::Display for Flags {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let execution = if self.uses_jit() {
            "JIT compiler"
        } else {
            "interpreter"
        };
        let aes = if self.uses_hardware_aes() {
            "hardware AES"
        } else {
            "software AES"
        };
        write!(f, "{execution}, {aes}, {} Argon2", self.argon2())
    }
}

impl fmt::Debug for Flags {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Flags({self})")
    }
}

/// Why RandomX could not do what was asked.
///
/// [`Error::KeyTooLong`] is a mistake of the caller, [`Error::BrokenVm`]
/// follows an earlier failure, and [`Error::WrongOutput`] is a broken build.
/// The others are failures of this machine at this moment: memory that
/// could not be had, or a system that forbids generated code. None of them
/// says anything about the data that was to be hashed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// The key is longer than [`MAX_KEY_LENGTH`].
    KeyTooLong { length: usize },

    /// The memory of a cache could not be had.
    CacheAllocation { flags: Flags },

    /// A cache could not be filled.
    CacheInitialisation { status: i32 },

    /// A virtual machine could not be made: no memory or, with the JIT
    /// compiler, a system that forbids generated code.
    VmCreation { flags: Flags },

    /// A hash could not be computed by a machine with these flags. The
    /// machine is of no use after this.
    Hash { flags: Flags, status: i32 },

    /// The machine failed in an earlier call.
    BrokenVm,

    /// This build computed a hash that differs from an official test
    /// vector. Nothing it computes can be relied on.
    WrongOutput {
        flags: Flags,
        expected: String,
        actual: String,
    },
}

impl Error {
    /// Whether the error is a wrong hash, as opposed to no hash.
    pub fn is_wrong_output(&self) -> bool {
        matches!(self, Self::WrongOutput { .. })
    }

    /// Whether a machine with the JIT compiler could not be made or could
    /// not hash: what the interpreter may still be able to do.
    fn is_of_a_jit_machine(&self) -> bool {
        matches!(
            self,
            Self::VmCreation { flags } | Self::Hash { flags, .. } if flags.uses_jit()
        )
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::KeyTooLong { length } => write!(
                f,
                "a RandomX key holds at most {MAX_KEY_LENGTH} bytes, not {length}"
            ),
            Self::CacheAllocation { flags } => write!(
                f,
                "could not allocate a RandomX cache of {} MiB ({flags})",
                CACHE_MEMORY >> 20
            ),
            Self::CacheInitialisation { status } => {
                write!(f, "could not fill a RandomX cache (status {status})")
            }
            Self::VmCreation { flags } => {
                write!(f, "could not make a RandomX virtual machine ({flags})")
            }
            Self::Hash { flags, status } => {
                write!(
                    f,
                    "could not compute a RandomX hash ({flags}; status {status})"
                )
            }
            Self::BrokenVm => write!(f, "the RandomX virtual machine failed earlier"),
            Self::WrongOutput {
                flags,
                expected,
                actual,
            } => write!(
                f,
                "this build of RandomX is wrong ({flags}): an official test vector \
                 gives {actual} in place of {expected}"
            ),
        }
    }
}

impl std::error::Error for Error {}

/// The memory that all hashes of one key share. Read-only once made.
#[derive(Debug)]
pub struct Cache {
    raw: NonNull<ffi::RandomxCache>,

    /// Of these, the cache itself uses the choice of Argon2 only; the rest
    /// is what [`Vm::new`] makes its machines with.
    flags: Flags,
}

// SAFETY: once `Cache::new` has returned, nothing writes to the cache. This
// crate binds no function that re-keys it, and RandomX's light-mode machines
// only read its memory, its programs and its reciprocals, both when they are
// made (`setCache` in `vm_interpreted_light.cpp` and `vm_compiled_light.cpp`)
// and when they hash (`initDatasetItem` in `dataset.cpp`).
unsafe impl Send for Cache {}
// SAFETY: as above.
unsafe impl Sync for Cache {}

impl Cache {
    /// Allocates a cache and fills it for this key.
    ///
    /// Takes [`CACHE_MEMORY`] and, by RandomX's documentation, on the order
    /// of a second. Of the flags, only the choice of Argon2 changes how the
    /// cache is made: a cache holds no generated code, with any flags.
    pub fn new(flags: Flags, key: &[u8]) -> Result<Self, Error> {
        if key.len() > MAX_KEY_LENGTH {
            return Err(Error::KeyTooLong { length: key.len() });
        }

        // SAFETY: the shim returns null or a new cache, which this value
        // owns from here on.
        let raw = unsafe { ffi::brx_cache_alloc(flags.0) };
        let raw = NonNull::new(raw).ok_or(Error::CacheAllocation { flags })?;

        // Released on every path from here on.
        let cache = Self { raw, flags };

        // SAFETY: the cache is live and no other thread can reach it yet;
        // the key pointer is valid for `key.len()` bytes; the shim lets no
        // exception out.
        let status = unsafe { ffi::brx_cache_init(cache.raw.as_ptr(), key.as_ptr(), key.len()) };
        if status != ffi::STATUS_OK {
            return Err(Error::CacheInitialisation { status });
        }

        Ok(cache)
    }

    /// The flags that the cache was made with.
    pub fn flags(&self) -> Flags {
        self.flags
    }
}

impl Drop for Cache {
    fn drop(&mut self) {
        // SAFETY: the cache is live, this is its only release, and every
        // machine on it is gone: each holds an `Arc` of the cache until
        // after it has been destroyed.
        unsafe { ffi::brx_cache_release(self.raw.as_ptr()) };
    }
}

/// A RandomX virtual machine: computes hashes on one cache, for one thread
/// at a time.
#[derive(Debug)]
pub struct Vm {
    raw: NonNull<ffi::RandomxVm>,

    /// The machine points into the cache. Released only after `Drop` has
    /// destroyed the machine.
    cache: Arc<Cache>,

    flags: Flags,
    broken: bool,
}

// SAFETY: a machine is tied to no thread. Its state is memory of its own,
// and a hash saves and restores the floating-point environment of whichever
// thread runs it. Every call that touches the machine takes `&mut self`, so
// it is never used by two threads at once; it is not `Sync`.
unsafe impl Send for Vm {}

/// Held while RandomX makes a machine. With hardware AES it then reads and
/// writes a global of its own without synchronisation (`aesDummy` in
/// `virtual_machine.cpp`), so two machines must not be made at the same
/// time.
///
/// By a reading of the vendored tree, that is the only global that the
/// calls bound here write, but for two in a build for macOS (`MacOSchecked`
/// and `MacOSver` in `virtual_memory.c`). Those are written by the first
/// call that maps or protects the pages of generated code, which is the
/// allocation in the constructor of a JIT compiler and so falls under this
/// lock; later calls, also while a machine hashes, only read them. Nothing
/// was built for macOS to see that, and this wrapper uses no JIT compiler
/// there: see [`Flags::recommended`].
static VM_CREATION: Mutex<()> = Mutex::new(());

impl Vm {
    /// A machine on this cache, with the flags that the cache was made with.
    pub fn new(cache: &Arc<Cache>) -> Result<Self, Error> {
        Self::with_flags(cache, cache.flags())
    }

    /// A machine on this cache with flags of its own: any machine can use
    /// any cache.
    pub fn with_flags(cache: &Arc<Cache>, flags: Flags) -> Result<Self, Error> {
        let raw = {
            // The lock guards nothing of Rust's, so a poisoned one is as
            // good as any.
            let _one_at_a_time = VM_CREATION.lock().unwrap_or_else(PoisonError::into_inner);

            // SAFETY: a `Cache` exists only once it has been filled, and
            // this one outlives the machine (see the field `cache`). Making
            // a machine only reads the cache, so other threads may hash on
            // it meanwhile; the lock keeps them from making machines.
            unsafe { ffi::brx_vm_create(flags.0, cache.raw.as_ptr()) }
        };
        let raw = NonNull::new(raw).ok_or(Error::VmCreation { flags })?;

        Ok(Self {
            raw,
            cache: Arc::clone(cache),
            flags,
            broken: false,
        })
    }

    /// The RandomX hash of this input, under the key of the machine's cache.
    pub fn hash(&mut self, input: &[u8]) -> Result<Hash, Error> {
        if self.broken {
            return Err(Error::BrokenVm);
        }

        let mut output = [0u8; HASH_LENGTH];
        // SAFETY: the machine is live and `&mut self` keeps other threads
        // off it; its cache is alive; the pointers are valid for the lengths
        // given, with room for a whole hash at `output`; the shim lets no
        // exception out and restores the floating-point environment.
        let status = unsafe {
            ffi::brx_hash(
                self.raw.as_ptr(),
                input.as_ptr(),
                input.len(),
                output.as_mut_ptr(),
            )
        };
        if status != ffi::STATUS_OK {
            self.broken = true;
            return Err(Error::Hash {
                flags: self.flags,
                status,
            });
        }

        Ok(output)
    }

    /// The flags that the machine was made with.
    pub fn flags(&self) -> Flags {
        self.flags
    }

    /// The cache that the machine hashes on.
    pub fn cache(&self) -> &Arc<Cache> {
        &self.cache
    }
}

impl Drop for Vm {
    fn drop(&mut self) {
        // SAFETY: the machine is live and this is its only destruction. The
        // field `cache` is dropped after this body has run.
        unsafe { ffi::brx_vm_destroy(self.raw.as_ptr()) };
    }
}

/// Bytes of a test vector, written as upstream's test program writes them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Bytes {
    Text(&'static str),
    Hex(&'static str),
}

impl Bytes {
    pub fn to_vec(self) -> Vec<u8> {
        match self {
            Self::Text(text) => text.as_bytes().to_vec(),
            Self::Hex(digits) => unhex(digits),
        }
    }
}

/// A key, an input and the hash that RandomX must give for them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TestVector {
    pub key: Bytes,
    pub input: Bytes,

    /// The hash, in hexadecimal.
    pub output: &'static str,
}

impl TestVector {
    /// Computes the vector's hash on this machine, whose cache must be the
    /// one of the vector's key, and compares.
    pub fn check(&self, vm: &mut Vm) -> Result<(), Error> {
        let actual = hex(&vm.hash(&self.input.to_vec())?);
        if actual != self.output {
            return Err(Error::WrongOutput {
                flags: vm.flags(),
                expected: self.output.to_owned(),
                actual,
            });
        }

        Ok(())
    }
}

/// The hash test vectors of RandomX version 1 with the default
/// configuration: tests `a` to `f` of `src/tests/tests.cpp` in the vendored
/// tree. This project produced none of these values.
pub const OFFICIAL_VECTORS: [TestVector; 6] = [
    TestVector {
        key: Bytes::Text("test key 000"),
        input: Bytes::Text("This is a test"),
        output: "639183aae1bf4c9a35884cb46b09cad9175f04efd7684e7262a0ac1c2f0b4e3f",
    },
    TestVector {
        key: Bytes::Text("test key 000"),
        input: Bytes::Text("Lorem ipsum dolor sit amet"),
        output: "300a0adb47603dedb42228ccb2b211104f4da45af709cd7547cd049e9489c969",
    },
    TestVector {
        key: Bytes::Text("test key 000"),
        input: Bytes::Text("sed do eiusmod tempor incididunt ut labore et dolore magna aliqua"),
        output: "c36d4ed4191e617309867ed66a443be4075014e2b061bcdaf9ce7b721d2b77a8",
    },
    TestVector {
        key: Bytes::Text("test key 001"),
        input: Bytes::Text("sed do eiusmod tempor incididunt ut labore et dolore magna aliqua"),
        output: "e9ff4503201c0c2cca26d285c93ae883f9b1d30c9eb240b820756f2d5a7905fc",
    },
    TestVector {
        key: Bytes::Text("test key 001"),
        input: Bytes::Hex(
            "0b0b98bea7e805e0010a2126d287a2a0cc833d312cb786385a7c2f9de69d25537f584a9bc9977b\
             00000000666fd8753bf61a8631f12984e3fd44f4014eca629276817b56f32e9b68bd82f416",
        ),
        output: "c56414121acda1713c2f2a819d8ae38aed7c80c35c2a769298d34f03833cd5f1",
    },
    // Upstream's test of an edge case of the ISUB_R instruction. Its key is
    // 31 bytes: the test program drops the last byte of its 32-byte array.
    TestVector {
        key: Bytes::Hex("7797373ea4633194640bf8d8c3b66724d6aa7bd2dc20e009df2f8f1710abe8"),
        input: Bytes::Hex(
            "1010e1eaf8cf067b37b5f0ee031ab23ed1755e090a3af4415830145853e2be3e1f6821fed84dae\
             58d00e00da5214d6c1f2d0622e0abd51f9373d04e0b0f8e6d6514d90689721c4aac5a9bb0d",
        ),
        output: "78af2a1864c42abce36d2e8983e13df99b2af0ce1362999af09fab004d4435a8",
    },
];

/// Checks this build of RandomX, under these flags, against the first two
/// official test vectors: with a machine of these flags and, if that is not
/// the portable implementation already, with the portable one too.
///
/// One cache is filled (the two vectors share a key), so this costs about
/// as much as the first hash of any key.
pub fn self_check(flags: Flags) -> Result<(), Error> {
    let vectors = &OFFICIAL_VECTORS[..2];
    debug_assert_eq!(vectors[0].key, vectors[1].key);

    let cache = Arc::new(Cache::new(flags, &vectors[0].key.to_vec())?);
    let mut machines = vec![Vm::new(&cache)?];
    if flags.uses_jit() || flags.uses_hardware_aes() {
        machines.push(Vm::with_flags(&cache, Flags::PORTABLE)?);
    }
    for vm in &mut machines {
        for vector in vectors {
            vector.check(vm)?;
        }
    }

    Ok(())
}

/// RandomX as this process uses it: the flags for this machine, with the
/// build checked against the official test vectors.
#[derive(Debug, Clone)]
pub struct Engine {
    flags: Flags,
    jit_refused: Option<Error>,
}

impl Engine {
    /// Picks the flags for this machine and runs [`self_check`] with them.
    ///
    /// If a machine with the JIT compiler cannot be made or cannot hash (no
    /// memory for its code, or a system that forbids generated code), the
    /// interpreter is used instead: slower, same hashes. Every other error
    /// is returned as it is: a cache that could not be had is not a reason
    /// to give up the JIT compiler, and a wrong hash is never worked around.
    pub fn start() -> Result<Self, Error> {
        Self::start_with(Flags::recommended())
    }

    /// As [`Engine::start`], from flags of the caller's choice.
    pub fn start_with(preferred: Flags) -> Result<Self, Error> {
        Self::start_with_check(preferred, self_check)
    }

    /// The rule of [`Engine::start`]. The check is a parameter so that the
    /// tests can run the rule without RandomX.
    fn start_with_check(
        preferred: Flags,
        mut check: impl FnMut(Flags) -> Result<(), Error>,
    ) -> Result<Self, Error> {
        match check(preferred) {
            Ok(()) => Ok(Self {
                flags: preferred,
                jit_refused: None,
            }),
            Err(error) if error.is_of_a_jit_machine() => {
                let fallback = preferred.without_jit();
                check(fallback)?;
                Ok(Self {
                    flags: fallback,
                    jit_refused: Some(error),
                })
            }
            Err(error) => Err(error),
        }
    }

    /// The flags that every cache and machine of this engine is made with.
    pub fn flags(&self) -> Flags {
        self.flags
    }

    /// The error that made this engine give up the JIT compiler that its
    /// preferred flags asked for. `None` also when those flags never asked
    /// for it (on macOS, or by the caller's choice).
    pub fn jit_refused(&self) -> Option<&Error> {
        self.jit_refused.as_ref()
    }

    /// A cache for this key.
    pub fn cache(&self, key: &[u8]) -> Result<Cache, Error> {
        Cache::new(self.flags, key)
    }
}

/// Lower-case hexadecimal.
pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// The bytes that hexadecimal digits spell.
///
/// # Panics
///
/// If the text is not an even number of hexadecimal digits. It is only used
/// on the constants of this crate.
fn unhex(digits: &str) -> Vec<u8> {
    assert!(
        digits.len().is_multiple_of(2),
        "an even number of hexadecimal digits"
    );
    (0..digits.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&digits[i..i + 2], 16).expect("hexadecimal digits"))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::ffi::FLAG_ARGON2_AVX2 as AVX2;
    use super::ffi::FLAG_ARGON2_SSSE3 as SSSE3;
    use super::ffi::FLAG_HARD_AES as AES;
    use super::ffi::FLAG_JIT as JIT;
    use super::ffi::FLAG_SECURE as SECURE;
    use super::*;

    /// Flags with the JIT compiler, as `Flags::recommended` gives them on a
    /// machine that has everything.
    fn jit_flags() -> Flags {
        Flags::from_reported(c_int::MAX, true, true)
    }

    /// What is left of `jit_flags()` without the JIT compiler. Written out,
    /// and not taken from `Flags::without_jit`, which the tests check.
    const INTERPRETER: Flags = Flags(AES | SSSE3 | AVX2);

    /// The errors that are not a failure of a machine with the JIT compiler,
    /// for an engine that prefers `jit_flags()`.
    fn errors_that_are_not_of_a_jit_machine() -> Vec<Error> {
        let jit = jit_flags();
        vec![
            Error::VmCreation { flags: INTERPRETER },
            Error::Hash {
                flags: INTERPRETER,
                status: 2,
            },
            Error::VmCreation {
                flags: Flags::PORTABLE,
            },
            Error::CacheAllocation { flags: jit },
            Error::CacheInitialisation { status: 2 },
            Error::KeyTooLong { length: 61 },
            Error::BrokenVm,
            Error::WrongOutput {
                flags: jit,
                expected: "00".to_owned(),
                actual: "01".to_owned(),
            },
        ]
    }

    /// Runs the rule of `Engine::start` with these results of the check, in
    /// this order. Gives the outcome and the flags that each check was run
    /// with.
    fn start_scripted(
        preferred: Flags,
        results: Vec<Result<(), Error>>,
    ) -> (Result<Engine, Error>, Vec<Flags>) {
        let mut results = results.into_iter();
        let mut checked = Vec::new();
        let outcome = Engine::start_with_check(preferred, |flags| {
            checked.push(flags);
            results.next().expect("no check beyond the scripted ones")
        });

        (outcome, checked)
    }

    #[test]
    fn recommended_flags_hold_only_what_the_wrapper_uses() {
        for (jit_is_usable, avx2_is_enabled) in
            [(true, true), (true, false), (false, true), (false, false)]
        {
            // RandomX reports every flag there is, and more.
            let flags = Flags::from_reported(c_int::MAX, jit_is_usable, avx2_is_enabled);
            assert_eq!(0, flags.0 & !Flags::KNOWN, "{flags:?}");
            assert_eq!(jit_is_usable, flags.uses_jit());
            assert_eq!(
                flags.uses_jit(),
                flags.0 & SECURE != 0,
                "secure mode comes with the JIT compiler and only with it"
            );
            assert!(flags.uses_hardware_aes());
            assert_eq!(
                if avx2_is_enabled { "AVX2" } else { "SSSE3" },
                flags.argon2()
            );

            // RandomX reports nothing, or the shim failed: every negative
            // number is a failure, whatever flags its bits would spell.
            for reported in [0, -1, -2, c_int::MIN, c_int::MIN | 0x7f] {
                assert_eq!(
                    Flags::PORTABLE,
                    Flags::from_reported(reported, jit_is_usable, avx2_is_enabled)
                );
            }
        }

        // Large pages (1), the full dataset (4) and secure mode without the
        // JIT compiler are never taken from a report.
        assert_eq!(
            Flags::PORTABLE,
            Flags::from_reported(1 | 4 | SECURE, true, true)
        );
        assert_eq!(
            Flags(AES | SSSE3),
            Flags::from_reported(1 | 4 | AES | SSSE3, true, true)
        );
    }

    #[test]
    fn each_rule_of_the_recommended_flags_holds_whatever_else_is_reported() {
        // What RandomX reports, whether the JIT compiler is usable, whether
        // AVX2 is enabled, and the flags that must come of it. Real reports
        // lack features: each rule is seen here without the flags that the
        // other rules are about.
        let cases = [
            // A build for ARM64 reports the JIT compiler and hardware AES.
            (JIT | AES, true, false, JIT | SECURE | AES),
            // The same build on macOS.
            (JIT | AES, false, false, AES),
            (JIT, true, true, JIT | SECURE),
            // A processor with AVX2 under a system that has not enabled it.
            (JIT | SSSE3 | AVX2, true, false, JIT | SECURE | SSSE3),
            (AVX2, true, false, 0),
            (JIT | AVX2, false, true, AVX2),
        ];
        for (reported, jit_is_usable, avx2_is_enabled, expected) in cases {
            assert_eq!(
                Flags(expected),
                Flags::from_reported(reported, jit_is_usable, avx2_is_enabled),
                "report {reported}, JIT usable: {jit_is_usable}, AVX2 enabled: {avx2_is_enabled}"
            );
        }
    }

    #[test]
    fn each_method_takes_away_its_own_feature_and_nothing_else() {
        let all = jit_flags();
        assert_eq!(Flags(JIT | SECURE | AES | SSSE3 | AVX2), all);
        assert_eq!(Flags::KNOWN, all.0);

        // No secure mode without the JIT compiler.
        assert_eq!(INTERPRETER, all.without_jit());
        assert_eq!(
            Flags(JIT | SECURE | SSSE3 | AVX2),
            all.without_hardware_aes()
        );
        assert_eq!(Flags(JIT | SECURE | AES | SSSE3), all.without_avx2());
        assert_eq!(Flags(JIT | SECURE | AES), all.without_vector_argon2());

        assert_eq!("AVX2", all.argon2());
        assert_eq!("SSSE3", all.without_avx2().argon2());
        assert_eq!("reference", all.without_vector_argon2().argon2());
        assert_eq!(
            Flags::PORTABLE,
            all.without_jit()
                .without_hardware_aes()
                .without_vector_argon2()
        );

        // The same from every other combination of features, the ones that
        // lack a feature among them: a method takes away its own and adds
        // none, so no value asks for what was not there before.
        let methods: [(fn(Flags) -> Flags, c_int); 4] = [
            (Flags::without_jit, JIT | SECURE),
            (Flags::without_hardware_aes, AES),
            (Flags::without_avx2, AVX2),
            (Flags::without_vector_argon2, SSSE3 | AVX2),
        ];
        let combinations = (0..=Flags::KNOWN).filter(|bits| bits & !Flags::KNOWN == 0);
        assert_eq!(32, combinations.clone().count());
        for bits in combinations {
            for (method, its_own) in methods {
                assert_eq!(
                    Flags(bits & !its_own),
                    method(Flags(bits)),
                    "from the flags {bits:#x}, less {its_own:#x}"
                );
            }
        }
    }

    #[test]
    fn engine_keeps_its_preferred_flags_when_the_check_passes() {
        for preferred in [jit_flags(), INTERPRETER, Flags::PORTABLE] {
            let (outcome, checked) = start_scripted(preferred, vec![Ok(())]);
            let engine = outcome.unwrap();
            assert_eq!(vec![preferred], checked);
            assert_eq!(preferred, engine.flags());
            assert_eq!(None, engine.jit_refused());
        }
    }

    #[test]
    fn engine_uses_the_interpreter_when_a_jit_machine_fails() {
        let jit = jit_flags();
        for error in [
            Error::VmCreation { flags: jit },
            Error::Hash {
                flags: jit,
                status: 2,
            },
        ] {
            let (outcome, checked) = start_scripted(jit, vec![Err(error.clone()), Ok(())]);
            let engine = outcome.unwrap();
            assert_eq!(vec![jit, INTERPRETER], checked);
            assert_eq!(INTERPRETER, engine.flags());
            assert!(!engine.flags().uses_jit());
            assert_eq!(Some(&error), engine.jit_refused());
        }
    }

    /// On a processor that lacks a feature, the interpreter that an engine
    /// falls back to must not ask for it either.
    #[test]
    fn engine_falls_back_to_no_feature_that_its_preferred_flags_lack() {
        for (preferred, fallback) in [
            (Flags(JIT | SECURE | AES), Flags(AES)),
            (Flags(JIT | SECURE | SSSE3), Flags(SSSE3)),
            (Flags(JIT | SECURE), Flags::PORTABLE),
        ] {
            let error = Error::VmCreation { flags: preferred };
            let (outcome, checked) = start_scripted(preferred, vec![Err(error), Ok(())]);
            assert_eq!(vec![preferred, fallback], checked);
            assert_eq!(fallback, outcome.unwrap().flags());
        }
    }

    #[test]
    fn engine_returns_every_other_error_and_checks_nothing_else() {
        let jit = jit_flags();
        for error in errors_that_are_not_of_a_jit_machine() {
            let (outcome, checked) = start_scripted(jit, vec![Err(error.clone())]);
            assert_eq!(error, outcome.unwrap_err());
            assert_eq!(vec![jit], checked, "{error}");
        }

        // Flags without the JIT compiler have nothing to fall back to.
        let error = Error::VmCreation { flags: INTERPRETER };
        let (outcome, checked) = start_scripted(INTERPRETER, vec![Err(error.clone())]);
        assert_eq!(error, outcome.unwrap_err());
        assert_eq!(vec![INTERPRETER], checked);
    }

    #[test]
    fn engine_returns_the_error_of_the_interpreter_when_that_fails_too() {
        let jit = jit_flags();
        let first = Error::VmCreation { flags: jit };
        for second in [
            Error::VmCreation { flags: INTERPRETER },
            Error::CacheAllocation { flags: INTERPRETER },
            Error::WrongOutput {
                flags: INTERPRETER,
                expected: "00".to_owned(),
                actual: "01".to_owned(),
            },
        ] {
            let (outcome, checked) =
                start_scripted(jit, vec![Err(first.clone()), Err(second.clone())]);
            assert_eq!(second, outcome.unwrap_err());
            assert_eq!(vec![jit, INTERPRETER], checked);
        }
    }

    #[test]
    fn failure_of_a_jit_machine_is_told_from_every_other_error() {
        let jit = jit_flags();
        assert!(jit.uses_jit());
        assert!(Error::VmCreation { flags: jit }.is_of_a_jit_machine());
        assert!(Error::Hash {
            flags: jit,
            status: 2
        }
        .is_of_a_jit_machine());

        for error in errors_that_are_not_of_a_jit_machine() {
            assert!(!error.is_of_a_jit_machine(), "{error}");
        }
    }

    #[test]
    fn hexadecimal_goes_both_ways() {
        assert_eq!(vec![0x00, 0x0f, 0xa5, 0xff], unhex("000fa5ff"));
        assert_eq!("000fa5ff", hex(&[0x00, 0x0f, 0xa5, 0xff]));
        assert!(unhex("").is_empty());
    }
}
