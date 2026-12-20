// Modified by the Baryon project, 2026: added the Baryon and
// BaryonTestnetMock networks, the proof-of-work algorithm of each network,
// and whether each network has lustration (docs/design/emission.md, 5.3);
// the test network's launch date, and with it its genesis, moves at each
// reset of the test network; the difficulty rule of each network, with the
// test network's rule as a switch, whether a network's genesis block commits
// to its rules, and the pinned bootstrap entries of the Baryon networks
// (docs/design/test-network.md); a rehearsal build, made with the cargo
// feature `rehearsal-genesis`, gives the test network the launch date it was
// built for, which must differ from the public one, and no bootstrap entry.

use std::fmt;
use std::str::FromStr;

use get_size2::GetSize;
use serde::Deserialize;
use serde::Serialize;
use tasm_lib::twenty_first::math::b_field_element::BFieldElement;

use crate::difficulty_control::Difficulty;
use crate::timestamp::Timestamp;

#[derive(
    Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, Default, strum::EnumIs, GetSize,
)]
#[non_exhaustive]
pub enum Network {
    /// Main net. Feature-complete: Uses real PoW mining and real proofs.
    #[default]
    Main,

    /// Public test network that utilizes mock proofs and difficulty resets so
    /// that mining is possible without high-end hardware.
    TestnetMock,

    /// Network for individual unit and integration tests. Uses mock proofs so
    /// tests can be run without relying on expensive-to-compute cryptographic
    /// proof.
    ///
    /// This network is considered local and is intended for integration testing
    /// on local network.
    RegTest,

    /// Feature-complete
    ///
    /// For integration tests involving multiple nodes over a network.
    ///
    /// All these networks are considered global and are intended for
    /// integration testing without the risk of losing real money.
    Testnet(u8),

    /// Baryon main net: a fresh chain with no premine, real PoW and real
    /// proofs, on the latest consensus rules from block 1.
    Baryon,

    /// Baryon public test network with mock proofs, so that it can be mined
    /// and used without high-end hardware. Its coins have no value.
    BaryonTestnetMock,
}

/// The proof-of-work algorithm of a network.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PowAlgorithm {
    /// Upstream's rule: the Tip5 hash of the block must not exceed the target
    /// that the difficulty dictates.
    Tip5,

    /// RandomX over the Tip5 hash of the block, checked natively by every
    /// node. The RandomX key changes every `key_epoch_length` blocks. The
    /// rule is defined in the Baryon project's `docs/design/randomx.md`.
    RandomX { key_epoch_length: u64 },
}

/// How the difficulty of a block follows from its parent's
/// (docs/design/test-network.md).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DifficultyRule {
    /// The difficulty controller alone
    /// ([`difficulty_control`](crate::difficulty_control::difficulty_control)),
    /// as on upstream's main net.
    Controller,

    /// The controller, except that a block dated `interval` or more after its
    /// parent carries the network's genesis difficulty. Only a mock-proof
    /// network may have it: the proven block rules have no reset branch.
    ResetToGenesis { interval: Timestamp },
}

impl DifficultyRule {
    /// A number that names the variant of the rule. The chain tag and the
    /// genesis block of the Baryon test network commit to it.
    pub const fn code(&self) -> u64 {
        match self {
            DifficultyRule::Controller => 0,
            DifficultyRule::ResetToGenesis { .. } => 1,
        }
    }

    /// The parameter of the rule in milliseconds, zero for a rule without
    /// one. The chain tag and the genesis block of the Baryon test network
    /// commit to it.
    pub const fn parameter_millis(&self) -> u64 {
        match self {
            DifficultyRule::Controller => 0,
            DifficultyRule::ResetToGenesis { interval } => interval.to_millis(),
        }
    }
}

/// The difficulty rule of the Baryon test network: a switch that a one-line
/// change flips (docs/design/test-network.md). Today's rule gives a block
/// dated twice the target block interval or more after its parent the
/// genesis difficulty. The genesis block of the test network commits to the
/// rule, so a change of the switch gives the test network a new genesis
/// block, and a node refuses a data directory of the old one.
pub const BARYON_TESTNET_MOCK_DIFFICULTY_RULE: DifficultyRule = DifficultyRule::ResetToGenesis {
    interval: Timestamp::millis(1_176_000),
};

