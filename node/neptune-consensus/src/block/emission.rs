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
//! block program use it. Some callers run on blocks that were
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
use tasm_lib::twenty_first::math::bfield_codec::BFieldCodec;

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
}
