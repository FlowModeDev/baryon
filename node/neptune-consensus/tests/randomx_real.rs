//! RandomX itself behind the work rule of the Baryon networks. Added by the
//! Baryon project, 2026.
//!
//! A test binary of this crate that runs RandomX: its unit tests use a
//! stand-in. The library crate `baryon-randomx` checks RandomX against the
//! official test vectors; this file checks what this crate puts around it,
//! the key and the input of the rule, against outputs computed outside this
//! crate. Each case below holds the key and the input written byte by byte
//! from the rule in `docs/design/randomx.md`, and the output that the example
//! program of the library crate gives for them, with the JIT compiler and
//! with the interpreter, which agree:
//!
//! ```text
//! cargo run -p baryon-randomx --example hash -- <key in hex> <input in hex>
//! ```
//!
//! The outputs were computed on x86-64 Linux, with the vendored RandomX tree
//! at the commit named in `node/baryon-randomx/vendor/RandomX.COMMIT`. So a
//! change of the key or the input that the miner and the verifier would share
//! is caught here.

use std::sync::atomic::AtomicBool;
use std::sync::atomic::Ordering;

use neptune_consensus::block::block_appendix::BlockAppendix;
use neptune_consensus::block::block_header::BlockHeaderWithBlockHashWitness;
use neptune_consensus::block::randomx_pow;
use neptune_consensus::block::Block;
use neptune_consensus::block::BlockProof;
use neptune_primitives::network::Network;
use neptune_primitives::timestamp::Timestamp;
use tasm_lib::prelude::Digest;
use tasm_lib::twenty_first::bfe;
use tasm_lib::twenty_first::math::b_field_element::BFieldElement;

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// A digest with a different value in each element, the largest among them.
fn sample_digest() -> Digest {
    Digest::new([
        bfe!(1),
        bfe!(0x0102_0304_0506_0708_u64),
        bfe!(0),
        bfe!(BFieldElement::MAX),
        bfe!(0xfffe_fdfc_fbfa_f9f8_u64),
    ])
}

/// "Baryon/RandomX/key/v1" in hexadecimal.
const TAG: &str = "426172796f6e2f52616e646f6d582f6b65792f7631";

/// The input of the block hash [`sample_digest`].
const SAMPLE_INPUT: &str = concat!(
    "0100000000000000",
    "0807060504030201",
    "0000000000000000",
    "00000000ffffffff",
    "f8f9fafbfcfdfeff",
);

#[test]
fn outputs_through_the_key_and_the_input_of_the_rule_are_these() {
    // The first hash starts the engine of the process, as in a node that
    // checks a block before anything else.
    let cases = [
        (
            Network::BaryonTestnetMock,
            1,
            Digest::default(),
            format!("{TAG}747972620000000000000000"),
            "00".repeat(40),
            "01e452bbc629b968b9d2605d27531e2244f4b2e112330d07128b5f13cd3c4ae3",
        ),
        (
            Network::BaryonTestnetMock,
            64,
            sample_digest(),
            format!("{TAG}747972620100000000000000"),
            SAMPLE_INPUT.to_string(),
            "12877fd3dd55bd6486aede2a66020559f578ea1b568562698be625917ef7069b",
        ),
        (
            Network::Baryon,
            3 * 2048,
            sample_digest(),
            format!("{TAG}6e7972620300000000000000"),
            SAMPLE_INPUT.to_string(),
            "cae725bc33938c5ea60face294262ecc82fb6a4234d4a68625aba26d39e3277f",
        ),
    ];
    for (network, height, digest, key_hex, input_hex, expected) in cases {
        let key = randomx_pow::key(network, height.into()).unwrap();
        let input = randomx_pow::input(digest);
        assert_eq!(key_hex, hex(&key), "key of {network} at height {height}");
        assert_eq!(
            input_hex,
            hex(&input),
            "input of {network} at height {height}"
        );
        let output = randomx_pow::hash(&key, &input).unwrap();
        assert_eq!(expected, hex(&output), "{network} at height {height}");
    }

    // The miner's machine, on the cache that the engine holds, gives the
    // verifier's output.
    for (network, height) in [(Network::BaryonTestnetMock, 64u64), (Network::Baryon, 6144)] {
        let mut guesser = randomx_pow::Guesser::new(network, height.into()).unwrap();
        let key = randomx_pow::key(network, height.into()).unwrap();
        let input = randomx_pow::input(sample_digest());
        assert_eq!(
            randomx_pow::hash(&key, &input).unwrap(),
            guesser.hash(sample_digest()).unwrap(),
            "the miner's machine on {network} at height {height}"
        );
    }

    // The engine that the hash started is RandomX itself: the start of a node
    // finds it in place and reports it. This build holds the stand-in, which
    // nothing here asked for.
    let report = randomx_pow::start_engine().expect("RandomX is the engine of this process");
    println!("RandomX runs with {}", report.implementation);
    assert!(randomx_pow::stand_in_is_compiled());
}

