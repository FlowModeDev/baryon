// Modified by the Baryon project, 2026: on the Baryon networks the extra data
// of a handshake ends in the node's chain tag, and a handshake whose chain tag
// differs from the local one, or that carries none, is refused
// (docs/design/test-network.md).

use std::fmt::Display;
use std::ops::Deref;
use std::time::Duration;
use std::time::SystemTime;

use arraystring::ArrayString;
use arraystring::typenum::U30;
use arraystring::typenum::U255;
use neptune_consensus::block::block_header::BlockHeader;
use neptune_consensus::block::chain_tag::CHAIN_TAG_LEN;
use neptune_primitives::network::Network;
use serde::Deserialize;
use serde::Serialize;

/// Maximum tolerated clock difference between two peers during the handshake.
const PEER_TIME_DIFFERENCE_THRESHOLD: Duration = Duration::from_secs(90);

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub struct VersionString(ArrayString<U30>);

impl Deref for VersionString {
    type Target = ArrayString<U30>;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl Display for VersionString {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}

impl VersionString {
    pub fn new_from_str(s: &str) -> Self {
        let array_string = ArrayString::<U30>::from_chars(s.chars());
        Self(array_string)
    }

    /// Whether a peer of this version announces new blocks with
    /// [`PeerMessage::BlockNotificationWithPowWitness`](super::PeerMessage::BlockNotificationWithPowWitness)
    /// rather than
    /// [`PeerMessage::BlockNotification`](super::PeerMessage::BlockNotification),
    /// and expects the same of its peers. True for every version above
    /// 0.19.0.
    pub fn announces_blocks_with_pow(self) -> bool {
        self.is_above_0_19_0()
    }

    /// Whether a peer of this version sends no transactions to a peer whose
    /// handshake declines them. True for every version above 0.19.0.
    pub fn honors_tx_relay_flag(self) -> bool {
        self.is_above_0_19_0()
    }

    fn is_above_0_19_0(self) -> bool {
        semver::Version::parse(&self).is_ok_and(|version| version > semver::Version::new(0, 19, 0))
    }

    /// Whether a peer of this version understands
    /// [`PeerMessage::BlockProposalNotificationRequest`](super::PeerMessage::BlockProposalNotificationRequest).
    /// True for every version above 0.19.3.
    pub fn answers_block_proposal_notification_requests(self) -> bool {
        semver::Version::parse(&self).is_ok_and(|version| version > semver::Version::new(0, 19, 3))
    }

    pub fn versions_are_compatible(own: Self, other: Self) -> bool {
        let own = semver::Version::parse(&own)
            .unwrap_or_else(|_| panic!("Must be able to parse own version string. Got: {own}"));
        let Ok(other) = semver::Version::parse(&other) else {
            return false;
        };

        // Cannot connect two different versions on either side of 0.17.0
        if own.major == 0 && other.major == 0 {
            const LATEST_ACTIVATED_HARDFORK_V: u64 = 17;
            let own_is_less = own.minor < LATEST_ACTIVATED_HARDFORK_V;
            let other_is_more = other.minor >= LATEST_ACTIVATED_HARDFORK_V;
            if own_is_less && other_is_more {
                return false;
            }

            let own_is_more = own.minor >= LATEST_ACTIVATED_HARDFORK_V;
            let other_is_less = other.minor < LATEST_ACTIVATED_HARDFORK_V;
            if own_is_more && other_is_less {
                return false;
            }
        }

        true
    }
}

/// Handshake flags, one character each at a fixed position. A string too
/// short to hold a flag reads as that flag's default.
pub type ExtraDataString = ArrayString<U255>;

/// `'0'` at this position means the node declines transactions from peers.
const TX_RELAY_FLAG_POSITION: usize = 0;
const NO_TX_RELAY: char = '0';
const TX_RELAY: char = '1';

/// `'0'` at this position means the node does not serve its archival
/// mutator set; any other character is `'1'` plus the hashes, as a power of
/// two, a request for it must contain.
const AMS_WORK_POSITION: usize = 1;
const NO_AMS: char = '0';
const AMS_WORK_BASE: u8 = b'1';

/// Baryon: the character that precedes the chain tag at the end of the extra
/// data (docs/design/test-network.md).
const CHAIN_TAG_SEPARATOR: char = '/';

/// Datastruct defining the handshake peers exchange when establishing a new
/// connection.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct HandshakeData {
    pub tip_header: BlockHeader,
    pub listen_port: Option<u16>,
    pub network: Network,
    pub instance_id: u128,
    pub version: VersionString,
    pub is_archival_node: bool,

