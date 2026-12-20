//! Baryon's emission: the halving schedule without the offset that Neptune
//! Cash kept from its 2025 restart, a burn that consensus counts out of each
//! block's fee, and a public pool that returns burned and unclaimed coins to
//! issuance over the following years. Added by the Baryon project, 2026.
//! The normative definition, the reason for each choice and the arithmetic
//! are in the project's `docs/design/emission.md`; every number below is
//! recomputed by `docs/design/emission-check/check_final.py`.
//!
//! Stage 3 of the implementation plan in section 7.1 of that document made
//! the native rules use it (2.y, 2.z, the coinbase bound), and the node's
//! relay, mempool, composer, proof upgrader and wallet; stage 4 made the
//! block program use it; stage 5 added the figures that the node's RPCs and
//! CLI report (section 5.4): [`EmissionStatus`], [`block_emission`] and
//! [`parent_pool_of`]. Some callers run on blocks that were
//! not validated, so every function that can fail returns `None` instead of
//! panicking.
//!
//! Units are nau, the smallest unit: 1 coin is 4 * 10^30 nau.
//!
//! ```text
//! H(n)    = 128 coins >> min(floor((n + offset) / 160,815), 127)   offset 0 on Baryon
//! w(k)    = 50 * inputs + 5 * outputs + encoded length of the announcements
//! B_n     = beta * max(0, w(k_n) - 1024)        beta = 2^-20 coin = 2^12 * 5^30 nau
//! R_n     = P_(n-1) >> 18
//! rule:     0 <= C_n <= H(n) + R_n
//! P_n     = P_(n-1) + H(n) + B_n - C_n          P_0 = 0, and P_n <= CAP
//! ```

use neptune_primitives::block_height::BlockHeight;
use neptune_primitives::block_height::BLOCKS_PER_GENERATION;
use neptune_primitives::network::Network;
use num_traits::CheckedSub;
use serde::Deserialize;
use serde::Serialize;
use tasm_lib::twenty_first::math::b_field_element::BFieldElement;
use tasm_lib::twenty_first::math::bfield_codec::BFieldCodec;

use crate::block::block_header::BlockHeader;
use crate::transaction::transaction_kernel::TransactionKernel;
use crate::type_scripts::native_currency_amount::NativeCurrencyAmount;

/// The subsidy of a block of the first generation: 128 coins, as upstream's
/// `INITIAL_BLOCK_SUBSIDY`.
const INITIAL_SUBSIDY_NAU: i128 = 128 * NativeCurrencyAmount::coin_as_nau();

/// The largest shift of the subsidy; generation 108 is the last whose
/// subsidy is not zero, and every later one shifts it to zero.
const MAX_SUBSIDY_SHIFT: u64 = 127;

/// Every nau that the halving schedule of a Baryon network issues: 41,168,512
/// coins minus 5,950,155 nau (docs/design/emission.md, section 1.3). The pool
/// never holds more (rule 2.z), and coins minted minus coins burned never
/// exceed it on a sound chain (section 3.3).
pub const BARYON_EMISSION_CAP_NAU: i128 = 164_674_047_999_999_999_999_999_999_999_994_049_845;

/// The pool releases `P >> 18` per block: K = 2^18 blocks, a half-life of
/// about 3.4 years when every block claims its full bound (decision D2).
pub const POOL_RELEASE_SHIFT: u32 = 18;

/// The burn per word of weight: 2^-20 coin, which is 2^12 * 5^30 nau
/// (decision D1).
pub const BURN_NAU_PER_WORD: i128 = 4096 * 931_322_574_615_478_515_625;

/// Words of burn weight per input: an input's absolute index set is 49
/// words.
pub const BURN_WORDS_PER_INPUT: u64 = 50;

/// Words of burn weight per output: one 5-word digest.
pub const BURN_WORDS_PER_OUTPUT: u64 = 5;

/// The weight of a block that burns nothing: enough for the default
/// composer's coinbase transaction, so that the subsidy is not burned.
pub const BURN_FREE_WORDS: u64 = 1024;

/// The window, in blocks, over which the node estimates the mining rewards
/// that are still time-locked: the lock period of three years
/// (`MINING_REWARD_TIME_LOCK_PERIOD`, 94,670,208 s) over the target block
/// interval of 588 s, rounded up. The locks end at timestamps, not heights:
/// where blocks come slower than the target on average, an estimate over
/// this window still counts locks that have ended (docs/design/emission.md,
/// 5.4).
pub const BARYON_LOCK_WINDOW_BLOCKS: u64 = 161_004;

/// The subsidy `H(n)` of a block of this height on this network: 128 coins,
/// halved once per generation of 160,815 blocks. On the Baryon networks the
/// generations start at height 0; on Neptune's they are counted with the
/// offset of 21,310 blocks left from its restart, and this equals upstream's
/// `Block::block_subsidy`. The genesis block mints nothing, whatever this says
/// of height 0.
pub fn scheduled_subsidy(network: Network, height: BlockHeight) -> NativeCurrencyAmount {
    let shift = height.get_generation_on(network).min(MAX_SUBSIDY_SHIFT);
    NativeCurrencyAmount::from_nau(INITIAL_SUBSIDY_NAU >> shift)
}

/// The sum of `H(i)` over the heights `1..=height`: what the schedule has
/// issued up to and including this height. Exact, generation by generation:
/// at most 110 steps.
pub fn scheduled_supply(network: Network, height: BlockHeight) -> NativeCurrencyAmount {
    let offset = neptune_primitives::block_height::generation_offset(network);

    // On the shifted scale x = i + offset, generation g holds the x with
    // floor(x / G) = g. Sum the heights 1..=height there.
    let first = 1 + offset;
    let last = height.value().saturating_add(offset);
    let mut total: i128 = 0;
    if first > last {
        return NativeCurrencyAmount::from_nau(total);
    }
    let mut generation = first / BLOCKS_PER_GENERATION;
    loop {
        let start = first.max(generation * BLOCKS_PER_GENERATION);
        let end = last.min((generation + 1) * BLOCKS_PER_GENERATION - 1);
        let per_block = INITIAL_SUBSIDY_NAU >> generation.min(MAX_SUBSIDY_SHIFT);
        if per_block == 0 || start > end {
            break;
        }
        total += i128::from(end - start + 1) * per_block;
        if end == last {
            break;
        }
        generation += 1;
    }

    NativeCurrencyAmount::from_nau(total)
}

