//! The work checks of a block on a network whose proof of work is RandomX.
//! Added by the Baryon project, 2026; the tests of the difficulty rule at the
//! header check and at rule 0.e, in each state of the test network's switch
//! (docs/design/test-network.md).
//!
//! The unit tests of this crate run with the stand-in in the place of
//! RandomX (see the module `engine`), so blocks with valid work are found in
//! milliseconds. The rule is the same; only the hash function differs.

use macro_rules_attr::apply;
use neptune_mutator_set::mutator_set_accumulator::MutatorSetAccumulator;
use neptune_primitives::difficulty_control::difficulty_control;
use neptune_primitives::network::DifficultyRule;
use neptune_primitives::timestamp::Timestamp;
use rand::rng;
use rand::RngExt;
use tasm_lib::twenty_first::math::b_field_element::BFieldElement;

use super::*;
use crate::block::block_header::BlockHeaderValidationError;
use crate::block::block_header::BlockHeaderWithBlockHashWitness;
use crate::block::block_validation_error::BlockValidationError;
use crate::block::difficulty_rule::with_baryon_testnet_mock_rule;
use crate::block::test_helpers::invalid_empty_block;
use crate::block::validity::predecessor_is_valid::PredecessorIsValid;
use crate::block::Block;
use crate::block::FUTUREDATING_LIMIT;
use crate::consensus_rule_set::ConsensusRuleSet;
use crate::proof_abstractions::tasm::program::TritonProgram;
use crate::proof_abstractions::test_runtime::shared_tokio_runtime;

const NETWORK: Network = Network::BaryonTestnetMock;

/// The reset interval of today's switch of `BaryonTestnetMock`: twice the
/// target block interval.
const RESET_INTERVAL: Timestamp = Timestamp::millis(1_176_000);

/// Both variants of the difficulty rule, for tests that run in each state of
/// the switch.
const RULES: [DifficultyRule; 2] = [
    DifficultyRule::Controller,
    DifficultyRule::ResetToGenesis {
        interval: RESET_INTERVAL,
    },
];

/// A block on this parent, at the next height, an hour later, with the
/// difficulty that the rule in force gives it. On a genesis parent that is
/// the network's genesis difficulty under either variant of the rule. It is
/// a copy of the parent with a new header, because the work checks read only
/// the header and the block hash.
fn block_after(parent: &Block, network: Network) -> Block {
    let parent_header = parent.header();
    let timestamp = parent_header.timestamp + Timestamp::hours(1);
    let difficulty = Block::difficulty_required_by_rule_0e(
        network,
        timestamp,
        parent_header.timestamp,
        parent_header.difficulty,
        parent_header.height,
    )
    .expect("an hour is more than the minimum block time");
    let mut block = block_on(parent, parent_header, timestamp, difficulty);
    block.kernel.header.prev_block_digest = parent.hash();
    block.unset_digest();

    block
}

/// A copy of `template` with a header on `parent` dated `timestamp`, at the
/// next height, of difficulty `difficulty` and the cumulative work that
/// follows.
fn block_on(
    template: &Block,
    parent: &BlockHeader,
    timestamp: Timestamp,
    difficulty: Difficulty,
) -> Block {
    let mut block = template.clone();
    let header = &mut block.kernel.header;
    header.height = parent.height.next();
    header.timestamp = timestamp;
    header.difficulty = difficulty;
    header.cumulative_proof_of_work = parent.cumulative_proof_of_work + difficulty;
    block.unset_digest();

    block
}

/// Twice the minimum: a parent difficulty that the controller and the reset
/// treat differently, and that a test can still meet quickly.
fn twice_the_minimum() -> Difficulty {
    Difficulty::from_biguint(BigUint::from(Difficulty::MINIMUM) * 2u32).unwrap()
}

/// What `rule` gives a block dated `elapsed` after `parent`, computed here
/// and not through `difficulty_rule`.
fn difficulty_by_hand(
    rule: DifficultyRule,
    parent: &BlockHeader,
    elapsed: Timestamp,
) -> Difficulty {
    let controller = difficulty_control(
        parent.timestamp + elapsed,
        parent.timestamp,
        parent.difficulty,
        NETWORK.target_block_interval(),
        parent.height,
    );
    match rule {
        DifficultyRule::Controller => controller,
        DifficultyRule::ResetToGenesis { interval } if elapsed >= interval => {
            NETWORK.genesis_difficulty()
        }
        DifficultyRule::ResetToGenesis { .. } => controller,
    }
}

