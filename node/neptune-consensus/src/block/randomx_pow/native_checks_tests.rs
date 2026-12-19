//! The work checks of a block on a network whose proof of work is RandomX.
//! Added by the Baryon project, 2026.
//!
//! The unit tests of this crate run with the stand-in in the place of
//! RandomX (see the module `engine`), so blocks with valid work are found in
//! milliseconds. The rule is the same; only the hash function differs.

use macro_rules_attr::apply;
use neptune_mutator_set::mutator_set_accumulator::MutatorSetAccumulator;
use neptune_primitives::timestamp::Timestamp;
use rand::rng;
use rand::RngExt;

use super::*;
use crate::block::block_header::BlockHeaderValidationError;
use crate::block::block_header::BlockHeaderWithBlockHashWitness;
use crate::block::block_validation_error::BlockValidationError;
use crate::block::validity::predecessor_is_valid::PredecessorIsValid;
use crate::block::Block;
use crate::proof_abstractions::tasm::program::TritonProgram;
use crate::proof_abstractions::test_runtime::shared_tokio_runtime;

const NETWORK: Network = Network::BaryonTestnetMock;

/// A block on this parent, at the next height, an hour later: on
/// `BaryonTestnetMock` that is late enough for the difficulty to reset to
/// the network's genesis difficulty, which the block carries. It is a copy
/// of the parent with a new header, because the work checks read only the
/// header and the block hash.
fn block_after(parent: &Block, network: Network) -> Block {
    let mut block = parent.clone();
    let parent_header = parent.header();
    let header = &mut block.kernel.header;
    header.height = parent_header.height.next();
    header.prev_block_digest = parent.hash();
    header.timestamp = parent_header.timestamp + Timestamp::hours(1);
    header.difficulty = network.genesis_difficulty();
    header.cumulative_proof_of_work = parent_header.cumulative_proof_of_work + header.difficulty;
    block.unset_digest();

    block
}

/// What each of the four work checks says of this block on this parent:
/// `has_proof_of_work`, `has_proof_of_work_against`, `has_own_proof_of_work`
/// and `validate_against_parent`.
fn verdicts(block: &Block, parent: &BlockHeader, network: Network) -> [bool; 4] {
    let with_witness = BlockHeaderWithBlockHashWitness::new(*block.header(), block.into());
    [
        block.has_proof_of_work(network, parent),
        block.has_proof_of_work_against(network, parent.timestamp, parent.difficulty),
        block.has_own_proof_of_work(network),
        with_witness
            .validate_against_parent(parent, network)
            .is_ok(),
    ]
}

/// The stand-in's output for the block, computed here and not through the
/// engine.
fn stand_in_output(block: &Block, network: Network) -> Output {
    let key = key(network, block.header().height).expect("a RandomX network");
    engine::stand_in_hash(&key, &input(block.hash()))
}

/// What the rule says of the block, with the stand-in.
fn rule(block: &Block, network: Network) -> bool {
    let verdict = work_is_valid(
        network,
        block.header().height,
        block.header().difficulty,
        block.hash(),
        |key, input| Ok::<_, Infallible>(engine::stand_in_hash(key, input)),
    );
    match verdict {
        Ok(verdict) => verdict,
        Err(never) => match never {},
    }
}

/// Draws nonces until `wanted` says yes to the block.
fn drawn_until(mut block: Block, wanted: impl Fn(&Block) -> bool) -> Block {
    while !wanted(&block) {
        let mut pow = block.header().pow;
        pow.nonce = rng().random();
        block.set_header_pow(pow);
    }

    block
}

/// Draws nonces until the rule says `wanted` of the block.
fn with_work(block: Block, network: Network, wanted: bool) -> Block {
    drawn_until(block, |block| rule(block, network) == wanted)
}

#[test]
fn work_checks_agree_with_the_rule() {
    let genesis = Block::genesis(NETWORK);
    let parent = genesis.header();
    let block = block_after(&genesis, NETWORK);

    let valid = with_work(block.clone(), NETWORK, true);
    assert_eq!([true; 4], verdicts(&valid, parent, NETWORK));

    let invalid = with_work(block, NETWORK, false);
    assert_eq!([false; 4], verdicts(&invalid, parent, NETWORK));

    // And for whatever nonce: the four checks are four copies of one rule.
    let mut block = valid;
    for _ in 0..20 {
        let mut pow = block.header().pow;
        pow.nonce = rng().random();
        block.set_header_pow(pow);
        assert_eq!(
            [rule(&block, NETWORK); 4],
            verdicts(&block, parent, NETWORK)
        );
    }
}