/// The release `R = P >> 18` of a pool. The remainder stays in the pool, so
/// rounding creates and loses nothing. A negative pool, which no valid chain
/// has, releases nothing.
pub fn pool_release(pool: NativeCurrencyAmount) -> NativeCurrencyAmount {
    NativeCurrencyAmount::from_nau(pool.to_nau().max(0) >> POOL_RELEASE_SHIFT)
}

/// The largest coinbase a block of this height may claim after a parent with
/// this pool: `H(n) + R_n`. Cannot overflow: the release of any pool that
/// decodes is below 2^109 nau.
pub fn max_coinbase(
    network: Network,
    height: BlockHeight,
    parent_pool: NativeCurrencyAmount,
) -> NativeCurrencyAmount {
    NativeCurrencyAmount::from_nau(
        scheduled_subsidy(network, height).to_nau() + pool_release(parent_pool).to_nau(),
    )
}

/// The pool after a block: `P + H + B - C`, or `None` if that overflows an
/// i128 or is negative. Does not check the cap, which is a rule of its own
/// (2.z), so that the native checks and the program agree on which rule a
/// block breaks.
pub fn next_pool(
    parent_pool: NativeCurrencyAmount,
    subsidy: NativeCurrencyAmount,
    burn: NativeCurrencyAmount,
    coinbase: NativeCurrencyAmount,
) -> Option<NativeCurrencyAmount> {
    let pool = parent_pool
        .to_nau()
        .checked_add(subsidy.to_nau())?
        .checked_add(burn.to_nau())?
        .checked_sub(coinbase.to_nau())?;
    (pool >= 0).then(|| NativeCurrencyAmount::from_nau(pool))
}

/// The burn weight `w` of a kernel, from its public counts: 50 words per
/// input, 5 per output, and the encoded length of its announcements. It
/// leaves out the encoded inputs on purpose: their chunk dictionaries change
/// when a transaction is updated to a newer mutator set, and a fee fixed at
/// signing must keep covering the burn.
pub fn burn_weight(kernel: &TransactionKernel) -> Option<u64> {
    weight_of(
        kernel.inputs.len(),
        kernel.outputs.len(),
        kernel.announcements.encode().len(),
    )
}

/// The burn `B = beta * max(0, w - 1024)` of a block whose transaction has
/// this kernel. `None` if it overflows or exceeds the largest amount.
pub fn block_burn(kernel: &TransactionKernel) -> Option<NativeCurrencyAmount> {
    burn_of(burn_weight(kernel)?.saturating_sub(BURN_FREE_WORDS))
}

/// The least fee with which a transaction is relayed and accepted into the
/// mempool on a Baryon network: `beta * w`, with no free weight. `None` as
/// for [`block_burn`].
pub fn tx_min_burn_fee(kernel: &TransactionKernel) -> Option<NativeCurrencyAmount> {
    burn_of(burn_weight(kernel)?)
}

/// Whether a transaction's fee pays the burn of its whole weight, which the
/// Baryon networks ask of every transaction they relay or keep in a mempool
/// (docs/design/emission.md, 2.4); the block's free weight is the composer's.
/// Always true on Neptune's networks.
pub fn tx_pays_its_burn(network: Network, kernel: &TransactionKernel) -> bool {
    !network.is_baryon_family() || tx_min_burn_fee(kernel).is_some_and(|floor| kernel.fee >= floor)
}

/// Baryon: an upper bound on the words that one on-chain UTXO notification
/// adds to the encoded announcements of a kernel, its length word included,
/// for every key type of the wallet (docs/design/emission.md, 2.1; measured by
/// the wallet's test `an_onchain_notification_fits_its_burn_bound`).
pub const NOTIFICATION_WORDS_BOUND: u64 = 400;

/// Baryon: an upper bound on the words that a fee gobbler adds to the burn
/// weight of a transaction it is merged into: one output and its on-chain
/// notification.
pub const GOBBLER_WORDS_BOUND: u64 = BURN_WORDS_PER_OUTPUT + NOTIFICATION_WORDS_BOUND;

/// Baryon: the least fee, as [`tx_min_burn_fee`] gives it, of a transaction
/// with these numbers of inputs and outputs and these encoded announcement
/// words; for a wallet that sets a fee before it builds the transaction.
pub fn min_burn_fee_of_counts(
    inputs: usize,
    outputs: usize,
    announcement_words: usize,
) -> Option<NativeCurrencyAmount> {
    burn_of(weight_of(inputs, outputs, announcement_words)?)
}

/// Baryon: the most that a proof upgrader may take out of the fee of a
/// transaction it raises, so that what is left still pays the burn of the
/// raised transaction, gobbler included (docs/design/emission.md, 2.4). Zero if
/// nothing can be taken; the whole fee on Neptune's networks.
pub fn gobble_limit(network: Network, kernel: &TransactionKernel) -> NativeCurrencyAmount {
    if !network.is_baryon_family() {
        return kernel.fee;
    }
    burn_weight(kernel)
        .and_then(|weight| weight.checked_add(GOBBLER_WORDS_BOUND))
        .and_then(burn_of)
        .and_then(|floor| kernel.fee.checked_sub(&floor))
        .unwrap_or_default()
}

/// Baryon: the pool of a block's parent, from the block's own public
/// figures: `P_(n-1) = P_n - H(n) - B_n + C_n`, the inverse of
/// [`next_pool`]. `None` for the genesis block, which has no parent, and
/// where the arithmetic overflows or gives a negative pool, which no valid
/// chain has.
pub fn parent_pool_of(
    network: Network,
    height: BlockHeight,
    pool: NativeCurrencyAmount,
    burn: NativeCurrencyAmount,
    coinbase: NativeCurrencyAmount,
) -> Option<NativeCurrencyAmount> {
    if height.is_genesis() {
        return None;
    }
    let parent_pool = pool
        .to_nau()
        .checked_sub(scheduled_subsidy(network, height).to_nau())?
        .checked_sub(burn.to_nau())?
        .checked_add(coinbase.to_nau())?;
    (parent_pool >= 0).then(|| NativeCurrencyAmount::from_nau(parent_pool))
}

