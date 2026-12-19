//! Does this build compute RandomX? Added by the Baryon project, 2026.
//!
//! The expected hashes are the official test vectors of RandomX version 1
//! with the default configuration, from the test program in the vendored
//! tree. This project produced none of them.

use std::fs;
use std::path::Path;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::MutexGuard;
use std::sync::PoisonError;
use std::thread;

use baryon_randomx::hex;
use baryon_randomx::self_check;
use baryon_randomx::Bytes;
use baryon_randomx::Cache;
use baryon_randomx::Engine;
use baryon_randomx::Error;
use baryon_randomx::Flags;
use baryon_randomx::TestVector;
use baryon_randomx::Vm;
use baryon_randomx::MAX_KEY_LENGTH;
use baryon_randomx::OFFICIAL_VECTORS;

/// A cache is 256 MiB and the test harness runs tests side by side, so the
/// tests that make caches take turns: two caches at most are alive at any
/// time. A test that fails does not stop the others.
static CACHES: Mutex<()> = Mutex::new(());

fn my_turn_to_hold_caches() -> MutexGuard<'static, ()> {
    CACHES.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Checks the vectors with caches made under `cache_flags` and machines made
/// under `vm_flags`. One cache per distinct key, one cache at a time.
fn check_vectors(cache_flags: Flags, vm_flags: Flags, vectors: &[TestVector]) {
    let mut current: Option<(Bytes, Vm)> = None;
    for vector in vectors {
        if current.as_ref().map(|(key, _)| *key) != Some(vector.key) {
            // Let go of the old cache before asking for the next one.
            drop(current.take());
            let cache = Arc::new(Cache::new(cache_flags, &vector.key.to_vec()).unwrap());
            current = Some((vector.key, Vm::with_flags(&cache, vm_flags).unwrap()));
        }
        let (_, vm) = current.as_mut().unwrap();
        vector
            .check(vm)
            .unwrap_or_else(|error| panic!("cache {cache_flags}, machine {vm_flags}: {error}"));
    }
}

/// Every implementation that this machine supports: the recommended flags
/// with each combination of features taken away.
fn supported_flags() -> Vec<Flags> {
    let mut all = vec![];
    let recommended = Flags::recommended();
    for jit in [true, false] {
        for hardware_aes in [true, false] {
            for argon2 in 0..3 {
                let mut flags = recommended;
                if !jit {
                    flags = flags.without_jit();
                }
                if !hardware_aes {
                    flags = flags.without_hardware_aes();
                }
                flags = match argon2 {
                    0 => flags,
                    1 => flags.without_avx2(),
                    _ => flags.without_vector_argon2(),
                };
                if !all.contains(&flags) {
                    all.push(flags);
                }
            }
        }
    }

    all
}

#[test]
fn the_vectors_here_are_the_ones_of_the_vendored_test_program() {
    let test_program =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("vendor/RandomX/src/tests/tests.cpp");
    let test_program = fs::read_to_string(test_program).unwrap();

    for vector in OFFICIAL_VECTORS {
        for (what, bytes) in [("key", vector.key), ("input", vector.input)] {
            let (Bytes::Text(literal) | Bytes::Hex(literal)) = bytes;
            // The 31-byte key of the last vector is an array of bytes there,
            // not a string.
            let found = test_program.contains(&format!("\"{literal}\""))
                || test_program.contains(&as_array_of_bytes(literal));
            assert!(found, "{what} {literal} is not in upstream's test program");
        }
        let assertion = format!("equalsHex(hash, \"{}\")", vector.output);
        assert!(
            test_program.contains(&assertion),
            "output {} is not in upstream's test program",
            vector.output
        );
    }
}

/// `7797…` as `0x77, 0x97, …`, the way upstream writes the key of test `f`.
fn as_array_of_bytes(digits: &str) -> String {
    (0..digits.len())
        .step_by(2)
        .map(|i| format!("0x{}", &digits[i..i + 2]))
        .collect::<Vec<_>>()
        .join(", ")
}

#[test]
fn official_vectors_under_the_portable_implementation() {
    let _turn = my_turn_to_hold_caches();
    check_vectors(Flags::PORTABLE, Flags::PORTABLE, &OFFICIAL_VECTORS);
}

#[test]
fn official_vectors_under_the_recommended_flags() {
    let _turn = my_turn_to_hold_caches();
    let flags = Flags::recommended();
    println!("recommended flags: {flags}");
    check_vectors(flags, flags, &OFFICIAL_VECTORS);
}

