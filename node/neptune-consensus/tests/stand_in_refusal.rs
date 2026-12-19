//! A node does not start on the stand-in of RandomX. Added by the Baryon
//! project, 2026.
//!
//! In a test binary of its own: the engine of a process is chosen once, by
//! whatever comes first, so a test that asks for the stand-in must not share
//! a process with one that starts RandomX (see `tests/randomx_real.rs`).

use neptune_consensus::block::randomx_pow;
use neptune_primitives::network::Network;
use tasm_lib::prelude::Digest;

#[test]
fn start_of_a_node_refuses_the_stand_in() {
    assert!(randomx_pow::stand_in_is_compiled());

    // A pin starts no engine: a node sets its tip before anything hashes,
    // and a test may ask for the stand-in after that. (If the pin started
    // RandomX, the request below would panic.)
    randomx_pow::pin_next_block(Network::BaryonTestnetMock, 63u64.into());
    randomx_pow::use_stand_in();
    randomx_pow::use_stand_in();

    let error = randomx_pow::start_engine().expect_err("no node starts on the stand-in");
    assert!(error.0.contains("stand-in"), "{error}");

    // Hashes are the stand-in's: they come at once.
    let key = randomx_pow::key(Network::BaryonTestnetMock, 1u64.into()).unwrap();
    let input = randomx_pow::input(Digest::default());
    let output = randomx_pow::hash(&key, &input).unwrap();
    assert_eq!(output, randomx_pow::hash(&key, &input).unwrap());
}
