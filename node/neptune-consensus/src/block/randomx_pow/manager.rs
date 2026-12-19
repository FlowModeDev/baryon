//! Which RandomX caches stay in memory. Added by the Baryon project, 2026.
//!
//! A RandomX hash needs the cache of its key: 256 MiB that take about 0.65 s
//! to fill on the machine where this was measured (docs/design/randomx.md,
//! section 1), and about a second by RandomX's own documentation. Keys
//! change with the height of the block, and peers decide which blocks a node
//! is asked to check. So the manager keeps
//!
//! - one cache *pinned* to the key that the node itself names, the key of
//!   the next block on its tip, which no request for another key can evict;
//! - one *floating* cache for whichever other key was asked for last;
//! - one cache build at a time in the whole process, so that provoked
//!   builds cost one core and never pile up.
//!
//! So two caches are resident at most, counting one that is being built. A
//! cache that has been evicted stays alive for as long as something still
//! uses it: a hash that is running, or a caller of [`CacheManager::cache`]
//! that holds on to its handle. The caches alive are therefore two plus the
//! evicted ones still in use; the manager does not limit that last number,
//! the callers that keep handles do.
//!
//! None of this is consensus: every policy here gives the same hashes. The
//! manager is generic over a [`Backend`], so that the policy is tested
//! without RandomX.

use std::sync::atomic::AtomicU64;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::MutexGuard;
use std::sync::PoisonError;

use super::EngineError;
use super::Output;

/// The most virtual machines that are kept, per cache, for the next hash.
const MAX_IDLE_VMS: usize = 4;

/// What computes the hashes: RandomX, or a stand-in under test.
pub(crate) trait Backend: Send + Sync + 'static {
    /// The memory that all hashes of one key share. Read-only once built.
    type Cache: Send + Sync + 'static;

    /// The state for hashing with one cache, used by one thread at a time.
    type Vm: Send + 'static;

    fn build_cache(&self, key: &[u8]) -> Result<Self::Cache, EngineError>;

    fn create_vm(&self, cache: &Arc<Self::Cache>) -> Result<Self::Vm, EngineError>;

    fn hash(&self, vm: &mut Self::Vm, input: &[u8]) -> Result<Output, EngineError>;
}

/// The cache of one key, with the virtual machines that wait for a hash.
struct Slot<B: Backend> {
    key: Vec<u8>,

    // Ahead of the cache, so that the machines go before it does.
    idle_vms: Mutex<Vec<B::Vm>>,

    cache: Arc<B::Cache>,
}

struct Slots<B: Backend> {
    /// The key that the pinned slot is kept for, once the node has named
    /// one.
    pinned_key: Option<Vec<u8>>,

    /// The cache of the pinned key, once a hash has needed it.
    pinned: Option<Arc<Slot<B>>>,

    floating: Option<Arc<Slot<B>>>,
}

pub(crate) struct CacheManager<B: Backend> {
    backend: B,
    slots: Mutex<Slots<B>>,

    /// Held while a cache is built: one build at a time.
    building: Mutex<()>,

    num_builds: AtomicU64,
}

/// A panic elsewhere must not stop every later hash: the guarded values are
/// whole after any single step.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl<B: Backend> CacheManager<B> {
    pub(crate) fn new(backend: B) -> Self {
        Self {
            backend,
            slots: Mutex::new(Slots {
                pinned_key: None,
                pinned: None,
                floating: None,
            }),
            building: Mutex::new(()),
            num_builds: AtomicU64::new(0),
        }
    }

    pub(crate) fn backend(&self) -> &B {
        &self.backend
    }

    /// The number of caches built so far.
    #[cfg_attr(not(test), expect(dead_code, reason = "read by tests only"))]
    pub(crate) fn num_builds(&self) -> u64 {
        self.num_builds.load(Ordering::Relaxed)
    }

    /// Keep the pinned slot for this key from now on.
    ///
    /// Builds nothing, so that it can be called where blocking is not
    /// welcome; the cache is built when a hash needs it. The cache that was
    /// pinned until now becomes the floating one, so that both sides of a
    /// key change stay in memory while blocks around it are still checked.
    pub(crate) fn pin(&self, key: &[u8]) {
        let mut slots = lock(&self.slots);
        if slots.pinned_key.as_deref() == Some(key) {
            return;
        }

        let unpinned = slots.pinned.take();
        if slots
            .floating
            .as_ref()
            .is_some_and(|floating| floating.key == key)
        {
            slots.pinned = slots.floating.take();
        }
        if unpinned.is_some() {
            slots.floating = unpinned;
        }
        slots.pinned_key = Some(key.to_vec());
    }

    fn resident(&self, key: &[u8]) -> Option<Arc<Slot<B>>> {
        let slots = lock(&self.slots);
        let resident = [&slots.pinned, &slots.floating]
            .into_iter()
            .flatten()
            .find(|slot| slot.key == key)
            .cloned();

        resident
    }

    /// The slot of this key, with its cache built if it is not in memory.
    fn slot(&self, key: &[u8]) -> Result<Arc<Slot<B>>, EngineError> {
        if let Some(slot) = self.resident(key) {
            return Ok(slot);
        }

        let _one_build_at_a_time = lock(&self.building);
        if let Some(slot) = self.resident(key) {
            // Built while this thread waited for its turn.
            return Ok(slot);
        }

        // Let go of the cache that this one replaces before asking for the
        // memory of the new one.
        {
            let mut slots = lock(&self.slots);
            if slots.pinned_key.as_deref() != Some(key) {
                slots.floating = None;
            }
        }

        let cache = self.backend.build_cache(key)?;
        self.num_builds.fetch_add(1, Ordering::Relaxed);
        let slot = Arc::new(Slot {
            key: key.to_vec(),
            idle_vms: Mutex::new(Vec::new()),
            cache: Arc::new(cache),
        });

        // The pin may have moved while the cache was built.
        let mut slots = lock(&self.slots);
        if slots.pinned_key.as_deref() == Some(key) {
            slots.pinned = Some(Arc::clone(&slot));
        } else {
            slots.floating = Some(Arc::clone(&slot));
        }

        Ok(slot)
    }

    /// The hash of this input under this key.
    pub(crate) fn hash(&self, key: &[u8], input: &[u8]) -> Result<Output, EngineError> {
        let slot = self.slot(key)?;
        let idle_vm = lock(&slot.idle_vms).pop();
        let mut vm = match idle_vm {
            Some(vm) => vm,
            None => self.backend.create_vm(&slot.cache)?,
        };

        // A machine whose hash failed is not used again.
        let output = self.backend.hash(&mut vm, input)?;

        let mut idle_vms = lock(&slot.idle_vms);
        if idle_vms.len() < MAX_IDLE_VMS {
            idle_vms.push(vm);
        }

        Ok(output)
    }

    /// The cache of this key, for a caller that brings its own virtual
    /// machines: the miner. The cache stays alive for as long as the caller
    /// holds it, whatever happens to its slot. A caller that drops its handle
    /// before it asks for the next one adds one cache at most to the two
    /// resident ones.
    pub(crate) fn cache(&self, key: &[u8]) -> Result<Arc<B::Cache>, EngineError> {
        Ok(Arc::clone(&self.slot(key)?.cache))
    }

    /// The key that the pinned slot is kept for.
    #[cfg(test)]
    pub(crate) fn pinned_key(&self) -> Option<Vec<u8>> {
        lock(&self.slots).pinned_key.clone()
    }

    /// Give back the memory that no hash is using: the floating cache and
    /// the idle virtual machines. For one more attempt after a failure.
    pub(crate) fn release_idle(&self) {
        let mut slots = lock(&self.slots);
        slots.floating = None;
        if let Some(pinned) = &slots.pinned {
            lock(&pinned.idle_vms).clear();
        }
    }
}

