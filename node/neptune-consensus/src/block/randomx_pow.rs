//! Proof of work by RandomX, for the networks whose
//! [`Network::pow_algorithm`] says so. Added by the Baryon project, 2026.
//! The normative definition and the reasons for each
//! choice are in the project's `docs/design/randomx.md`.
//!
//! The rule, for a block with height `h ≥ 1`, difficulty `D ≥ 6000` and Tip5
//! block hash `X`:
//!
//! ```text
//! K = "Baryon/RandomX/key/v1" ‖ LE32(network id) ‖ LE64(h / L)   33 bytes
//! M = LE64(X[0]) ‖ LE64(X[1]) ‖ LE64(X[2]) ‖ LE64(X[3]) ‖ LE64(X[4])   40 bytes
//! R = RandomX(K, M)                                              32 bytes
//! valid  ⟺  LE256(R) · D ≤ 2^256 − 1
//! ```
//!
//! where `L` is the network's key epoch length in blocks. There is no
//! exemption: not for blocks that reset the difficulty, and not for mock
//! work. The key depends on the network and the height only, so every check
//! can be made without access to the chain.
//!
//! This file holds the parts of the rule that are plain arithmetic on bytes,
//! and [`block_has_work`], the native check that every work check of a block
//! on these networks comes down to. The submodule `manager` decides which
//! RandomX caches stay in memory; the submodule `engine` puts RandomX behind
//! it, or a stand-in in tests.

mod engine;
pub(crate) mod manager;
#[cfg(test)]
mod native_checks_tests;

use std::convert::Infallible;

pub use engine::start as start_engine;
#[cfg(any(test, feature = "test-helpers"))]
pub use engine::use_stand_in;
pub use engine::EngineReport;
use neptune_primitives::block_height::BlockHeight;
use neptune_primitives::difficulty_control::Difficulty;
use neptune_primitives::network::Network;
use neptune_primitives::network::PowAlgorithm;
use num_bigint::BigUint;
use tasm_lib::prelude::Digest;

use crate::block::block_header::BlockHeader;

/// The start of every RandomX key: 21 bytes of ASCII.
pub const KEY_TAG: &[u8; 21] = b"Baryon/RandomX/key/v1";

/// The length of a RandomX key in bytes. RandomX accepts at most 60.
pub const KEY_LENGTH: usize = KEY_TAG.len() + 4 + 8;

/// The length of the RandomX input in bytes: one Tip5 digest.
pub const INPUT_LENGTH: usize = Digest::BYTES;

/// The length of a RandomX output in bytes.
pub const OUTPUT_LENGTH: usize = 32;

/// A RandomX key, for one network and one key epoch.
pub type Key = [u8; KEY_LENGTH];

/// The RandomX input for one block.
pub type Input = [u8; INPUT_LENGTH];

/// The RandomX output for one key and one input.
pub type Output = [u8; OUTPUT_LENGTH];

/// The RandomX engine could not compute a hash on this machine, for example
/// because memory for a cache could not be had.
///
/// This says nothing about the block the hash was for. It must never be
/// turned into "the block has no work".
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("RandomX engine failure: {0}")]
pub struct EngineError(pub String);

/// The number of the key epoch that a block at this height belongs to.
///
/// `None` on networks whose proof of work is not RandomX.
pub fn key_epoch(network: Network, height: BlockHeight) -> Option<u64> {
    match network.pow_algorithm() {
        PowAlgorithm::Tip5 => None,
        PowAlgorithm::RandomX { key_epoch_length } => Some(u64::from(height) / key_epoch_length),
    }
}

/// The RandomX key of this network's key epoch with this number.
///
/// Each byte is written out here, so that no change in a dependency can
/// change a key.
pub fn key_of_epoch(network: Network, epoch: u64) -> Key {
    let (tag, rest) = (KEY_TAG.len(), KEY_TAG.len() + 4);
    let mut key = [0u8; KEY_LENGTH];
    key[..tag].copy_from_slice(KEY_TAG);
    key[tag..rest].copy_from_slice(&network.id().to_le_bytes());
    key[rest..].copy_from_slice(&epoch.to_le_bytes());

    key
}

/// The RandomX key for a block of this network at this height.
///
/// `None` on networks whose proof of work is not RandomX.
pub fn key(network: Network, height: BlockHeight) -> Option<Key> {
    key_epoch(network, height).map(|epoch| key_of_epoch(network, epoch))
}

