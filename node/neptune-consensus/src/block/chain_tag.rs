// SPDX-License-Identifier: Apache-2.0
// Added by the Baryon project, 2026: the chain tag of the Baryon networks, and
// the commitment of the Baryon test network's genesis block to its rules
// (docs/design/test-network.md).

//! The chain tag: a short name of the chain that a Baryon node follows.
//!
//! A node puts the tag into its handshake and into the names of its
//! Kademlia and Identify protocols, and refuses a peer whose tag differs.
//! That keeps an honest node with another genesis block or other rules from
//! taking up connections it cannot use. It is a filter for honest stale
//! nodes, not a security control: a peer states its own tag and can copy any
//! public one, and only the validation of blocks keeps a foreign chain out.
//!
//! The tag is derived from the genesis digest and from the network's
//! [`ChainRules`]: the network id, the epoch of the native-only rules, the
//! difficulty rule with its parameter, the proof-of-work algorithm, the
//! native constants of block validity, and the digests of the consensus
//! programs that every block's proof rests on. A change of any of them
//! changes the tag, also when nobody bumps the epoch. On the Baryon test
//! network the genesis block commits to the same rules, so that such a
//! change also gives it another genesis block. Upstream's networks have no
//! tag.

use std::sync::Mutex;
use std::sync::OnceLock;

use neptune_primitives::block_height::BlockHeight;
use neptune_primitives::difficulty_control::Difficulty;
use neptune_primitives::network::DifficultyRule;
use neptune_primitives::network::Network;
use neptune_primitives::network::PowAlgorithm;
use neptune_primitives::timestamp::Timestamp;
use tasm_lib::prelude::Digest;
use tasm_lib::prelude::Tip5;
use tasm_lib::twenty_first::math::b_field_element::BFieldElement;

use crate::block::validity::block_program::BlockProgram;
use crate::block::validity::knows_mutator_set::KnowsMutatorSet;
use crate::block::validity::predecessor_is_valid::PredecessorIsValid;
use crate::block::validity::swbf_update::aggregation::SwbfUpdateAggregation;
use crate::block::Block;
use crate::block::FUTUREDATING_LIMIT;
use crate::consensus_rule_set::ConsensusRuleSet;
use crate::proof_abstractions::tasm::program::TritonProgram;
use crate::transaction::validity::single_proof::single_proof_claim;

/// The epoch of the native-only rules of the Baryon networks: the rules that
/// every node checks natively and that neither a consensus program nor a
/// constant in [`ChainRules`] pins. Bump it with every change to such a
/// rule. On the Baryon test network the genesis block commits to it, so a
/// bump gives that network another genesis block; on both Baryon networks it
/// changes the chain tag.
pub const BARYON_RULES_EPOCH: u32 = 1;

/// The number of hexadecimal characters in a chain tag.
pub const CHAIN_TAG_LEN: usize = 16;

/// The chain tags computed so far, one per network.
static CHAIN_TAGS: OnceLock<Mutex<Vec<(Network, String)>>> = OnceLock::new();

/// The genesis commitments computed so far, one per network.
static GENESIS_COMMITMENTS: OnceLock<Mutex<Vec<(Network, Digest)>>> = OnceLock::new();

/// The rules of a network that its chain tag commits to, and on the Baryon
/// test network also its genesis block.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChainRules {
    pub network_id: u32,
    pub difficulty_rule: DifficultyRule,
    pub rules_epoch: u32,
    pub pow_algorithm: PowAlgorithm,
    pub genesis_difficulty: Difficulty,
    pub minimum_block_time: Timestamp,
    pub target_block_interval: Timestamp,
    pub futuredating_limit: Timestamp,

    /// See [`consensus_program_digests`].
    pub program_digests: Vec<Digest>,
}