#[cfg(test)]
#[cfg_attr(coverage_nightly, coverage(off))]
mod tests {
    use std::sync::atomic::AtomicBool;
    use std::sync::atomic::AtomicUsize;
    use std::sync::mpsc;
    use std::sync::Condvar;
    use std::sync::TryLockError;
    use std::thread;
    use std::time::Duration;
    use std::time::Instant;

    use super::*;

    /// How long a test waits for something that must happen.
    const TEST_PATIENCE: Duration = Duration::from_secs(20);

    /// How long the fake backend waits for the test before it gives up, so
    /// that a manager that keeps a call of the backend waiting, or keeps one
    /// from being made, fails a test and does not hang it. Longer than all
    /// the waits of any one test together. A manager that waits for a lock
    /// of its own that is never given back still hangs the test: only a time
    /// limit on the whole run ends that.
    const BACKEND_PATIENCE: Duration = Duration::from_secs(90);

    /// What the fake backend has done, and what it should do next.
    #[derive(Default)]
    struct Record {
        live_caches: AtomicUsize,
        most_live_caches: AtomicUsize,
        builds_in_flight: AtomicUsize,
        most_builds_in_flight: AtomicUsize,
        vms_created: AtomicUsize,
        live_vms: AtomicUsize,
        fail_builds: AtomicBool,
        fail_vms: AtomicBool,
        fail_hashes: AtomicBool,
        panic_in_builds: AtomicBool,
        build_millis: AtomicU64,

        /// When set, the next build stops inside the backend until the test
        /// lets it go on.
        build_gate: Mutex<Option<Gate>>,

        /// The same for the next machine that is made.
        vm_gate: Mutex<Option<Gate>>,

        /// When set, every hash waits inside the backend until as many
        /// hashes as the meeting counts are there with it.
        hash_gate: Mutex<Option<Arc<Meeting>>>,
    }

    /// The backend's ends of the two channels of a [`GatedCall`].
    struct Gate {
        entered: mpsc::Sender<Vec<u8>>,
        release: mpsc::Receiver<()>,
    }

    impl Gate {
        /// Says which key the call is for and waits for the word to go on.
        /// Panics when the word does not come: see [`BACKEND_PATIENCE`].
        fn hold(self, key: &[u8]) {
            self.entered.send(key.to_vec()).expect("the test listens");
            self.release
                .recv_timeout(BACKEND_PATIENCE)
                .expect("the test lets the call go on");
        }
    }

    /// The test's ends: the key of the call that has stopped inside the
    /// backend, and the word that lets it go on. Dropping this makes the
    /// call panic, so that a test that fails while a call waits does not
    /// hang.
    struct GatedCall {
        entered: mpsc::Receiver<Vec<u8>>,
        release: mpsc::Sender<()>,
    }

    impl GatedCall {
        /// The key of the call that has stopped at the gate.
        fn entered(&self) -> Vec<u8> {
            self.entered
                .recv_timeout(TEST_PATIENCE)
                .expect("a call reaches the gate")
        }

        fn release(&self) {
            self.release.send(()).expect("the call still waits");
        }
    }

    /// Hashes wait here until as many of them as `parties` are inside the
    /// backend together. A `Barrier` that gives up after a while.
    struct Meeting {
        parties: usize,
        arrived: Mutex<usize>,
        all_here: Condvar,
    }