/// The RandomX input for the block with this Tip5 hash: the canonical value
/// of each of the digest's five elements, in order, as eight bytes with the
/// least significant byte ahead.
///
/// Each byte is written out here, so that no change in a dependency can
/// change the input.
pub fn input(block_hash: Digest) -> Input {
    let mut input = [0u8; INPUT_LENGTH];
    for (bytes, element) in input.chunks_exact_mut(8).zip(block_hash.values()) {
        bytes.copy_from_slice(&element.value().to_le_bytes());
    }

    input
}

/// Whether this RandomX output, read as an integer with the least
/// significant byte ahead, times the difficulty is at most 2^256 − 1.
///
/// The one implementation of the inequality: the check of a block and the
/// search for one both use it. The caller checks that the difficulty is at
/// least [`Difficulty::MINIMUM`].
pub fn output_meets_difficulty(output: &Output, difficulty: Difficulty) -> bool {
    let product = BigUint::from_bytes_le(output) * BigUint::from(difficulty);

    product.bits() <= 256
}

/// The work rule for one block, with the RandomX hash function passed in.
///
/// `Ok(false)` when the block has no valid work; an error only when the hash
/// function fails. The hash function is not called for the genesis height,
/// for a difficulty below the minimum, or on a network whose proof of work
/// is not RandomX: those are never valid here.
pub fn work_is_valid<E>(
    network: Network,
    height: BlockHeight,
    difficulty: Difficulty,
    block_hash: Digest,
    hash: impl FnOnce(&Key, &Input) -> Result<Output, E>,
) -> Result<bool, E> {
    if height.is_genesis() || difficulty < Difficulty::MINIMUM {
        return Ok(false);
    }
    let Some(key) = key(network, height) else {
        return Ok(false);
    };
    let output = hash(&key, &input(block_hash))?;

    Ok(output_meets_difficulty(&output, difficulty))
}

/// Whether the block with this header and this Tip5 hash has valid work:
/// [`work_is_valid`], with the RandomX engine of this process.
///
/// The native check behind every work check of a block on the networks
/// whose proof of work is RandomX. It never answers "no work" for an engine
/// failure (no memory for a cache or a machine): the process stops instead,
/// after one more attempt in a running engine and at once when the engine
/// cannot start, because such an answer would reject a valid block and
/// sanction the honest peer that sent it.
pub fn block_has_work(network: Network, header: &BlockHeader, block_hash: Digest) -> bool {
    let verdict = work_is_valid(
        network,
        header.height,
        header.difficulty,
        block_hash,
        |key, input| Ok::<_, Infallible>(engine::hash_or_stop(key, input)),
    );
    match verdict {
        Ok(verdict) => verdict,
        Err(never) => match never {},
    }
}

/// The RandomX hash of this input under this key, by the engine of this
/// process, which is started if it has not been yet. An engine that cannot
/// start, or a failure that happens again on one more attempt, is returned.
pub fn hash(key: &Key, input: &Input) -> Result<Output, EngineError> {
    engine::hash(key, input)
}

/// The key of the block after a tip at this height. `None` on networks whose
/// proof of work is not RandomX.
pub fn next_block_key(network: Network, tip_height: BlockHeight) -> Option<Key> {
    key(network, tip_height.next())
}

/// Keep the cache of the key of the block after the tip in memory, whatever
/// other keys are asked for. Builds nothing and starts no engine (a key
/// pinned before the engine starts is pinned when it does), and does
/// nothing on networks whose proof of work is not RandomX.
pub fn pin_next_block(network: Network, tip_height: BlockHeight) {
    if let Some(key) = next_block_key(network, tip_height) {
        engine::pin(&key);
    }
}

/// A RandomX machine for one thread of a miner, for the blocks of one height
/// on one network, on the cache that the engine of this process holds for
/// their key. The cache stays in memory while the machine does, so a miner
/// drops its machines before it asks for others.
#[derive(Debug)]
pub struct Guesser {
    vm: engine::MiningVm,
}

impl Guesser {
    /// A machine for blocks at this height. Builds the cache of their key
    /// if the engine does not hold it.
    pub fn new(network: Network, height: BlockHeight) -> Result<Self, EngineError> {
        let key = key(network, height)
            .ok_or_else(|| EngineError(format!("the proof of work of {network} is not RandomX")))?;

        Ok(Self {
            vm: engine::mining_vm(&key)?,
        })
    }