    /// Indicates whether node acts as a bootstrapping node in a network
    /// context.
    pub is_bootstrapper_node: bool,

    /// Client's timestamp when the handshake was generated. Can be used to
    /// compare own timestamp to peer's or to a list of peers.
    pub timestamp: SystemTime,

    /// Flags added after the other fields, one character each if possible.
    /// Otherwise, as few characters as possible, and statically sized.
    pub extra_data: ExtraDataString,
}

#[derive(Debug, Clone, Copy, Eq, PartialEq, thiserror::Error)]
pub enum HandshakeValidationError {
    #[error("connect to self")]
    SelfConnect,

    #[error("local network ({local}) =/= remote network {remote}")]
    NetworkMismatch { local: Network, remote: Network },

    #[error("local version ({local}) is incompatible with remote version ({remote})")]
    IncompatibleVersion {
        local: VersionString,
        remote: VersionString,
    },

    #[error("clock difference between local and remote too large")]
    ExcessiveClockDifference {
        local: SystemTime,
        remote: SystemTime,
    },

    /// Baryon: on the Baryon networks only.
    #[error("the remote's chain tag differs from the local one, or is missing")]
    ChainTagMismatch,
}

impl HandshakeData {
    /// Flags describing node behavior
    pub fn extra_data(
        relay_transactions: bool,
        archival_mutator_set_work: Option<u8>,
    ) -> ExtraDataString {
        let tx_relay_flag = if relay_transactions {
            TX_RELAY
        } else {
            NO_TX_RELAY
        };
        let ams_flag = match archival_mutator_set_work {
            Some(work) => char::from(AMS_WORK_BASE + work),
            None => NO_AMS,
        };
        ExtraDataString::from_chars([tx_relay_flag, ams_flag])
    }

    /// Baryon: [`Self::extra_data`], followed by a separator and the chain
    /// tag if there is one (docs/design/test-network.md). The tag comes after
    /// the flags, so that the flags keep their positions.
    pub fn extra_data_with_chain_tag(
        relay_transactions: bool,
        archival_mutator_set_work: Option<u8>,
        chain_tag: Option<&str>,
    ) -> ExtraDataString {
        let flags = Self::extra_data(relay_transactions, archival_mutator_set_work);
        match chain_tag {
            Some(tag) => ExtraDataString::from_chars(
                flags
                    .chars()
                    .chain([CHAIN_TAG_SEPARATOR])
                    .chain(tag.chars()),
            ),
            None => flags,
        }
    }

    /// Baryon: the chain tag at the end of the extra data, if it ends in a
    /// separator and a tag of the right form. A filter for honest stale
    /// nodes, not a security control: a peer states its own tag.
    pub fn chain_tag(&self) -> Option<&str> {
        let (_, tag) = self.extra_data.rsplit_once(CHAIN_TAG_SEPARATOR)?;
        let well_formed =
            tag.len() == CHAIN_TAG_LEN && tag.bytes().all(|byte| byte.is_ascii_hexdigit());

        well_formed.then_some(tag)
    }

    /// Baryon: whether `remote` carries a well-formed chain tag and it is
    /// this handshake's. False if either lacks a tag, so that a local
    /// handshake built without one refuses every peer rather than accepting
    /// those without one (docs/design/test-network.md).
    pub fn chain_tag_matches(&self, remote: &HandshakeData) -> bool {
        matches!(
            (self.chain_tag(), remote.chain_tag()),
            (Some(own), Some(theirs)) if own == theirs
        )
    }

    /// Whether the peer accepts transactions and their announcements. It
    /// announces and serves its own transactions either way.
    pub fn relays_transactions(&self) -> bool {
        self.extra_data.chars().nth(TX_RELAY_FLAG_POSITION) != Some(NO_TX_RELAY)
    }