    impl Meeting {
        fn new(parties: usize) -> Self {
            Self {
                parties,
                arrived: Mutex::new(0),
                all_here: Condvar::new(),
            }
        }

        /// Whether all parties came before [`BACKEND_PATIENCE`] ran out.
        fn wait(&self) -> bool {
            let mut arrived = lock(&self.arrived);
            *arrived += 1;
            if *arrived >= self.parties {
                self.all_here.notify_all();
                return true;
            }
            let (arrived, _) = self
                .all_here
                .wait_timeout_while(arrived, BACKEND_PATIENCE, |arrived| *arrived < self.parties)
                .unwrap_or_else(PoisonError::into_inner);

            *arrived >= self.parties
        }
    }

    struct FakeCache {
        key: Vec<u8>,
        record: Arc<Record>,
    }

    impl Drop for FakeCache {
        fn drop(&mut self) {
            self.record.live_caches.fetch_sub(1, Ordering::SeqCst);
        }
    }

    struct FakeVm {
        cache: Arc<FakeCache>,
    }

    impl Drop for FakeVm {
        fn drop(&mut self) {
            self.cache.record.live_vms.fetch_sub(1, Ordering::SeqCst);
        }
    }

    struct FakeBackend(Arc<Record>);

    impl Backend for FakeBackend {
        type Cache = FakeCache;
        type Vm = FakeVm;

        fn build_cache(&self, key: &[u8]) -> Result<FakeCache, EngineError> {
            let record = &self.0;
            let in_flight = record.builds_in_flight.fetch_add(1, Ordering::SeqCst) + 1;
            record
                .most_builds_in_flight
                .fetch_max(in_flight, Ordering::SeqCst);

            // A gate holds one build; it is taken out first, so that nothing
            // is locked while the build waits.
            let gate = lock(&record.build_gate).take();
            if let Some(gate) = gate {
                gate.hold(key);
            }
            thread::sleep(Duration::from_millis(
                record.build_millis.load(Ordering::SeqCst),
            ));
            record.builds_in_flight.fetch_sub(1, Ordering::SeqCst);
            assert!(
                !record.panic_in_builds.load(Ordering::SeqCst),
                "the fake backend panics, as the test asked"
            );
            if record.fail_builds.load(Ordering::SeqCst) {
                return Err(EngineError("no memory for a cache".to_string()));
            }

            let live = record.live_caches.fetch_add(1, Ordering::SeqCst) + 1;
            record.most_live_caches.fetch_max(live, Ordering::SeqCst);
            Ok(FakeCache {
                key: key.to_vec(),
                record: Arc::clone(record),
            })
        }

        fn create_vm(&self, cache: &Arc<FakeCache>) -> Result<FakeVm, EngineError> {
            let gate = lock(&self.0.vm_gate).take();
            if let Some(gate) = gate {
                gate.hold(&cache.key);
            }
            if self.0.fail_vms.load(Ordering::SeqCst) {
                return Err(EngineError("no memory for a machine".to_string()));
            }
            self.0.vms_created.fetch_add(1, Ordering::SeqCst);
            self.0.live_vms.fetch_add(1, Ordering::SeqCst);
            Ok(FakeVm {
                cache: Arc::clone(cache),
            })
        }

        fn hash(&self, vm: &mut FakeVm, input: &[u8]) -> Result<Output, EngineError> {
            let gate = lock(&self.0.hash_gate).clone();
            if let Some(meeting) = gate {
                if !meeting.wait() {
                    return Err(EngineError("the other hashes never came".to_string()));
                }
            }
            if self.0.fail_hashes.load(Ordering::SeqCst) {
                return Err(EngineError("the machine broke".to_string()));
            }
            Ok(fake_hash(&vm.cache.key, input))
        }
    }

    /// Tells keys and inputs apart, which is all these tests need.
    fn fake_hash(key: &[u8], input: &[u8]) -> Output {
        let mut output = [0u8; 32];
        for (i, byte) in key.iter().enumerate() {
            output[i % 16] ^= byte.rotate_left(i as u32 % 8);
        }
        for (i, byte) in input.iter().enumerate() {
            output[16 + i % 16] ^= byte.rotate_left(i as u32 % 8);
        }
        output
    }

    fn manager() -> (CacheManager<FakeBackend>, Arc<Record>) {
        let record = Arc::new(Record::default());
        (CacheManager::new(FakeBackend(Arc::clone(&record))), record)
    }

    fn gate() -> (Gate, GatedCall) {
        let (entered, has_entered) = mpsc::channel();
        let (release, released) = mpsc::channel();
        (
            Gate {
                entered,
                release: released,
            },
            GatedCall {
                entered: has_entered,
                release,
            },
        )
    }

    /// The next build stops inside the backend, says which key it is for,
    /// and goes on when the test sends the word.
    fn gate_next_build(record: &Record) -> GatedCall {
        let (gate, call) = gate();
        *lock(&record.build_gate) = Some(gate);

        call
    }

    /// The same for the next machine that is made.
    fn gate_next_vm(record: &Record) -> GatedCall {
        let (gate, call) = gate();
        *lock(&record.vm_gate) = Some(gate);

        call
    }

    /// The keys of the pinned and of the floating cache.
    fn resident_keys(manager: &CacheManager<FakeBackend>) -> (Option<Vec<u8>>, Option<Vec<u8>>) {
        let slots = lock(&manager.slots);
        (
            slots.pinned.as_ref().map(|slot| slot.key.clone()),
            slots.floating.as_ref().map(|slot| slot.key.clone()),
        )
    }