impl ChainRules {
    /// The compiled rules of `network`. They never follow a stand-in that a
    /// test puts in place, neither for the difficulty switch nor for the
    /// consensus rule set, since the values computed from them are kept for
    /// the whole process.
    pub fn compiled(network: Network) -> Self {
        Self {
            network_id: network.id(),
            difficulty_rule: network.difficulty_rule(),
            rules_epoch: BARYON_RULES_EPOCH,
            pow_algorithm: network.pow_algorithm(),
            genesis_difficulty: network.genesis_difficulty(),
            minimum_block_time: network.minimum_block_time(),
            target_block_interval: network.target_block_interval(),
            futuredating_limit: FUTUREDATING_LIMIT,
            program_digests: consensus_program_digests(network),
        }
    }

    /// The field elements that the tag and the genesis commitment hash:
    /// every scalar at a fixed position, then the number of program digests
    /// and the digests.
    fn words(&self) -> Vec<BFieldElement> {
        let (pow_code, pow_parameter) = match self.pow_algorithm {
            PowAlgorithm::Tip5 => (0, 0),
            PowAlgorithm::RandomX { key_epoch_length } => (1, key_epoch_length),
        };
        let scalars = [
            u64::from(self.network_id),
            self.difficulty_rule.code(),
            self.difficulty_rule.parameter_millis(),
            u64::from(self.rules_epoch),
            pow_code,
            pow_parameter,
            self.minimum_block_time.to_millis(),
            self.target_block_interval.to_millis(),
            self.futuredating_limit.to_millis(),
        ];
        let num_digests = u64::try_from(self.program_digests.len()).unwrap_or(u64::MAX);

        scalars
            .into_iter()
            .chain(self.genesis_difficulty.into_iter().map(u64::from))
            .chain([num_digests])
            .map(BFieldElement::new)
            .chain(
                self.program_digests
                    .iter()
                    .flat_map(|digest| digest.values()),
            )
            .collect()
    }
}

/// The chain tag of `network`, computed once per process from the compiled
/// rules; `None` on every network but the Baryon networks.
pub fn chain_tag(network: Network) -> Option<String> {
    if !network.is_baryon_family() {
        return None;
    }

    let tag = once_per_network(&CHAIN_TAGS, network, || {
        chain_tag_of(
            network,
            Block::genesis_digest(network),
            &ChainRules::compiled(network),
        )
        .expect("a Baryon network has a chain tag")
    });

    Some(tag)
}

/// The chain tag of `network` on explicit inputs: the leading
/// [`CHAIN_TAG_LEN`] hexadecimal characters of a domain-separated Tip5 hash
/// of the rules and the genesis digest. `None` on every network but the
/// Baryon networks.
pub fn chain_tag_of(
    network: Network,
    genesis_digest: Digest,
    rules: &ChainRules,
) -> Option<String> {
    if !network.is_baryon_family() {
        return None;
    }

    let elements = rules.words().into_iter().chain(genesis_digest.values());
    let digest = tagged_hash("Baryon/chain-tag/v1", elements);

    Some(digest.to_hex().chars().take(CHAIN_TAG_LEN).collect())
}

/// The digest by which the genesis block of `network` commits to the
/// network's compiled [`ChainRules`], computed once per process; `None` on a
/// network whose genesis block commits to no rules (see
/// [`Network::genesis_commits_to_rules`]).
///
/// The rules hold everything that the chain tag covers except the genesis
/// digest itself, so a change that changes the tag of such a network also
/// changes its genesis block, and a node refuses a data directory of the old
/// one. The consensus programs read the genesis digest only as an input of
/// their claims, so the commitment does not depend on itself.
pub fn genesis_rules_commitment(network: Network) -> Option<Digest> {
    if !network.genesis_commits_to_rules() {
        return None;
    }

    let commitment = once_per_network(&GENESIS_COMMITMENTS, network, || {
        rules_commitment(&ChainRules::compiled(network))
    });

    Some(commitment)
}

/// [`genesis_rules_commitment`] on explicit rules.
pub fn rules_commitment(rules: &ChainRules) -> Digest {
    tagged_hash("Baryon/genesis-rules/v1", rules.words())
}