    /// The hashes, as a power of two, the peer wants a ticket for its
    /// archival mutator set to represent. `None` if the peer does not serve
    /// it.
    pub fn archival_mutator_set_work(&self) -> Option<u8> {
        let flag = self.extra_data.chars().nth(AMS_WORK_POSITION)?;
        u8::try_from(flag).ok()?.checked_sub(AMS_WORK_BASE)
    }

    /// Determine whether two handshakes are compatible, up to everything that
    /// can be checked without using async code.
    pub fn validate(
        local_handshake: &HandshakeData,
        remote_handshake: &HandshakeData,
    ) -> Result<(), HandshakeValidationError> {
        // Instance ID
        if local_handshake.instance_id == remote_handshake.instance_id {
            return Err(HandshakeValidationError::SelfConnect);
        }

        // Network
        if local_handshake.network != remote_handshake.network {
            return Err(HandshakeValidationError::NetworkMismatch {
                local: local_handshake.network,
                remote: remote_handshake.network,
            });
        }

        // Baryon: the chain tag, on the Baryon networks only. A remote whose
        // tag differs from the local one, or that carries none, is refused
        // (docs/design/test-network.md).
        if local_handshake.network.is_baryon_family()
            && !local_handshake.chain_tag_matches(remote_handshake)
        {
            return Err(HandshakeValidationError::ChainTagMismatch);
        }

        // Versions
        if !VersionString::versions_are_compatible(
            local_handshake.version,
            remote_handshake.version,
        ) {
            return Err(HandshakeValidationError::IncompatibleVersion {
                local: local_handshake.version,
                remote: remote_handshake.version,
            });
        }

        // Time difference
        let lag = remote_handshake
            .timestamp
            .duration_since(local_handshake.timestamp)
            .ok();
        let front = local_handshake
            .timestamp
            .duration_since(remote_handshake.timestamp)
            .ok();
        let absolute_time_delta = lag.unwrap_or_else(|| front.unwrap());
        if absolute_time_delta > PEER_TIME_DIFFERENCE_THRESHOLD {
            return Err(HandshakeValidationError::ExcessiveClockDifference {
                local: local_handshake.timestamp,
                remote: remote_handshake.timestamp,
            });
        }

        Ok(())
    }
}

/// Proptest strategies for the handshake types.
#[cfg(any(test, feature = "arbitrary-impls"))]
pub mod arbitrary_impls {
    use std::time::Duration;

    use neptune_primitives::block_height::BlockHeight;
    use neptune_primitives::difficulty_control::Difficulty;
    use proptest::collection::vec;
    use proptest::prelude::BoxedStrategy;
    use proptest::prelude::Strategy;
    use proptest_arbitrary_interop::arb;

    use super::*;

    impl VersionString {
        /// Generate a version string that is guaranteed to parse correctly.
        pub fn arbitrary_semver() -> BoxedStrategy<Self> {
            (0..5, 0..50, 0..200)
                .prop_map(|(major, minor, point)| {
                    Self::new_from_str(&format!("{major}.{minor}.{point}"))
                })
                .boxed()
        }
    }

    pub fn arbitrary_extra_data_string() -> BoxedStrategy<ExtraDataString> {
        vec(0u8..=u8::MAX, 256)
            .prop_map(|bytes| ExtraDataString::from_chars(bytes.into_iter().map(|b| b as char)))
            .boxed()
    }