/// Baryon: what one block adds to the totals that the node keeps along the
/// chain (docs/design/emission.md, 5.4).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BlockEmission {
    /// The burn `B` that consensus counts out of the block's fee.
    pub burn: NativeCurrencyAmount,

    /// An estimate, from below, of the mining rewards that the block locks
    /// for three years; see [`block_emission`].
    pub locked_estimate: NativeCurrencyAmount,
}

/// Baryon: the [`BlockEmission`] of a block whose transaction has this
/// kernel. `None` where the burn does not compute, or where the fee is
/// negative, the fee does not cover the burn or the coinbase is negative:
/// no valid Baryon block has any of these.
///
/// The locked estimate is `floor((fee - B) / 2) + floor(max(0, C - fee) / 2)`.
/// The fee term is the guesser's half, locked as the block kernel's
/// `guesser_fee_utxos` locks it. The composer pays the guesser's share `g`
/// as the fee of its coinbase transaction and must lock half of the rest,
/// `C - g`; `g <= fee` when no merged transaction has a negative fee, so
/// half of `C - fee` is a lower bound for that part. Counting `C / 2` as
/// well, as a draft of the specification did, would count `g` twice.
pub fn block_emission(kernel: &TransactionKernel) -> Option<BlockEmission> {
    let burn = block_burn(kernel)?;
    let fee = kernel.fee.to_nau();
    let coinbase = kernel.coinbase.map_or(0, |coinbase| coinbase.to_nau());
    if fee < burn.to_nau() || coinbase < 0 {
        return None;
    }

    let guesser_locked = (fee - burn.to_nau()) / 2;
    let composer_locked = coinbase.checked_sub(fee)?.max(0) / 2;
    let locked_estimate = guesser_locked.checked_add(composer_locked)?;

    Some(BlockEmission {
        burn,
        locked_estimate: NativeCurrencyAmount::from_nau(locked_estimate),
    })
}

/// Baryon: the public emission figures after a block, which the node's RPCs
/// and CLI report (docs/design/emission.md, 5.4). Every figure follows from
/// the block's header and the constants of this module.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct EmissionStatus {
    /// The height of the block.
    pub height: BlockHeight,

    /// The pool `P_h` after the block.
    pub emission_pool: NativeCurrencyAmount,

    /// `M(h)`: what the halving schedule has issued up to this height.
    pub scheduled_issuance: NativeCurrencyAmount,

    /// `M(h) - P_h`: the coins that coinbases claimed minus the coins that
    /// blocks burned, so far. Signed: a mock-proof network attests nothing,
    /// and its figure can be negative.
    pub net_issued: NativeCurrencyAmount,

    /// The cap on everything the schedule issues.
    pub emission_cap: NativeCurrencyAmount,

    /// `H(h + 1)`: the subsidy of the next block.
    pub next_subsidy: NativeCurrencyAmount,

    /// `P_h >> 18`: what the pool releases to the next block.
    pub next_pool_release: NativeCurrencyAmount,

    /// `H(h + 1) + (P_h >> 18)`: the largest coinbase of the next block.
    pub next_max_coinbase: NativeCurrencyAmount,

    /// The height of the next block whose subsidy differs from the next
    /// block's; `None` once the subsidy is zero.
    pub next_subsidy_change_height: Option<BlockHeight>,

    /// Whether this network's proofs are mocked: nothing attests figures
    /// from such a network.
    pub proofs_mocked: bool,

    /// The burn per word of weight, `beta`.
    pub burn_nau_per_word: NativeCurrencyAmount,

    /// The weight of a block that burns nothing.
    pub burn_free_words: u64,

    /// Words of burn weight per input.
    pub burn_words_per_input: u64,

    /// Words of burn weight per output.
    pub burn_words_per_output: u64,

    /// The pool releases `P / pool_release_divisor` per block, rounded down.
    pub pool_release_divisor: u64,
}

/// Baryon: the [`EmissionStatus`] after the block with this header. `None`
/// off the Baryon networks, and where the header's pool does not decode.
/// Reads nothing but the header.
pub fn emission_status(network: Network, header: &BlockHeader) -> Option<EmissionStatus> {
    if !network.is_baryon_family() {
        return None;
    }

    let height = header.height;
    let pool = header.pow.emission_pool().ok()?;
    let next_height = height.next();
    let scheduled_issuance = scheduled_supply(network, height);

    Some(EmissionStatus {
        height,
        emission_pool: pool,
        scheduled_issuance,
        net_issued: NativeCurrencyAmount::from_nau(scheduled_issuance.to_nau() - pool.to_nau()),
        emission_cap: NativeCurrencyAmount::from_nau(BARYON_EMISSION_CAP_NAU),
        next_subsidy: scheduled_subsidy(network, next_height),
        next_pool_release: pool_release(pool),
        next_max_coinbase: max_coinbase(network, next_height, pool),
        next_subsidy_change_height: subsidy_change_after(network, next_height),
        proofs_mocked: network.use_mock_proof(),
        burn_nau_per_word: NativeCurrencyAmount::from_nau(BURN_NAU_PER_WORD),
        burn_free_words: BURN_FREE_WORDS,
        burn_words_per_input: BURN_WORDS_PER_INPUT,
        burn_words_per_output: BURN_WORDS_PER_OUTPUT,
        pool_release_divisor: 1 << POOL_RELEASE_SHIFT,
    })
}

/// The lowest height above `height` whose subsidy differs from that of
/// `height`: the start of the next generation. `None` where the subsidy is
/// already zero.
fn subsidy_change_after(network: Network, height: BlockHeight) -> Option<BlockHeight> {
    if scheduled_subsidy(network, height).to_nau() == 0 {
        return None;
    }
    let offset = neptune_primitives::block_height::generation_offset(network);
    let next_generation = height.get_generation_on(network).checked_add(1)?;
    let change = next_generation
        .checked_mul(BLOCKS_PER_GENERATION)?
        .checked_sub(offset)?;
    Some(BlockHeight::new(BFieldElement::new(change)))
}