#[test]
fn work_is_judged_by_the_difficulty_of_the_block_and_never_of_its_parent() {
    let genesis = Block::genesis(NETWORK);
    let block = block_after(&genesis, NETWORK);

    // A parent whose difficulty no output could meet. The block resets the
    // difficulty, so it stays valid on that parent, with or without work as
    // the rule says.
    let mut hard_parent = *genesis.header();
    hard_parent.difficulty = Difficulty::MAXIMUM;
    let valid = with_work(block.clone(), NETWORK, true);
    assert_eq!([true; 4], verdicts(&valid, &hard_parent, NETWORK));
    let invalid = with_work(block.clone(), NETWORK, false);
    assert_eq!([false; 4], verdicts(&invalid, &hard_parent, NETWORK));

    // A block of twice the minimum difficulty whose output meets the minimum
    // and not its own difficulty. Its parent, the genesis block, has the
    // minimum. (The header check, which `has_proof_of_work` is on RandomX
    // networks, refuses this block for its difficulty before it looks at the
    // work, so both are left out here.)
    let twice_the_minimum =
        Difficulty::from_biguint(BigUint::from(Difficulty::MINIMUM) * 2u32).unwrap();
    let mut harder = block;
    harder.kernel.header.difficulty = twice_the_minimum;
    harder.unset_digest();
    let harder = drawn_until(harder, |block| {
        let output = stand_in_output(block, NETWORK);
        output_meets_difficulty(&output, Difficulty::MINIMUM)
            && !output_meets_difficulty(&output, twice_the_minimum)
    });
    let parent = genesis.header();
    assert!(!harder.has_proof_of_work_against(NETWORK, parent.timestamp, parent.difficulty));
    assert!(!harder.has_own_proof_of_work(NETWORK));
}

#[test]
fn block_that_resets_the_difficulty_needs_work_as_well() {
    let genesis = Block::genesis(NETWORK);
    let parent = genesis.header();
    let block = block_after(&genesis, NETWORK);

    // The conditions under which upstream's rules ask no work of a block.
    assert!(Block::should_reset_difficulty(
        NETWORK,
        block.header().timestamp,
        parent.timestamp
    ));
    assert_eq!(NETWORK.genesis_difficulty(), block.header().difficulty);

    let without = with_work(block.clone(), NETWORK, false);
    assert_eq!([false; 4], verdicts(&without, parent, NETWORK));
    let with = with_work(block, NETWORK, true);
    assert_eq!([true; 4], verdicts(&with, parent, NETWORK));
}

#[test]
fn height_must_follow_from_the_parent() {
    let genesis = Block::genesis(NETWORK);
    let block = with_work(block_after(&genesis, NETWORK), NETWORK, true);

    // A parent at the height of the block itself.
    let mut parent = *genesis.header();
    parent.height = block.header().height;
    let with_witness = BlockHeaderWithBlockHashWitness::new(*block.header(), (&block).into());
    assert!(!block.has_proof_of_work(NETWORK, &parent));
    assert_eq!(
        Err(BlockHeaderValidationError::BlockHeight),
        with_witness.validate_against_parent(&parent, NETWORK)
    );

    // A block at the first height of the second key epoch has the work of
    // another key to show, and the parent of that height. The two checks
    // that see no parent height judge the work alone.
    let mut later = block;
    later.set_header_height(64u64.into());
    let later = with_work(later, NETWORK, true);
    assert_ne!(key(NETWORK, 1u64.into()), key(NETWORK, 64u64.into()));
    assert!(!later.has_proof_of_work(NETWORK, genesis.header()));
    assert!(later.has_own_proof_of_work(NETWORK));
    let mut parent_of_later = *genesis.header();
    parent_of_later.height = 63u64.into();
    assert!(later.has_proof_of_work(NETWORK, &parent_of_later));

    // Work for the key of the parent's epoch is not work for the block.
    let old_key = key(NETWORK, 63u64.into()).unwrap();
    let on_the_old_key = drawn_until(later, |block| {
        let output = engine::stand_in_hash(&old_key, &input(block.hash()));
        output_meets_difficulty(&output, block.header().difficulty) && !rule(block, NETWORK)
    });
    assert!(!on_the_old_key.has_proof_of_work(NETWORK, &parent_of_later));
    assert!(!on_the_old_key.has_own_proof_of_work(NETWORK));
}

