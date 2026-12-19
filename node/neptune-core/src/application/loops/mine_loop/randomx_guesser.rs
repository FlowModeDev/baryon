//! Guessing on the networks whose proof of work is RandomX. Added by the
//! Baryon project, 2026.
//!
//! Light mode only: the threads share the cache of the block's key, which the
//! engine of the process holds, and each owns one RandomX machine for the
//! round. A thread looks for a cancellation before every hash. Only the
//! nonce of the pow field changes; the lustration status and the version
//! that the composer put there stay. The rule and the reasons are in the
//! project's `docs/design/randomx.md` (D9).

use std::sync::atomic::AtomicBool;
use std::sync::atomic::AtomicU64;
use std::sync::atomic::Ordering;
use std::time::Duration;
use std::time::Instant;

use futures::channel::oneshot;
use neptune_consensus::block::block_header::BlockHeader;
use neptune_consensus::block::block_header::BlockHeaderWithBlockHashWitness;
use neptune_consensus::block::block_header::BlockPow;
use neptune_consensus::block::block_header::HeaderToBlockHashWitness;
use neptune_consensus::block::randomx_pow;
use neptune_consensus::block::Block;
use neptune_primitives::network::Network;
use rand::rngs::StdRng;
use rand::RngExt;
use rand::SeedableRng;
use tasm_lib::triton_vm::prelude::BFieldElement;
use tasm_lib::twenty_first::tip5::digest::Digest;
use tracing::*;

use crate::application::loops::channel::NewBlockFound;

/// How long a round waits after an engine failure before it returns, so that
/// the mining loop, which starts the next round at once, does not ask for
/// the memory of a cache again and again.
const PAUSE_AFTER_ENGINE_FAILURE: Duration = Duration::from_secs(10);

/// What one round of guessing shares between its threads.
struct Round<'a> {
    network: Network,
    header: BlockHeader,
    witness: HeaderToBlockHashWitness,
    rng_seed: Option<u64>,
    sender: &'a oneshot::Sender<NewBlockFound>,

    /// Set when a thread has found work, failed, or seen the cancellation.
    over: AtomicBool,

    /// Set when the engine failed.
    failed: AtomicBool,

    num_hashes: AtomicU64,
}

/// Searches, on this many threads, for a nonce that gives the block valid
/// RandomX work at the difficulty of its header, and sends the block when
/// one is found. Returns without a block when the receiver is gone or the
/// engine fails.
///
/// With a seed the search runs on one thread, so that the block it finds
/// depends on the seed alone, as upstream's search promises.
pub(super) fn guess(
    network: Network,
    mut block: Block,
    sender: oneshot::Sender<NewBlockFound>,
    num_threads: usize,
    rng_seed: Option<u64>,
    guess_rate: &AtomicU64,
) {
    let height = block.header().height;
    let num_threads = if rng_seed.is_some() {
        1
    } else {
        num_threads.max(1)
    };

    // The first machine, made here, puts the cache of the key in place
    // before the other threads ask for it, and a failure is met once.
    let first_guesser = match randomx_pow::Guesser::new(network, height) {
        Ok(guesser) => guesser,
        Err(error) => {
            error!("RandomX gave no machine for guessing: {error}");
            pause_after_engine_failure(&sender);
            return;
        }
    };

    let round = Round {
        network,
        header: *block.header(),
        witness: (&block).into(),
        rng_seed,
        sender: &sender,
        over: AtomicBool::new(false),
        failed: AtomicBool::new(false),
        num_hashes: AtomicU64::new(0),
    };
    let started = Instant::now();
    let found = std::thread::scope(|scope| {
        let mut first_guesser = Some(first_guesser);
        let searches: Vec<_> = (0..num_threads)
            .map(|thread| {
                let round = &round;
                let guesser = first_guesser.take();
                scope.spawn(move || round.search(thread as u64, guesser))
            })
            .collect();
        let mut found = None;
        for search in searches {
            let result = search.join().expect("a guessing thread does not panic");
            found = found.or(result);
        }
        found
    });

    let seconds = started.elapsed().as_secs_f64();
    let num_hashes = round.num_hashes.load(Ordering::Relaxed);
    let rate = if seconds > 0.0 {
        num_hashes as f64 / seconds
    } else {
        0.0
    };
    guess_rate.store(rate.round() as u64, Ordering::Relaxed);
    info!("Guessed at {rate:.1} RandomX hashes per second on {num_threads} threads");

    let Some(pow) = found else {
        if round.failed.load(Ordering::Relaxed) {
            pause_after_engine_failure(&sender);
        }
        debug!("Stopping guessing task");
        return;
    };
    block.set_header_pow(pow);

    let header = block.header();
    info!(
        "Found valid RandomX work: height {}, digest {:x}, difficulty {}, after {num_hashes} \
         hashes in {seconds:.0} s",
        header.height,
        block.hash(),
        header.difficulty,
    );
    sender
        .send(NewBlockFound {
            block: Box::new(block),
        })
        .unwrap_or_else(|_| warn!("Receiver in mining loop closed prematurely"));
}

/// Waits [`PAUSE_AFTER_ENGINE_FAILURE`], or less if nobody waits for the
/// block any more: a node that shuts down does not wait for the pause.
fn pause_after_engine_failure(sender: &oneshot::Sender<NewBlockFound>) {
    let until = Instant::now() + PAUSE_AFTER_ENGINE_FAILURE;
    while Instant::now() < until && !sender.is_canceled() {
        std::thread::sleep(Duration::from_millis(100));
    }
}

impl Round<'_> {
    /// One thread of the round, with the machine made for it, if one was.
    /// The pow field that gives the block valid work, if this thread finds
    /// it.
    fn search(&self, thread: u64, guesser: Option<randomx_pow::Guesser>) -> Option<BlockPow> {
        if self.stops() {
            return None;
        }
        let height = self.header.height;
        let difficulty = self.header.difficulty;
        let made = guesser.map_or_else(|| randomx_pow::Guesser::new(self.network, height), Ok);
        let mut guesser = match made {
            Ok(guesser) => guesser,
            Err(error) => {
                error!("RandomX gave no machine for guessing: {error}");
                self.fail();
                return None;
            }
        };

        let mut rng = match self.rng_seed {
            Some(seed) => StdRng::seed_from_u64(seed.wrapping_add(thread)),
            None => StdRng::seed_from_u64(rand::random()),
        };
        let mut nonce: Digest = rng.random();
        let mut with_witness = BlockHeaderWithBlockHashWitness::new(self.header, self.witness);
        loop {
            if self.stops() {
                return None;
            }

            nonce.0[0] += BFieldElement::new(1);
            with_witness.header_mut().pow.nonce = nonce;
            let output = match guesser.hash(with_witness.hash()) {
                Ok(output) => output,
                Err(error) => {
                    error!("RandomX could not compute a hash for guessing: {error}");
                    self.fail();
                    return None;
                }
            };
            self.num_hashes.fetch_add(1, Ordering::Relaxed);

            if randomx_pow::output_meets_difficulty(&output, difficulty) {
                self.over.store(true, Ordering::Relaxed);
                return Some(with_witness.header().pow);
            }
        }
    }

    /// Whether this thread stops: the round is over, or nobody waits for
    /// its block any more.
    fn stops(&self) -> bool {
        if self.over.load(Ordering::Relaxed) || self.sender.is_canceled() {
            self.over.store(true, Ordering::Relaxed);
            return true;
        }

        false
    }

    fn fail(&self) {
        self.failed.store(true, Ordering::Relaxed);
        self.over.store(true, Ordering::Relaxed);
    }
}
