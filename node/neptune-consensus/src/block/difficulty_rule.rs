// SPDX-License-Identifier: Apache-2.0
// Added by the Baryon project, 2026: the difficulty that a block must carry
// after its parent, in one place for the three native checks that compute it,
// and in tests a stand-in for the difficulty switch of the Baryon test
// network (docs/design/test-network.md).

//! The difficulty that a block must carry after its parent.
//!
//! Rule 0.e of block validation, the check of a header against its parent
//! (`BlockHeaderWithBlockHashWitness::validate_against_parent`) and the
//! guesser all compute it through [`expected_difficulty`], so that the three
//! cannot drift apart.

#[cfg(any(test, feature = "test-helpers"))]
use std::cell::Cell;

use neptune_primitives::block_height::BlockHeight;
use neptune_primitives::difficulty_control::difficulty_control;
use neptune_primitives::difficulty_control::Difficulty;
use neptune_primitives::network::DifficultyRule;
use neptune_primitives::network::Network;
use neptune_primitives::timestamp::Timestamp;

#[cfg(any(test, feature = "test-helpers"))]
thread_local! {
    /// In tests, the difficulty rule that stands in for the switch of the
    /// Baryon test network on this thread.
    static BARYON_TESTNET_MOCK_RULE: Cell<Option<DifficultyRule>> = const { Cell::new(None) };
}

/// What the expected difficulty of a block depends on, apart from its own
/// timestamp and its parent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DifficultyParameters {
    pub rule: DifficultyRule,
    pub genesis_difficulty: Difficulty,
    pub minimum_block_time: Timestamp,
    pub target_block_interval: Timestamp,
}

impl DifficultyParameters {
    /// The parameters of `network`, with the rule in force there (see
    /// [`rule_in_force`]).
    pub fn of(network: Network) -> Self {
        Self {
            rule: rule_in_force(network),
            genesis_difficulty: network.genesis_difficulty(),
            minimum_block_time: network.minimum_block_time(),
            target_block_interval: network.target_block_interval(),
        }
    }

    /// These parameters with another target block interval for the
    /// controller. Only the guesser of a test passes one.
    pub fn with_target_block_interval(self, target_block_interval: Timestamp) -> Self {
        Self {
            target_block_interval,
            ..self
        }
    }

    /// The difficulty that a block dated `timestamp` must carry after a
    /// parent dated `parent_timestamp`, of difficulty `parent_difficulty`, at
    /// height `parent_height`.
    ///
    /// `None` if the block is dated less than the minimum block time after
    /// its parent: no difficulty makes such a block valid (rule 0.d). The
    /// check compares the timestamps as integers, before any arithmetic in
    /// the field, where both the sum and the difference of two timestamps
    /// wrap around.
    pub fn expected_difficulty(
        &self,
        timestamp: Timestamp,
        parent_timestamp: Timestamp,
        parent_difficulty: Difficulty,
        parent_height: BlockHeight,
    ) -> Option<Difficulty> {
        let earliest = parent_timestamp
            .to_millis()
            .saturating_add(self.minimum_block_time.to_millis());
        if timestamp.to_millis() < earliest {
            return None;
        }

        Some(self.difficulty_ignoring_order(
            timestamp,
            parent_timestamp,
            parent_difficulty,
            parent_height,
        ))
    }

    /// The difficulty that the rule gives, without the order check of
    /// [`Self::expected_difficulty`]. The elapsed time is the field difference
    /// of the two timestamps, as upstream computes it, so it wraps around for
    /// a block dated before its parent. Upstream's networks keep this for the
    /// header check and the guesser, which never checked the order there.
    pub fn difficulty_ignoring_order(
        &self,
        timestamp: Timestamp,
        parent_timestamp: Timestamp,
        parent_difficulty: Difficulty,
        parent_height: BlockHeight,
    ) -> Difficulty {
        let controller = || {
            difficulty_control(
                timestamp,
                parent_timestamp,
                parent_difficulty,
                self.target_block_interval,
                parent_height,
            )
        };

        match self.rule {
            DifficultyRule::Controller => controller(),
            DifficultyRule::ResetToGenesis { interval } => {
                if timestamp - parent_timestamp >= interval {
                    self.genesis_difficulty
                } else {
                    controller()
                }
            }
        }
    }
}

/// The difficulty that a block dated `timestamp` must carry on `network`
/// after a parent dated `parent_timestamp`, of difficulty
/// `parent_difficulty`, at height `parent_height`; `None` if no difficulty
/// makes the block valid (see [`DifficultyParameters::expected_difficulty`]).
pub fn expected_difficulty(
    network: Network,
    timestamp: Timestamp,
    parent_timestamp: Timestamp,
    parent_difficulty: Difficulty,
    parent_height: BlockHeight,
) -> Option<Difficulty> {
    DifficultyParameters::of(network).expected_difficulty(
        timestamp,
        parent_timestamp,
        parent_difficulty,
        parent_height,
    )
}

