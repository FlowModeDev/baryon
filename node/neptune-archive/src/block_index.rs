// Modified by the Baryon project, 2026: the index also keeps, for each block
// of a Baryon network, the emission totals of its ancestry
// (docs/design/emission.md, 5.4).

use neptune_consensus::block::block_header::BlockHeader;
use neptune_consensus::block::block_header::HeaderToBlockHashWitness;
use neptune_consensus::block::emission::BlockEmission;
use neptune_consensus::type_scripts::native_currency_amount::NativeCurrencyAmount;
use neptune_primitives::block_height::BlockHeight;
use neptune_primitives::timestamp::Timestamp;
use serde::Deserialize;
use serde::Serialize;
use tasm_lib::twenty_first::tip5::digest::Digest;

#[derive(Debug, Copy, Clone, Serialize, Deserialize)]
pub struct BlockFileLocation {
    pub file_index: u32,
    pub offset: u64,
    pub block_length: usize,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct BlockRecord {
    pub block_header: BlockHeader,
    pub file_location: BlockFileLocation,

    /// First AOCL index for this block's outputs
    pub min_aocl_index: u64,

    /// The number of addition records in this block. Includes guesser reward
    /// UTXOs.
    pub num_additions: u64,

    /// The data missing from BlockHeader in order to calculate the block hash.
    pub block_hash_witness: HeaderToBlockHashWitness,
}

impl BlockRecord {
    /// The last AOCL index for this block's outputs. This addition record *is*
    /// contained in this block. Counts the guesser reward outputs as belonging
    /// to this block.
    pub fn max_aocl_index(&self) -> u64 {
        // If the genesis block has any outputs (any premine), this is
        // guaranteed to not overflow.
        self.min_aocl_index + self.num_additions - 1
    }
}

#[derive(Debug, Copy, Clone, Serialize, Deserialize)]
pub struct FileRecord {
    pub blocks_in_file_count: u32,
    pub file_size: u64,

    // min and max block height in file, both inclusive
    pub min_block_height: BlockHeight,
    pub max_block_height: BlockHeight,

    // min and max block timestamp in file, both inclusive
    pub min_block_timestamp: Timestamp,
    pub max_block_timestamp: Timestamp,
}

impl FileRecord {
    /// Get a file record representing a single block stored in the file
    pub fn new(block_size: u64, block_header: &BlockHeader) -> Self {
        Self {
            blocks_in_file_count: 1,
            file_size: block_size,
            min_block_height: block_header.height,
            max_block_height: block_header.height,
            min_block_timestamp: block_header.timestamp,
            max_block_timestamp: block_header.timestamp,
        }
    }

    /// Return a new file record describing the file after having added a new block to file
    pub fn add(&self, block_size: u64, block_header: &BlockHeader) -> Self {
        let mut ret = self.to_owned();
        ret.blocks_in_file_count += 1;
        ret.file_size += block_size;
        ret.min_block_height = std::cmp::min(self.max_block_height, block_header.height);
        ret.max_block_height = std::cmp::max(self.max_block_height, block_header.height);
        ret.min_block_timestamp =
            std::cmp::min_by(ret.min_block_timestamp, block_header.timestamp, |x, y| {
                x.cmp(y)
            });
        ret.max_block_timestamp =
            std::cmp::max_by(ret.min_block_timestamp, block_header.timestamp, |x, y| {
                x.cmp(y)
            });
        ret
    }
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize)]
pub struct LastFileRecord {
    pub last_file: u32,
}

#[derive(Debug, Copy, Clone, Serialize, Deserialize)]
pub enum BlockIndexKey {
    Block(Digest),       // points to block headers and file locations
    File(u32),           // points to file information
    Height(BlockHeight), // Maps from block height to list of blocks
    LastFile,            // points to last file used

    // Tip-hash could also be fetched from archival block MMR instead. Maybe
    // this key is superfluous?
    BlockTipDigest, // points to block digest of most canonical block known

    // Baryon: points to the emission totals of the block with this digest and
    // its ancestry. Appended last, so that the encoding of every other key
    // stays as it was.
    EmissionTotals(Digest),
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum BlockIndexValue {
    Block(Box<BlockRecord>),
    File(FileRecord),
    Height(Vec<Digest>),
    LastFile(LastFileRecord),
    BlockTipDigest(Digest),

    // Baryon; appended last, as its key.
    EmissionTotals(EmissionTotals),
}

impl BlockIndexValue {
    pub fn as_block_record(&self) -> BlockRecord {
        match self {
            BlockIndexValue::Block(rec) => *rec.to_owned(),
            _ => panic!("Requested BlockTipDigest, found {:?}", self),
        }
    }

    pub fn as_file_record(&self) -> FileRecord {
        match self {
            BlockIndexValue::File(rec) => rec.to_owned(),
            _ => panic!("Requested BlockTipDigest, found {:?}", self),
        }
    }

    pub fn as_height_record(&self) -> Vec<Digest> {
        match self {
            BlockIndexValue::Height(rec) => rec.to_owned(),
            _ => panic!("Requested BlockTipDigest, found {:?}", self),
        }
    }

    pub fn as_last_file_record(&self) -> LastFileRecord {
        match self {
            BlockIndexValue::LastFile(rec) => rec.to_owned(),
            _ => panic!("Requested BlockTipDigest, found {:?}", self),
        }
    }

    pub fn as_tip_digest(&self) -> Digest {
        match self {
            BlockIndexValue::BlockTipDigest(digest) => digest.to_owned(),
            _ => panic!("Requested BlockTipDigest, found {:?}", self),
        }
    }