#[test]
fn genesis_block_carries_no_work() {
    // A genesis block whose output meets its difficulty: refused for its
    // height alone.
    let genesis_key = key_of_epoch(NETWORK, 0);
    let genesis = drawn_until(Block::genesis(NETWORK), |block| {
        let output = engine::stand_in_hash(&genesis_key, &input(block.hash()));
        output_meets_difficulty(&output, block.header().difficulty)
    });
    assert!(!genesis.has_own_proof_of_work(NETWORK));
    assert!(!block_has_work(NETWORK, genesis.header(), genesis.hash()));
}

#[test]
fn work_is_checked_on_the_main_network_of_baryon_too() {
    // The genesis difficulty of `Baryon` is far beyond a search in a test, so
    // block and parent get the minimum instead. The Tip5 rule, which these
    // checks must not fall back to, would refuse the block whatever its
    // RandomX work: its pow field solves no Tip5 puzzle.
    let network = Network::Baryon;
    let genesis = Block::genesis(network);
    let mut parent = *genesis.header();
    parent.difficulty = Difficulty::MINIMUM;
    let mut block = block_after(&genesis, network);
    block.kernel.header.difficulty = Difficulty::MINIMUM;
    block.kernel.header.cumulative_proof_of_work =
        parent.cumulative_proof_of_work + Difficulty::MINIMUM;
    block.unset_digest();

    let valid = with_work(block.clone(), network, true);
    assert_eq!([true; 4], verdicts(&valid, &parent, network));
    let invalid = with_work(block, network, false);
    assert_eq!([false; 4], verdicts(&invalid, &parent, network));
}

#[test]
fn work_is_checked_by_the_engine_of_the_process() {
    let genesis = Block::genesis(NETWORK);
    for wanted in [true, false] {
        let block = with_work(block_after(&genesis, NETWORK), NETWORK, wanted);
        assert_eq!(
            wanted,
            block_has_work(NETWORK, block.header(), block.hash())
        );
    }

    let key = key(NETWORK, 1u64.into()).unwrap();
    let input = input(Digest::default());
    assert_eq!(Ok(engine::stand_in_hash(&key, &input)), hash(&key, &input));
}

#[test]
fn pin_follows_the_height_after_the_tip() {
    assert_eq!(None, next_block_key(Network::Main, 63u64.into()));
    for (tip, epoch) in [(62u64, 0), (63, 1), (64, 1)] {
        assert_eq!(
            Some(key_of_epoch(NETWORK, epoch)),
            next_block_key(NETWORK, tip.into()),
            "tip at {tip}"
        );
    }

    // The engine of the process pins that key, whether it ran before the pin
    // or started after it. No other test of this crate pins a key.
    pin_next_block(NETWORK, 63u64.into());
    hash(&key_of_epoch(NETWORK, 0), &[0u8; INPUT_LENGTH]).unwrap();
    assert_eq!(
        Some(key_of_epoch(NETWORK, 1).to_vec()),
        engine::pinned_key()
    );
}

#[test]
fn claims_of_these_networks_name_the_variant_of_the_block_program() {
    let networks = [
        Network::Main,
        Network::TestnetMock,
        Network::RegTest,
        Network::Testnet(0),
        Network::Baryon,
        Network::BaryonTestnetMock,
    ];
    for network in networks {
        let genesis = Block::genesis(network);
        let body: Digest = rng().random();
        let height: BlockHeight = 1u64.into();
        let expected = if network.uses_randomx() {
            PredecessorIsValid::for_network(network).hash()
        } else {
            PredecessorIsValid::new().hash()
        };
        assert_eq!(
            expected,
            PredecessorIsValid::required_claim(body, height, network).program_digest,
            "{network}"
        );
        assert_eq!(
            expected,
            PredecessorIsValid::claim_about(&genesis, body, network).program_digest,
            "{network}"
        );
    }
    assert_ne!(
        PredecessorIsValid::new().hash(),
        PredecessorIsValid::for_network(NETWORK).hash()
    );
}