/// The difficulty rule in force on `network`: [`Network::difficulty_rule`],
/// except in a test that puts another rule in place of the Baryon test
/// network's switch with `with_baryon_testnet_mock_rule`, which exists in
/// tests only.
///
/// Only the three native checks read it. The chain tag, the genesis block
/// and `Block::should_reset_difficulty` always read the compiled rule.
pub fn rule_in_force(network: Network) -> DifficultyRule {
    #[cfg(any(test, feature = "test-helpers"))]
    if network == Network::BaryonTestnetMock {
        if let Some(rule) = BARYON_TESTNET_MOCK_RULE.with(Cell::get) {
            return rule;
        }
    }

    network.difficulty_rule()
}

/// Run `f` with `rule` in place of the difficulty switch of the Baryon test
/// network, on this thread only. The three native checks then follow `rule`,
/// so that a test can run them in each state of the switch.
///
/// Limits, so that a test does not draw a false conclusion:
///
/// - The stand-in does not reach other threads. Do not wrap code that runs
///   a check on a thread or task of its own, such as the guesser, which
///   runs in a blocking task, or the peer loops and the sync of a node: they
///   would follow the compiled switch while the code here follows `rule`.
/// - `Block::should_reset_difficulty`, and with it the guesser's log line
///   about a reset and the shortcuts of the Tip5 work checks, reads the
///   compiled switch. On the Baryon test network the RandomX work checks
///   do not use it.
#[cfg(any(test, feature = "test-helpers"))]
pub fn with_baryon_testnet_mock_rule<R>(rule: DifficultyRule, f: impl FnOnce() -> R) -> R {
    let previous = BARYON_TESTNET_MOCK_RULE.with(|cell| cell.replace(Some(rule)));
    let _restore = RestoreRule(previous);
    f()
}

/// Puts the earlier stand-in back, also when the test panics.
#[cfg(any(test, feature = "test-helpers"))]
#[derive(Debug)]
struct RestoreRule(Option<DifficultyRule>);

#[cfg(any(test, feature = "test-helpers"))]
impl Drop for RestoreRule {
    fn drop(&mut self) {
        BARYON_TESTNET_MOCK_RULE.with(|cell| cell.set(self.0));
    }
}

#[cfg(test)]
#[cfg_attr(coverage_nightly, coverage(off))]
mod tests {
    use tasm_lib::twenty_first::math::b_field_element::BFieldElement;

    use super::*;

    const RESET_INTERVAL: Timestamp = Timestamp::millis(1_176_000);
    const RULES: [DifficultyRule; 2] = [
        DifficultyRule::Controller,
        DifficultyRule::ResetToGenesis {
            interval: RESET_INTERVAL,
        },
    ];

    /// Sixteen times the minimum: a parent whose difficulty the controller
    /// and the reset treat differently.
    fn sixteen_times_the_minimum() -> Difficulty {
        Difficulty::new([16 * 6000, 0, 0, 0, 0])
    }

    fn parameters(rule: DifficultyRule) -> DifficultyParameters {
        DifficultyParameters {
            rule,
            ..DifficultyParameters::of(Network::BaryonTestnetMock)
        }
    }

    #[test]
    fn each_rule_around_the_reset_interval() {
        let parent_timestamp = Network::BaryonTestnetMock.launch_date() + Timestamp::days(1);
        let parent_difficulty = sixteen_times_the_minimum();
        let parent_height = BlockHeight::from(5u64);
        let target = Network::BaryonTestnetMock.target_block_interval();
        let controller_at = |elapsed: Timestamp| {
            difficulty_control(
                parent_timestamp + elapsed,
                parent_timestamp,
                parent_difficulty,
                target,
                parent_height,
            )
        };
        let genesis_difficulty = Network::BaryonTestnetMock.genesis_difficulty();

        let just_before = Timestamp::millis(RESET_INTERVAL.to_millis() - 1);
        let just_after = Timestamp::millis(RESET_INTERVAL.to_millis() + 1);
        for elapsed in [just_before, RESET_INTERVAL, just_after] {
            let found = RULES.map(|rule| {
                parameters(rule).expected_difficulty(
                    parent_timestamp + elapsed,
                    parent_timestamp,
                    parent_difficulty,
                    parent_height,
                )
            });
            let reset = if elapsed < RESET_INTERVAL {
                controller_at(elapsed)
            } else {
                genesis_difficulty
            };
            assert_eq!(
                [Some(controller_at(elapsed)), Some(reset)],
                found,
                "{elapsed}"
            );
        }

        // The two rules differ on this parent once the interval is reached.
        assert_ne!(controller_at(RESET_INTERVAL), genesis_difficulty);
    }

