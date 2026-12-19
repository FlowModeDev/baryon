//! The RandomX engine of this process. Added by the Baryon project, 2026.
//!
//! Every work check of the process goes through one cache manager (see the
//! module `manager`). Its backend is RandomX, through the library crate
//! `baryon-randomx`, which runs its self-check against the official test
//! vectors when it starts: at the start of a node ([`start`]), or the first
//! time a hash is needed.
//!
//! Tests may put a stand-in in its place ([`use_stand_in`]): a cheap hash
//! behind the same manager, so that a test finds a block with valid work in
//! milliseconds. The stand-in is compiled only into tests and into builds
//! with the `test-helpers` feature, and [`start`] refuses to run with it.
//! In the unit tests of this crate it is the only engine. Every other test
//! binary that reaches a work check on a RandomX network runs RandomX
//! itself, unless it asks for the stand-in before anything starts the
//! engine. One process has one engine, so a test binary that calls
//! [`start`] holds no test that asks for the stand-in: which of them came
//! first would decide the outcome of both.
//!
//! An engine failure (no memory for a cache or a machine) is never a verdict
//! on a block. In a running engine, a failed hash is tried once more after
//! the memory that no hash is using is let go of; [`hash_or_stop`] then stops
//! the process, and it stops it at once when the engine cannot start.

use std::sync::Arc;
use std::sync::Mutex;
use std::sync::MutexGuard;
use std::sync::OnceLock;
use std::sync::PoisonError;

use baryon_randomx as randomx;

use super::manager::Backend;
use super::manager::CacheManager;
use super::EngineError;
use super::Output;

/// RandomX, through the library crate.
pub(crate) struct RandomX {
    engine: randomx::Engine,
}

impl Backend for RandomX {
    type Cache = randomx::Cache;
    type Vm = randomx::Vm;

    fn build_cache(&self, key: &[u8]) -> Result<randomx::Cache, EngineError> {
        self.engine.cache(key).map_err(failure)
    }

    fn create_vm(&self, cache: &Arc<randomx::Cache>) -> Result<randomx::Vm, EngineError> {
        randomx::Vm::new(cache).map_err(failure)
    }

    fn hash(&self, vm: &mut randomx::Vm, input: &[u8]) -> Result<Output, EngineError> {
        vm.hash(input).map_err(failure)
    }
}

fn failure(error: randomx::Error) -> EngineError {
    EngineError(error.to_string())
}

/// A cheap hash in the place of RandomX, for tests: Tip5 of the key and the
/// input, one field element per byte, cut to 32 bytes. Its outputs are as
/// good as uniform for the inequality of the work rule, so a block at the
/// minimum difficulty needs about 6000 attempts, as with RandomX.
#[cfg(any(test, feature = "test-helpers"))]
pub(crate) struct StandIn;

#[cfg(any(test, feature = "test-helpers"))]
impl Backend for StandIn {
    /// The key.
    type Cache = Vec<u8>;

    /// The key, shared with the cache.
    type Vm = Arc<Vec<u8>>;

    fn build_cache(&self, key: &[u8]) -> Result<Vec<u8>, EngineError> {
        Ok(key.to_vec())
    }

    fn create_vm(&self, cache: &Arc<Vec<u8>>) -> Result<Arc<Vec<u8>>, EngineError> {
        Ok(Arc::clone(cache))
    }

    fn hash(&self, key: &mut Arc<Vec<u8>>, input: &[u8]) -> Result<Output, EngineError> {
        Ok(stand_in_hash(key, input))
    }
}

/// The hash of the stand-in. Keys of the work rule all have the same length,
/// so the joined bytes tell key and input apart.
#[cfg(any(test, feature = "test-helpers"))]
pub(crate) fn stand_in_hash(key: &[u8], input: &[u8]) -> Output {
    use tasm_lib::prelude::Digest;
    use tasm_lib::prelude::Tip5;
    use tasm_lib::twenty_first::math::b_field_element::BFieldElement;

    let elements: Vec<BFieldElement> = key
        .iter()
        .chain(input)
        .map(|&byte| BFieldElement::new(byte.into()))
        .collect();
    let digest = <[u8; Digest::BYTES]>::from(Tip5::hash_varlen(&elements));
    let mut output = [0u8; 32];
    output.copy_from_slice(&digest[..32]);

    output
}

/// What computes the hashes of this process.
enum Hasher {
    #[cfg_attr(
        test,
        expect(dead_code, reason = "the unit tests of this crate never start RandomX")
    )]
    RandomX(CacheManager<RandomX>),
    #[cfg(any(test, feature = "test-helpers"))]
    StandIn(CacheManager<StandIn>),
}