    impl HandshakeData {
        pub fn arbitrary() -> BoxedStrategy<Self> {
            let height_strategy = arb::<BlockHeight>();
            let difficulty_strategy = arb::<Difficulty>();

            (height_strategy, difficulty_strategy)
                .prop_flat_map(|(height, difficulty)| {
                    let block_header_strategy =
                        BlockHeader::arbitrary_with_height_and_difficulty(height, difficulty);
                    let port_option_strategy = arb::<bool>();
                    let port_strategy = 0u16..=u16::MAX;
                    let network_strategy = Network::arbitrary();
                    let instance_id_strategy = 0u128..u128::MAX;
                    let version_string_strategy = VersionString::arbitrary_semver();
                    let is_archival_strategy = arb::<bool>();
                    let is_bootstrapper_strategy = arb::<bool>();
                    let timestamp_strategy = arb::<i64>().prop_map(|offset| {
                        let now = SystemTime::now();
                        if offset > 0 {
                            now + Duration::from_secs(offset as u64 % 315360000)
                        } else {
                            now - Duration::from_secs(offset.unsigned_abs() % 315360000)
                        }
                    });
                    let extra_data_strategy = arbitrary_extra_data_string();

                    (
                        block_header_strategy,
                        port_option_strategy,
                        port_strategy,
                        network_strategy,
                        instance_id_strategy,
                        version_string_strategy,
                        is_archival_strategy,
                        is_bootstrapper_strategy,
                        timestamp_strategy,
                        extra_data_strategy,
                    )
                        .prop_map(
                            |(
                                block_header,
                                port_option,
                                port,
                                network,
                                instance_id,
                                version_string,
                                is_archival,
                                is_bootstrapper,
                                timestamp,
                                extra_data,
                            )| {
                                HandshakeData {
                                    tip_header: block_header,
                                    listen_port: if port_option { Some(port) } else { None },
                                    network,
                                    instance_id,
                                    version: version_string,
                                    is_archival_node: is_archival,
                                    is_bootstrapper_node: is_bootstrapper,
                                    timestamp,
                                    extra_data,
                                }
                            },
                        )
                })
                .boxed()
        }
    }
}

#[cfg(test)]
mod tests {
    use proptest::prop_assert;
    use proptest::prop_assert_eq;
    use test_strategy::proptest;

    use super::*;

    #[test]
    fn malformed_version_from_peer_doesnt_crash() {
        let too_long = str::repeat("a", 100);
        let version_numbers = ["potato", "&&&&", "", &too_long];
        for b in version_numbers {
            assert!(!VersionString::versions_are_compatible(
                VersionString::new_from_str("0.12.0"),
                VersionString::new_from_str(b)
            ));
        }
    }

    #[test]
    fn versions_above_0_19_0_announce_blocks_with_pow() {
        for version in ["0.19.1", "0.19.1-alpha.1", "0.20.0", "1.0.0"] {
            assert!(VersionString::new_from_str(version).announces_blocks_with_pow());
        }
        for version in ["0.19.0", "0.18.3", "0.19.0-rc.1", "potato", ""] {
            assert!(!VersionString::new_from_str(version).announces_blocks_with_pow());
        }
    }

    #[test]
    fn versions_above_0_19_3_answer_block_proposal_notification_requests() {
        for version in ["0.19.4", "0.19.4-alpha.1", "0.20.0", "1.0.0"] {
            assert!(
                VersionString::new_from_str(version).answers_block_proposal_notification_requests()
            );
        }
        for version in ["0.19.3", "0.19.0", "0.18.3", "0.19.3-rc.1", "potato", ""] {
            assert!(
                !VersionString::new_from_str(version)
                    .answers_block_proposal_notification_requests()
            );
        }
    }

    #[test]
    fn versions_above_0_19_0_honor_tx_relay_flag() {
        for version in ["0.19.1", "0.20.0", "1.0.0"] {
            assert!(VersionString::new_from_str(version).honors_tx_relay_flag());
        }
        for version in ["0.19.0", "0.18.3", "potato", ""] {
            assert!(!VersionString::new_from_str(version).honors_tx_relay_flag());
        }
    }

    #[proptest(cases = 5)]
    fn tx_relay_flag_is_the_first_character_of_the_extra_data(
        #[strategy(HandshakeData::arbitrary())] mut handshake: HandshakeData,
    ) {
        handshake.extra_data = HandshakeData::extra_data(true, None);
        prop_assert!(handshake.relays_transactions());
        handshake.extra_data = HandshakeData::extra_data(false, None);
        prop_assert!(!handshake.relays_transactions());

        // Peers that predate the flag send no extra data.
        let cases = [
            ("", true),
            ("1", true),
            ("0", false),
            ("0x", false),
            ("x0", true),
        ];
        for (extra_data, relays) in cases {
            handshake.extra_data = ExtraDataString::from_chars(extra_data.chars());
            prop_assert_eq!(
                relays,
                handshake.relays_transactions(),
                "extra data {:?}",
                extra_data
            );
        }
    }