#[apply(shared_tokio_runtime)]
async fn tip_is_not_validated_without_its_parent() {
    let genesis = Block::genesis(NETWORK);
    let block = with_work(block_after(&genesis, NETWORK), NETWORK, true);
    let now = block.header().timestamp + Timestamp::minutes(1);
    let parent_mutator_set: MutatorSetAccumulator =
        genesis.mutator_set_accumulator_after(NETWORK).unwrap();
    assert_eq!(
        Some(BlockValidationError::TipWithoutAncestorsOnRandomX),
        block
            .validate_tip(&parent_mutator_set, now, NETWORK)
            .await
            .err()
    );
}

#[test]
fn guesser_finds_work_that_every_check_accepts() {
    let genesis = Block::genesis(NETWORK);
    let parent = genesis.header();
    let mut block = block_after(&genesis, NETWORK);
    let difficulty = block.header().difficulty;
    let mut guesser = Guesser::new(NETWORK, block.header().height).unwrap();

    // What a miner does: draw nonces until the output meets the difficulty.
    loop {
        let mut pow = block.header().pow;
        pow.nonce = rng().random();
        block.set_header_pow(pow);
        let output = guesser.hash(block.hash()).unwrap();
        assert_eq!(stand_in_output(&block, NETWORK), output);
        if output_meets_difficulty(&output, difficulty) {
            break;
        }
    }
    assert_eq!([true; 4], verdicts(&block, parent, NETWORK));
}

#[test]
fn guesser_is_refused_where_the_proof_of_work_is_not_randomx() {
    for network in [Network::Main, Network::RegTest, Network::Testnet(0)] {
        assert!(Guesser::new(network, 1u64.into()).is_err(), "{network}");
    }
    assert!(stand_in_is_compiled());
}

#[test]
fn work_check_against_a_parent_looks_at_the_cheap_rules_first() {
    // A block whose cumulative work does not follow from its parent's. With
    // valid work, it is refused by the check against the parent and accepted
    // by the check that sees no parent. Without work, the refusal names the
    // cumulative work, not the work: RandomX did not run first, so a header
    // that breaks the cheap rules costs no cache build.
    let genesis = Block::genesis(NETWORK);
    let mut block = block_after(&genesis, NETWORK);
    block.kernel.header.cumulative_proof_of_work =
        block.header().cumulative_proof_of_work + Difficulty::MINIMUM;
    block.unset_digest();

    let with_valid_work = with_work(block.clone(), NETWORK, true);
    assert!(with_valid_work.has_own_proof_of_work(NETWORK));
    assert!(!with_valid_work.has_proof_of_work(NETWORK, genesis.header()));

    let without_work = with_work(block, NETWORK, false);
    let verdict =
        BlockHeaderWithBlockHashWitness::new(*without_work.header(), (&without_work).into())
            .validate_against_parent(genesis.header(), NETWORK);
    assert_eq!(
        Err(BlockHeaderValidationError::CumulativeProofOfWork),
        verdict
    );
}

#[test]
fn fork_choice_rule_is_its_condition_on_heights_and_work() {
    let genesis = Block::genesis(NETWORK);
    let block = block_after(&genesis, NETWORK);
    let work = |block: &Block| {
        (
            block.header().height,
            block.header().cumulative_proof_of_work,
        )
    };
    assert!(Block::incoming_wins_fork_choice(
        work(&genesis),
        work(&block)
    ));
    assert_eq!(
        block.hash(),
        Block::fork_choice_rule(&genesis, &block).hash()
    );
    assert!(!Block::incoming_wins_fork_choice(
        work(&block),
        work(&genesis)
    ));
    assert_eq!(
        block.hash(),
        Block::fork_choice_rule(&block, &genesis).hash()
    );

    let (height, cumulative) = work(&block);
    let more = cumulative + Difficulty::MINIMUM;
    assert!(!Block::incoming_wins_fork_choice(
        (height, cumulative),
        (height, more)
    ));
    let lower = genesis.header().height;
    assert!(Block::incoming_wins_fork_choice(
        (height, cumulative),
        (lower, more)
    ));
    assert!(!Block::incoming_wins_fork_choice(
        (height, cumulative),
        (lower, cumulative)
    ));
}