    /// Baryon: the emission totals, if this is such a value. Does not panic:
    /// the totals are an index the node adds to, and a reader must cope
    /// with their absence.
    pub fn try_as_emission_totals(&self) -> Option<EmissionTotals> {
        match self {
            BlockIndexValue::EmissionTotals(totals) => Some(*totals),
            _ => None,
        }
    }
}

/// Baryon: the emission totals of a block and its ancestry, kept in the block
/// index for each block that the node stores on a Baryon network
/// (docs/design/emission.md, 5.4). Both are sums of non-negative nau, kept
/// as `u128` and added with checks. The coins minted are not kept: they
/// follow exactly from the header as `(M(h) - P_h) + D(h)`, and since
/// burned coins are minted again they can grow past the largest amount.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct EmissionTotals {
    /// `D(h)`: the burns that consensus counted out of the fees of the
    /// blocks from genesis up to and including this one.
    pub burned: u128,

    /// The sum of the blocks' locked estimates over the same blocks
    /// (`emission::block_emission`).
    pub locked_estimate: u128,
}

impl EmissionTotals {
    /// The totals after a child block with this emission. `None` if a
    /// figure is negative, which no valid block has, or a sum overflows.
    pub fn after(&self, emission: &BlockEmission) -> Option<Self> {
        let burn = u128::try_from(emission.burn.to_nau()).ok()?;
        let locked = u128::try_from(emission.locked_estimate.to_nau()).ok()?;
        Some(Self {
            burned: self.burned.checked_add(burn)?,
            locked_estimate: self.locked_estimate.checked_add(locked)?,
        })
    }

    /// `D(h)` as an amount; `None` above the largest amount.
    pub fn burned_amount(&self) -> Option<NativeCurrencyAmount> {
        amount_of(self.burned)
    }

    /// The locked total as an amount; `None` above the largest amount.
    pub fn locked_estimate_amount(&self) -> Option<NativeCurrencyAmount> {
        amount_of(self.locked_estimate)
    }
}

fn amount_of(nau: u128) -> Option<NativeCurrencyAmount> {
    i128::try_from(nau)
        .ok()
        .filter(|nau| *nau <= NativeCurrencyAmount::MAX_NAU)
        .map(NativeCurrencyAmount::from_nau)
}

#[cfg(test)]
#[cfg_attr(coverage_nightly, coverage(off))]
mod tests {
    use tasm_lib::twenty_first::math::b_field_element::BFieldElement;

    use super::*;

    #[test]
    fn emission_totals_round_trip() {
        let digest = Digest::new([BFieldElement::new(3); 5]);
        let key = BlockIndexKey::EmissionTotals(digest);
        let bytes = bincode::serialize(&key).unwrap();
        // The variant tag of the new key comes after the five old ones.
        assert_eq!(vec![5, 0, 0, 0], bytes[..4].to_vec());
        match bincode::deserialize::<BlockIndexKey>(&bytes).unwrap() {
            BlockIndexKey::EmissionTotals(read) => assert_eq!(digest, read),
            other => panic!("read back {other:?}"),
        }

        let totals = EmissionTotals {
            burned: 7,
            locked_estimate: u128::MAX,
        };
        let value = BlockIndexValue::EmissionTotals(totals);
        let read: BlockIndexValue =
            bincode::deserialize(&bincode::serialize(&value).unwrap()).unwrap();
        assert_eq!(Some(totals), read.try_as_emission_totals());
        assert_eq!(
            None,
            BlockIndexValue::BlockTipDigest(digest).try_as_emission_totals()
        );
    }

    #[test]
    fn the_old_keys_encode_as_before() {
        assert_eq!(
            vec![4, 0, 0, 0],
            bincode::serialize(&BlockIndexKey::BlockTipDigest).unwrap()
        );
        assert_eq!(
            vec![3, 0, 0, 0],
            bincode::serialize(&BlockIndexKey::LastFile).unwrap()
        );
        assert_eq!(
            vec![1, 0, 0, 0, 9, 0, 0, 0],
            bincode::serialize(&BlockIndexKey::File(9)).unwrap()
        );
        let height = BlockHeight::new(BFieldElement::new(12));
        let mut expected = vec![2, 0, 0, 0];
        expected.extend(bincode::serialize(&height).unwrap());
        assert_eq!(
            expected,
            bincode::serialize(&BlockIndexKey::Height(height)).unwrap()
        );
    }

    #[test]
    fn emission_totals_add_with_checks() {
        let emission = |burn: i128, locked: i128| BlockEmission {
            burn: NativeCurrencyAmount::from_nau(burn),
            locked_estimate: NativeCurrencyAmount::from_nau(locked),
        };
        let start = EmissionTotals::default();
        let one = start.after(&emission(5, 7)).unwrap();
        assert_eq!(
            EmissionTotals {
                burned: 5,
                locked_estimate: 7
            },
            one
        );
        assert_eq!(
            Some(EmissionTotals {
                burned: 5,
                locked_estimate: 9
            }),
            one.after(&emission(0, 2))
        );

        assert_eq!(None, start.after(&emission(-1, 0)));
        assert_eq!(None, start.after(&emission(0, -1)));
        let full = EmissionTotals {
            burned: u128::MAX,
            locked_estimate: 0,
        };
        assert_eq!(None, full.after(&emission(1, 0)));
        assert_eq!(Some(full), full.after(&emission(0, 0)));

        assert_eq!(None, full.burned_amount());
        let largest = u128::try_from(NativeCurrencyAmount::MAX_NAU).unwrap();
        let at_most = EmissionTotals {
            burned: largest,
            locked_estimate: largest + 1,
        };
        assert_eq!(
            Some(NativeCurrencyAmount::from_nau(
                NativeCurrencyAmount::MAX_NAU
            )),
            at_most.burned_amount()
        );
        assert_eq!(None, at_most.locked_estimate_amount());
    }
}
