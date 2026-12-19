// Modified by the Baryon project, 2026: added the Baryon and
// BaryonTestnetMock networks, and the proof-of-work algorithm of each network.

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

    pub fn launch_date(&self) -> Timestamp {
        match self {
            // 13 December 2026, 00:00:00 UTC
            Self::BaryonTestnetMock => Timestamp(BFieldElement::new(1797120000000u64)),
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
    /// - testnet-mock: Some(19.6 minutes)
    /// - mainnet, testnet, others: None
    pub fn difficulty_reset_interval(&self) -> Option<Timestamp> {
        match *self {
            Self::TestnetMock | Self::BaryonTestnetMock => Some(self.target_block_interval() * 2),
            _ => None,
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