fn weight_of(inputs: usize, outputs: usize, announcement_words: usize) -> Option<u64> {
    let inputs = u64::try_from(inputs)
        .ok()?
        .checked_mul(BURN_WORDS_PER_INPUT)?;
    let outputs = u64::try_from(outputs)
        .ok()?
        .checked_mul(BURN_WORDS_PER_OUTPUT)?;
    let announcements = u64::try_from(announcement_words).ok()?;
    inputs.checked_add(outputs)?.checked_add(announcements)
}

fn burn_of(words: u64) -> Option<NativeCurrencyAmount> {
    let nau = i128::from(words).checked_mul(BURN_NAU_PER_WORD)?;
    (nau <= NativeCurrencyAmount::MAX_NAU).then(|| NativeCurrencyAmount::from_nau(nau))
}

#[cfg(test)]
#[cfg_attr(coverage_nightly, coverage(off))]
mod tests {
    use neptune_mutator_set::addition_record::AdditionRecord;
    use neptune_mutator_set::removal_record::RemovalRecord;
    use neptune_primitives::block_height::NUM_BLOCKS_SKIPPED_BECAUSE_REBOOT;
    use num_traits::Zero;
    use rand::rngs::StdRng;
    use rand::RngExt;
    use rand::SeedableRng;
    use tasm_lib::prelude::Digest;
    use tasm_lib::twenty_first::math::b_field_element::BFieldElement;

    use super::*;
    use crate::block::Block;
    use crate::transaction::announcement::Announcement;
    use crate::transaction::transaction_kernel::TransactionKernelModifier;
    use crate::transaction::transaction_kernel::TransactionKernelProxy;

    const G: u64 = BLOCKS_PER_GENERATION;
    const COIN: i128 = NativeCurrencyAmount::coin_as_nau();
    const H0: i128 = INITIAL_SUBSIDY_NAU;
    const K: i128 = 1 << POOL_RELEASE_SHIFT;
    const BARYON: [Network; 2] = [Network::Baryon, Network::BaryonTestnetMock];

    fn nau(nau: i128) -> NativeCurrencyAmount {
        NativeCurrencyAmount::from_nau(nau)
    }

    fn at(height: u64) -> BlockHeight {
        BlockHeight::new(BFieldElement::new(height))
    }

    fn subsidy_nau(network: Network, height: u64) -> i128 {
        scheduled_subsidy(network, at(height)).to_nau()
    }

    /// The sum of `H(i)` for `i` in `1..=height`, one block at a time.
    fn slow_supply(network: Network, height: u64) -> i128 {
        (1..=height).map(|i| subsidy_nau(network, i)).sum()
    }

    fn kernel_with(outputs: usize, announcements: Vec<Announcement>) -> TransactionKernel {
        TransactionKernelProxy {
            inputs: vec![],
            outputs: vec![AdditionRecord::new(Digest::default()); outputs],
            announcements,
            fee: NativeCurrencyAmount::zero(),
            coinbase: None,
            timestamp: Default::default(),
            mutator_set_hash: Digest::default(),
            merge_bit: false,
        }
        .into_kernel()
    }

    fn announcement(words: usize) -> Announcement {
        Announcement::new(vec![BFieldElement::new(7); words])
    }

    #[test]
    fn cap_is_the_sum_of_the_schedule() {
        // Generation 0 holds the heights 1..G-1; every later one holds G.
        let blocks = |generation: u64| if generation == 0 { G - 1 } else { G };
        let sum: i128 = (0..=MAX_SUBSIDY_SHIFT)
            .map(|generation| i128::from(blocks(generation)) * (H0 >> generation))
            .sum();
        assert_eq!(BARYON_EMISSION_CAP_NAU, sum);
        assert_eq!(BARYON_EMISSION_CAP_NAU, 321_629 * H0 - 5_950_155);
        assert_eq!(BARYON_EMISSION_CAP_NAU, 41_168_512 * COIN - 5_950_155);
        for network in BARYON {
            assert_eq!(
                BARYON_EMISSION_CAP_NAU,
                scheduled_supply(network, at(BlockHeight::MAX)).to_nau()
            );
        }
    }

    #[test]
    fn cap_fits() {
        assert!(BARYON_EMISSION_CAP_NAU < NativeCurrencyAmount::MAX_NAU);
        let largest_burn = BURN_NAU_PER_WORD * 1_901_120;
        assert!(BARYON_EMISSION_CAP_NAU
            .checked_add(H0)
            .and_then(|sum| sum.checked_add(largest_burn))
            .is_some());
        assert!(largest_burn < 2 * COIN);
    }

    #[test]
    fn baryon_schedule_boundaries() {
        for network in BARYON {
            assert_eq!(128 * COIN, subsidy_nau(network, 1));
            assert_eq!(128 * COIN, subsidy_nau(network, G - 1));
            assert_eq!(64 * COIN, subsidy_nau(network, G));
            assert_eq!(32 * COIN, subsidy_nau(network, 2 * G));
            assert_eq!(1, subsidy_nau(network, 108 * G));
            assert_eq!(1, subsidy_nau(network, 109 * G - 1));
            assert_eq!(0, subsidy_nau(network, 109 * G));
            assert_eq!(0, subsidy_nau(network, BlockHeight::MAX));
        }

        // Neptune's networks keep their offset.
        let offset = NUM_BLOCKS_SKIPPED_BECAUSE_REBOOT;
        assert_eq!(128 * COIN, subsidy_nau(Network::Main, G - offset - 1));
        assert_eq!(64 * COIN, subsidy_nau(Network::Main, G - offset));
        assert_eq!(128 * COIN, subsidy_nau(Network::Main, 139_504));
        assert_eq!(64 * COIN, subsidy_nau(Network::Main, 139_505));
    }

    #[test]
    fn on_neptunes_networks_the_subsidy_is_upstreams() {
        // Upstream's formula, as the epoch without speedup computes it.
        let upstream = crate::block::validity::epoch_table::Epoch::default();
        let mut rng = StdRng::seed_from_u64(5550041);
        for _ in 0..1000 {
            let height = at(rng.random_range(0..30 * G));
            for network in [Network::Main, Network::Testnet(0), Network::RegTest] {
                assert_eq!(
                    upstream.block_subsidy(height),
                    scheduled_subsidy(network, height),
                    "{network} at {height}"
                );
            }
        }
    }

