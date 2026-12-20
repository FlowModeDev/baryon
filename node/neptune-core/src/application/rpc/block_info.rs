// Modified by the Baryon project, 2026: the block subsidy takes
// the network (docs/design/emission.md, section 1.4); on the Baryon networks a
// block's summary also gives its emission pool, its burn, the release of its
// parent's pool and its largest coinbase, and the expected coinbase is that
// bound (docs/design/emission.md, 5.4); it gives no lustration status there,
// since the Baryon networks have no lustration (docs/design/emission.md, 5.3).

//! BlockInfo is a concise summary of a block intended for human
//! consumption/reporting in block explorers, cli, dashboard, etc.

use itertools::Itertools;
use neptune_consensus::block::emission;
use neptune_consensus::block::pow::LustrationStatus;
use neptune_consensus::block::Block;
use neptune_consensus::consensus_rule_set::ConsensusRuleSet;
use neptune_consensus::type_scripts::native_currency_amount::NativeCurrencyAmount;
use neptune_primitives::block_height::BlockHeight;
use neptune_primitives::difficulty_control::Difficulty;
use neptune_primitives::difficulty_control::ProofOfWork;
use neptune_primitives::network::Network;
use neptune_primitives::timestamp::Timestamp;
use num_traits::Zero;
use rand::distr::Distribution;
use rand::distr::StandardUniform;
use rand::Rng;
use rand::RngExt;
use serde::Deserialize;
use serde::Serialize;
use tasm_lib::twenty_first::tip5::digest::Digest;

/// Provides summary information about a Block
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct BlockInfo {
    pub height: BlockHeight,

    /// Block size in number of
    /// [`BFieldElement`](tasm_lib::twenty_first::math::b_field_element::BFieldElement)s.
    pub size: usize,
    pub digest: Digest,
    pub prev_block_digest: Digest,
    pub timestamp: Timestamp,
    pub cumulative_proof_of_work: ProofOfWork,
    pub difficulty: Difficulty,
    pub num_inputs: usize,
    pub num_outputs: usize,
    pub num_announcements: usize,
    pub coinbase_amount: NativeCurrencyAmount,
    pub fee: NativeCurrencyAmount,
    pub is_genesis: bool,
    pub is_tip: bool,
    pub is_canonical: bool,
    pub sibling_blocks: Vec<Digest>, // blocks at same height
    pub lustration_status: Option<LustrationStatus>,

    /// Baryon: the emission pool after the block; `None` off the Baryon
    /// networks and where it does not decode.
    pub emission_pool: Option<NativeCurrencyAmount>,

    /// Baryon: the burn that consensus counts out of the block's fee.
    pub burn: Option<NativeCurrencyAmount>,

    /// Baryon: what the parent's pool released to this block.
    pub pool_release: Option<NativeCurrencyAmount>,

    /// Baryon: the largest coinbase the block could claim, its subsidy plus
    /// the release of its parent's pool.
    pub max_coinbase: Option<NativeCurrencyAmount>,
}

// note: this is used by neptune-cli block-info command.
impl std::fmt::Display for BlockInfo {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let lustration_state = self
            .lustration_status
            .map(|status| {
                String::new()
                    + &format!("lustration counter: {}\n", status.counter)
                    + &format!(
                        "lustration threshold: {:x}\n",
                        status.max_lustrating_aocl_leaf_index
                    )
            })
            .unwrap_or_default();
        let emission_state = [
            ("emission_pool", self.emission_pool),
            ("burn", self.burn),
            ("pool_release", self.pool_release),
            ("max_coinbase", self.max_coinbase),
        ]
        .into_iter()
        .filter_map(|(name, value)| {
            value.map(|value| format!("{name}: {}\n", value.display_lossless()))
        })
        .collect::<String>();
        let buf = String::new()
            + &format!("height: {}\n", self.height)
            + &format!("digest: {:x}\n", self.digest)
            + &format!("size: {}\n", self.size)
            + &format!("prev_block_digest: {:x}\n", self.prev_block_digest)
            + &format!("timestamp: {}\n", self.timestamp.standard_format())
            + &format!(
                "cumulative_proof_of_work: {}\n",
                self.cumulative_proof_of_work
            )
            + &format!("difficulty: {}\n", self.difficulty)
            + &format!("num_inputs: {}\n", self.num_inputs)
            + &format!("num_outputs: {}\n", self.num_outputs)
            + &format!("num_announcements: {}\n", self.num_announcements)
            + &format!("coinbase_amount: {}\n", self.coinbase_amount)
            + &format!("fee: {}\n", self.fee)
            + &emission_state
            + &format!("is_genesis: {}\n", self.is_genesis)
            + &format!("is_tip: {}\n", self.is_tip)
            + &format!("is_canonical: {}\n", self.is_canonical)
            + &lustration_state
            + &format!(
                "sibling_blocks: {}\n",
                self.sibling_blocks.iter().map(|d| d.to_hex()).join(",")
            );