/// The pinned bootstrap entries of the Baryon test network: libp2p addresses
/// that end in the entry's peer id, `/ip4/<address>/tcp/9801/p2p/<peer id>`.
/// Empty until the key of the test network's seed node exists. A rehearsal
/// build compiles none of them (see [`REHEARSAL_GENESIS`]).
const BARYON_TESTNET_MOCK_BOOTSTRAP: &[&str] = &[];

/// Whether this is a rehearsal build, made with the cargo feature
/// `rehearsal-genesis` for a rehearsal of the test network's launch. Such a
/// build gives the Baryon test network the launch date it was built for, and
/// with it another genesis block, compiles no bootstrap entry, and keeps the
/// network's data in a folder of its own, so that it never reaches the
/// public test network. Release builds never have it.
pub const REHEARSAL_GENESIS: bool = cfg!(feature = "rehearsal-genesis");

/// The launch date of a rehearsal build, in milliseconds since the Unix
/// epoch, read at compile time from the variable `BARYON_REHEARSAL_LAUNCH_MS`.
/// A build with the feature does not compile without the variable, nor with
/// one that holds anything but decimal digits.
#[cfg(feature = "rehearsal-genesis")]
const BARYON_TESTNET_MOCK_REHEARSAL_LAUNCH_MS: u64 = parse_decimal_millis(env!(
    "BARYON_REHEARSAL_LAUNCH_MS",
    "a build with the feature rehearsal-genesis needs BARYON_REHEARSAL_LAUNCH_MS: the \
     rehearsal's launch date in milliseconds since the Unix epoch"
));

/// The launch date of the Baryon test network, in milliseconds since the
/// Unix epoch: 20 December 2026, 00:00:00 UTC (see [`Network::launch_date`]).
const BARYON_TESTNET_MOCK_LAUNCH_MS: u64 = 1797724800000;

// A rehearsal build at the public launch date would have the public genesis
// and chain tag, and would join the public test network.
#[cfg(feature = "rehearsal-genesis")]
const _: () = assert!(
    BARYON_TESTNET_MOCK_REHEARSAL_LAUNCH_MS != BARYON_TESTNET_MOCK_LAUNCH_MS,
    "BARYON_REHEARSAL_LAUNCH_MS must differ from the public launch date of the test network"
);

/// The number that `digits` spells in decimal: one or more of the digits 0
/// to 9 and nothing else, at most `u64::MAX`. Evaluated at compile time for
/// the launch date of a rehearsal build, where a panic stops the build.
#[cfg(any(test, feature = "rehearsal-genesis"))]
const fn parse_decimal_millis(digits: &str) -> u64 {
    let bytes = digits.as_bytes();
    assert!(!bytes.is_empty(), "BARYON_REHEARSAL_LAUNCH_MS is empty");

    let mut value: u64 = 0;
    let mut i = 0;
    while i < bytes.len() {
        let digit = match bytes[i] {
            b'0' => 0,
            b'1' => 1,
            b'2' => 2,
            b'3' => 3,
            b'4' => 4,
            b'5' => 5,
            b'6' => 6,
            b'7' => 7,
            b'8' => 8,
            b'9' => 9,
            _ => panic!("BARYON_REHEARSAL_LAUNCH_MS must hold decimal digits only"),
        };
        value = match value.checked_mul(10) {
            Some(tens) => match tens.checked_add(digit) {
                Some(sum) => sum,
                None => panic!("BARYON_REHEARSAL_LAUNCH_MS is too large"),
            },
            None => panic!("BARYON_REHEARSAL_LAUNCH_MS is too large"),
        };
        i += 1;
    }

    value
}

impl Network {
    pub fn id(&self) -> u32 {
        match self {
            Network::Main => 0u32,
            Network::TestnetMock => 1u32,
            Network::RegTest => 2u32,
            Network::Testnet(i) => 3u32 + u32::from(*i),
            // "bryn" and "bryt" in ASCII: far from upstream's ids 0..=258.
            Network::Baryon => 0x6272_796e_u32,
            Network::BaryonTestnetMock => 0x6272_7974_u32,
        }
    }