impl Hasher {
    fn hash(&self, key: &[u8], input: &[u8]) -> Result<Output, EngineError> {
        match self {
            Self::RandomX(manager) => hash_with_one_retry(manager, key, input),
            #[cfg(any(test, feature = "test-helpers"))]
            Self::StandIn(manager) => hash_with_one_retry(manager, key, input),
        }
    }

    fn pin(&self, key: &[u8]) {
        match self {
            Self::RandomX(manager) => manager.pin(key),
            #[cfg(any(test, feature = "test-helpers"))]
            Self::StandIn(manager) => manager.pin(key),
        }
    }
}

static HASHER: OnceLock<Hasher> = OnceLock::new();

/// Held while the engine of the process is put in place: one start at a
/// time.
static STARTING: Mutex<()> = Mutex::new(());

/// The key pinned before the engine was in place, for the engine to pin
/// when it is.
static PENDING_PIN: Mutex<Option<Vec<u8>>> = Mutex::new(None);

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The engine of this process, which is started if it has not been yet. An
/// engine that cannot start is an error, and a later call tries again.
fn hasher() -> Result<&'static Hasher, EngineError> {
    get_or_install(first_engine)
}

/// The engine of this process, or the one that `make` gives, put in place
/// with the key that was pinned so far.
fn get_or_install(
    make: impl FnOnce() -> Result<Hasher, EngineError>,
) -> Result<&'static Hasher, EngineError> {
    install_in(&HASHER, &STARTING, &PENDING_PIN, make)
}

/// [`get_or_install`] on the engine in `cell`, the start lock and the pending
/// pin given: an engine that `make` cannot give leaves the cell empty, so
/// that a later call tries again.
fn install_in<'a>(
    cell: &'a OnceLock<Hasher>,
    starting: &Mutex<()>,
    pending_pin: &Mutex<Option<Vec<u8>>>,
    make: impl FnOnce() -> Result<Hasher, EngineError>,
) -> Result<&'a Hasher, EngineError> {
    if let Some(hasher) = cell.get() {
        return Ok(hasher);
    }
    let _one_start_at_a_time = lock(starting);
    if let Some(hasher) = cell.get() {
        return Ok(hasher);
    }

    let hasher = make()?;
    if let Some(key) = lock(pending_pin).take() {
        hasher.pin(&key);
    }

    Ok(cell.get_or_init(|| hasher))
}

/// The unit tests of this crate never run RandomX itself.
#[cfg(test)]
fn first_engine() -> Result<Hasher, EngineError> {
    Ok(Hasher::StandIn(CacheManager::new(StandIn)))
}

#[cfg(not(test))]
fn first_engine() -> Result<Hasher, EngineError> {
    let engine = randomx::Engine::start().map_err(failure)?;
    tracing::info!(
        "RandomX started and passed its self-check, with {}",
        engine.flags()
    );
    if let Some(error) = engine.jit_refused() {
        tracing::warn!(
            "RandomX runs without its JIT compiler, which this system refused \
             ({error}): the same hashes, more slowly"
        );
    }

    Ok(Hasher::RandomX(CacheManager::new(RandomX { engine })))
}

/// How the engine of a node runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EngineReport {
    /// The implementation, in words: JIT compiler or interpreter, hardware
    /// or software AES, and the variant of Argon2.
    pub implementation: String,

    /// Why the JIT compiler is not used although the processor has it, if
    /// that is the case.
    pub jit_refused: Option<String>,
}

/// Starts RandomX for this process, with the self-check of the library
/// crate, if it has not started yet, and says how it runs. For the start of
/// a node: an error here means that the node must not run.
///
/// Refuses when a test has put the stand-in in the place of RandomX.
pub fn start() -> Result<EngineReport, EngineError> {
    match off_the_async_workers(hasher)? {
        Hasher::RandomX(manager) => {
            let engine = &manager.backend().engine;
            Ok(EngineReport {
                implementation: engine.flags().to_string(),
                jit_refused: engine.jit_refused().map(ToString::to_string),
            })
        }
        #[cfg(any(test, feature = "test-helpers"))]
        Hasher::StandIn(_) => Err(EngineError(
            "a stand-in computes the hashes of this process in the place of RandomX: \
             only tests may run so"
                .to_string(),
        )),
    }
}