    /// The RandomX output for the block with this Tip5 hash, which the rule
    /// compares with the block's difficulty: see [`output_meets_difficulty`].
    pub fn hash(&mut self, block_hash: Digest) -> Result<Output, EngineError> {
        self.vm.hash(&input(block_hash))
    }
}

/// Whether this build holds the stand-in that tests may put in the place of
/// RandomX: test builds and builds with the `test-helpers` feature. A node
/// for the main network refuses to start in such a build.
pub const fn stand_in_is_compiled() -> bool {
    cfg!(any(test, feature = "test-helpers"))
}

#[cfg(test)]
#[cfg_attr(coverage_nightly, coverage(off))]
mod tests {
    use std::cell::Cell;

    use num_traits::One;
    use tasm_lib::twenty_first::bfe;
    use tasm_lib::twenty_first::math::b_field_element::BFieldElement;

    use super::*;

    const TEST_EPOCH_LENGTH: u64 = 64;
    const MAIN_EPOCH_LENGTH: u64 = 2048;

    fn hex(bytes: &[u8]) -> String {
        bytes.iter().map(|byte| format!("{byte:02x}")).collect()
    }

    /// 2^256 − 1.
    fn max_product() -> BigUint {
        (BigUint::one() << 256) - 1u32
    }

    fn output_from(value: &BigUint) -> Output {
        let mut bytes = value.to_bytes_le();
        assert!(bytes.len() <= OUTPUT_LENGTH, "value must fit an output");
        bytes.resize(OUTPUT_LENGTH, 0);

        bytes.try_into().unwrap()
    }

    #[test]
    fn key_lengths_fit_randomx() {
        assert_eq!(21, KEY_TAG.len());
        assert_eq!(33, KEY_LENGTH);
        assert!(KEY_LENGTH <= 60, "RandomX keys hold at most 60 bytes");
        assert_eq!(40, INPUT_LENGTH);
    }

    #[test]
    fn upstream_networks_have_no_key() {
        for network in Network::all_networks().filter(|network| !network.uses_randomx()) {
            for height in [0, 1, 64, 2048, 1 << 40] {
                assert_eq!(None, key_epoch(network, height.into()), "{network}");
                assert_eq!(None, key(network, height.into()), "{network}");
            }
        }
    }

    #[test]
    fn key_epoch_changes_exactly_at_multiples_of_the_epoch_length() {
        for (network, length) in [
            (Network::BaryonTestnetMock, TEST_EPOCH_LENGTH),
            (Network::Baryon, MAIN_EPOCH_LENGTH),
        ] {
            let epoch = |height: u64| key_epoch(network, height.into()).unwrap();
            assert_eq!(0, epoch(0));
            assert_eq!(0, epoch(1));
            assert_eq!(0, epoch(length - 1));
            assert_eq!(1, epoch(length));
            assert_eq!(1, epoch(length + 1));
            assert_eq!(1, epoch(2 * length - 1));
            assert_eq!(2, epoch(2 * length));
            assert_eq!(BlockHeight::MAX / length, epoch(BlockHeight::MAX));
        }
    }

    #[test]
    fn keys_are_these_bytes() {
        // "Baryon/RandomX/key/v1", then the network id and the epoch number,
        // least significant byte ahead.
        let tag = "426172796f6e2f52616e646f6d582f6b65792f7631";
        assert_eq!(tag, hex(KEY_TAG));

        let cases = [
            (
                Network::BaryonTestnetMock,
                1,
                "74797262",
                "0000000000000000",
            ),
            (
                Network::BaryonTestnetMock,
                63,
                "74797262",
                "0000000000000000",
            ),
            (
                Network::BaryonTestnetMock,
                64,
                "74797262",
                "0100000000000000",
            ),
            (
                Network::BaryonTestnetMock,
                64 * 258 + 5,
                "74797262",
                "0201000000000000",
            ),
            (Network::Baryon, 1, "6e797262", "0000000000000000"),
            (Network::Baryon, 2047, "6e797262", "0000000000000000"),
            (Network::Baryon, 2048, "6e797262", "0100000000000000"),
            (
                Network::Baryon,
                2048 * 258 + 5,
                "6e797262",
                "0201000000000000",
            ),
        ];
        for (network, height, id, epoch) in cases {
            let key = key(network, height.into()).unwrap();
            assert_eq!(
                format!("{tag}{id}{epoch}"),
                hex(&key),
                "{network} at {height}"
            );
        }

        // An epoch number with a different value in each of its eight bytes.
        // No height reaches it, so the key is asked for by epoch.
        assert_eq!(
            format!("{tag}6e7972620102030405060708"),
            hex(&key_of_epoch(Network::Baryon, 0x0807_0605_0403_0201))
        );
    }