        write!(f, "{}", buf)
    }
}

impl BlockInfo {
    pub fn new(
        block: &Block,
        genesis_digest: Digest,
        tip_digest: Digest,
        sibling_blocks: Vec<Digest>, // other blocks at same height
        is_canonical: bool,
        network: Network,
    ) -> Self {
        let body = block.body();
        let header = block.header();
        let digest = block.hash();
        let [emission_pool, burn, pool_release, max_coinbase] = emission_figures(block, network);
        Self {
            digest,
            prev_block_digest: header.prev_block_digest,
            height: header.height,
            size: block.size(),
            timestamp: header.timestamp,
            difficulty: header.difficulty,
            cumulative_proof_of_work: header.cumulative_proof_of_work,
            num_inputs: body.transaction_kernel.inputs.len(),
            num_outputs: body.transaction_kernel.outputs.len(),
            num_announcements: body.transaction_kernel.announcements.len(),
            fee: body.transaction_kernel.fee,
            coinbase_amount: block.coinbase_amount(),
            is_genesis: digest == genesis_digest,
            is_tip: digest == tip_digest,
            is_canonical,
            sibling_blocks,
            // Baryon: no lustration status on a network without lustration,
            // whose six status words are zero (docs/design/emission.md, 5.3).
            lustration_status: header
                .pow
                .lustration_status()
                .ok()
                .filter(|_| ConsensusRuleSet::uses_lustration(network)),
            emission_pool,
            burn,
            pool_release,
            max_coinbase,
        }
    }

    /// Returns expected (calculated) coinbase amount for this block's height.
    ///
    /// note that this calculated value may be more than the coinbase_amount
    /// field because a miner may choose to reward themself less than the
    /// calculated reward amount.
    ///
    /// Baryon: on the Baryon networks it is the largest coinbase, the
    /// subsidy plus the release of the parent's pool, and `None` where that
    /// is unknown; there is no fallback to the subsidy.
    pub fn expected_coinbase_amount(&self, network: Network) -> Option<NativeCurrencyAmount> {
        if network.is_baryon_family() {
            self.max_coinbase
        } else {
            Some(Block::block_subsidy(network, self.height))
        }
    }
}

/// Baryon: a block's emission pool, burn, the release of its parent's pool
/// and its largest coinbase, in that order. All `None` off the Baryon
/// networks: there a PoW field of zeros would decode as a pool of zero, and
/// words of a Tip5 path as arbitrary amounts. Zero for the genesis block,
/// which has no parent and claims nothing. A figure that does not compute is
/// `None`, never the subsidy.
fn emission_figures(block: &Block, network: Network) -> [Option<NativeCurrencyAmount>; 4] {
    if !network.is_baryon_family() {
        return [None; 4];
    }
    let header = block.header();
    if header.height.is_genesis() {
        return [Some(NativeCurrencyAmount::zero()); 4];
    }

    let pool = header.pow.emission_pool().ok();
    let burn = emission::block_burn(&block.body().transaction_kernel);
    let parent_pool = pool.zip(burn).and_then(|(pool, burn)| {
        emission::parent_pool_of(network, header.height, pool, burn, block.coinbase_amount())
    });
    let pool_release = parent_pool.map(emission::pool_release);
    let max_coinbase =
        parent_pool.map(|parent_pool| emission::max_coinbase(network, header.height, parent_pool));
    [pool, burn, pool_release, max_coinbase]
}

/// A random amount, or none, for sampled summaries.
fn random_amount<R: Rng + ?Sized>(rng: &mut R) -> Option<NativeCurrencyAmount> {
    rng.random_bool(0.7).then(|| {
        NativeCurrencyAmount::from_nau(rng.random_range(0..NativeCurrencyAmount::MAX_NAU) >> 20)
    })
}

impl Distribution<BlockInfo> for StandardUniform {
    fn sample<R: Rng + ?Sized>(&self, rng: &mut R) -> BlockInfo {
        let lustration_status = if rng.random_bool(0.7) {
            Some(LustrationStatus {
                counter: NativeCurrencyAmount::coins(rng.random_range(0..10_000_000)),
                max_lustrating_aocl_leaf_index: rng.random_range(100_000..1_000_000_000),
            })
        } else {
            None
        };
        BlockInfo {
            height: rng.random(),
            size: rng.random_range(100_000..1_000_000),
            digest: rng.random(),
            prev_block_digest: rng.random(),
            timestamp: rng.random(),
            cumulative_proof_of_work: rng.random(),
            difficulty: rng.random(),
            num_inputs: rng.random_range(0..30),
            num_outputs: rng.random_range(0..10),
            num_announcements: rng.random_range(0..10),
            coinbase_amount: NativeCurrencyAmount::from_nau(
                (1i128 << rng.random_range(0..=8)) >> 1,
            ),
            fee: NativeCurrencyAmount::from_nau(
                rng.random_range(0..NativeCurrencyAmount::MAX_NAU) >> 20,
            ),
            is_genesis: rng.random(),
            is_tip: rng.random(),
            is_canonical: rng.random(),
            sibling_blocks: (0..rng.random_range(0..2))
                .map(|_| rng.random())
                .collect_vec(),
            lustration_status,
            emission_pool: random_amount(rng),
            burn: random_amount(rng),
            pool_release: random_amount(rng),
            max_coinbase: random_amount(rng),
        }
    }
}