    fn idle_vms(manager: &CacheManager<FakeBackend>, key: &[u8]) -> usize {
        lock(&manager.resident(key).unwrap().idle_vms).len()
    }

    /// Waits until the manager has counted this many builds.
    fn wait_for_builds(manager: &CacheManager<FakeBackend>, builds: u64) {
        let deadline = Instant::now() + TEST_PATIENCE;
        while manager.num_builds() < builds {
            assert!(Instant::now() < deadline, "the build does not end");
            thread::sleep(Duration::from_millis(1));
        }
    }

    const A: &[u8] = b"key a";
    const B: &[u8] = b"key b";
    const C: &[u8] = b"key c";
    const D: &[u8] = b"key d";

    #[test]
    fn hash_is_the_backends_hash_under_the_right_key() {
        let (manager, _) = manager();
        manager.pin(A);

        // The last three are keys of their own, although a resident key
        // begins with two of them and the third begins with a resident key.
        let keys: [&[u8]; 9] = [A, B, A, C, B, A, b"key", b"", b"key a and more"];
        for key in keys {
            for input in [b"one".as_slice(), b"two"] {
                assert_eq!(fake_hash(key, input), manager.hash(key, input).unwrap());
            }
        }
    }

    #[test]
    fn one_build_serves_every_hash_of_a_resident_key() {
        let (manager, record) = manager();
        for _ in 0..10 {
            manager.hash(A, b"input").unwrap();
        }
        assert_eq!(1, manager.num_builds());
        assert_eq!(1, record.live_caches.load(Ordering::SeqCst));
    }

    #[test]
    fn without_a_pin_one_cache_at_a_time_is_kept() {
        let (manager, record) = manager();
        for key in [A, B, A] {
            manager.hash(key, b"input").unwrap();
        }
        assert_eq!(3, manager.num_builds());
        assert_eq!((None, Some(A.to_vec())), resident_keys(&manager));
        assert_eq!(1, record.most_live_caches.load(Ordering::SeqCst));
    }

    #[test]
    fn pinning_builds_nothing() {
        let (manager, record) = manager();
        manager.pin(A);
        manager.pin(B);
        assert_eq!(0, manager.num_builds());
        assert_eq!(0, record.live_caches.load(Ordering::SeqCst));
        assert_eq!((None, None), resident_keys(&manager));
    }

    #[test]
    fn pinned_cache_survives_requests_for_other_keys() {
        let (manager, record) = manager();
        manager.pin(A);
        manager.hash(A, b"input").unwrap();
        for _ in 0..3 {
            for key in [B, C, D] {
                manager.hash(key, b"input").unwrap();
                assert_eq!(Some(A.to_vec()), resident_keys(&manager).0);
            }
        }
        assert_eq!(10, manager.num_builds());

        manager.hash(A, b"input").unwrap();
        assert_eq!(
            10,
            manager.num_builds(),
            "the pinned cache was never evicted"
        );
        assert_eq!(2, record.most_live_caches.load(Ordering::SeqCst));
    }

    #[test]
    fn moving_the_pin_keeps_both_sides_of_a_key_change() {
        let (manager, record) = manager();
        manager.pin(A);
        manager.hash(A, b"input").unwrap();
        manager.hash(B, b"input").unwrap();
        assert_eq!(2, manager.num_builds());

        // The floating cache is promoted, the pinned one floats.
        manager.pin(B);
        assert_eq!(
            (Some(B.to_vec()), Some(A.to_vec())),
            resident_keys(&manager)
        );
        manager.hash(A, b"input").unwrap();
        manager.hash(B, b"input").unwrap();
        assert_eq!(2, manager.num_builds());

        // A pin on a key that is not in memory: the old pinned cache floats
        // and the new one is built when it is needed.
        manager.pin(C);
        assert_eq!((None, Some(B.to_vec())), resident_keys(&manager));
        manager.hash(B, b"input").unwrap();
        assert_eq!(2, manager.num_builds());
        manager.hash(C, b"input").unwrap();
        assert_eq!(3, manager.num_builds());
        assert_eq!(
            (Some(C.to_vec()), Some(B.to_vec())),
            resident_keys(&manager)
        );

        // Pinning the same key again changes nothing.
        manager.pin(C);
        assert_eq!(
            (Some(C.to_vec()), Some(B.to_vec())),
            resident_keys(&manager)
        );
        assert_eq!(2, record.most_live_caches.load(Ordering::SeqCst));
    }

    #[test]
    fn one_build_at_a_time_and_one_build_per_key() {
        let (manager, record) = manager();
        record.build_millis.store(20, Ordering::SeqCst);

        // Many threads, one key: one build.
        thread::scope(|scope| {
            for _ in 0..8 {
                scope.spawn(|| manager.hash(A, b"input").unwrap());
            }
        });
        assert_eq!(1, manager.num_builds());

        // Many threads, many keys: the builds never overlap, and the pinned
        // cache is the same one afterwards.
        manager.pin(A);
        let pinned_before = manager.resident(A).unwrap();
        thread::scope(|scope| {
            for key in [B, C, D, B, C, D, A, A] {
                let manager = &manager;
                scope.spawn(move || {
                    assert_eq!(
                        fake_hash(key, b"input"),
                        manager.hash(key, b"input").unwrap()
                    );
                });
            }
        });
        assert_eq!(1, record.most_builds_in_flight.load(Ordering::SeqCst));
        assert_eq!(Some(A.to_vec()), resident_keys(&manager).0);
        assert!(
            Arc::ptr_eq(&pinned_before, &manager.resident(A).unwrap()),
            "the pinned cache was evicted and built again"
        );
        assert!(
            (4..=7).contains(&manager.num_builds()),
            "one build of the pinned key, then three to six of the others"
        );
        drop(pinned_before);

        // Nothing holds an evicted cache once the threads are done.
        assert!(record.live_caches.load(Ordering::SeqCst) <= 2);
    }