/// The digests of the consensus programs that pin the rules of `network`:
/// those whose claims a block on the network carries from height 1, and the
/// block program, whose proof shows that the claims hold. Over-inclusive on
/// purpose: a program the network's blocks do not need costs nothing here.
/// The variant of `PredecessorIsValid` is the network's, and the rule set is
/// the compiled one, never a test's override.
pub fn consensus_program_digests(network: Network) -> Vec<Digest> {
    let consensus_rule_set =
        ConsensusRuleSet::infer_from_compiled(network, BlockHeight::genesis().next());
    vec![
        single_proof_claim(Digest::default(), consensus_rule_set).program_digest,
        PredecessorIsValid::for_network(network).hash(),
        KnowsMutatorSet.hash(),
        SwbfUpdateAggregation::new().hash(),
        BlockProgram::program_hash_for(consensus_rule_set),
    ]
}

/// The value of `network` in `cache`, computed by `compute` if it is not
/// there yet. The lock is not held while `compute` runs.
fn once_per_network<T: Clone>(
    cache: &OnceLock<Mutex<Vec<(Network, T)>>>,
    network: Network,
    compute: impl FnOnce() -> T,
) -> T {
    let cache = cache.get_or_init(Default::default);
    let known = cache
        .lock()
        .unwrap()
        .iter()
        .find(|(known, _)| *known == network)
        .map(|(_, value)| value.clone());
    if let Some(value) = known {
        return value;
    }

    let value = compute();
    cache.lock().unwrap().push((network, value.clone()));

    value
}

/// A Tip5 hash of `elements` under `domain`.
fn tagged_hash(domain: &str, elements: impl IntoIterator<Item = BFieldElement>) -> Digest {
    let elements: Vec<BFieldElement> = domain
        .bytes()
        .map(|byte| BFieldElement::new(byte.into()))
        .chain(elements)
        .collect();

    Tip5::hash_varlen(&elements)
}

#[cfg(test)]
#[cfg_attr(coverage_nightly, coverage(off))]
mod tests {
    use neptune_primitives::mast_hash::MastHash;
    use neptune_primitives::network::BARYON_TESTNET_MOCK_DIFFICULTY_RULE;
    use tasm_lib::twenty_first::bfe_array;

    use super::*;
    use crate::block::block_appendix::BlockAppendix;
    use crate::block::test_helpers::invalid_empty_block;
    use crate::proof_abstractions::test_runtime::tokio_runtime;

    const BARYON_NETWORKS: [Network; 2] = [Network::Baryon, Network::BaryonTestnetMock];

    fn reset_rule() -> DifficultyRule {
        DifficultyRule::ResetToGenesis {
            interval: Timestamp::millis(1_176_000),
        }
    }

    /// Rules of the shape of the test network's, with made-up digests.
    fn sample_rules() -> ChainRules {
        ChainRules {
            network_id: Network::BaryonTestnetMock.id(),
            difficulty_rule: reset_rule(),
            rules_epoch: 1,
            pow_algorithm: PowAlgorithm::RandomX {
                key_epoch_length: 64,
            },
            genesis_difficulty: Difficulty::MINIMUM,
            minimum_block_time: Timestamp::millis(100),
            target_block_interval: Timestamp::millis(588_000),
            futuredating_limit: Timestamp::millis(60_001),
            program_digests: (0..5u64)
                .map(|i| Digest::new([BFieldElement::new(i + 1); Digest::LEN]))
                .collect(),
        }
    }