    #[test]
    fn keys_differ_between_networks_and_between_epochs() {
        let test_network = |height: u64| key(Network::BaryonTestnetMock, height.into()).unwrap();
        let main_network = |height: u64| key(Network::Baryon, height.into()).unwrap();
        assert_eq!(test_network(1), test_network(63));
        assert_ne!(test_network(63), test_network(64));
        assert_ne!(test_network(1), main_network(1));
        assert_eq!(
            key_of_epoch(Network::Baryon, 3),
            main_network(3 * MAIN_EPOCH_LENGTH)
        );
    }

    #[test]
    fn input_is_these_bytes() {
        let digest = Digest::new([
            bfe!(1),
            bfe!(0x0102_0304_0506_0708_u64),
            bfe!(0),
            bfe!(BFieldElement::MAX),
            bfe!(0xfffe_fdfc_fbfa_f9f8_u64),
        ]);
        let expected = concat!(
            "0100000000000000",
            "0807060504030201",
            "0000000000000000",
            "00000000ffffffff",
            "f8f9fafbfcfdfeff",
        );
        assert_eq!(expected, hex(&input(digest)));
    }

    #[test]
    fn input_agrees_with_the_digest_to_bytes_conversion_of_the_dependency() {
        let mut state = 0x9e37_79b9_7f4a_7c15_u64;
        for _ in 0..100 {
            let digest = Digest::new(std::array::from_fn(|_| {
                state = state
                    .wrapping_mul(6364136223846793005)
                    .wrapping_add(1442695040888963407);
                bfe!(state)
            }));
            assert_eq!(<[u8; Digest::BYTES]>::from(digest), input(digest));
        }
    }

    #[test]
    fn inequality_holds_up_to_and_not_beyond_the_bound() {
        let max = max_product();

        // 2^32 + 1 divides 2^256 − 1, so the product can hit the bound.
        let divisor = Difficulty::from_biguint((BigUint::one() << 32) + 1u32).unwrap();
        let exact = &max / BigUint::from(divisor);
        assert_eq!(max, &exact * BigUint::from(divisor));
        assert!(output_meets_difficulty(&output_from(&exact), divisor));
        assert!(!output_meets_difficulty(
            &output_from(&(&exact + 1u32)),
            divisor
        ));

        for difficulty in [
            Difficulty::MINIMUM,
            Difficulty::new([100_000_000, 0, 0, 0, 0]),
            Difficulty::new([7, 0, 9, 0, 0]),
            Difficulty::MAXIMUM,
        ] {
            let largest_valid = &max / BigUint::from(difficulty);
            assert!(output_meets_difficulty(
                &output_from(&largest_valid),
                difficulty
            ));
            assert!(!output_meets_difficulty(
                &output_from(&(&largest_valid + 1u32)),
                difficulty
            ));
        }

        assert!(output_meets_difficulty(&[0; 32], Difficulty::MAXIMUM));
        assert!(!output_meets_difficulty(&[0xff; 32], Difficulty::MINIMUM));
    }

    #[test]
    fn difficulty_is_read_with_the_least_significant_limb_ahead() {
        // Limbs [0, 1, 0, 0, 0] are 2^32: an output of 2^224 − 1 is the
        // largest that passes, and 2^224 does not.
        let difficulty = Difficulty::new([0, 1, 0, 0, 0]);
        let mut largest_valid = [0xff_u8; 32];
        largest_valid[28..].fill(0);
        let mut smallest_invalid = [0u8; 32];
        smallest_invalid[28] = 1;
        assert!(output_meets_difficulty(&largest_valid, difficulty));
        assert!(!output_meets_difficulty(&smallest_invalid, difficulty));
    }