    #[test]
    fn turn_to_build_lasts_until_the_new_cache_is_in_its_slot() {
        let (manager, record) = manager();

        thread::scope(|scope| {
            let build = gate_next_build(&record);
            scope.spawn(|| manager.hash(A, b"input").unwrap());
            assert_eq!(A, build.entered());

            // With the slots held here, the request can end its build but
            // cannot put the cache in its slot. Its turn must last until it
            // has: a request that waits would otherwise build the same key
            // a second time, or a third cache, in between. The pause is for
            // a manager that ends the turn right after the build; a right
            // one passes without it.
            let slots = lock(&manager.slots);
            build.release();
            wait_for_builds(&manager, 1);
            thread::sleep(Duration::from_millis(100));
            let turn_goes_on = matches!(manager.building.try_lock(), Err(TryLockError::WouldBlock));
            drop(slots);
            assert!(turn_goes_on, "the cache was not in its slot yet");
        });
        assert_eq!((None, Some(A.to_vec())), resident_keys(&manager));
        assert_eq!(1, manager.num_builds());
    }

    #[test]
    fn hash_under_a_resident_key_does_not_wait_for_another_keys_build() {
        let (manager, record) = manager();
        manager.pin(A);
        manager.hash(A, b"input").unwrap();

        thread::scope(|scope| {
            let manager = &manager;
            let build = gate_next_build(&record);
            scope.spawn(move || manager.hash(B, b"input").unwrap());
            assert_eq!(B, build.entered());

            // The build of B is stopped inside the backend: a hash under A
            // must answer now, not after it.
            let (answer, answered) = mpsc::channel();
            scope.spawn(move || answer.send(manager.hash(A, b"input")).unwrap());
            let during_the_build = answered.recv_timeout(TEST_PATIENCE);
            build.release();
            assert_eq!(Ok(Ok(fake_hash(A, b"input"))), during_the_build);
        });
        assert_eq!(
            (Some(A.to_vec()), Some(B.to_vec())),
            resident_keys(&manager)
        );
        assert_eq!(2, manager.num_builds());
    }

    #[test]
    fn pin_that_moves_onto_the_key_being_built_keeps_the_new_cache_pinned() {
        let (manager, record) = manager();
        manager.pin(A);
        manager.hash(A, b"input").unwrap();

        thread::scope(|scope| {
            let build = gate_next_build(&record);
            scope.spawn(|| manager.hash(B, b"input").unwrap());
            assert_eq!(B, build.entered());
            manager.pin(B);
            build.release();
        });
        assert_eq!(
            (Some(B.to_vec()), Some(A.to_vec())),
            resident_keys(&manager)
        );
        assert_eq!(2, manager.num_builds());

        // The cache whose build began under the old pin is the pinned one: a
        // request for another key replaces the floating cache, not this one.
        manager.hash(C, b"input").unwrap();
        assert_eq!(
            (Some(B.to_vec()), Some(C.to_vec())),
            resident_keys(&manager)
        );
        assert_eq!(3, manager.num_builds());
    }

    #[test]
    fn pin_that_moves_off_the_key_being_built_lets_the_new_cache_float() {
        let (manager, record) = manager();
        manager.pin(A);

        thread::scope(|scope| {
            let build = gate_next_build(&record);
            scope.spawn(|| manager.hash(A, b"input").unwrap());
            assert_eq!(A, build.entered());
            manager.pin(B);
            build.release();
        });
        assert_eq!((None, Some(A.to_vec())), resident_keys(&manager));

        manager.hash(B, b"input").unwrap();
        assert_eq!(
            (Some(B.to_vec()), Some(A.to_vec())),
            resident_keys(&manager)
        );
        assert_eq!(2, manager.num_builds());
    }

    #[test]
    fn pin_that_moves_onto_a_key_that_waits_for_its_build_keeps_the_floating_cache() {
        let (manager, record) = manager();
        manager.pin(A);
        manager.hash(A, b"input").unwrap();

        thread::scope(|scope| {
            let manager = &manager;
            let build_of_b = gate_next_build(&record);
            scope.spawn(move || manager.hash(B, b"input").unwrap());
            assert_eq!(B, build_of_b.entered());

            // A request for C waits for its turn, and the pin moves onto C
            // before the turn comes. Which cache the build of C replaces is
            // decided by the pin at its turn, not by the pin as it was when
            // the request arrived (the pause is for that arrival; a right
            // manager passes however slow the request is).
            scope.spawn(move || manager.hash(C, b"input").unwrap());
            thread::sleep(Duration::from_millis(200));
            manager.pin(C);
            build_of_b.release();
        });

        // The cache of B was built for the floating slot and stays there:
        // the build of C is the build of the pinned key.
        assert_eq!(
            (Some(C.to_vec()), Some(B.to_vec())),
            resident_keys(&manager)
        );
        assert_eq!(3, manager.num_builds());
        assert_eq!(2, record.live_caches.load(Ordering::SeqCst));
    }