#[cfg(test)]
#[cfg_attr(coverage_nightly, coverage(off))]
mod tests {
    use neptune_consensus::block::test_helpers::invalid_empty_block;
    use neptune_consensus::block::test_helpers::invalid_empty_block_with_announcements;
    use neptune_consensus::transaction::announcement::Announcement;
    use tasm_lib::twenty_first::bfe;
    use tasm_lib::twenty_first::math::b_field_element::BFieldElement;

    use super::*;

    fn emission_fields(info: &BlockInfo) -> [Option<NativeCurrencyAmount>; 4] {
        [
            info.emission_pool,
            info.burn,
            info.pool_release,
            info.max_coinbase,
        ]
    }

    /// Baryon (docs/design/emission.md, 5.4): the summary gives the pool in
    /// the header, the burn of the block's kernel, and the release and the
    /// coinbase bound of the pool in the parent's header; zeros at genesis.
    #[test]
    fn baryon_block_info_reports_pool_and_burn() {
        let network = Network::BaryonTestnetMock;
        let genesis = Block::genesis(network);
        let block1 = invalid_empty_block_with_announcements(
            &genesis,
            network,
            vec![Announcement::new(vec![bfe!(1); 2_000])],
        );
        let block2 = invalid_empty_block(&block1, network);
        let info = |block: &Block| {
            BlockInfo::new(block, genesis.hash(), block2.hash(), vec![], true, network)
        };

        let zero = Some(NativeCurrencyAmount::zero());
        assert_eq!([zero; 4], emission_fields(&info(&genesis)));

        for (parent, block) in [(&genesis, &block1), (&block1, &block2)] {
            let summary = info(block);
            let parent_pool = parent.header().pow.emission_pool().unwrap();
            let height = block.header().height;
            assert_eq!(
                [
                    Some(block.header().pow.emission_pool().unwrap()),
                    emission::block_burn(&block.body().transaction_kernel),
                    Some(emission::pool_release(parent_pool)),
                    Some(emission::max_coinbase(network, height, parent_pool)),
                ],
                emission_fields(&summary),
                "height {height}"
            );
            assert_eq!(
                summary.max_coinbase,
                summary.expected_coinbase_amount(network)
            );

            // The Baryon networks have no lustration status, though six zero
            // words would decode as one.
            assert!(block.header().pow.lustration_status().is_ok());
            assert_eq!(None, summary.lustration_status, "height {height}");
        }
        assert!(info(&block1).burn.unwrap() > NativeCurrencyAmount::zero());

        // A block whose pool does not give a parent: no release, no bound,
        // and no expected coinbase.
        let mut orphan = block2.clone();
        orphan.set_header_emission_pool(NativeCurrencyAmount::zero());
        let summary = info(&orphan);
        assert_eq!(Some(NativeCurrencyAmount::zero()), summary.emission_pool);
        assert_eq!(None, summary.pool_release);
        assert_eq!(None, summary.max_coinbase);
        assert_eq!(None, summary.expected_coinbase_amount(network));
    }

    /// Off the Baryon networks there are no emission figures, even where a
    /// pool was written into the header.
    #[test]
    fn block_info_has_no_emission_figures_off_the_baryon_networks() {
        let network = Network::Main;
        let genesis = Block::genesis(network);
        let mut block1 = invalid_empty_block(&genesis, network);
        block1.set_header_emission_pool(NativeCurrencyAmount::coins(7));
        let summary = BlockInfo::new(
            &block1,
            genesis.hash(),
            block1.hash(),
            vec![],
            true,
            network,
        );
        assert_eq!([None; 4], emission_fields(&summary));
        assert_eq!(
            Some(Block::block_subsidy(network, block1.header().height)),
            summary.expected_coinbase_amount(network)
        );

        let at_genesis = BlockInfo::new(
            &genesis,
            genesis.hash(),
            genesis.hash(),
            vec![],
            true,
            network,
        );
        assert_eq!([None; 4], emission_fields(&at_genesis));
    }

    #[test]
    fn display_shows_the_emission_lines_only_where_known() {
        let mut summary: BlockInfo = rand::random();
        summary.emission_pool = Some(NativeCurrencyAmount::coins(3));
        summary.burn = None;
        let text = summary.to_string();
        assert!(text.contains("emission_pool: "));
        assert!(!text.contains("burn: "));
    }
}