#[test]
fn official_vectors_under_every_supported_implementation() {
    let _turn = my_turn_to_hold_caches();
    let all = supported_flags();
    assert!(all.contains(&Flags::recommended()));
    assert!(all.contains(&Flags::PORTABLE));
    for flags in all {
        println!("checking: {flags}");
        check_vectors(flags, flags, &OFFICIAL_VECTORS);
    }
}

/// Any machine can use any cache: the start-up check relies on it.
#[test]
fn portable_machine_on_a_recommended_cache_and_the_other_way_around() {
    let _turn = my_turn_to_hold_caches();
    let recommended = Flags::recommended();
    check_vectors(recommended, Flags::PORTABLE, &OFFICIAL_VECTORS[..2]);
    check_vectors(Flags::PORTABLE, recommended, &OFFICIAL_VECTORS[..2]);
}

/// Upstream's portable build for x86-64 holds every implementation, and
/// RandomX picks among them when it runs: so what it recommends is what the
/// processor has. A build that missed one (a compiler option that the
/// configuration did not get) computes the same hashes more slowly, and the
/// tests of the vectors would not notice: they take their list of
/// implementations from the same recommendation.
#[cfg(target_arch = "x86_64")]
#[test]
fn build_holds_every_implementation_that_this_processor_can_run() {
    let flags = Flags::recommended();
    assert_eq!(
        std::arch::is_x86_feature_detected!("aes"),
        flags.uses_hardware_aes(),
        "hardware AES: {flags}"
    );
    assert_eq!(
        std::arch::is_x86_feature_detected!("avx2"),
        flags.argon2() == "AVX2",
        "Argon2 with AVX2: {flags}"
    );
    assert_eq!(
        std::arch::is_x86_feature_detected!("ssse3"),
        flags.without_avx2().argon2() == "SSSE3",
        "Argon2 with SSSE3: {flags}"
    );
}

#[test]
fn self_check_passes_under_every_supported_implementation() {
    let _turn = my_turn_to_hold_caches();
    for flags in supported_flags() {
        self_check(flags).unwrap_or_else(|error| panic!("{flags}: {error}"));
    }
}

#[test]
fn engine_starts_with_the_recommended_flags_and_hashes_like_the_vectors() {
    let _turn = my_turn_to_hold_caches();
    let engine = Engine::start().unwrap();
    println!("engine flags: {}", engine.flags());
    if let Some(reason) = engine.jit_refused() {
        println!("the JIT compiler was refused: {reason}");
        assert!(!engine.flags().uses_jit());
    } else {
        assert_eq!(Flags::recommended(), engine.flags());
    }

    let vector = OFFICIAL_VECTORS[3];
    let cache = Arc::new(engine.cache(&vector.key.to_vec()).unwrap());
    assert_eq!(engine.flags(), cache.flags());
    let mut vm = Vm::new(&cache).unwrap();
    assert_eq!(engine.flags(), vm.flags());
    vector.check(&mut vm).unwrap();
}

#[test]
fn wrong_output_is_reported_as_such() {
    let _turn = my_turn_to_hold_caches();
    let mut vector = OFFICIAL_VECTORS[0];
    vector.output = OFFICIAL_VECTORS[1].output;

    let cache = Arc::new(Cache::new(Flags::recommended(), &vector.key.to_vec()).unwrap());
    let mut vm = Vm::new(&cache).unwrap();
    let error = vector.check(&mut vm).unwrap_err();
    assert!(error.is_wrong_output());
    assert_eq!(
        Error::WrongOutput {
            flags: Flags::recommended(),
            expected: OFFICIAL_VECTORS[1].output.to_owned(),
            actual: OFFICIAL_VECTORS[0].output.to_owned(),
        },
        error
    );
}

#[test]
fn recommended_flags_hold_nothing_that_the_wrapper_refuses() {
    // Large pages are 1, the full dataset is 4.
    assert_eq!(0, Flags::recommended().bits() & (1 | 4));
    assert_eq!(0, Flags::PORTABLE.bits());

    // With the JIT compiler comes the flag that keeps its pages from being
    // writable and executable at once (16), and never without it.
    let recommended = Flags::recommended();
    assert_eq!(recommended.uses_jit(), recommended.bits() & 16 != 0);
    assert_eq!(0, recommended.without_jit().bits() & (8 | 16));
}