    /// Whether this is one of the Baryon networks (a fresh chain without
    /// upstream's premine, reboot history or redemption fund).
    pub fn is_baryon_family(&self) -> bool {
        matches!(self, Self::Baryon | Self::BaryonTestnetMock)
    }

    /// The proof-of-work algorithm that the blocks of this network must
    /// satisfy.
    ///
    /// The match has no wildcard arm on purpose: a network that is added
    /// later must be given its algorithm here before the code compiles.
    pub const fn pow_algorithm(&self) -> PowAlgorithm {
        match self {
            Network::Main | Network::TestnetMock | Network::RegTest | Network::Testnet(_) => {
                PowAlgorithm::Tip5
            }
            Network::Baryon => PowAlgorithm::RandomX {
                key_epoch_length: 2048,
            },
            Network::BaryonTestnetMock => PowAlgorithm::RandomX {
                key_epoch_length: 64,
            },
        }
    }

    /// Whether the blocks of this network carry RandomX work instead of
    /// upstream's Tip5 work.
    pub const fn uses_randomx(&self) -> bool {
        matches!(self.pow_algorithm(), PowAlgorithm::RandomX { .. })
    }

    /// Whether the network has upstream's lustration rules: the lustration
    /// status in the block header, the lustration announcements and the
    /// lustration counter. The Baryon networks have none of them
    /// (docs/design/emission.md, 5.3).
    ///
    /// The match has no wildcard arm on purpose: a network that is added
    /// later must be given its lustration rule here before the code compiles.
    pub const fn uses_lustration(&self) -> bool {
        match self {
            Network::Main | Network::TestnetMock | Network::RegTest | Network::Testnet(_) => true,
            Network::Baryon | Network::BaryonTestnetMock => false,
        }
    }

    /// How the difficulty of a block on this network follows from its
    /// parent's (docs/design/test-network.md).
    ///
    /// The match has no wildcard arm on purpose: a network that is added
    /// later must be given its difficulty rule here before the code compiles.
    pub const fn difficulty_rule(&self) -> DifficultyRule {
        match self {
            Network::Main | Network::RegTest | Network::Testnet(_) | Network::Baryon => {
                DifficultyRule::Controller
            }
            // Twice the target block interval; a test checks it.
            Network::TestnetMock => DifficultyRule::ResetToGenesis {
                interval: Timestamp::millis(1_176_000),
            },
            Network::BaryonTestnetMock => BARYON_TESTNET_MOCK_DIFFICULTY_RULE,
        }
    }

    /// Whether the genesis block of this network commits to the network's
    /// rules: its difficulty rule, the epoch of its native-only rules, its
    /// proof-of-work algorithm, the native constants of block validity and
    /// the digests of its consensus programs, so that a change of any of
    /// them gives the network another genesis block
    /// (docs/design/test-network.md). True only on the Baryon test network,
    /// whose difficulty rule is a switch.
    ///
    /// The match has no wildcard arm on purpose: a network that is added
    /// later must be given its answer here before the code compiles.
    pub const fn genesis_commits_to_rules(&self) -> bool {
        match self {
            Network::Main
            | Network::TestnetMock
            | Network::RegTest
            | Network::Testnet(_)
            | Network::Baryon => false,
            Network::BaryonTestnetMock => true,
        }
    }