    /// The native subsidy is the one the program computes from the epoch
    /// table, with the network's generation offset, on every network.
    #[test]
    fn the_block_subsidy_is_the_epoch_tables() {
        use crate::consensus_rule_set::ConsensusRuleSet;
        use neptune_primitives::block_height::generation_offset;

        let mut rng = StdRng::seed_from_u64(5550047);
        for network in [
            Network::Main,
            Network::Testnet(0),
            Network::RegTest,
            Network::Baryon,
            Network::BaryonTestnetMock,
        ] {
            let table = ConsensusRuleSet::epoch_table(network);
            for _ in 0..200 {
                let height = at(rng.random_range(0..120 * G));
                let epoch = table.in_force_at(height);
                assert_eq!(
                    epoch.block_subsidy_with_offset(height, generation_offset(network)),
                    Block::block_subsidy(network, height),
                    "{network} at {height}"
                );
            }
        }
    }

    /// The supply of the Baryon schedule, summed per generation from the
    /// definition, without any offset.
    fn baryon_supply_by_definition(height: u64) -> i128 {
        (0..=MAX_SUBSIDY_SHIFT)
            .map(|generation| {
                let first = (generation * G).max(1);
                let last = ((generation + 1) * G - 1).min(height);
                let blocks = if last >= first { last - first + 1 } else { 0 };
                i128::from(blocks) * (H0 >> generation)
            })
            .sum()
    }

    #[test]
    fn no_baryon_path_uses_the_upstream_offset() {
        let mut rng = StdRng::seed_from_u64(5550042);
        for _ in 0..1000 {
            let height: u64 = rng.random_range(0..120 * G);
            let generation = height / G;
            for network in BARYON {
                assert_eq!(generation, at(height).get_generation_on(network));
                assert_eq!(
                    H0 >> generation.min(MAX_SUBSIDY_SHIFT),
                    subsidy_nau(network, height)
                );
                assert_eq!(
                    baryon_supply_by_definition(height),
                    scheduled_supply(network, at(height)).to_nau(),
                    "{network} at {height}"
                );
            }
        }
        for generation in [50, 107, 108, 109, 110] {
            for height in [generation * G - 1, generation * G, generation * G + 1] {
                assert_eq!(
                    baryon_supply_by_definition(height),
                    scheduled_supply(Network::Baryon, at(height)).to_nau()
                );
            }
        }
    }

    #[test]
    fn scheduled_supply_matches_the_slow_sum() {
        let mut heights = vec![0, 1, 2, G - 2, G - 1, G, G + 1, 2 * G - 1, 2 * G];
        let mut rng = StdRng::seed_from_u64(5550043);
        heights.extend((0..6).map(|_| rng.random_range(0..3 * G)));
        for network in [Network::Baryon, Network::Main] {
            for &height in &heights {
                assert_eq!(
                    slow_supply(network, height),
                    scheduled_supply(network, at(height)).to_nau(),
                    "{network} at {height}"
                );
            }
        }
    }

    #[test]
    fn pool_release_floors() {
        assert_eq!(0, pool_release(nau(K - 1)).to_nau());
        assert_eq!(1, pool_release(nau(K)).to_nau());
        assert_eq!(0, pool_release(nau(-K)).to_nau());
        assert_eq!(
            152_587_890_625_000_000_000_000_000,
            pool_release(nau(10 * COIN + 12_345)).to_nau()
        );
    }

    #[test]
    fn next_pool_vector() {
        let parent_pool = nau(10 * COIN + 12_345);
        let subsidy = scheduled_subsidy(Network::Baryon, at(1));
        let burn = burn_of(2_024 - BURN_FREE_WORDS).unwrap();
        assert_eq!(3_814_697_265_625_000_000_000_000_000, burn.to_nau());
        let coinbase = max_coinbase(Network::Baryon, at(1), parent_pool);
        assert_eq!(
            512_000_152_587_890_625_000_000_000_000_000,
            coinbase.to_nau()
        );
        assert_eq!(
            Some(nau(40_003_662_109_375_000_000_000_000_012_345)),
            next_pool(parent_pool, subsidy, burn, coinbase)
        );
    }

    #[test]
    fn the_coinbase_bound_is_the_subsidy_plus_the_release() {
        let parent_pool = nau(3 * COIN + 5);
        for network in BARYON {
            let bound = max_coinbase(network, at(G), parent_pool);
            assert_eq!(64 * COIN + ((3 * COIN + 5) >> 18), bound.to_nau());
        }
    }

    #[test]
    fn next_pool_does_not_check_the_cap() {
        let cap = nau(BARYON_EMISSION_CAP_NAU);
        let subsidy = nau(128 * COIN);
        let zero = NativeCurrencyAmount::zero();
        assert_eq!(
            Some(nau(BARYON_EMISSION_CAP_NAU + 128 * COIN)),
            next_pool(cap, subsidy, zero, zero)
        );
    }

    #[test]
    fn next_pool_refuses_what_does_not_exist() {
        let zero = NativeCurrencyAmount::zero();
        assert_eq!(None, next_pool(zero, zero, zero, nau(1)));
        assert_eq!(None, next_pool(nau(i128::MAX), nau(1), zero, zero));
    }

    #[test]
    fn next_pool_is_never_negative_under_the_bound() {
        let mut rng = StdRng::seed_from_u64(5550044);
        for _ in 0..10_000 {
            let network = BARYON[rng.random_range(0..2)];
            let height = at(rng.random_range(1..120 * G));
            let parent_pool = nau(rng.random_range(0..=BARYON_EMISSION_CAP_NAU));
            let bound = max_coinbase(network, height, parent_pool).to_nau();
            let coinbase = nau(rng.random_range(0..=bound));
            let burn = burn_of(rng.random_range(0..1u64 << 21)).unwrap();
            let pool = next_pool(
                parent_pool,
                scheduled_subsidy(network, height),
                burn,
                coinbase,
            );
            assert!(pool.is_some_and(|pool| pool.to_nau() >= 0));
        }
    }

