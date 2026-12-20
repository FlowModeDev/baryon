// Modified by the Baryon project, 2026: the supply commands describe the
// Baryon definitions as well as upstream's, and `emission-status` shows the
// emission figures after the tip (docs/design/emission.md, 5.4).

use clap::Parser;
use neptune_consensus::block::emission::EmissionStatus;
use neptune_primitives::block_selector::BlockSelector;

/// Statistics Command -- a command computing and showing statistics related to
/// the blockchain.
#[derive(Debug, Clone, Parser)]
pub(crate) enum StatisticsCommand {
    /// Show block intervals in milliseconds, in reverse chronological order.
    BlockIntervals {
        last_block: BlockSelector,
        max_num_blocks: Option<usize>,
    },

    /// Show difficulties for a list of blocks.
    BlockDifficulties {
        last_block: BlockSelector,
        max_num_blocks: Option<usize>,
    },

    /// Shows the coins in circulation.
    ///
    /// On the Baryon networks it is an estimate of the coins that are not
    /// time-locked: the coins claimed by coinbases minus the coins burned,
    /// minus the locked estimate of the last 161,004 blocks (three years at
    /// the target block interval), never below zero. It fails where a figure
    /// is unknown.
    ///
    /// On Neptune's networks it is upstream's heuristic: "circulating" means
    /// "not time-locked" or "time-locked but with an expired release date",
    /// and it assumes that every block minted the maximum allowable coinbase,
    /// that time-locks expire after one generation of blocks, and that all
    /// burns are known.
    CirculatingSupply,

    /// Shows the limit on the coins that can exist.
    ///
    /// On the Baryon networks it is the emission cap, everything the halving
    /// schedule issues. On Neptune's networks it is upstream's heuristic: every
    /// block, past or future, mints the maximum allowable coinbase, and all
    /// burns are known.
    MaxSupply,

    /// Shows the coins burned.
    ///
    /// On the Baryon networks: the burns that consensus counted out of the fees
    /// of every block up to the tip; payments to the burn lock script are not
    /// counted. On Neptune's networks: the known burn events.
    BurnedSupply,

    /// Shows the emission figures after the tip, on the Baryon networks: the
    /// coins claimed by coinbases minus the coins burned, the emission pool,
    /// what the halving schedule issued, the cap, and the next block's
    /// subsidy, pool release and largest coinbase, and the height of the next
    /// change of the subsidy.
    EmissionStatus,
}

/// Baryon: the lines that `emission-status` prints for this status. Where
/// the network's proofs are mocked, a note comes at the top; the coins claimed
/// minus the coins burned come before every other figure; the next change of
/// the subsidy is given as a height only.
pub(crate) fn emission_status_lines(status: &EmissionStatus) -> Vec<String> {
    let mut lines = vec![];
    if status.proofs_mocked {
        lines.push(MOCK_PROOFS_NOTE.to_string());
    }
    lines.push(format!("height: {}", status.height));
    lines.push(format!(
        "net issued (claimed minus burned): {}",
        status.net_issued.display_lossless()
    ));
    lines.push(format!(
        "emission pool: {}",
        status.emission_pool.display_lossless()
    ));
    lines.push(format!(
        "scheduled issuance: {}",
        status.scheduled_issuance.display_lossless()
    ));
    lines.push(format!(
        "emission cap: {}",
        status.emission_cap.display_lossless()
    ));
    lines.push(format!(
        "next subsidy: {}",
        status.next_subsidy.display_lossless()
    ));
    lines.push(format!(
        "next pool release: {}",
        status.next_pool_release.display_lossless()
    ));
    lines.push(format!(
        "next max coinbase: {}",
        status.next_max_coinbase.display_lossless()
    ));
    lines.push(match status.next_subsidy_change_height {
        Some(height) => format!("next subsidy change at height: {height}"),
        None => "next subsidy change at height: none, the subsidy is zero".to_string(),
    });
    lines.push(format!(
        "burn per word of weight: {}",
        status.burn_nau_per_word.display_lossless()
    ));
    lines.push(format!(
        "burn-free words per block: {}",
        status.burn_free_words
    ));
    lines.push(format!(
        "burn words per input: {}; per output: {}",
        status.burn_words_per_input, status.burn_words_per_output
    ));
    lines.push(format!(
        "pool release divisor: {}",
        status.pool_release_divisor
    ));
    lines
}

/// Baryon: the note shown with figures from a network whose proofs are mocked.
pub(crate) const MOCK_PROOFS_NOTE: &str =
    "note: this network's proofs are mocked: nothing attests these figures, and its test coins have no value";

/// Baryon: what `emission-status` prints where the node reports no figures.
pub(crate) const NO_EMISSION_STATUS: &str =
    "no emission figures: the node is not on a Baryon network, or the pool in the tip's header does not decode";

#[cfg(test)]
mod tests {
    use neptune_consensus::block::emission::emission_status;
    use neptune_consensus::block::Block;
    use neptune_primitives::network::Network;

    use super::*;

    fn lines_on(network: Network) -> Vec<String> {
        let status = emission_status(network, Block::genesis(network).header()).unwrap();
        emission_status_lines(&status)
    }

    #[test]
    fn the_note_comes_first_exactly_where_proofs_are_mocked() {
        let mocked = lines_on(Network::BaryonTestnetMock);
        assert_eq!(MOCK_PROOFS_NOTE, mocked[0]);
        assert!(mocked[1].starts_with("height: "));
        assert!(mocked[2].starts_with("net issued"));

        let real = lines_on(Network::Baryon);
        assert!(!real.iter().any(|line| line == MOCK_PROOFS_NOTE));
        assert!(real[1].starts_with("net issued"));
        assert_eq!(mocked.len(), real.len() + 1);
    }

    #[test]
    fn the_next_change_of_the_subsidy_is_a_height_only() {
        let lines = lines_on(Network::Baryon);
        assert!(lines
            .iter()
            .any(|line| line == "next subsidy change at height: 160815"));
        for line in &lines {
            let line = line.to_lowercase();
            for word in [
                "remaining",
                "left",
                "countdown",
                "halving",
                "date",
                "days",
                "price",
                "market",
            ] {
                assert!(!line.contains(word), "{line} contains {word}");
            }
        }
    }
}