    /// The pinned bootstrap entries of a Baryon network: libp2p addresses
    /// that end in the peer id of the node behind them, so that a node
    /// refuses a connection from any other key at that address
    /// (docs/design/test-network.md). Empty on every upstream network, whose
    /// bootstrap lists stay where upstream keeps them, and on the Baryon main
    /// network, which has not launched. Empty on the test network as well in
    /// a rehearsal build (see [`REHEARSAL_GENESIS`]).
    ///
    /// The match has no wildcard arm on purpose: a network that is added
    /// later must be given its list here before the code compiles.
    pub const fn baryon_bootstrap_peers(&self) -> &'static [&'static str] {
        match self {
            Network::Main
            | Network::TestnetMock
            | Network::RegTest
            | Network::Testnet(_)
            | Network::Baryon => &[],
            Network::BaryonTestnetMock => {
                if REHEARSAL_GENESIS {
                    &[]
                } else {
                    BARYON_TESTNET_MOCK_BOOTSTRAP
                }
            }
        }
    }

    /// Whether this build gives the network a rehearsal genesis: only the
    /// Baryon test network, and only in a rehearsal build (see
    /// [`REHEARSAL_GENESIS`]).
    ///
    /// The match has no wildcard arm on purpose: a network that is added
    /// later must be given its answer here before the code compiles.
    pub const fn has_rehearsal_genesis(&self) -> bool {
        match self {
            Network::Main
            | Network::TestnetMock
            | Network::RegTest
            | Network::Testnet(_)
            | Network::Baryon => false,
            Network::BaryonTestnetMock => REHEARSAL_GENESIS,
        }
    }

    pub fn launch_date(&self) -> Timestamp {
        match self {
            // A rehearsal build: the launch date it was built for.
            #[cfg(feature = "rehearsal-genesis")]
            Self::BaryonTestnetMock => {
                Timestamp(BFieldElement::new(BARYON_TESTNET_MOCK_REHEARSAL_LAUNCH_MS))
            }
            // 20 December 2026, 00:00:00 UTC. Provisional: it moved from
            // 13 December 2026 with the removal of lustration, so that a node
            // refuses the data directory of the earlier test chain, and it
            // becomes the announced start time of the public test network.
            #[cfg(not(feature = "rehearsal-genesis"))]
            Self::BaryonTestnetMock => Timestamp(BFieldElement::new(BARYON_TESTNET_MOCK_LAUNCH_MS)),
            // Placeholder: there is no Baryon main-net launch date. One is set
            // only after Triton VM has gone 6-12 months without a soundness
            // advisory and an external audit has covered the Triton AIR, the
            // tasm-lib recursive verifier, the consensus programs and the
            // note-encryption KEM; it is published in advance.
            Self::Baryon => Timestamp(BFieldElement::new(1797120000000u64)),
            // 5 August 2025, 19:00:00 UTC
            _ => Timestamp(BFieldElement::new(1754420400000u64)),
        }
    }

    /// indicates if the network uses mock proofs
    ///
    /// mock proofs enable transactions and blocks to be created quickly but
    /// must only be used for testing purposes.
    pub fn use_mock_proof(&self) -> bool {
        matches!(
            self,
            Self::RegTest | Self::TestnetMock | Self::BaryonTestnetMock
        )
    }

    /// Indicates if network allows for mocked PoW
    pub fn allows_mock_pow(self) -> bool {
        matches!(self, Network::RegTest)
    }

    /// indicates max duration between blocks before difficulty reset, if any.
    ///
    /// The difficulty is reset to genesis difficulty on the mock network any
    /// time the duration between a block and the previous block is >= twice the
    /// target interval ie 19.6 minutes. Only a mock-proof network may reset:
    /// the proven block rules have no reset branch.
    ///
    /// Baryon: read from [`Self::difficulty_rule`]; the Baryon test network
    /// resets while its switch, [`BARYON_TESTNET_MOCK_DIFFICULTY_RULE`], says
    /// so.
    ///
    /// - testnet-mock: Some(19.6 minutes)
    /// - baryon-testnet-mock: Some(19.6 minutes) under today's switch
    /// - mainnet, testnet, others: None
    pub fn difficulty_reset_interval(&self) -> Option<Timestamp> {
        match self.difficulty_rule() {
            DifficultyRule::Controller => None,
            DifficultyRule::ResetToGenesis { interval } => Some(interval),
        }
    }

    /// difficulty setting for the Genesis block
    pub fn genesis_difficulty(&self) -> Difficulty {
        match *self {
            // Baryon main: placeholder equal to upstream's main net, to be
            // set from the test network's hash rate before launch.
            Self::Main | Self::Baryon => Difficulty::new([100_000_000, 0, 0, 0, 0]),
            Self::Testnet(0) => Difficulty::new([100_000, 0, 0, 0, 0]),
            _ => Difficulty::MINIMUM,
        }
    }

    /// minimum time between blocks.
    ///
    /// Blocks spaced apart by less than this amount of time are not valid.
    pub fn minimum_block_time(&self) -> Timestamp {
        match *self {
            Self::RegTest => Timestamp::millis(1),
            Self::TestnetMock | Self::BaryonTestnetMock => Timestamp::millis(100),
            Self::Main | Self::Testnet(_) | Self::Baryon => Timestamp::seconds(60),
        }
    }

    /// desired/average time between blocks.
    pub fn target_block_interval(&self) -> Timestamp {
        match *self {
            Self::RegTest => Timestamp::millis(100),
            Self::Main
            | Self::Testnet(_)
            | Self::TestnetMock
            | Self::Baryon
            | Self::BaryonTestnetMock => Timestamp::millis(588000),
        }
    }
}