    #[test]
    fn flags_round_trip() {
        use proptest::strategy::Strategy;
        use proptest::strategy::ValueTree;
        use proptest::test_runner::TestRunner;

        let mut runner = TestRunner::deterministic();
        let mut handshake = HandshakeData::arbitrary()
            .new_tree(&mut runner)
            .unwrap()
            .current();
        for relays in [false, true] {
            for work in [None, Some(0), Some(26), Some(63)] {
                handshake.extra_data = HandshakeData::extra_data(relays, work);
                assert_eq!(relays, handshake.relays_transactions());
                assert_eq!(work, handshake.archival_mutator_set_work());
            }
        }

        // Peers that predate the field announce no work.
        handshake.extra_data = ExtraDataString::from_chars("1".chars());
        assert_eq!(None, handshake.archival_mutator_set_work());
    }

    /// A deterministic handshake to vary in the tests below.
    fn sample_handshake(network: Network) -> HandshakeData {
        use proptest::strategy::Strategy;
        use proptest::strategy::ValueTree;
        use proptest::test_runner::TestRunner;

        let mut runner = TestRunner::deterministic();
        let mut handshake = HandshakeData::arbitrary()
            .new_tree(&mut runner)
            .unwrap()
            .current();
        handshake.network = network;

        handshake
    }

    /// The same handshake from another node.
    fn from_another_node(handshake: HandshakeData) -> HandshakeData {
        HandshakeData {
            instance_id: handshake.instance_id.wrapping_add(1),
            ..handshake
        }
    }

    const TAG: &str = "0123456789abcdef";
    const OTHER_TAG: &str = "0123456789abcdee";

    /// Baryon: the chain tag goes after the flags, which keep their
    /// positions and values.
    #[test]
    fn flags_round_trip_with_a_chain_tag() {
        let mut handshake = sample_handshake(Network::BaryonTestnetMock);
        for relays in [false, true] {
            for work in [None, Some(0), Some(26), Some(63)] {
                handshake.extra_data =
                    HandshakeData::extra_data_with_chain_tag(relays, work, Some(TAG));
                assert_eq!(relays, handshake.relays_transactions());
                assert_eq!(work, handshake.archival_mutator_set_work());
                assert_eq!(Some(TAG), handshake.chain_tag());

                handshake.extra_data = HandshakeData::extra_data_with_chain_tag(relays, work, None);
                assert_eq!(
                    HandshakeData::extra_data(relays, work),
                    handshake.extra_data
                );
                assert_eq!(None, handshake.chain_tag());
            }
        }
    }

    /// Baryon: the chain tag follows the two flags of upstream's extra data.
    /// If upstream adds a flag, a Baryon node would read the separator as
    /// that flag: this test fails so that the layout is reviewed before such
    /// a change is merged.
    #[test]
    fn upstream_extra_data_holds_two_flags() {
        for relays in [false, true] {
            for work in [None, Some(0), Some(63)] {
                assert_eq!(2, HandshakeData::extra_data(relays, work).chars().count());
            }
        }
    }

    #[test]
    fn chain_tag_must_be_well_formed() {
        let mut handshake = sample_handshake(Network::BaryonTestnetMock);
        for extra_data in [
            "",
            "10",
            "10/",
            "10/0123456789abcde",
            "10/0123456789abcdef0",
            "10/0123456789abcdeg",
            "10/0123456789abcdef/",
        ] {
            handshake.extra_data = ExtraDataString::from_chars(extra_data.chars());
            assert_eq!(None, handshake.chain_tag(), "{extra_data:?}");
        }
        handshake.extra_data = ExtraDataString::from_chars("10/x/0123456789abcdef".chars());
        assert_eq!(Some(TAG), handshake.chain_tag());
    }