    #[test]
    fn pin_that_moves_off_a_key_that_waits_for_its_build_lets_go_of_the_floating_cache() {
        let (manager, record) = manager();
        manager.pin(A);
        manager.hash(B, b"input").unwrap();
        assert_eq!((None, Some(B.to_vec())), resident_keys(&manager));

        thread::scope(|scope| {
            let manager = &manager;
            let build_of_a = gate_next_build(&record);
            let hash_of_a = scope.spawn(move || manager.hash(A, b"input").unwrap());
            assert_eq!(A, build_of_a.entered());

            // The other way round: a request for C waits for its turn while
            // C is the pinned key, and the pin moves off C before the turn
            // comes, onto B, whose cache becomes the pinned one. The build
            // of C is then no build of the pinned key, whatever it was when
            // the request arrived (the pause is for that arrival; a right
            // manager passes however slow the request is).
            manager.pin(C);
            scope.spawn(move || manager.hash(C, b"input").unwrap());
            thread::sleep(Duration::from_millis(200));
            manager.pin(B);

            let build_of_c = gate_next_build(&record);
            build_of_a.release();
            assert_eq!(C, build_of_c.entered());
            let as_the_build_of_c_begins = resident_keys(manager);
            hash_of_a.join().unwrap();
            let live_caches = record.live_caches.load(Ordering::SeqCst);
            build_of_c.release();

            // The cache of A was placed in the floating slot and is gone
            // before the build of C began: the pinned cache and the one
            // being built, never three.
            assert_eq!((Some(B.to_vec()), None), as_the_build_of_c_begins);
            assert_eq!(1, live_caches);
        });
        assert_eq!(
            (Some(B.to_vec()), Some(C.to_vec())),
            resident_keys(&manager)
        );
        assert_eq!(3, manager.num_builds());
        assert_eq!(2, record.most_live_caches.load(Ordering::SeqCst));
    }

    #[test]
    fn cache_that_starts_to_float_during_a_build_gives_way_to_the_new_one() {
        let (manager, record) = manager();
        manager.pin(A);
        manager.hash(A, b"input").unwrap();

        thread::scope(|scope| {
            let build = gate_next_build(&record);
            scope.spawn(|| manager.hash(B, b"input").unwrap());
            assert_eq!(B, build.entered());
            manager.pin(C);
            assert_eq!((None, Some(A.to_vec())), resident_keys(&manager));
            build.release();
        });
        assert_eq!((None, Some(B.to_vec())), resident_keys(&manager));
        assert_eq!(2, manager.num_builds());
        assert_eq!(
            1,
            record.live_caches.load(Ordering::SeqCst),
            "the cache that floated is gone"
        );
    }

    #[test]
    fn floating_cache_stays_while_the_request_that_replaces_it_waits_for_its_turn() {
        let (manager, record) = manager();
        manager.pin(A);
        manager.hash(B, b"input").unwrap();
        assert_eq!((None, Some(B.to_vec())), resident_keys(&manager));

        thread::scope(|scope| {
            let manager = &manager;

            // The build of the pinned key keeps the floating cache.
            let build_of_a = gate_next_build(&record);
            scope.spawn(move || manager.hash(A, b"input").unwrap());
            assert_eq!(A, build_of_a.entered());

            // A request for C now waits for its turn to build, and the cache
            // of B, which it will replace, must stay until then. Nothing
            // tells the test that the request has begun to wait, hence the
            // pause: with a right manager the test never fails, and a
            // manager that lets go of the floating cache as soon as the
            // request arrives fails it unless the request is slower than
            // the pause.
            scope.spawn(move || manager.hash(C, b"input").unwrap());
            thread::sleep(Duration::from_millis(200));
            let while_c_waits = resident_keys(manager);

            build_of_a.release();
            assert_eq!((None, Some(B.to_vec())), while_c_waits);
        });
        assert_eq!(
            (Some(A.to_vec()), Some(C.to_vec())),
            resident_keys(&manager)
        );
        assert_eq!(3, manager.num_builds());
        assert_eq!(2, record.most_live_caches.load(Ordering::SeqCst));
    }

    #[test]
    fn floating_cache_is_gone_when_the_build_that_replaces_it_begins() {
        let (manager, record) = manager();
        manager.pin(A);
        manager.hash(A, b"input").unwrap();

        thread::scope(|scope| {
            let manager = &manager;
            let build_of_b = gate_next_build(&record);
            let hash_of_b = scope.spawn(move || manager.hash(B, b"input").unwrap());
            assert_eq!(B, build_of_b.entered());

            // A request for C now waits for its turn to build, behind the
            // build of B. Nothing tells the test that it has begun to wait,
            // hence the pause; what follows holds whether or not the request
            // is there by then.
            scope.spawn(move || manager.hash(C, b"input").unwrap());
            thread::sleep(Duration::from_millis(200));

            let build_of_c = gate_next_build(&record);
            build_of_b.release();
            assert_eq!(C, build_of_c.entered());

            // The cache of B was resident for a moment and is gone before
            // the build of C began: the pinned cache and the one being
            // built, never three.
            assert_eq!((Some(A.to_vec()), None), resident_keys(&manager));
            hash_of_b.join().unwrap();
            assert_eq!(1, record.live_caches.load(Ordering::SeqCst));
            build_of_c.release();
        });
        assert_eq!(
            (Some(A.to_vec()), Some(C.to_vec())),
            resident_keys(&manager)
        );
        assert_eq!(3, manager.num_builds());
        assert_eq!(2, record.most_live_caches.load(Ordering::SeqCst));
    }