impl fmt::Display for Network {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let string = match self {
            Network::TestnetMock => "testnet-mock".to_string(),
            Network::Testnet(i) => format!("testnet-{i}"),
            Network::RegTest => "regtest".to_string(),
            Network::Main => "main".to_string(),
            Network::Baryon => "baryon".to_string(),
            Network::BaryonTestnetMock => "baryon-testnet-mock".to_string(),
        };
        write!(f, "{}", string)
    }
}

impl FromStr for Network {
    type Err = String;
    fn from_str(input: &str) -> Result<Network, String> {
        match input {
            "testnet-mock" => Ok(Network::TestnetMock),
            "testnet" => Ok(Network::Testnet(0)), // default to 0
            "regtest" => Ok(Network::RegTest),
            "main" => Ok(Network::Main),
            "baryon" => Ok(Network::Baryon),
            "baryon-testnet-mock" => Ok(Network::BaryonTestnetMock),
            _ => {
                if let Some(stripped) = input.strip_prefix("testnet-") {
                    match stripped.parse::<u8>() {
                        Ok(id) => Ok(Network::Testnet(id)),
                        Err(_) => Err(format!("Invalid testnet ID in '{}'", input)),
                    }
                } else {
                    Err(format!("Failed to parse '{}' as network", input))
                }
            }
        }
    }
}

#[cfg(any(test, feature = "test-helpers"))]
pub mod arbitrary {
    use proptest::prelude::BoxedStrategy;
    use proptest::prelude::Strategy;
    use proptest_arbitrary_interop::arb;

    use super::*;

    impl Network {
        pub fn arbitrary() -> BoxedStrategy<Self> {
            let determinant_strategy = 0..6;
            let distinguisher_strategy = arb::<u8>();

            (determinant_strategy, distinguisher_strategy)
                .prop_map(|(determinant, distinguisher)| match determinant {
                    0 => Network::TestnetMock,
                    1 => Network::Testnet(distinguisher),
                    2 => Network::RegTest,
                    3 => Network::Main,
                    4 => Network::Baryon,
                    5 => Network::BaryonTestnetMock,
                    _ => unreachable!("all networks accounted for"),
                })
                .boxed()
        }
    }
}

#[cfg(any(test, feature = "test-helpers"))]
impl Network {
    pub fn all_networks() -> impl Iterator<Item = Self> {
        [
            Self::Main,
            Self::TestnetMock,
            Self::RegTest,
            Self::Baryon,
            Self::BaryonTestnetMock,
        ]
        .into_iter()
        .chain((0..=u8::MAX).map(Self::Testnet))
    }
}

#[cfg(test)]
#[cfg_attr(coverage_nightly, coverage(off))]
mod tests {
    use std::collections::HashSet;

    use super::*;

    #[test]
    fn main_id() {
        assert_eq!(0, Network::Main.id());
    }

    #[test]
    fn baryon_networks_round_trip_and_differ_from_upstream() {
        for network in [Network::Baryon, Network::BaryonTestnetMock] {
            assert_eq!(network, network.to_string().parse::<Network>().unwrap());
            assert!(network.is_baryon_family());
        }
        assert!(!Network::Baryon.use_mock_proof());
        assert!(Network::BaryonTestnetMock.use_mock_proof());
        assert!(!Network::Main.is_baryon_family());
    }

