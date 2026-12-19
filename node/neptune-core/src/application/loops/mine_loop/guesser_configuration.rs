// Modified by the Baryon project, 2026: documented what a seed
// means on networks whose proof of work is RandomX.

use std::sync::atomic::AtomicU64;
use std::sync::Arc;

use neptune_primitives::timestamp::Timestamp;
use neptune_wallet::address::ReceivingAddress;
use tasm_lib::triton_vm::prelude::BFieldElement;

/// Information related to guessing.
#[derive(Debug, Clone)]
pub(crate) struct GuessingConfiguration {
    pub(crate) num_guesser_threads: Option<usize>,
    pub(crate) address: ReceivingAddress,

    /// With a seed, the block that guessing finds depends on the seed alone.
    /// On networks whose proof of work is RandomX that holds because the
    /// search then runs on one thread (`randomx_guesser::guess`).
    pub(crate) override_rng_seed: Option<u64>,
    pub(crate) override_timestamp: Option<Timestamp>,

    /// The version to set in the block's header before guessing, if any.
    pub(crate) override_version: Option<BFieldElement>,

    /// Number of guesses per seconds reported by guesser.
    pub(crate) guess_rate: Arc<AtomicU64>,
}