    #[test]
    fn pin_of_a_key_without_a_cache_leaves_the_floating_cache() {
        let (manager, _record) = manager();
        manager.hash(B, b"input").unwrap();

        // Nothing was pinned.
        manager.pin(A);
        assert_eq!((None, Some(B.to_vec())), resident_keys(&manager));
        manager.hash(B, b"input").unwrap();
        assert_eq!(1, manager.num_builds());

        // A key was pinned, and no cache was ever built for it.
        manager.pin(C);
        assert_eq!((None, Some(B.to_vec())), resident_keys(&manager));
        manager.hash(B, b"input").unwrap();
        assert_eq!(1, manager.num_builds());
    }

    #[test]
    fn backend_that_panics_during_a_build_does_not_stop_later_requests() {
        let (manager, record) = manager();
        manager.pin(A);
        manager.hash(A, b"input").unwrap();

        // The build lock is held when the backend panics.
        record.panic_in_builds.store(true, Ordering::SeqCst);
        let outcome = thread::scope(|scope| scope.spawn(|| manager.hash(B, b"input")).join());
        assert!(outcome.is_err(), "the fake backend was told to panic");
        record.panic_in_builds.store(false, Ordering::SeqCst);

        assert_eq!(fake_hash(B, b"input"), manager.hash(B, b"input").unwrap());
        assert_eq!(fake_hash(C, b"input"), manager.hash(C, b"input").unwrap());
        assert_eq!(fake_hash(A, b"input"), manager.hash(A, b"input").unwrap());
        assert_eq!(
            (Some(A.to_vec()), Some(C.to_vec())),
            resident_keys(&manager)
        );
        assert_eq!(3, manager.num_builds());
    }

    #[test]
    fn failed_build_is_an_error_and_the_next_request_builds_again() {
        let (manager, record) = manager();
        manager.pin(A);
        record.fail_builds.store(true, Ordering::SeqCst);
        assert!(manager.hash(A, b"input").is_err());
        assert!(manager.hash(B, b"input").is_err());
        assert_eq!(0, manager.num_builds());
        assert_eq!((None, None), resident_keys(&manager));

        record.fail_builds.store(false, Ordering::SeqCst);
        manager.hash(A, b"input").unwrap();
        manager.hash(B, b"input").unwrap();
        assert_eq!(2, manager.num_builds());
        assert_eq!(
            (Some(A.to_vec()), Some(B.to_vec())),
            resident_keys(&manager)
        );
    }

    #[test]
    fn failed_build_leaves_the_pinned_cache_and_has_let_go_of_the_floating_one() {
        let (manager, record) = manager();
        manager.pin(A);
        manager.hash(A, b"input").unwrap();
        manager.hash(B, b"input").unwrap();
        assert_eq!(
            (Some(A.to_vec()), Some(B.to_vec())),
            resident_keys(&manager)
        );

        record.fail_builds.store(true, Ordering::SeqCst);
        assert!(manager.hash(C, b"input").is_err());
        assert_eq!((Some(A.to_vec()), None), resident_keys(&manager));
        manager.hash(A, b"input").unwrap();
        assert_eq!(2, manager.num_builds());
    }

    #[test]
    fn failed_build_of_the_pinned_key_leaves_the_floating_cache() {
        let (manager, record) = manager();
        manager.pin(A);
        manager.hash(B, b"input").unwrap();

        record.fail_builds.store(true, Ordering::SeqCst);
        assert!(manager.hash(A, b"input").is_err());
        assert_eq!((None, Some(B.to_vec())), resident_keys(&manager));
        manager.hash(B, b"input").unwrap();
        assert_eq!(1, manager.num_builds());
    }

    #[test]
    fn virtual_machines_are_reused_and_capped() {
        let (manager, record) = manager();
        for _ in 0..5 {
            manager.hash(A, b"input").unwrap();
        }
        assert_eq!(1, record.vms_created.load(Ordering::SeqCst));
        assert_eq!(1, idle_vms(&manager, A));

        // More hashes at once than the pool keeps: each waits inside the
        // backend until all of them hold a machine.
        let at_once = MAX_IDLE_VMS + 3;
        *lock(&record.hash_gate) = Some(Arc::new(Meeting::new(at_once)));
        thread::scope(|scope| {
            for _ in 0..at_once {
                scope.spawn(|| manager.hash(A, b"input").unwrap());
            }
        });
        assert_eq!(
            at_once,
            record.vms_created.load(Ordering::SeqCst),
            "one machine was idle, the others were made"
        );
        assert_eq!(MAX_IDLE_VMS, idle_vms(&manager, A));
        assert_eq!(
            MAX_IDLE_VMS,
            record.live_vms.load(Ordering::SeqCst),
            "machines beyond the cap are dropped"
        );
    }

    #[test]
    fn machine_that_is_being_made_holds_up_no_other_request() {
        let (manager, record) = manager();
        manager.pin(A);
        drop(manager.cache(A).unwrap());

        thread::scope(|scope| {
            let manager = &manager;
            let making = gate_next_vm(&record);
            scope.spawn(move || manager.hash(A, b"input").unwrap());
            assert_eq!(A, making.entered());

            // One request is stopped inside the backend while its machine
            // is made. A hash under the same key makes a machine of its
            // own, and the idle machines can be released: neither waits.
            let (done, is_done) = mpsc::channel();
            let also_done = done.clone();
            scope.spawn(move || done.send(manager.hash(A, b"input")).unwrap());
            let hash_meanwhile = is_done.recv_timeout(TEST_PATIENCE);
            scope.spawn(move || {
                manager.release_idle();
                also_done.send(Ok(fake_hash(A, b"released"))).unwrap();
            });
            let release_meanwhile = is_done.recv_timeout(TEST_PATIENCE);

            making.release();
            assert_eq!(Ok(Ok(fake_hash(A, b"input"))), hash_meanwhile);
            assert_eq!(Ok(Ok(fake_hash(A, b"released"))), release_meanwhile);
        });
        assert_eq!(2, record.vms_created.load(Ordering::SeqCst));
        assert_eq!(1, manager.num_builds());
    }