/// A parent at height 5 of twice the minimum difficulty, dated a day after
/// the genesis block.
fn later_parent(genesis: &Block) -> BlockHeader {
    let mut parent = *genesis.header();
    parent.height = 5u64.into();
    parent.timestamp += Timestamp::days(1);
    parent.difficulty = twice_the_minimum();
    parent.cumulative_proof_of_work = parent.cumulative_proof_of_work + twice_the_minimum();

    parent
}

/// Times around the reset interval.
fn around_the_reset_interval() -> [Timestamp; 3] {
    [
        Timestamp::millis(RESET_INTERVAL.to_millis() - 1),
        RESET_INTERVAL,
        Timestamp::millis(RESET_INTERVAL.to_millis() + 1),
    ]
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
    // the rule says. Baryon: under the reset rule, whatever the state of the
    // switch.
    let mut hard_parent = *genesis.header();
    hard_parent.difficulty = Difficulty::MAXIMUM;
    with_baryon_testnet_mock_rule(RULES[1], || {
        let valid = with_work(block.clone(), NETWORK, true);
        assert_eq!([true; 4], verdicts(&valid, &hard_parent, NETWORK));
        let invalid = with_work(block.clone(), NETWORK, false);
        assert_eq!([false; 4], verdicts(&invalid, &hard_parent, NETWORK));
    });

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
    // Baryon: they hold while the switch resets the difficulty.
    if NETWORK.difficulty_reset_interval().is_some() {
        assert!(Block::should_reset_difficulty(
            NETWORK,
            block.header().timestamp,
            parent.timestamp
        ));
    }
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

/// Baryon: in each state of the switch, the header check takes the
/// difficulty that the rule gives a block around the reset interval, and
/// refuses the other variant's where the two differ
/// (docs/design/test-network.md).
#[test]
fn header_check_follows_the_difficulty_rule_in_each_switch_state() {
    let genesis = Block::genesis(NETWORK);
    let parent = later_parent(&genesis);
    for rule in RULES {
        with_baryon_testnet_mock_rule(rule, || {
            for elapsed in around_the_reset_interval() {
                let timestamp = parent.timestamp + elapsed;
                let check = |difficulty: Difficulty| {
                    let block = block_on(&genesis, &parent, timestamp, difficulty);
                    BlockHeaderWithBlockHashWitness::new(*block.header(), (&block).into())
                        .validate_against_parent_at(&parent, NETWORK, timestamp)
                };

                // The rule's difficulty passes the difficulty check; the
                // work, not drawn here, is all that may still be missing.
                let expected = difficulty_by_hand(rule, &parent, elapsed);
                assert!(
                    matches!(
                        check(expected),
                        Ok(()) | Err(BlockHeaderValidationError::ProofOfWork)
                    ),
                    "{rule:?} {elapsed}"
                );

                for other in RULES {
                    let theirs = difficulty_by_hand(other, &parent, elapsed);
                    if theirs != expected {
                        assert_eq!(
                            Err(BlockHeaderValidationError::Difficulty),
                            check(theirs),
                            "{rule:?} {elapsed}"
                        );
                    }
                }
            }

            // With work, the block is valid.
            let timestamp = parent.timestamp + RESET_INTERVAL;
            let difficulty = difficulty_by_hand(rule, &parent, RESET_INTERVAL);
            let block = with_work(
                block_on(&genesis, &parent, timestamp, difficulty),
                NETWORK,
                true,
            );
            assert_eq!(
                Ok(()),
                BlockHeaderWithBlockHashWitness::new(*block.header(), (&block).into())
                    .validate_against_parent_at(&parent, NETWORK, timestamp),
                "{rule:?}"
            );
        });
    }

    // The two variants do differ on this parent at the interval.
    assert_ne!(
        difficulty_by_hand(RULES[0], &parent, RESET_INTERVAL),
        difficulty_by_hand(RULES[1], &parent, RESET_INTERVAL)
    );
}

/// Baryon: on the Baryon networks the header check refuses a block dated
/// before its parent, at its parent's time or less than the minimum block
/// time after it, whatever its difficulty, and one dated too far into the
/// future (docs/design/test-network.md).
#[test]
fn header_check_refuses_disordered_and_future_timestamps() {
    let genesis = Block::genesis(NETWORK);
    let parent = later_parent(&genesis);
    let minimum = NETWORK.minimum_block_time();
    for rule in RULES {
        with_baryon_testnet_mock_rule(rule, || {
            for timestamp in [
                parent.timestamp - Timestamp::hours(1),
                parent.timestamp - Timestamp::millis(1),
                parent.timestamp,
                parent.timestamp + minimum - Timestamp::millis(1),
            ] {
                for difficulty in [
                    Difficulty::MINIMUM,
                    twice_the_minimum(),
                    NETWORK.genesis_difficulty(),
                ] {
                    let block = block_on(&genesis, &parent, timestamp, difficulty);
                    let with_witness =
                        BlockHeaderWithBlockHashWitness::new(*block.header(), (&block).into());
                    assert_eq!(
                        Err(BlockHeaderValidationError::MinimumBlockTime),
                        with_witness.validate_against_parent(&parent, NETWORK),
                        "{rule:?} {timestamp}"
                    );
                    assert_eq!(
                        Err(BlockHeaderValidationError::MinimumBlockTime),
                        with_witness.validate_against_parent_at(&parent, NETWORK, timestamp),
                        "{rule:?} {timestamp}"
                    );
                    assert!(!block.has_proof_of_work(NETWORK, &parent), "{rule:?}");
                }
            }

            // At the minimum block time the order is right.
            let timestamp = parent.timestamp + minimum;
            let difficulty = difficulty_by_hand(rule, &parent, minimum);
            let block = block_on(&genesis, &parent, timestamp, difficulty);
            let with_witness =
                BlockHeaderWithBlockHashWitness::new(*block.header(), (&block).into());
            assert!(
                matches!(
                    with_witness.validate_against_parent_at(&parent, NETWORK, timestamp),
                    Ok(()) | Err(BlockHeaderValidationError::ProofOfWork)
                ),
                "{rule:?}"
            );

            // The future limit, against the clock of the check.
            let now = timestamp - FUTUREDATING_LIMIT;
            assert_eq!(
                Err(BlockHeaderValidationError::FutureDating),
                with_witness.validate_against_parent_at(&parent, NETWORK, now),
                "{rule:?}"
            );
            let now = timestamp - FUTUREDATING_LIMIT + Timestamp::millis(1);
            assert!(
                matches!(
                    with_witness.validate_against_parent_at(&parent, NETWORK, now),
                    Ok(()) | Err(BlockHeaderValidationError::ProofOfWork)
                ),
                "{rule:?}"
            );
        });
    }
}

/// Baryon: upstream's networks keep upstream's header check: it does not
/// look at the order of the timestamps, nor at the clock.
#[test]
fn upstream_header_check_ignores_the_order_and_the_clock() {
    let network = Network::Testnet(42);
    let genesis = Block::genesis(network);
    let mut parent = *genesis.header();
    parent.height = 5u64.into();
    for timestamp in [parent.timestamp - Timestamp::millis(1), parent.timestamp] {
        let difficulty = difficulty_control(
            timestamp,
            parent.timestamp,
            parent.difficulty,
            network.target_block_interval(),
            parent.height,
        );
        let block = block_on(&genesis, &parent, timestamp, difficulty);
        let with_witness = BlockHeaderWithBlockHashWitness::new(*block.header(), (&block).into());
        let far_past = timestamp - Timestamp::days(1);
        for verdict in [
            with_witness.validate_against_parent(&parent, network),
            with_witness.validate_against_parent_at(&parent, network, far_past),
        ] {
            assert!(
                matches!(
                    verdict,
                    Ok(()) | Err(BlockHeaderValidationError::ProofOfWork)
                ),
                "{timestamp}"
            );
        }
    }
}

/// Baryon: rule 0.e asks of a block the difficulty that the header check
/// and the guesser give it, in each state of the switch, and none of a block
/// that rule 0.d refuses.
#[test]
fn rule_0e_follows_the_difficulty_rule_in_each_switch_state() {
    let genesis = Block::genesis(NETWORK);
    let parent = later_parent(&genesis);
    let rule_0e = |timestamp: Timestamp| {
        Block::difficulty_required_by_rule_0e(
            NETWORK,
            timestamp,
            parent.timestamp,
            parent.difficulty,
            parent.height,
        )
    };
    for rule in RULES {
        with_baryon_testnet_mock_rule(rule, || {
            for elapsed in around_the_reset_interval() {
                assert_eq!(
                    Some(difficulty_by_hand(rule, &parent, elapsed)),
                    rule_0e(parent.timestamp + elapsed),
                    "{rule:?} {elapsed}"
                );
            }
            let minimum = NETWORK.minimum_block_time();
            assert_eq!(
                None,
                rule_0e(parent.timestamp - Timestamp::millis(1)),
                "{rule:?}"
            );
            assert_eq!(None, rule_0e(parent.timestamp), "{rule:?}");
            assert_eq!(
                None,
                rule_0e(parent.timestamp + minimum - Timestamp::millis(1)),
                "{rule:?}"
            );
            assert!(rule_0e(parent.timestamp + minimum).is_some(), "{rule:?}");
        });
    }
}

/// What `Block::validate` says of `block` on `parent` at `now`, up to the
/// block's proof.
fn validate_up_to_the_proof(
    block: &Block,
    parent: &Block,
    now: Timestamp,
    network: Network,
) -> Result<(), BlockValidationError> {
    let parent_mutator_set = parent.mutator_set_accumulator_after(network).unwrap();
    let parent_info = PredecessorIsValid::for_network(network).parent_block_info(
        parent,
        &ConsensusRuleSet::epoch_table(network),
        Block::genesis_digest(network),
        network,
    );
    block.validate_except_proof(
        &parent_info,
        &parent_mutator_set,
        Some(&parent.body().block_mmr_accumulator),
        now,
        network,
    )
}

/// Baryon: in the validation of a whole block, rule 0.e refuses in each
/// state of the switch a block that carries the other state's difficulty,
/// and rule 0.d a block dated at its parent's time
/// (docs/design/test-network.md).
#[test]
fn block_validation_applies_rule_0e_in_each_switch_state() {
    // A genesis parent of twice the minimum difficulty: after a genesis
    // parent the controller keeps its difficulty, and the reset gives the
    // network's genesis difficulty.
    let mut parent = Block::genesis(NETWORK);
    parent.kernel.header.difficulty = twice_the_minimum();
    parent.unset_digest();
    let template = invalid_empty_block(&parent, NETWORK);
    let at = |timestamp: Timestamp, difficulty: Difficulty| {
        let mut block = template.clone();
        let cumulative_proof_of_work = parent.header().cumulative_proof_of_work + difficulty;
        block.set_difficulty_related_fields(timestamp, difficulty, Some(cumulative_proof_of_work));
        validate_up_to_the_proof(&block, &parent, timestamp, NETWORK)
    };

    let timestamp = parent.header().timestamp + RESET_INTERVAL;
    let by_rule = RULES.map(|rule| difficulty_by_hand(rule, parent.header(), RESET_INTERVAL));
    assert_ne!(by_rule[0], by_rule[1]);
    for (rule, own) in RULES.into_iter().zip(by_rule) {
        with_baryon_testnet_mock_rule(rule, || {
            let verdict = at(timestamp, own);
            assert!(
                !matches!(
                    verdict,
                    Err(BlockValidationError::Difficulty | BlockValidationError::MinimumBlockTime)
                ),
                "{rule:?}: {verdict:?}"
            );
            for other in by_rule.into_iter().filter(|other| *other != own) {
                assert_eq!(
                    Err(BlockValidationError::Difficulty),
                    at(timestamp, other),
                    "{rule:?}"
                );
            }
            assert_eq!(
                Err(BlockValidationError::MinimumBlockTime),
                at(parent.header().timestamp, own),
                "{rule:?}"
            );
        });
    }
}

/// Baryon: a parent dated within the minimum block time of the field's
/// modulus, where the field sum of rule 0.d wraps around to a small value.
/// On the Baryon test network rule 0.e refuses a block dated after that
/// small value, which is dated before its parent; upstream's networks keep
/// upstream's verdict, which lets it past rules 0.d and 0.e.
#[test]
fn rule_0e_refuses_a_block_dated_before_a_parent_at_the_end_of_the_field() {
    for network in [NETWORK, Network::Testnet(42)] {
        let mut parent = Block::genesis(network);
        parent.kernel.header.timestamp = Timestamp(BFieldElement::new(BFieldElement::P - 1));
        parent.unset_digest();
        let block = invalid_empty_block(&parent, network);
        let timestamp = block.header().timestamp;
        assert!(timestamp < parent.header().timestamp);
        assert!(timestamp >= parent.header().timestamp + network.minimum_block_time());

        let verdict = validate_up_to_the_proof(&block, &parent, timestamp, network);
        if network.is_baryon_family() {
            assert_eq!(Err(BlockValidationError::MinimumBlockTime), verdict);
        } else {
            assert!(
                !matches!(
                    verdict,
                    Err(BlockValidationError::Difficulty | BlockValidationError::MinimumBlockTime)
                ),
                "{network}: {verdict:?}"
            );
        }
    }
}