#[test]
fn hashes_repeat_and_differ_by_key_and_by_input() {
    let _turn = my_turn_to_hold_caches();
    let flags = Flags::recommended();
    let cache_a = Arc::new(Cache::new(flags, b"key a").unwrap());
    let cache_b = Arc::new(Cache::new(flags, b"key b").unwrap());
    let mut vm_a = Vm::new(&cache_a).unwrap();
    let mut vm_b = Vm::new(&cache_b).unwrap();

    let first = vm_a.hash(b"input 1").unwrap();
    assert_eq!(first, vm_a.hash(b"input 1").unwrap());
    assert_ne!(first, vm_a.hash(b"input 2").unwrap());
    assert_ne!(first, vm_b.hash(b"input 1").unwrap());

    // The second cache goes before a third one is made: its machine holds
    // it too.
    drop(vm_b);
    drop(cache_b);

    // A second machine on the same cache, and a second cache of the same
    // key, give the same hash.
    assert_eq!(first, Vm::new(&cache_a).unwrap().hash(b"input 1").unwrap());
    let cache_a_again = Arc::new(Cache::new(flags, b"key a").unwrap());
    assert_eq!(
        first,
        Vm::new(&cache_a_again).unwrap().hash(b"input 1").unwrap()
    );
}

#[test]
fn inputs_of_any_length_are_hashed() {
    let _turn = my_turn_to_hold_caches();
    let cache = Arc::new(Cache::new(Flags::recommended(), b"lengths").unwrap());
    let mut fast = Vm::new(&cache).unwrap();
    let mut portable = Vm::with_flags(&cache, Flags::PORTABLE).unwrap();

    let long = vec![0xa5u8; 100_000];
    let mut seen = vec![];
    for input in [&[][..], &[0], &long[..40], &long[..]] {
        let hash = fast.hash(input).unwrap();
        assert_eq!(hash, portable.hash(input).unwrap());
        assert!(!seen.contains(&hash));
        seen.push(hash);
    }
}

#[test]
fn key_lengths_up_to_the_limit_are_accepted_and_longer_ones_refused() {
    let _turn = my_turn_to_hold_caches();
    let flags = Flags::recommended();
    let key = [0x5au8; MAX_KEY_LENGTH + 1];

    assert_eq!(
        Some(Error::KeyTooLong {
            length: MAX_KEY_LENGTH + 1
        }),
        Cache::new(flags, &key).err()
    );

    let longest = Arc::new(Cache::new(flags, &key[..MAX_KEY_LENGTH]).unwrap());
    let empty = Arc::new(Cache::new(flags, &[]).unwrap());
    let hash_longest = Vm::new(&longest).unwrap().hash(b"input").unwrap();
    let hash_empty = Vm::new(&empty).unwrap().hash(b"input").unwrap();
    assert_ne!(hash_longest, hash_empty);
}

#[test]
fn one_cache_serves_machines_on_many_threads() {
    let _turn = my_turn_to_hold_caches();
    let cache = Arc::new(Cache::new(Flags::recommended(), b"shared").unwrap());
    let inputs: Vec<Vec<u8>> = (0u8..24).map(|i| vec![i; 40]).collect();

    let mut reference = Vm::new(&cache).unwrap();
    let expected: Vec<_> = inputs
        .iter()
        .map(|input| reference.hash(input).unwrap())
        .collect();

    thread::scope(|scope| {
        for offset in 0..6 {
            let (cache, inputs, expected) = (&cache, &inputs, &expected);
            scope.spawn(move || {
                // Machines are made while other threads hash.
                let mut vm = Vm::new(cache).unwrap();
                for round in 0..inputs.len() {
                    let i = (round + 4 * offset) % inputs.len();
                    assert_eq!(expected[i], vm.hash(&inputs[i]).unwrap());
                }
            });
        }
    });
}

#[test]
fn machine_moves_between_threads_and_keeps_its_cache_alive() {
    let _turn = my_turn_to_hold_caches();
    let vector = OFFICIAL_VECTORS[0];
    let cache = Arc::new(Cache::new(Flags::recommended(), &vector.key.to_vec()).unwrap());
    let mut vm = Vm::new(&cache).unwrap();
    vector.check(&mut vm).unwrap();

    // The machine now holds the only reference to the cache.
    drop(cache);
    assert_eq!(1, Arc::strong_count(vm.cache()));

    let mut vm = thread::spawn(move || {
        vector.check(&mut vm).unwrap();
        vm
    })
    .join()
    .unwrap();
    vector.check(&mut vm).unwrap();
    assert_eq!(
        vector.output,
        hex(&vm.hash(&vector.input.to_vec()).unwrap())
    );
}