    #[test]
    fn only_the_baryon_networks_use_randomx() {
        for network in Network::all_networks() {
            let expected = match network {
                Network::Baryon => PowAlgorithm::RandomX {
                    key_epoch_length: 2048,
                },
                Network::BaryonTestnetMock => PowAlgorithm::RandomX {
                    key_epoch_length: 64,
                },
                _ => PowAlgorithm::Tip5,
            };
            assert_eq!(expected, network.pow_algorithm(), "network {network}");
            assert_eq!(
                expected != PowAlgorithm::Tip5,
                network.uses_randomx(),
                "network {network}"
            );
        }
        assert_eq!(
            2,
            Network::all_networks()
                .filter(Network::uses_randomx)
                .count()
        );
    }

    /// Baryon: upstream's networks keep upstream's difficulty rules; the
    /// Baryon test network has its switch, and the Baryon main network the
    /// controller alone.
    #[test]
    fn difficulty_rules_are_these() {
        let twice_the_target = |network: Network| network.target_block_interval() * 2;
        for network in Network::all_networks() {
            let expected = match network {
                Network::TestnetMock => DifficultyRule::ResetToGenesis {
                    interval: twice_the_target(network),
                },
                Network::BaryonTestnetMock => BARYON_TESTNET_MOCK_DIFFICULTY_RULE,
                _ => DifficultyRule::Controller,
            };
            assert_eq!(expected, network.difficulty_rule(), "network {network}");
        }

        // The literals are twice the target block interval, as upstream's
        // reset interval was computed.
        assert_eq!(
            Some(twice_the_target(Network::TestnetMock)),
            Network::TestnetMock.difficulty_reset_interval()
        );
        if let DifficultyRule::ResetToGenesis { interval } = BARYON_TESTNET_MOCK_DIFFICULTY_RULE {
            assert_eq!(twice_the_target(Network::BaryonTestnetMock), interval);
        }
    }

    /// Baryon: the reset interval follows from the difficulty rule, so
    /// upstream's networks keep theirs.
    #[test]
    fn difficulty_reset_interval_follows_from_the_rule() {
        for network in Network::all_networks() {
            let expected = match network.difficulty_rule() {
                DifficultyRule::Controller => None,
                DifficultyRule::ResetToGenesis { interval } => Some(interval),
            };
            assert_eq!(
                expected,
                network.difficulty_reset_interval(),
                "network {network}"
            );
        }
        assert_eq!(None, Network::Main.difficulty_reset_interval());
        assert_eq!(None, Network::RegTest.difficulty_reset_interval());
        assert_eq!(None, Network::Testnet(0).difficulty_reset_interval());
        assert_eq!(None, Network::Baryon.difficulty_reset_interval());
        assert_eq!(
            Some(Timestamp::millis(1_176_000)),
            Network::TestnetMock.difficulty_reset_interval()
        );
    }

    #[test]
    fn difficulty_rule_codes_and_parameters_differ() {
        let rules = [
            DifficultyRule::Controller,
            DifficultyRule::ResetToGenesis {
                interval: Timestamp::millis(1_176_000),
            },
            DifficultyRule::ResetToGenesis {
                interval: Timestamp::millis(1_176_001),
            },
        ];
        let encoded: HashSet<(u64, u64)> = rules
            .iter()
            .map(|rule| (rule.code(), rule.parameter_millis()))
            .collect();
        assert_eq!(rules.len(), encoded.len());
    }

    #[test]
    fn only_the_baryon_test_network_commits_its_genesis_to_its_rules() {
        for network in Network::all_networks() {
            assert_eq!(
                network == Network::BaryonTestnetMock,
                network.genesis_commits_to_rules(),
                "network {network}"
            );
        }
    }

    #[test]
    fn bootstrap_lists_are_empty_except_on_baryon_testnet_mock() {
        for network in Network::all_networks() {
            if network == Network::BaryonTestnetMock {
                let expected: &[&str] = if REHEARSAL_GENESIS {
                    &[]
                } else {
                    BARYON_TESTNET_MOCK_BOOTSTRAP
                };
                assert_eq!(expected, network.baryon_bootstrap_peers());
            } else {
                assert!(
                    network.baryon_bootstrap_peers().is_empty(),
                    "network {network}"
                );
            }
        }
    }