/// Puts the stand-in in the place of RandomX for the rest of this process.
/// For tests only; [`start`] refuses to run after it.
///
/// # Panics
///
/// If RandomX already runs in this process, started by [`start`] or by a
/// hash.
#[cfg(any(test, feature = "test-helpers"))]
pub fn use_stand_in() {
    let hasher = get_or_install(|| Ok(Hasher::StandIn(CacheManager::new(StandIn))))
        .expect("the stand-in always starts");
    assert!(
        matches!(hasher, Hasher::StandIn(_)),
        "RandomX already runs in this process: a test must ask for the stand-in \
         before anything starts the engine"
    );
}

/// The hash of this input under this key, by the engine of this process. An
/// engine that cannot start, or a failure that happens again on the one more
/// attempt, is returned.
pub(crate) fn hash(key: &[u8], input: &[u8]) -> Result<Output, EngineError> {
    off_the_async_workers(|| hasher()?.hash(key, input))
}

/// Runs RandomX work, which may build a cache (about a second) or start the
/// engine, so that it holds no worker thread of a multi-threaded tokio
/// runtime: the runtime moves its other tasks to another thread meanwhile.
/// Elsewhere (outside a runtime, on a current-thread runtime, on a blocking
/// thread) the work runs as it is.
fn off_the_async_workers<R>(work: impl FnOnce() -> R) -> R {
    use tokio::runtime::Handle;
    use tokio::runtime::RuntimeFlavor;

    let on_a_multi_threaded_runtime = Handle::try_current()
        .is_ok_and(|handle| handle.runtime_flavor() == RuntimeFlavor::MultiThread);
    if on_a_multi_threaded_runtime {
        tokio::task::block_in_place(work)
    } else {
        work()
    }
}

/// As [`hash`], but an engine failure stops the process: where the caller
/// has no way to say "no verdict", and "no work" would reject a valid block
/// and sanction the honest peer that sent it.
pub(crate) fn hash_or_stop(key: &[u8], input: &[u8]) -> Output {
    hash(key, input).unwrap_or_else(|error| stop("RandomX could not compute a hash", &error))
}

/// Keep the cache of this key in memory from now on: the key of the next
/// block on the tip. Builds nothing and starts no engine: a key pinned
/// before the engine is in place is pinned when it is.
pub(crate) fn pin(key: &[u8]) {
    if let Some(hasher) = HASHER.get() {
        hasher.pin(key);
        return;
    }
    let _no_start_meanwhile = lock(&STARTING);
    match HASHER.get() {
        Some(hasher) => hasher.pin(key),
        None => *lock(&PENDING_PIN) = Some(key.to_vec()),
    }
}

/// The key that the engine of this process keeps pinned.
#[cfg(test)]
pub(crate) fn pinned_key() -> Option<Vec<u8>> {
    match HASHER.get()? {
        Hasher::RandomX(manager) => manager.pinned_key(),
        Hasher::StandIn(manager) => manager.pinned_key(),
    }
}

/// A machine of the engine for one thread of a miner. The cache of its key
/// stays alive for as long as the machine does.
#[derive(Debug)]
pub(crate) enum MiningVm {
    RandomX(randomx::Vm),
    #[cfg(any(test, feature = "test-helpers"))]
    StandIn(Arc<Vec<u8>>),
}

impl MiningVm {
    pub(crate) fn hash(&mut self, input: &[u8]) -> Result<Output, EngineError> {
        match self {
            Self::RandomX(vm) => vm.hash(input).map_err(failure),
            #[cfg(any(test, feature = "test-helpers"))]
            Self::StandIn(key) => Ok(stand_in_hash(key, input)),
        }
    }
}

/// A machine for one thread of a miner, on the cache of this key that the
/// cache manager holds, or builds.
pub(crate) fn mining_vm(key: &[u8]) -> Result<MiningVm, EngineError> {
    off_the_async_workers(|| mining_vm_of(key))
}

fn mining_vm_of(key: &[u8]) -> Result<MiningVm, EngineError> {
    match hasher()? {
        Hasher::RandomX(manager) => {
            let cache = manager.cache(key)?;
            manager.backend().create_vm(&cache).map(MiningVm::RandomX)
        }
        #[cfg(any(test, feature = "test-helpers"))]
        Hasher::StandIn(manager) => {
            let cache = manager.cache(key)?;
            manager.backend().create_vm(&cache).map(MiningVm::StandIn)
        }
    }
}