/// RandomX changes the rounding mode of the thread while it runs.
#[cfg(target_arch = "x86_64")]
#[test]
fn floating_point_control_state_is_the_same_after_a_hash() {
    /// The control bits of MXCSR: the rounding mode, the denormal and
    /// flush-to-zero modes and the exception masks. Not its six status bits,
    /// which the divisions of this test set themselves.
    fn control_state() -> u32 {
        let mut value = 0u32;
        let address: *mut u32 = &mut value;
        // SAFETY: `stmxcsr` writes four bytes to the address given, which is
        // a live `u32`.
        unsafe {
            std::arch::asm!(
                "stmxcsr [{address}]",
                address = in(reg) address,
                options(nostack, preserves_flags)
            );
        }
        value & 0xffc0
    }

    let _turn = my_turn_to_hold_caches();
    let cache = Arc::new(Cache::new(Flags::recommended(), b"rounding").unwrap());
    for flags in [Flags::recommended(), Flags::PORTABLE] {
        let mut vm = Vm::with_flags(&cache, flags).unwrap();
        let before = control_state();
        let division_before = std::hint::black_box(1.0f64) / std::hint::black_box(3.0f64);
        for input in 0u8..8 {
            vm.hash(&[input]).unwrap();
        }
        assert_eq!(before, control_state(), "{flags}");
        let division_after = std::hint::black_box(1.0f64) / std::hint::black_box(3.0f64);
        assert_eq!(division_before.to_bits(), division_after.to_bits());
    }
}

/// A cache gets no compiler of its own, whatever its flags say, so it maps
/// no memory that can run: the shim sees to it. Seen from outside, by the
/// mappings of this process that belong to no file and can run but cannot
/// be written. That is how RandomX leaves generated code, on a cache with a
/// compiler and on a machine in secure mode. A stack that can run (the next
/// test is about that) can be written too, so the stacks of the threads
/// that come and go meanwhile are not counted.
#[cfg(target_os = "linux")]
#[test]
fn cache_holds_no_generated_code() {
    fn nameless_mappings_of_code() -> usize {
        fs::read_to_string("/proc/self/maps")
            .unwrap()
            .lines()
            .filter(|line| {
                // Address, permissions, offset, device, inode, then a name
                // if the mapping has one.
                let mut fields = line.split_whitespace();
                let permissions = fields.nth(1).unwrap_or("");
                let name = fields.nth(3);
                permissions.contains('x') && !permissions.contains('w') && name.is_none()
            })
            .count()
    }

    // The turn also keeps other tests from making machines meanwhile.
    let _turn = my_turn_to_hold_caches();
    let flags = Flags::recommended();
    let before = nameless_mappings_of_code();
    let cache = Arc::new(Cache::new(flags, b"no code").unwrap());
    assert_eq!(
        before,
        nameless_mappings_of_code(),
        "a cache made with {flags} maps memory that can run"
    );

    // The count does see generated code: a machine with the JIT compiler
    // maps its own. Skipped where such a machine cannot be made.
    if flags.uses_jit() {
        if let Ok(mut vm) = Vm::new(&cache) {
            vm.hash(b"input").unwrap();
            assert!(
                nameless_mappings_of_code() > before,
                "the code of a machine with the JIT compiler is not among the mappings"
            );
        }
    }
}

/// The assembly in the vendored tree does not mark its object as one that
/// needs no executable stack (upstream added the note on its master branch
/// only), so the linker has to be told, or has to leave the stack alone by
/// itself. rustc passes `-z noexecstack` on its link line and links with
/// LLD here. Whatever the reason, this is the check of the outcome: the
/// stack of this very program.
#[cfg(target_os = "linux")]
#[test]
fn stack_of_a_program_that_links_randomx_is_not_executable() {
    // Something of the library is linked, or the test says nothing.
    assert_eq!(0, Flags::PORTABLE.bits());
    println!("recommended flags: {}", Flags::recommended());

    let maps = fs::read_to_string("/proc/self/maps").unwrap();
    let stack = maps
        .lines()
        .find(|line| line.ends_with("[stack]"))
        .expect("the kernel lists the stack of the main thread");
    let permissions = stack.split_whitespace().nth(1).unwrap();
    assert!(
        permissions.starts_with("rw") && !permissions.contains('x'),
        "the stack is mapped {permissions}: {stack}"
    );
}