    /// The rules with one input changed, for each input.
    fn one_change_each(rules: &ChainRules) -> Vec<ChainRules> {
        let mut variants = vec![
            ChainRules {
                network_id: Network::Baryon.id(),
                ..rules.clone()
            },
            ChainRules {
                difficulty_rule: DifficultyRule::Controller,
                ..rules.clone()
            },
            ChainRules {
                difficulty_rule: DifficultyRule::ResetToGenesis {
                    interval: Timestamp::millis(1_176_001),
                },
                ..rules.clone()
            },
            ChainRules {
                rules_epoch: rules.rules_epoch + 1,
                ..rules.clone()
            },
            ChainRules {
                pow_algorithm: PowAlgorithm::Tip5,
                ..rules.clone()
            },
            ChainRules {
                pow_algorithm: PowAlgorithm::RandomX {
                    key_epoch_length: 65,
                },
                ..rules.clone()
            },
            ChainRules {
                genesis_difficulty: Difficulty::new([6001, 0, 0, 0, 0]),
                ..rules.clone()
            },
            ChainRules {
                minimum_block_time: Timestamp::millis(101),
                ..rules.clone()
            },
            ChainRules {
                target_block_interval: Timestamp::millis(588_001),
                ..rules.clone()
            },
            ChainRules {
                futuredating_limit: Timestamp::millis(60_002),
                ..rules.clone()
            },
            ChainRules {
                program_digests: rules.program_digests[1..].to_vec(),
                ..rules.clone()
            },
        ];
        let other_digest = Digest::new([BFieldElement::new(99); Digest::LEN]);
        variants.extend((0..rules.program_digests.len()).map(|changed| {
            let mut program_digests = rules.program_digests.clone();
            program_digests[changed] = other_digest;
            ChainRules {
                program_digests,
                ..rules.clone()
            }
        }));

        variants
    }

    #[test]
    fn upstream_networks_have_no_chain_tag() {
        for network in Network::all_networks().filter(|network| !network.is_baryon_family()) {
            assert_eq!(None, chain_tag(network), "{network}");
            assert_eq!(
                None,
                chain_tag_of(network, Digest::default(), &sample_rules()),
                "{network}"
            );
        }
    }

    #[test]
    fn the_two_baryon_networks_have_different_tags_of_the_right_form() {
        let tags = BARYON_NETWORKS.map(|network| chain_tag(network).unwrap());
        assert_ne!(tags[0], tags[1]);
        for tag in &tags {
            assert_eq!(CHAIN_TAG_LEN, tag.len());
            assert!(tag.bytes().all(|byte| byte.is_ascii_hexdigit()), "{tag}");
        }

        // Computed once, and the same each time.
        assert_eq!(
            tags,
            BARYON_NETWORKS.map(|network| chain_tag(network).unwrap())
        );
    }

    /// The tag changes with each input, so that a forgotten bump of the
    /// epoch still changes it when a program, a constant, the rule or the
    /// genesis block changes.
    #[test]
    fn the_tag_changes_with_each_input() {
        let network = Network::BaryonTestnetMock;
        let genesis = Digest::new([BFieldElement::new(7); Digest::LEN]);
        let rules = sample_rules();
        let base = chain_tag_of(network, genesis, &rules).unwrap();

        let other_genesis = Digest::new([BFieldElement::new(8); Digest::LEN]);
        assert_ne!(
            Some(base.clone()),
            chain_tag_of(network, other_genesis, &rules)
        );
        let variants = one_change_each(&rules);
        assert_eq!(11 + rules.program_digests.len(), variants.len());
        for (i, variant) in variants.iter().enumerate() {
            assert_ne!(
                Some(base.clone()),
                chain_tag_of(network, genesis, variant),
                "variant {i}"
            );
        }
    }

    #[test]
    fn the_running_tag_is_the_tag_of_the_compiled_inputs() {
        for network in BARYON_NETWORKS {
            assert_eq!(
                chain_tag_of(
                    network,
                    Block::genesis_digest(network),
                    &ChainRules::compiled(network),
                ),
                chain_tag(network),
                "{network}"
            );
        }
    }