    /// Baryon: only the test network has a rehearsal genesis, and only in a
    /// rehearsal build.
    #[test]
    fn only_the_test_network_of_a_rehearsal_build_has_a_rehearsal_genesis() {
        for network in Network::all_networks() {
            assert_eq!(
                REHEARSAL_GENESIS && network == Network::BaryonTestnetMock,
                network.has_rehearsal_genesis(),
                "network {network}"
            );
        }
    }

    /// Baryon: the launch date of a rehearsal build is read as decimal
    /// digits, up to `u64::MAX`.
    #[test]
    fn rehearsal_launch_dates_are_read_as_decimal_digits() {
        assert_eq!(0, parse_decimal_millis("0"));
        assert_eq!(7, parse_decimal_millis("007"));
        assert_eq!(1797724800000, parse_decimal_millis("1797724800000"));
        assert_eq!(u64::MAX, parse_decimal_millis("18446744073709551615"));
    }

    #[test]
    #[should_panic(expected = "is empty")]
    fn an_empty_rehearsal_launch_date_is_refused() {
        parse_decimal_millis("");
    }

    #[test]
    fn a_rehearsal_launch_date_with_another_character_is_refused() {
        for digits in [
            "1797724800000ms",
            "+1797724800000",
            "-1",
            " 1797724800000",
            "1797724800000\n",
            "1_797_724_800_000",
            "1.5",
            "0x10",
        ] {
            let outcome = std::panic::catch_unwind(|| parse_decimal_millis(digits));
            assert!(outcome.is_err(), "{digits:?}");
        }
    }

    #[test]
    #[should_panic(expected = "too large")]
    fn a_rehearsal_launch_date_beyond_u64_is_refused() {
        parse_decimal_millis("18446744073709551616");
    }

    /// Baryon: a rehearsal build launches its test network at the date it
    /// was built for and compiles no bootstrap entry. Runs only in such a
    /// build.
    #[cfg(feature = "rehearsal-genesis")]
    #[test]
    fn a_rehearsal_build_launches_at_its_own_date_without_a_bootstrap_entry() {
        assert!(REHEARSAL_GENESIS);
        let launch = parse_decimal_millis(env!("BARYON_REHEARSAL_LAUNCH_MS"));
        assert_eq!(
            Timestamp(BFieldElement::new(launch)),
            Network::BaryonTestnetMock.launch_date()
        );
        assert!(Network::BaryonTestnetMock
            .baryon_bootstrap_peers()
            .is_empty());
    }

    #[test]
    fn expected_num_networks() {
        assert_eq!(261usize, Network::all_networks().count());
    }

    #[test]
    fn can_parse() {
        assert_eq!(Network::Main, Network::from_str("main").unwrap());
        assert_eq!(Network::Testnet(0), Network::from_str("testnet-0").unwrap());
        assert_eq!(
            Network::Testnet(42),
            Network::from_str("testnet-42").unwrap()
        );
        assert_eq!(
            Network::Testnet(255),
            Network::from_str("testnet-255").unwrap()
        );
    }

    #[test]
    fn no_parse_garbage() {
        assert!(Network::from_str("mainnn").is_err());
        assert!(Network::from_str("man").is_err());
        assert!(Network::from_str("testnet-777777777777777777777").is_err());
        assert!(Network::from_str("testnet-256").is_err());
        assert!(Network::from_str("Main").is_err());
        assert!(Network::from_str("").is_err());
        assert!(Network::from_str("testnet42").is_err());
        assert!(Network::from_str("testnet0").is_err());
        assert!(Network::from_str("0").is_err());
    }

    #[test]
    fn all_ids_unique() {
        let mut seen: HashSet<u32, _> = HashSet::new();
        for network in Network::all_networks() {
            assert!(
                seen.insert(network.id()),
                "All IDs must be unique. network {network} has non-unique ID."
            );
        }
    }
}