    #[test]
    fn machine_that_cannot_be_made_is_an_error_and_the_cache_stays() {
        let (manager, record) = manager();
        record.fail_vms.store(true, Ordering::SeqCst);
        assert!(manager.hash(A, b"input").is_err());
        assert_eq!((None, Some(A.to_vec())), resident_keys(&manager));
        assert_eq!(0, idle_vms(&manager, A));
        assert_eq!(0, record.live_vms.load(Ordering::SeqCst));

        record.fail_vms.store(false, Ordering::SeqCst);
        manager.hash(A, b"input").unwrap();
        assert_eq!(1, manager.num_builds(), "the cache is not rebuilt");
        assert_eq!(1, record.vms_created.load(Ordering::SeqCst));
        assert_eq!(1, idle_vms(&manager, A));
    }

    #[test]
    fn machine_whose_hash_failed_is_dropped() {
        let (manager, record) = manager();
        manager.hash(A, b"input").unwrap();
        assert_eq!(1, idle_vms(&manager, A));

        record.fail_hashes.store(true, Ordering::SeqCst);
        assert!(manager.hash(A, b"input").is_err());
        assert_eq!(0, idle_vms(&manager, A));
        assert_eq!(0, record.live_vms.load(Ordering::SeqCst));

        record.fail_hashes.store(false, Ordering::SeqCst);
        manager.hash(A, b"input").unwrap();
        assert_eq!(2, record.vms_created.load(Ordering::SeqCst));
        assert_eq!(1, manager.num_builds(), "the cache is not rebuilt");
    }

    #[test]
    fn release_idle_keeps_only_the_pinned_cache() {
        let (manager, record) = manager();
        manager.pin(A);
        manager.hash(A, b"input").unwrap();
        manager.hash(B, b"input").unwrap();
        assert_eq!(2, record.live_caches.load(Ordering::SeqCst));
        assert_eq!(2, record.live_vms.load(Ordering::SeqCst));

        manager.release_idle();
        assert_eq!((Some(A.to_vec()), None), resident_keys(&manager));
        assert_eq!(1, record.live_caches.load(Ordering::SeqCst));
        assert_eq!(0, record.live_vms.load(Ordering::SeqCst));

        manager.hash(A, b"input").unwrap();
        assert_eq!(2, manager.num_builds(), "the pinned cache is kept");
    }

    #[test]
    fn release_idle_leaves_the_pin_where_it_was() {
        let (manager, _record) = manager();
        manager.pin(A);
        manager.hash(A, b"input").unwrap();
        manager.release_idle();

        // The node names the same key again with every block of the epoch.
        // The cache of A must still be the pinned one then, which requests
        // for other keys do not evict.
        manager.hash(B, b"input").unwrap();
        manager.pin(A);
        manager.hash(C, b"input").unwrap();
        assert_eq!(
            (Some(A.to_vec()), Some(C.to_vec())),
            resident_keys(&manager)
        );
        assert_eq!(3, manager.num_builds());
    }

    #[test]
    fn release_idle_leaves_the_pin_of_a_key_whose_cache_is_not_built() {
        let (manager, record) = manager();
        manager.pin(A);
        record.fail_builds.store(true, Ordering::SeqCst);
        assert!(manager.hash(A, b"input").is_err());
        assert_eq!((None, None), resident_keys(&manager));

        // What `release_idle` is for: one more attempt after a failure. The
        // cache of that attempt is the pinned one, which requests for other
        // keys do not evict.
        manager.release_idle();
        record.fail_builds.store(false, Ordering::SeqCst);
        manager.hash(A, b"input").unwrap();
        manager.hash(B, b"input").unwrap();
        manager.hash(C, b"input").unwrap();
        assert_eq!(
            (Some(A.to_vec()), Some(C.to_vec())),
            resident_keys(&manager)
        );
        assert_eq!(3, manager.num_builds());
    }

    #[test]
    fn cache_handle_outlives_the_eviction_of_its_slot() {
        let (manager, record) = manager();
        let held = manager.cache(A).unwrap();
        assert_eq!(A, held.key);

        // The handle is the resident cache, the one that hashes use, and not
        // a cache of the caller's own.
        assert_eq!(1, manager.num_builds());
        assert_eq!((None, Some(A.to_vec())), resident_keys(&manager));
        manager.hash(A, b"input").unwrap();
        assert_eq!(1, manager.num_builds());
        assert!(Arc::ptr_eq(&held, &manager.cache(A).unwrap()));

        manager.hash(B, b"input").unwrap();
        assert_eq!((None, Some(B.to_vec())), resident_keys(&manager));
        assert_eq!(2, record.live_caches.load(Ordering::SeqCst));

        // The holder can still make machines on its cache.
        let mut vm = manager.backend().create_vm(&held).unwrap();
        assert_eq!(
            fake_hash(A, b"input"),
            manager.backend().hash(&mut vm, b"input").unwrap()
        );

        drop(vm);
        drop(held);
        assert_eq!(1, record.live_caches.load(Ordering::SeqCst));
    }
}