    /// Baryon: a Baryon node refuses a peer whose chain tag differs from its
    /// own or that carries none.
    #[test]
    fn baryon_peers_must_carry_the_same_chain_tag() {
        for network in [Network::Baryon, Network::BaryonTestnetMock] {
            let mut local = sample_handshake(network);
            local.extra_data = HandshakeData::extra_data_with_chain_tag(true, None, Some(TAG));
            let mut remote = from_another_node(local);
            assert_eq!(Ok(()), HandshakeData::validate(&local, &remote));

            for extra_data in [
                HandshakeData::extra_data_with_chain_tag(true, None, Some(OTHER_TAG)),
                HandshakeData::extra_data(true, None),
                ExtraDataString::default(),
            ] {
                remote.extra_data = extra_data;
                assert_eq!(
                    Err(HandshakeValidationError::ChainTagMismatch),
                    HandshakeData::validate(&local, &remote),
                    "{network} {extra_data}"
                );
            }

            // A local handshake without a tag refuses every peer, also one
            // without a tag.
            for local_extra_data in [
                HandshakeData::extra_data(true, None),
                ExtraDataString::default(),
            ] {
                local.extra_data = local_extra_data;
                for remote_extra_data in [
                    HandshakeData::extra_data_with_chain_tag(true, None, Some(TAG)),
                    HandshakeData::extra_data(true, None),
                    ExtraDataString::default(),
                ] {
                    remote.extra_data = remote_extra_data;
                    assert_eq!(
                        Err(HandshakeValidationError::ChainTagMismatch),
                        HandshakeData::validate(&local, &remote),
                        "{network} {local_extra_data} {remote_extra_data}"
                    );
                }
            }
        }
    }

    /// Baryon: upstream's networks ignore whatever follows the flags.
    #[test]
    fn upstream_peers_are_not_judged_by_chain_tag() {
        for network in [
            Network::Main,
            Network::TestnetMock,
            Network::RegTest,
            Network::Testnet(0),
        ] {
            let mut local = sample_handshake(network);
            local.extra_data = HandshakeData::extra_data_with_chain_tag(true, None, Some(TAG));
            let mut remote = from_another_node(local);
            for extra_data in [
                HandshakeData::extra_data_with_chain_tag(true, None, Some(OTHER_TAG)),
                HandshakeData::extra_data(true, None),
                ExtraDataString::default(),
            ] {
                remote.extra_data = extra_data;
                assert_eq!(
                    Ok(()),
                    HandshakeData::validate(&local, &remote),
                    "{network} {extra_data}"
                );
            }
        }
    }

    #[test]
    fn v0_16_0_and_0_17_0_are_incompatible() {
        assert!(!VersionString::versions_are_compatible(
            VersionString::new_from_str("0.17.0"),
            VersionString::new_from_str("0.16.0")
        ));
        assert!(!VersionString::versions_are_compatible(
            VersionString::new_from_str("0.16.0"),
            VersionString::new_from_str("0.17.0")
        ));
    }

    #[test]
    fn versions_are_compatible_for_all_versions_above_0_17_() {
        let version_numbers = [
            "0.17.0",
            "0.17.1",
            "0.17.99",
            "0.17.0",
            "0.18.0",
            "0.19.0",
            "0.20.0",
            "0.20.1",
            "0.20.2",
            "0.21.0",
            "0.21.1",
            "0.21.76",
            "1.0.0",
            "1.16.0",
            "1.17.0",
            "2.12.0",
            "3.12.0",
            "9999.99999.9999",
        ];
        for a in version_numbers {
            let a = VersionString::new_from_str(a);
            for b in version_numbers {
                let b = VersionString::new_from_str(b);
                assert!(VersionString::versions_are_compatible(a, b));
            }
        }
    }

    #[proptest(cases = 5)]
    fn handshake_with_self_fails_because_of_instance_id(
        #[strategy(HandshakeData::arbitrary())] mut handshake_data: HandshakeData,
    ) {
        // Baryon: a node on a Baryon network sends its chain tag, without
        // which its peers refuse it.
        if handshake_data.network.is_baryon_family() {
            handshake_data.extra_data =
                HandshakeData::extra_data_with_chain_tag(true, None, Some(TAG));
        }

        let handshake_failure =
            HandshakeData::validate(&handshake_data, &handshake_data).unwrap_err();
        prop_assert_eq!(handshake_failure, HandshakeValidationError::SelfConnect,);

        let mut clone_up_to_instance_id = handshake_data;
        clone_up_to_instance_id.instance_id =
            u128::wrapping_add(clone_up_to_instance_id.instance_id, 1);
        let handshake_success = HandshakeData::validate(&handshake_data, &clone_up_to_instance_id);
        prop_assert_eq!(Ok(()), handshake_success);
    }
}