    #[test]
    fn output_is_read_with_the_least_significant_byte_ahead() {
        // 2^255 as an output has its top bit in the last byte. Twice that
        // exceeds the bound; the same byte up front is 128, far below it.
        // `Difficulty::new` raises small values to the minimum; `from` does not.
        let two = Difficulty::from(2u32);
        let mut high = [0u8; 32];
        high[31] = 0x80;
        let mut low = [0u8; 32];
        low[0] = 0x80;
        assert!(!output_meets_difficulty(&high, two));
        assert!(output_meets_difficulty(&low, two));
    }

    #[test]
    fn work_rule_hashes_only_when_the_cheap_rules_pass() {
        let network = Network::BaryonTestnetMock;
        let block_hash = Digest::new([bfe!(5), bfe!(4), bfe!(3), bfe!(2), bfe!(1)]);
        let calls = Cell::new(0);
        let passing = |_: &Key, _: &Input| -> Result<Output, EngineError> {
            calls.set(calls.get() + 1);
            Ok([0; 32])
        };

        let below_minimum =
            Difficulty::from_biguint(BigUint::from(Difficulty::MINIMUM) - 1u32).unwrap();
        assert_eq!(
            Ok(false),
            work_is_valid(
                network,
                0u64.into(),
                Difficulty::MINIMUM,
                block_hash,
                passing
            )
        );
        assert_eq!(
            Ok(false),
            work_is_valid(network, 1u64.into(), below_minimum, block_hash, passing)
        );
        assert_eq!(
            Ok(false),
            work_is_valid(
                network,
                1u64.into(),
                Difficulty::from(0u32),
                block_hash,
                passing
            )
        );
        assert_eq!(
            Ok(false),
            work_is_valid(
                Network::Main,
                1u64.into(),
                Difficulty::MINIMUM,
                block_hash,
                passing
            )
        );
        assert_eq!(0, calls.get(), "no hash for what the cheap rules reject");

        assert_eq!(
            Ok(true),
            work_is_valid(
                network,
                1u64.into(),
                Difficulty::MINIMUM,
                block_hash,
                passing
            )
        );
        assert_eq!(1, calls.get());
    }

    #[test]
    fn work_rule_passes_key_and_input_of_the_block_to_the_hash() {
        let network = Network::BaryonTestnetMock;
        let block_hash = Digest::new([bfe!(5), bfe!(4), bfe!(3), bfe!(2), bfe!(1)]);
        for height in [1u64, 63, 64, 1000] {
            let seen = Cell::new(None);
            let failing_work = |key: &Key, input: &Input| -> Result<Output, EngineError> {
                seen.set(Some((*key, *input)));
                Ok([0xff; 32])
            };
            assert_eq!(
                Ok(false),
                work_is_valid(
                    network,
                    height.into(),
                    Difficulty::MINIMUM,
                    block_hash,
                    failing_work
                )
            );
            assert_eq!(
                Some((key(network, height.into()).unwrap(), input(block_hash))),
                seen.get()
            );
        }
    }

    #[test]
    fn work_rule_judges_the_output_by_the_difficulty_of_the_block() {
        let network = Network::BaryonTestnetMock;
        let twice_the_minimum =
            Difficulty::from_biguint(BigUint::from(Difficulty::MINIMUM) * 2u32).unwrap();

        // The largest output that the minimum difficulty accepts. Twice the
        // minimum must refuse it, and accept the largest one of its own.
        let for_the_minimum = output_from(&(max_product() / BigUint::from(Difficulty::MINIMUM)));
        let for_twice_the_minimum =
            output_from(&(max_product() / BigUint::from(twice_the_minimum)));
        for (expected, difficulty, output) in [
            (true, Difficulty::MINIMUM, for_the_minimum),
            (false, twice_the_minimum, for_the_minimum),
            (true, twice_the_minimum, for_twice_the_minimum),
        ] {
            let work = |_: &Key, _: &Input| -> Result<Output, EngineError> { Ok(output) };
            assert_eq!(
                Ok(expected),
                work_is_valid(network, 1u64.into(), difficulty, Digest::default(), work)
            );
        }
    }

    #[test]
    fn work_rule_reports_an_engine_failure_as_an_error_and_not_as_a_verdict() {
        let failing = |_: &Key, _: &Input| -> Result<Output, EngineError> {
            Err(EngineError("no memory".to_string()))
        };
        let result = work_is_valid(
            Network::BaryonTestnetMock,
            1u64.into(),
            Difficulty::MINIMUM,
            Digest::default(),
            failing,
        );
        assert_eq!(Err(EngineError("no memory".to_string())), result);
    }
}