/// Finds valid work for a block at the minimum difficulty, about 6000
/// RandomX hashes, and shows that every work check accepts it and that the
/// next nonce without work is refused by all of them.
#[test]
#[ignore = "slow: about 6000 RandomX hashes, a few minutes on two threads"]
fn block_with_real_work_passes_every_work_check() {
    let network = Network::BaryonTestnetMock;
    randomx_pow::start_engine().expect("RandomX starts and passes its self-check");
    let genesis = Block::genesis(network);
    let parent = *genesis.header();

    // A block on the genesis block an hour later, which resets the
    // difficulty to the genesis difficulty. Only its header matters here.
    let mut header = parent;
    header.height = parent.height.next();
    header.prev_block_digest = genesis.hash();
    header.timestamp = parent.timestamp + Timestamp::hours(1);
    header.difficulty = network.genesis_difficulty();
    header.cumulative_proof_of_work = parent.cumulative_proof_of_work + header.difficulty;
    let template = Block::new(
        header,
        genesis.body().clone(),
        BlockAppendix::default(),
        BlockProof::Invalid,
    );

    let found = AtomicBool::new(false);
    let mined = std::thread::scope(|scope| {
        let searches: Vec<_> = (0..2u64)
            .map(|thread| {
                let mut block = template.clone();
                let found = &found;
                scope.spawn(move || {
                    let mut pow = block.header().pow;
                    let mut nonce = thread << 48;
                    while !found.load(Ordering::Relaxed) {
                        let elements = [bfe!(nonce), bfe!(thread), bfe!(0), bfe!(0), bfe!(0)];
                        pow.nonce = Digest::new(elements);
                        block.set_header_pow(pow);
                        if randomx_pow::block_has_work(network, block.header(), block.hash()) {
                            found.store(true, Ordering::Relaxed);
                            return Some(block);
                        }
                        nonce += 1;
                    }
                    None
                })
            })
            .collect();
        searches
            .into_iter()
            .find_map(|search| search.join().unwrap())
            .unwrap()
    });

    let with_witness = BlockHeaderWithBlockHashWitness::new(*mined.header(), (&mined).into());
    assert!(mined.has_proof_of_work(network, &parent));
    assert!(mined.has_proof_of_work_against(network, parent.timestamp, parent.difficulty));
    assert!(mined.has_own_proof_of_work(network));
    assert_eq!(
        Ok(()),
        with_witness.validate_against_parent(&parent, network)
    );

    let mut other = mined.clone();
    let mut pow = other.header().pow;
    while randomx_pow::block_has_work(network, other.header(), other.hash()) {
        let last = pow.nonce.values()[4] + bfe!(1);
        pow.nonce = Digest::new([bfe!(7), bfe!(7), bfe!(7), bfe!(7), last]);
        other.set_header_pow(pow);
    }
    let with_witness = BlockHeaderWithBlockHashWitness::new(*other.header(), (&other).into());
    assert!(!other.has_proof_of_work(network, &parent));
    assert!(!other.has_proof_of_work_against(network, parent.timestamp, parent.difficulty));
    assert!(!other.has_own_proof_of_work(network));
    assert!(with_witness
        .validate_against_parent(&parent, network)
        .is_err());
}