    /// The compiled rules are the network's constants and programs, and no
    /// override of the consensus rule set in a test changes them.
    #[test]
    fn the_compiled_rules_are_the_networks_and_ignore_overrides() {
        for network in BARYON_NETWORKS {
            let rules = ChainRules::compiled(network);
            assert_eq!(network.id(), rules.network_id);
            assert_eq!(network.difficulty_rule(), rules.difficulty_rule);
            assert_eq!(BARYON_RULES_EPOCH, rules.rules_epoch);
            assert_eq!(network.pow_algorithm(), rules.pow_algorithm);
            assert_eq!(network.genesis_difficulty(), rules.genesis_difficulty);
            assert_eq!(network.minimum_block_time(), rules.minimum_block_time);
            assert_eq!(network.target_block_interval(), rules.target_block_interval);
            assert_eq!(FUTUREDATING_LIMIT, rules.futuredating_limit);
            assert_eq!(consensus_program_digests(network), rules.program_digests);
            assert_eq!(5, rules.program_digests.len());

            let overridden = tokio_runtime().block_on(
                ConsensusRuleSet::HardforkDelta
                    .overriding(async move { ChainRules::compiled(network) }),
            );
            assert_eq!(rules, overridden, "{network}");
        }
    }

    /// The program digests cover the program of every claim that a block at
    /// height 1 must carry, and the block program, whose proof shows that
    /// the claims hold.
    #[test]
    fn the_tag_covers_the_program_of_every_claim_and_the_block_program() {
        for network in BARYON_NETWORKS {
            let genesis = Block::genesis(network);
            let block = invalid_empty_block(&genesis, network);
            let height = block.header().height;
            let claims = BlockAppendix::consensus_claims(
                block.body(),
                height,
                genesis.hash(),
                &genesis.mutator_set_accumulator_after(network).unwrap(),
                network,
            );
            let digests = consensus_program_digests(network);
            assert!(claims.len() >= 2, "{network}");
            for claim in &claims {
                assert!(digests.contains(&claim.program_digest), "{network}");
            }

            let rule_set = ConsensusRuleSet::infer_from_compiled(network, height);
            assert!(
                digests.contains(&BlockProgram::program_hash_for(rule_set)),
                "{network}"
            );
            assert!(digests.contains(&BlockProgram.hash()), "{network}");
        }
    }

    /// The genesis block of the Baryon test network commits to its rules,
    /// so that a change of the switch, of a constant or of a consensus
    /// program, or a bump of the epoch, gives it another genesis block, and
    /// a node refuses the old data directory.
    #[test]
    fn the_test_network_genesis_commits_to_its_rules() {
        let network = Network::BaryonTestnetMock;
        let rules = ChainRules::compiled(network);
        assert_eq!(BARYON_TESTNET_MOCK_DIFFICULTY_RULE, rules.difficulty_rule);
        let commitment = genesis_rules_commitment(network).unwrap();
        assert_eq!(rules_commitment(&rules), commitment);
        assert_eq!(commitment, Block::genesis(network).header().pow.root);

        // Every other input gives another commitment.
        let variants = one_change_each(&rules);
        assert_eq!(11 + rules.program_digests.len(), variants.len());
        for (i, variant) in variants.iter().enumerate() {
            assert_ne!(commitment, rules_commitment(variant), "variant {i}");
        }

        // The commitment is part of the genesis digest.
        let mut header = *Block::genesis(network).header();
        header.pow.root = rules_commitment(&variants[1]);
        assert_ne!(
            Block::genesis(network).header().mast_hash(),
            header.mast_hash()
        );
    }

    /// Every other network keeps upstream's genesis header, so its genesis
    /// digest is unchanged.
    #[test]
    fn other_genesis_headers_commit_to_no_rules() {
        // Upstream's proof-of-work root of the genesis header: the mutator
        // set hash after block 21310 of the legacy chain.
        let upstream_root = Digest::new(bfe_array![
            0x49b65c974fa81f3eu64,
            0x6f2f87aec83ada68u64,
            0x236af11c284ed263u64,
            0xc5965b6ae3644d10u64,
            0x0f5a2b594d4b810au64
        ]);
        for network in [
            Network::Main,
            Network::TestnetMock,
            Network::RegTest,
            Network::Testnet(0),
            Network::Baryon,
        ] {
            assert_eq!(None, genesis_rules_commitment(network), "{network}");
            assert_eq!(
                upstream_root,
                Block::genesis(network).header().pow.root,
                "{network}"
            );
        }
    }
}
