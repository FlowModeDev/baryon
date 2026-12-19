// Modified by the Baryon project, 2026: the guesser fee of a
// notification is the guesser's reward, which on the Baryon networks is the
// fee minus the burn (docs/design/emission.md, 2.3).

use neptune_consensus::block::Block;
use neptune_consensus::type_scripts::native_currency_amount::NativeCurrencyAmount;
use neptune_primitives::block_height::BlockHeight;
use neptune_primitives::mast_hash::MastHash;
use neptune_primitives::network::Network;
use serde::Deserialize;
use serde::Serialize;
use tasm_lib::prelude::Digest;

/// A lightweight announcement that a new block proposal is available.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct BlockProposalNotification {
    pub body_mast_hash: Digest,
    pub guesser_fee: NativeCurrencyAmount,
    pub height: BlockHeight,
}

impl BlockProposalNotification {
    /// The notification of a block proposal. Its guesser fee is what the
    /// guesser would get, as the block body's `total_guesser_reward` gives
    /// it: on the Baryon networks the fee minus the burn of the block's
    /// weight, which is what receivers compare it with. `None` for a proposal
    /// without such a reward, which no node accepts.
    pub fn of_proposal(block: &Block, network: Network) -> Option<Self> {
        Some(Self {
            body_mast_hash: block.body().mast_hash(),
            guesser_fee: block.body().total_guesser_reward(network).ok()?,
            height: block.header().height,
        })
    }
}