    #[test]
    fn a_block_dated_before_its_parent_or_at_its_time_has_no_difficulty() {
        let parent_timestamp = Network::BaryonTestnetMock.launch_date() + Timestamp::days(1);
        let parent_difficulty = sixteen_times_the_minimum();
        let parent_height = BlockHeight::from(5u64);
        let minimum = Network::BaryonTestnetMock.minimum_block_time();
        for rule in RULES {
            let at = |timestamp: Timestamp| {
                parameters(rule).expected_difficulty(
                    timestamp,
                    parent_timestamp,
                    parent_difficulty,
                    parent_height,
                )
            };
            assert_eq!(
                None,
                at(parent_timestamp - Timestamp::millis(1)),
                "{rule:?}"
            );
            assert_eq!(None, at(parent_timestamp - Timestamp::hours(1)), "{rule:?}");
            assert_eq!(None, at(parent_timestamp), "{rule:?}");
            assert_eq!(
                None,
                at(parent_timestamp + minimum - Timestamp::millis(1)),
                "{rule:?}"
            );
            assert!(at(parent_timestamp + minimum).is_some(), "{rule:?}");
        }

        // A parent dated within the minimum block time of the field's
        // modulus, where the field sum of its timestamp and the minimum wraps
        // around to a small value: a block dated after that small value is
        // still dated before its parent, and has no difficulty.
        let last_millis = Timestamp(BFieldElement::new(BFieldElement::P - 1));
        let early = Timestamp::millis(150);
        assert!(early >= last_millis + minimum);
        for rule in RULES {
            assert_eq!(
                None,
                parameters(rule).expected_difficulty(
                    early,
                    last_millis,
                    parent_difficulty,
                    parent_height
                ),
                "{rule:?}"
            );
        }

        // On every network: no difficulty for a block at its parent's time.
        for network in Network::all_networks() {
            assert_eq!(
                None,
                expected_difficulty(
                    network,
                    parent_timestamp,
                    parent_timestamp,
                    parent_difficulty,
                    parent_height
                ),
                "{network}"
            );
        }
    }

    /// Upstream's networks get what upstream's code computed: the reset on
    /// testnet-mock, the controller elsewhere.
    #[test]
    fn upstream_networks_keep_their_difficulty() {
        let parent_difficulty = sixteen_times_the_minimum();
        let parent_height = BlockHeight::from(5u64);
        for network in [
            Network::Main,
            Network::TestnetMock,
            Network::RegTest,
            Network::Testnet(0),
            Network::Testnet(42),
        ] {
            let parent_timestamp = network.launch_date() + Timestamp::days(1);
            for elapsed in [
                network.minimum_block_time(),
                network.target_block_interval(),
                Timestamp::millis(1_175_999),
                Timestamp::millis(1_176_000),
                Timestamp::hours(5),
            ] {
                let timestamp = parent_timestamp + elapsed;
                let resets = network
                    .difficulty_reset_interval()
                    .is_some_and(|interval| elapsed >= interval);
                let upstream = if resets {
                    network.genesis_difficulty()
                } else {
                    difficulty_control(
                        timestamp,
                        parent_timestamp,
                        parent_difficulty,
                        network.target_block_interval(),
                        parent_height,
                    )
                };
                assert_eq!(
                    Some(upstream),
                    expected_difficulty(
                        network,
                        timestamp,
                        parent_timestamp,
                        parent_difficulty,
                        parent_height
                    ),
                    "{network} {elapsed}"
                );
            }
        }
    }

    #[test]
    fn the_stand_in_replaces_the_switch_on_this_thread_only() {
        let compiled = Network::BaryonTestnetMock.difficulty_rule();
        assert_eq!(compiled, rule_in_force(Network::BaryonTestnetMock));
        for rule in RULES {
            with_baryon_testnet_mock_rule(rule, || {
                assert_eq!(rule, rule_in_force(Network::BaryonTestnetMock));
                assert_eq!(
                    Network::TestnetMock.difficulty_rule(),
                    rule_in_force(Network::TestnetMock)
                );
                let other_thread = std::thread::spawn(|| rule_in_force(Network::BaryonTestnetMock))
                    .join()
                    .unwrap();
                assert_eq!(compiled, other_thread);
            });
            assert_eq!(compiled, rule_in_force(Network::BaryonTestnetMock));
        }
    }
}