/// One attempt, and after an engine failure one more, after letting go of
/// the floating cache and of the idle machines.
fn hash_with_one_retry<B: Backend>(
    manager: &CacheManager<B>,
    key: &[u8],
    input: &[u8],
) -> Result<Output, EngineError> {
    manager.hash(key, input).or_else(|first| {
        tracing::warn!("{first}; one more attempt with less memory in use");
        manager.release_idle();
        manager.hash(key, input)
    })
}

/// Ends the process. Release builds unwind on a panic, and a panic would
/// only end the task that met the failure.
fn stop(what: &str, error: &EngineError) -> ! {
    let message = format!(
        "{what}: {error}. The process stops, because an engine failure is no \
         verdict on a block."
    );
    tracing::error!("{message}");
    eprintln!("{message}");
    std::process::abort()
}

#[cfg(test)]
#[cfg_attr(coverage_nightly, coverage(off))]
mod tests {
    use std::sync::atomic::AtomicUsize;
    use std::sync::atomic::Ordering;

    use super::*;

    /// A backend whose next builds or hashes fail as often as it is told
    /// to, and that otherwise hashes like the stand-in. Each failed build
    /// says which build it was.
    #[derive(Default)]
    struct Failing {
        builds_to_fail: AtomicUsize,
        hashes_to_fail: AtomicUsize,
        builds: AtomicUsize,
    }

    /// Takes one from the counter if it is not zero; whether it did.
    fn take_one(counter: &AtomicUsize) -> bool {
        counter
            .try_update(Ordering::SeqCst, Ordering::SeqCst, |left| {
                left.checked_sub(1)
            })
            .is_ok()
    }

    impl Backend for Failing {
        type Cache = Vec<u8>;
        type Vm = Arc<Vec<u8>>;

        fn build_cache(&self, key: &[u8]) -> Result<Vec<u8>, EngineError> {
            let build = self.builds.fetch_add(1, Ordering::SeqCst) + 1;
            if take_one(&self.builds_to_fail) {
                return Err(EngineError(format!("no memory for cache build {build}")));
            }
            Ok(key.to_vec())
        }

        fn create_vm(&self, cache: &Arc<Vec<u8>>) -> Result<Arc<Vec<u8>>, EngineError> {
            Ok(Arc::clone(cache))
        }

        fn hash(&self, key: &mut Arc<Vec<u8>>, input: &[u8]) -> Result<Output, EngineError> {
            if take_one(&self.hashes_to_fail) {
                return Err(EngineError("the machine broke".to_string()));
            }
            Ok(stand_in_hash(key, input))
        }
    }

    fn failing(times: usize) -> CacheManager<Failing> {
        let backend = Failing::default();
        backend.builds_to_fail.store(times, Ordering::SeqCst);
        CacheManager::new(backend)
    }

    #[test]
    fn one_failure_is_tried_once_more() {
        let manager = failing(1);
        let output = hash_with_one_retry(&manager, b"key", b"input").unwrap();
        assert_eq!(stand_in_hash(b"key", b"input"), output);
        assert_eq!(2, manager.backend().builds.load(Ordering::SeqCst));
        assert_eq!(1, manager.num_builds());
    }

    #[test]
    fn two_failures_are_an_error_and_never_an_output() {
        let manager = failing(2);
        let error = hash_with_one_retry(&manager, b"key", b"input").unwrap_err();
        assert_eq!(
            EngineError("no memory for cache build 2".to_string()),
            error,
            "the error of the second attempt"
        );
        assert_eq!(0, manager.num_builds());
    }

    #[test]
    fn retry_builds_the_floating_cache_again_after_it_let_go_of_it() {
        // A machine that breaks on a resident cache. The one more attempt
        // comes after the floating cache is let go of, so it builds that
        // cache again: less memory in use, at the cost of a build.
        let manager = failing(0);
        manager.hash(b"key", b"input").unwrap();
        manager.backend().hashes_to_fail.store(1, Ordering::SeqCst);
        let output = hash_with_one_retry(&manager, b"key", b"input").unwrap();
        assert_eq!(stand_in_hash(b"key", b"input"), output);
        assert_eq!(2, manager.num_builds());
    }

    #[test]
    fn retry_lets_go_of_the_floating_cache_and_keeps_the_pinned_one() {
        let manager = failing(0);
        manager.pin(b"pinned");
        manager.hash(b"pinned", b"input").unwrap();
        manager.hash(b"floating", b"input").unwrap();
        manager.backend().builds_to_fail.store(1, Ordering::SeqCst);
        hash_with_one_retry(&manager, b"third", b"input").unwrap();

        // The pinned cache was not built again; the third key was built
        // twice, the second time after the release.
        manager.hash(b"pinned", b"input").unwrap();
        assert_eq!(3, manager.num_builds());
        assert_eq!(4, manager.backend().builds.load(Ordering::SeqCst));
    }