    #[test]
    fn invariant_holds_over_chains() {
        // Runs of consecutive blocks: from genesis, and across three
        // generation boundaries. Each block claims at most its bound and
        // burns at most the coins in existence, which is what fees can
        // carry. Then claimed minus burned is what the schedule issued
        // minus the pool, and 0 <= pool <= issued <= CAP.
        let mut rng = StdRng::seed_from_u64(5550045);
        for network in BARYON {
            let runs = [
                (1, 3_000),
                (G - 500, 1_000),
                (2 * G - 500, 1_000),
                (108 * G - 50, 300),
            ];
            for (first, length) in runs {
                // What the chain looked like before `first`: everything the
                // schedule issued so far, partly claimed and partly pooled.
                let issued_before = scheduled_supply(network, at(first - 1)).to_nau();
                let mut pool = rng.random_range(0..=issued_before);
                let mut in_existence = issued_before - pool;
                for height in first..first + length {
                    let subsidy = scheduled_subsidy(network, at(height));
                    let bound = max_coinbase(network, at(height), nau(pool)).to_nau();
                    let coinbase = match rng.random_range(0..4) {
                        0 => 0,
                        1 => bound,
                        _ => rng.random_range(0..=bound),
                    };
                    let largest_burn = in_existence.min(BURN_NAU_PER_WORD << 21);
                    let burn = rng.random_range(0..=largest_burn);
                    pool = next_pool(nau(pool), subsidy, nau(burn), nau(coinbase))
                        .unwrap()
                        .to_nau();
                    in_existence += coinbase - burn;
                    let issued = scheduled_supply(network, at(height)).to_nau();
                    assert_eq!(in_existence, issued - pool, "{network} at {height}");
                    assert!(0 <= pool && pool <= issued && issued <= BARYON_EMISSION_CAP_NAU);
                }
            }
        }
    }

    /// A kernel without inputs or outputs whose burn weight is exactly
    /// this: one announcement, grown until it is.
    fn kernel_of_weight(weight: u64) -> TransactionKernel {
        (0..weight as usize)
            .map(|words| kernel_with(0, vec![announcement(words)]))
            .find(|kernel| burn_weight(kernel) == Some(weight))
            .expect("some announcement has this weight")
    }

    #[test]
    fn burn_vectors() {
        assert_eq!(BURN_NAU_PER_WORD, COIN >> 20);
        assert_eq!(BURN_NAU_PER_WORD, 4096 * 5i128.pow(30));

        let at_the_free_weight = kernel_of_weight(1024);
        assert_eq!(
            Some(NativeCurrencyAmount::zero()),
            block_burn(&at_the_free_weight)
        );
        assert_eq!(
            Some(nau(1024 * BURN_NAU_PER_WORD)),
            tx_min_burn_fee(&at_the_free_weight)
        );

        let one_word_above = kernel_of_weight(1025);
        assert_eq!(Some(nau(BURN_NAU_PER_WORD)), block_burn(&one_word_above));
        assert_eq!(
            Some(nau(1025 * BURN_NAU_PER_WORD)),
            tx_min_burn_fee(&one_word_above)
        );

        // The burn of the pool vector, through a kernel.
        assert_eq!(
            Some(nau(3_814_697_265_625_000_000_000_000_000)),
            block_burn(&kernel_of_weight(2_024))
        );
    }

    #[test]
    fn burn_is_checked() {
        assert_eq!(None, burn_of(u64::MAX));
        // Within an i128, above the largest amount.
        let above_max =
            u64::try_from(NativeCurrencyAmount::MAX_NAU / BURN_NAU_PER_WORD).unwrap() + 1;
        assert!(i128::from(above_max)
            .checked_mul(BURN_NAU_PER_WORD)
            .is_some());
        assert_eq!(None, burn_of(above_max));
        assert!(burn_of(above_max - 1).is_some());
        assert_eq!(None, weight_of(usize::MAX, 0, 0));
        assert_eq!(None, weight_of(0, usize::MAX, 0));
    }

    /// Removal records with chunk dictionaries of varying sizes.
    fn random_removal_records(rng: &mut StdRng, num_records: usize) -> Vec<RemovalRecord> {
        let bytes = (0..num_records * 10_000)
            .map(|_| rng.random::<u8>())
            .collect::<Vec<_>>();
        let mut unstructured = arbitrary::Unstructured::new(&bytes);
        (0..num_records)
            .map(|_| unstructured.arbitrary().unwrap())
            .collect()
    }

    #[test]
    fn burn_weight_counts_inputs_by_number_only() {
        // Fifty words per input, whatever the record: a transaction updated
        // to a newer mutator set keeps its weight.
        let mut rng = StdRng::seed_from_u64(5550049);
        let kernel = kernel_with(2, vec![announcement(30)]);
        let without_inputs = burn_weight(&kernel).unwrap();
        for _ in 0..5 {
            let mut proxy = TransactionKernelProxy::from(kernel.clone());
            proxy.inputs = random_removal_records(&mut rng, 3);
            let with_inputs = proxy.into_kernel();
            assert_eq!(Some(without_inputs + 3 * 50), burn_weight(&with_inputs));
        }
    }

    #[test]
    fn burn_weight_counts_inputs_outputs_and_announcements() {
        assert_eq!(Some(2 * 50 + 3 * 5 + 7), weight_of(2, 3, 7));

        let empty = kernel_with(0, vec![]);
        let words_of_no_announcements = empty.announcements.encode().len();
        assert_eq!(
            Some(u64::try_from(words_of_no_announcements).unwrap()),
            burn_weight(&empty)
        );

        let kernel = kernel_with(2, vec![announcement(30), announcement(350)]);
        let announcement_words = u64::try_from(kernel.announcements.encode().len()).unwrap();
        assert!(announcement_words >= 380);
        assert_eq!(Some(2 * 5 + announcement_words), burn_weight(&kernel));

        // Below the free weight a block burns nothing; a single transaction
        // pays for every word.
        assert_eq!(Some(NativeCurrencyAmount::zero()), block_burn(&kernel));
        assert_eq!(
            burn_of(2 * 5 + announcement_words),
            tx_min_burn_fee(&kernel)
        );
    }