    #[test]
    fn engine_that_cannot_start_is_an_error_and_a_later_start_takes_the_pin() {
        static CELL: OnceLock<Hasher> = OnceLock::new();
        static STARTING: Mutex<()> = Mutex::new(());
        static PENDING: Mutex<Option<Vec<u8>>> = Mutex::new(None);

        *lock(&PENDING) = Some(b"pinned".to_vec());
        let refused = install_in(&CELL, &STARTING, &PENDING, || {
            Err(EngineError("no memory for the self-check".to_string()))
        });
        assert_eq!(
            Some(EngineError("no memory for the self-check".to_string())),
            refused.err()
        );
        assert!(
            CELL.get().is_none(),
            "nothing is in place after a failed start"
        );

        let started = install_in(&CELL, &STARTING, &PENDING, || {
            Ok(Hasher::StandIn(CacheManager::new(StandIn)))
        })
        .unwrap();
        let Hasher::StandIn(manager) = started else {
            panic!("the stand-in was put in place");
        };
        assert_eq!(Some(b"pinned".to_vec()), manager.pinned_key());
        assert!(lock(&PENDING).is_none());

        // The engine in place stays; `make` is not called again.
        let again = install_in(&CELL, &STARTING, &PENDING, || {
            panic!("an engine is in place already")
        })
        .unwrap();
        assert!(std::ptr::eq(started, again));
    }

    #[test]
    fn work_off_the_async_workers_lets_the_other_tasks_run() {
        // One worker thread. Task A waits, inside `off_the_async_workers`,
        // for a value that task B sends. Without `block_in_place`, A would
        // hold the only worker and B would never run before A gave up.
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .build()
            .unwrap();
        let (sender, receiver) = std::sync::mpsc::channel::<u32>();
        let received = runtime.block_on(async move {
            let a = tokio::spawn(async move {
                off_the_async_workers(|| receiver.recv_timeout(std::time::Duration::from_secs(10)))
            });
            let b = tokio::spawn(async move { sender.send(7).unwrap() });
            let received = a.await.unwrap();
            b.await.unwrap();
            received
        });
        assert_eq!(Ok(7), received);
    }

    #[test]
    fn hashes_run_on_every_kind_of_tokio_runtime_and_thread() {
        use_stand_in();
        let expected = stand_in_hash(b"key", b"input");

        let multi = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .build()
            .unwrap();
        let on_a_worker = multi.block_on(async {
            tokio::spawn(async { hash(b"key", b"input").unwrap() })
                .await
                .unwrap()
        });
        let on_a_blocking_thread = multi.block_on(async {
            tokio::task::spawn_blocking(|| hash(b"key", b"input").unwrap())
                .await
                .unwrap()
        });
        // Where the node starts the engine: inside the runtime's `block_on`.
        let in_block_on = multi.block_on(async { hash(b"key", b"input").unwrap() });
        let current = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        let on_a_current_thread_runtime =
            current.block_on(async { hash(b"key", b"input").unwrap() });

        assert_eq!(expected, on_a_worker);
        assert_eq!(expected, on_a_blocking_thread);
        assert_eq!(expected, in_block_on);
        assert_eq!(expected, on_a_current_thread_runtime);
    }

    #[test]
    fn stand_in_hash_depends_on_every_byte_of_key_and_input() {
        let key = [7u8; 33];
        let input = [9u8; 40];
        let reference = stand_in_hash(&key, &input);
        assert_eq!(reference, stand_in_hash(&key, &input));
        for position in 0..key.len() {
            let mut other = key;
            other[position] ^= 1;
            assert_ne!(
                reference,
                stand_in_hash(&other, &input),
                "key byte {position}"
            );
        }
        for position in 0..input.len() {
            let mut other = input;
            other[position] ^= 1;
            assert_ne!(
                reference,
                stand_in_hash(&key, &other),
                "input byte {position}"
            );
        }
    }

    #[test]
    fn unit_tests_of_this_crate_hash_with_the_stand_in() {
        use_stand_in();
        assert_eq!(
            stand_in_hash(b"key", b"input"),
            hash(b"key", b"input").unwrap()
        );
        assert!(start().is_err(), "a node never starts on the stand-in");
    }
}