    #[test]
    fn burn_weight_is_subadditive_when_kernels_are_merged() {
        // Merging concatenates inputs, outputs and announcements; the
        // merged announcements save length prefixes.
        let mut rng = StdRng::seed_from_u64(5550046);
        for _ in 0..200 {
            let random_announcements = |rng: &mut StdRng| {
                (0..rng.random_range(0..5))
                    .map(|_| announcement(rng.random_range(0..400)))
                    .collect::<Vec<_>>()
            };
            let a = kernel_with(rng.random_range(0..20), random_announcements(&mut rng));
            let b = kernel_with(rng.random_range(0..20), random_announcements(&mut rng));
            let merged = kernel_with(
                a.outputs.len() + b.outputs.len(),
                [a.announcements.clone(), b.announcements.clone()].concat(),
            );
            let separate = burn_weight(&a).unwrap() + burn_weight(&b).unwrap();
            assert!(burn_weight(&merged).unwrap() <= separate);
        }
    }

    fn with_fee(kernel: TransactionKernel, fee: NativeCurrencyAmount) -> TransactionKernel {
        TransactionKernelModifier::default().fee(fee).modify(kernel)
    }

    #[test]
    fn gobble_limit_leaves_the_burn_of_the_raised_transaction() {
        let kernel = kernel_of_weight(2000);
        let floor = 2000 + GOBBLER_WORDS_BOUND;
        assert_eq!(405, GOBBLER_WORDS_BOUND);

        // Neptune's networks: the whole fee, as upstream.
        for fee in [0, 1, 5 * COIN] {
            let kernel = with_fee(kernel.clone(), nau(fee));
            assert_eq!(nau(fee), gobble_limit(Network::Main, &kernel));
        }

        // Baryon: the fee minus the burn of the weight with the gobbler's
        // output and notification, never below zero.
        let network = Network::BaryonTestnetMock;
        let at_floor = i128::from(floor) * BURN_NAU_PER_WORD;
        for (fee, limit) in [
            (0, 0),
            (at_floor - 1, 0),
            (at_floor, 0),
            (at_floor + 1, 1),
            (at_floor + 3 * COIN, 3 * COIN),
        ] {
            let kernel = with_fee(kernel.clone(), nau(fee));
            assert_eq!(nau(limit), gobble_limit(network, &kernel), "fee {fee}");
        }

        // What is left after the largest gobble pays the raised
        // transaction's floor.
        let kernel = with_fee(kernel, nau(at_floor + 7));
        let left = kernel.fee.to_nau() - gobble_limit(network, &kernel).to_nau();
        assert_eq!(at_floor, left);
    }

    #[test]
    fn min_burn_fee_of_counts_is_the_floor_of_such_a_kernel() {
        for (outputs, words) in [(0, 0), (1, 400), (3, 1), (20, 2_000)] {
            let kernel = kernel_with(outputs, vec![announcement(words)]);
            let announcement_words = kernel.announcements.encode().len();
            assert_eq!(
                tx_min_burn_fee(&kernel),
                min_burn_fee_of_counts(0, outputs, announcement_words)
            );
        }
        assert_eq!(
            Some(nau((7 * 50 + 5 + 401) * BURN_NAU_PER_WORD)),
            min_burn_fee_of_counts(7, 1, 401)
        );
        assert_eq!(None, min_burn_fee_of_counts(usize::MAX, 0, 0));
    }

    #[test]
    fn lock_window_matches_the_lock_period() {
        use crate::block::block_kernel::BlockKernel;
        use crate::block::MINING_REWARD_TIME_LOCK_PERIOD;

        // The guesser's lock and the composer's lock are the same period.
        assert_eq!(
            MINING_REWARD_TIME_LOCK_PERIOD,
            BlockKernel::MINER_REWARD_TIME_LOCK_PERIOD
        );
        assert_eq!(94_670_208_000, MINING_REWARD_TIME_LOCK_PERIOD.to_millis());
        for network in BARYON {
            let interval = network.target_block_interval().to_millis();
            assert_eq!(588_000, interval, "{network}");
            assert_eq!(
                BARYON_LOCK_WINDOW_BLOCKS,
                MINING_REWARD_TIME_LOCK_PERIOD
                    .to_millis()
                    .div_ceil(interval),
                "{network}"
            );
        }
    }

    #[test]
    fn parent_pool_of_inverts_next_pool() {
        let mut rng = StdRng::seed_from_u64(5550051);
        for _ in 0..10_000 {
            let network = BARYON[rng.random_range(0..2)];
            let height = at(rng.random_range(1..120 * G));
            let parent_pool = nau(rng.random_range(0..=BARYON_EMISSION_CAP_NAU));
            let bound = max_coinbase(network, height, parent_pool).to_nau();
            let coinbase = nau(rng.random_range(0..=bound));
            let burn = burn_of(rng.random_range(0..1u64 << 21)).unwrap();
            let subsidy = scheduled_subsidy(network, height);
            let pool = next_pool(parent_pool, subsidy, burn, coinbase).unwrap();
            assert_eq!(
                Some(parent_pool),
                parent_pool_of(network, height, pool, burn, coinbase),
                "{network} at {height}"
            );
        }
    }

    #[test]
    fn parent_pool_of_refuses_what_has_no_parent() {
        let zero = NativeCurrencyAmount::zero();
        for network in BARYON {
            // The genesis block has no parent.
            assert_eq!(None, parent_pool_of(network, at(0), zero, zero, zero));

            // Block 1 claims nothing and burns nothing: its parent's pool is
            // its own minus the subsidy, and a smaller pool would need a
            // negative parent.
            assert_eq!(
                Some(zero),
                parent_pool_of(network, at(1), nau(128 * COIN), zero, zero)
            );
            assert_eq!(
                None,
                parent_pool_of(network, at(1), nau(128 * COIN - 1), zero, zero)
            );
            assert_eq!(
                None,
                parent_pool_of(network, at(1), nau(i128::MIN + 1), zero, zero)
            );
        }
    }

    /// A kernel without inputs, of burn weight at most the free weight,
    /// with this fee and coinbase.
    fn kernel_paying(fee: i128, coinbase: Option<i128>) -> TransactionKernel {
        TransactionKernelModifier::default()
            .fee(nau(fee))
            .coinbase(coinbase.map(nau))
            .modify(kernel_with(2, vec![announcement(30)]))
    }

    #[test]
    fn block_emission_vectors() {
        let burn_of_2024_words: i128 = 3_814_697_265_625_000_000_000_000_000;

        // (coinbase C, the guesser's share g, user fees, the locked estimate),
        // with no burn. A draft of the specification counted
        // C / 2 + (fee - B) / 2: 96 coins, not 64, where C is 128 and g is 64.
        for (coinbase, guesser_share, user_fees, locked) in [
            (128 * COIN, 64 * COIN, 0, 64 * COIN),
            (128 * COIN, 0, COIN, 64 * COIN),
            (128 * COIN, 128 * COIN, COIN, 64 * COIN + COIN / 2),
            (0, 0, 0, 0),
            (0, 0, 2 * COIN + 1, COIN),
            (7, 0, 0, 3),
        ] {
            let kernel = kernel_paying(guesser_share + user_fees, Some(coinbase));
            assert_eq!(
                Some(BlockEmission {
                    burn: NativeCurrencyAmount::zero(),
                    locked_estimate: nau(locked),
                }),
                block_emission(&kernel),
                "C {coinbase}, g {guesser_share}, fees {user_fees}"
            );
        }

        // No coinbase counts as a coinbase of zero.
        assert_eq!(
            Some(nau(COIN)),
            block_emission(&kernel_paying(2 * COIN, None)).map(|e| e.locked_estimate)
        );

        // With a burn: the guesser locks half of what the burn leaves, and
        // the composer's part is half of C minus the whole fee.
        let heavy = kernel_of_weight(2_024);
        let paying = |fee: i128, coinbase: i128| {
            TransactionKernelModifier::default()
                .fee(nau(fee))
                .coinbase(Some(nau(coinbase)))
                .modify(heavy.clone())
        };
        assert_eq!(
            Some(BlockEmission {
                burn: nau(burn_of_2024_words),
                locked_estimate: nau(64 * COIN - burn_of_2024_words / 2),
            }),
            block_emission(&paying(burn_of_2024_words + 2 * COIN, 128 * COIN))
        );
        assert_eq!(
            Some(nau(64 * COIN - burn_of_2024_words / 2)),
            block_emission(&paying(burn_of_2024_words, 128 * COIN)).map(|e| e.locked_estimate)
        );

        // A fee that does not cover the burn, a negative fee or a negative
        // coinbase: no valid block has one.
        assert_eq!(None, block_emission(&paying(burn_of_2024_words - 1, 0)));
        assert_eq!(None, block_emission(&kernel_paying(-1, Some(0))));
        assert_eq!(None, block_emission(&kernel_paying(COIN, Some(-1))));
    }

    /// A Baryon header at this height with this pool, from the network's
    /// genesis header.
    fn header_at(network: Network, height: u64, pool: NativeCurrencyAmount) -> BlockHeader {
        let mut header = *Block::genesis(network).header();
        header.height = at(height);
        header.pow.set_emission_pool(pool);
        header
    }

    #[test]
    fn emission_status_vectors() {
        let zero = NativeCurrencyAmount::zero();
        for network in BARYON {
            let status = emission_status(network, Block::genesis(network).header()).unwrap();
            assert_eq!(
                EmissionStatus {
                    height: at(0),
                    emission_pool: zero,
                    scheduled_issuance: zero,
                    net_issued: zero,
                    emission_cap: nau(164_674_047_999_999_999_999_999_999_999_994_049_845),
                    next_subsidy: nau(128 * COIN),
                    next_pool_release: zero,
                    next_max_coinbase: nau(128 * COIN),
                    next_subsidy_change_height: Some(at(160_815)),
                    proofs_mocked: network == Network::BaryonTestnetMock,
                    burn_nau_per_word: nau(3_814_697_265_625_000_000_000_000),
                    burn_free_words: 1024,
                    burn_words_per_input: 50,
                    burn_words_per_output: 5,
                    pool_release_divisor: 262_144,
                },
                status,
                "{network}"
            );
        }

        // Off the Baryon networks there are no such figures.
        for network in [Network::Main, Network::Testnet(0), Network::RegTest] {
            assert_eq!(
                None,
                emission_status(network, Block::genesis(network).header()),
                "{network}"
            );
        }

        // The pool of section 6.1 of the specification: 10 coins and 12,345
        // nau, at height 7.
        let pool = nau(10 * COIN + 12_345);
        let status =
            emission_status(Network::Baryon, &header_at(Network::Baryon, 7, pool)).unwrap();
        assert_eq!(pool, status.emission_pool);
        assert_eq!(nau(7 * 128 * COIN), status.scheduled_issuance);
        assert_eq!(nau(7 * 128 * COIN - 10 * COIN - 12_345), status.net_issued);
        assert_eq!(
            nau(152_587_890_625_000_000_000_000_000),
            status.next_pool_release
        );
        assert_eq!(
            nau(128 * COIN + 152_587_890_625_000_000_000_000_000),
            status.next_max_coinbase
        );

        // A pool larger than what the schedule issued: a mock-proof network
        // can show a negative net issue.
        let status = emission_status(
            Network::BaryonTestnetMock,
            &header_at(Network::BaryonTestnetMock, 1, nau(128 * COIN + 5)),
        )
        .unwrap();
        assert_eq!(nau(-5), status.net_issued);

        // A pool that does not decode gives nothing.
        let negative = header_at(Network::Baryon, 3, nau(-1));
        assert!(negative.pow.emission_pool().is_err());
        assert_eq!(None, emission_status(Network::Baryon, &negative));
    }

    #[test]
    fn next_subsidy_change_height_vectors() {
        for network in BARYON {
            for (height, change) in [
                (0, Some(160_815)),
                (160_813, Some(160_815)),
                (160_814, Some(321_630)),
                (17_528_833, Some(17_528_835)),
                (17_528_834, None),
            ] {
                let header = header_at(network, height, NativeCurrencyAmount::zero());
                let status = emission_status(network, &header).unwrap();
                assert_eq!(
                    change.map(at),
                    status.next_subsidy_change_height,
                    "{network} at {height}"
                );
            }
        }
    }
}
