// Modified by the Baryon project, 2026: with `--ephemeral-peer-data`, which
// only the Baryon networks accept, the standings of peers by IP address are
// kept in memory instead of a database: only negative ones, for 48 hours
// after their last punishment, and at most 10,000 of them.

//! Connected peers and their standings.
//!
//! Kept beside the global state lock rather than under it, so that
//! connecting, disconnecting and sanctioning peers never wait for block
//! processing, and never make block processing wait.

use std::collections::HashMap;
use std::fmt;
use std::net::IpAddr;
use std::sync::PoisonError;
use std::sync::RwLock;
use std::time::Duration;

use anyhow::Result;
use libp2p::PeerId;
use neptune_database::create_db_if_missing;
use neptune_database::NeptuneLevelDb;
use neptune_database::WriteBatchAsync;
use neptune_p2p::peer::peer_info::PeerInfo;
use neptune_p2p::peer::PeerSanction;
use neptune_p2p::peer::PeerStanding;
use neptune_p2p::peer::StandingExceedsBanThreshold;
use neptune_p2p::peer::STANDING_HALF_LIFE;
use neptune_primitives::data_directory::DataDirectory;

pub type PeerMap = HashMap<PeerId, PeerInfo>;

/// Baryon: how long a standing kept in memory lasts after its last
/// punishment. One half-life of a negative standing, which is also how long
/// a ban lasts.
const MEMORY_STANDING_LIFETIME: Duration = STANDING_HALF_LIFE;

/// Baryon: the most standings kept in memory. Beyond it, the standings whose
/// last punishment is the oldest are dropped.
const MEMORY_STANDINGS_CAP: usize = 10_000;

/// Where the standings of peers by IP address are kept.
enum Standings {
    /// A database in the data directory.
    Disk(NeptuneLevelDb<IpAddr, PeerStanding>),

    /// Baryon: in memory only, lost when the node stops
    /// (`--ephemeral-peer-data`). See [`store_in_memory`] for what is kept.
    Memory(RwLock<HashMap<IpAddr, PeerStanding>>),
}

/// The connected peers, with their standings, and the stored standings of
/// peers by IP address.
///
/// The connected peers are behind a lock that is only ever held for the
/// duration of a closure. The standings database needs no lock; standings in
/// memory are behind a lock that is held as briefly.
pub struct Peers {
    connected: RwLock<PeerMap>,

    // Storing IP addresses is, according to this answer, not a violation of
    // GDPR: https://law.stackexchange.com/a/28609/45846
    standings: Standings,
}

/// Baryon: whether a standing is kept in memory: while it is negative and
/// its last punishment is younger than [`MEMORY_STANDING_LIFETIME`]. A clock
/// that has moved backwards keeps it.
fn is_kept_in_memory(standing: &PeerStanding) -> bool {
    standing.is_negative()
        && standing
            .latest_punishment
            .is_some_and(|(_sanction, punished_at)| {
                !punished_at
                    .elapsed()
                    .is_ok_and(|age| age >= MEMORY_STANDING_LIFETIME)
            })
}

/// Baryon: record a standing in memory. A standing that is not kept removes
/// any earlier one of the address, so a peer that returns in good standing
/// starts again at 0. Standings that have expired are dropped, and beyond
/// [`MEMORY_STANDINGS_CAP`] the ones punished longest ago are dropped.
fn store_in_memory(
    standings: &mut HashMap<IpAddr, PeerStanding>,
    ip: IpAddr,
    standing: PeerStanding,
) {
    if is_kept_in_memory(&standing) {
        standings.insert(ip, standing);
    } else {
        standings.remove(&ip);
    }

    standings.retain(|_address, kept| is_kept_in_memory(kept));
    while standings.len() > MEMORY_STANDINGS_CAP {
        let Some(oldest) = standings
            .iter()
            .min_by_key(|(_address, kept)| {
                kept.latest_punishment
                    .map(|(_sanction, punished_at)| punished_at)
            })
            .map(|(address, _kept)| *address)
        else {
            break;
        };
        standings.remove(&oldest);
    }
}

impl fmt::Debug for Peers {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Peers")
            .field("num_connected", &self.with_connected(PeerMap::len))
            .finish_non_exhaustive()
    }
}

impl Peers {
    fn new(standings: Standings) -> Self {
        Self {
            connected: RwLock::new(PeerMap::new()),
            standings,
        }
    }

    /// Open the standings database in the data directory, creating it if it
    /// is missing. No peers are connected yet.
    ///
    /// Baryon: if `ephemeral`, the standings are kept in memory instead, and
    /// nothing is created in the data directory (`--ephemeral-peer-data`).
    pub(crate) async fn initialize(data_dir: &DataDirectory, ephemeral: bool) -> Result<Self> {
        if ephemeral {
            return Ok(Self::new(Standings::Memory(RwLock::new(HashMap::new()))));
        }

        let database_dir_path = data_dir.database_dir_path();
        DataDirectory::create_dir_if_not_exists(&database_dir_path).await?;

        let standings = NeptuneLevelDb::<IpAddr, PeerStanding>::new(
            &data_dir.banned_ips_database_dir_path(),
            &create_db_if_missing(),
        )
        .await?;

        Ok(Self::new(Standings::Disk(standings)))
    }

    /// Read the connected peers. The closure runs under the lock, so it must
    /// be quick and must not touch the connected peers again.
    pub fn with_connected<R>(&self, f: impl FnOnce(&PeerMap) -> R) -> R {
        f(&self
            .connected
            .read()
            .unwrap_or_else(PoisonError::into_inner))
    }

    /// Modify the connected peers. The closure runs under the lock, so it
    /// must be quick and must not touch the connected peers again.
    pub(crate) fn with_connected_mut<R>(&self, f: impl FnOnce(&mut PeerMap) -> R) -> R {
        f(&mut self
            .connected
            .write()
            .unwrap_or_else(PoisonError::into_inner))
    }

    /// A copy of the connected peers, for use outside the lock.
    pub(crate) fn snapshot(&self) -> PeerMap {
        self.with_connected(PeerMap::clone)
    }

    /// The number of connected peers.
    pub fn len(&self) -> usize {
        self.with_connected(PeerMap::len)
    }

    pub fn is_empty(&self) -> bool {
        self.with_connected(PeerMap::is_empty)
    }

    /// A copy of the connected peer's info, if it is connected.
    #[cfg(test)]
    pub(crate) fn get(&self, peer_id: PeerId) -> Option<PeerInfo> {
        self.with_connected(|connected| connected.get(&peer_id).cloned())
    }

    /// Add a connected peer, returning what was recorded for it before.
    #[cfg(test)]
    pub(crate) fn insert(&self, peer_id: PeerId, peer_info: PeerInfo) -> Option<PeerInfo> {
        self.with_connected_mut(|connected| connected.insert(peer_id, peer_info))
    }

    /// Apply a sanction to a connected peer's standing. Returns `None` if the
    /// peer is not connected, and otherwise whether the standing is still
    /// above the ban threshold.
    pub(crate) fn sanction(
        &self,
        peer_id: PeerId,
        sanction: PeerSanction,
    ) -> Option<Result<(), StandingExceedsBanThreshold>> {
        self.with_connected_mut(|connected| {
            let peer_info = connected.get_mut(&peer_id)?;
            Some(peer_info.standing.sanction(sanction))
        })
    }

    /// The stored standing of the IP address, if any.
    pub(crate) async fn stored_standing(&self, ip: IpAddr) -> Option<PeerStanding> {
        match &self.standings {
            Standings::Disk(database) => database.get(ip).await,
            Standings::Memory(memory) => {
                let standings = memory.read().unwrap_or_else(PoisonError::into_inner);
                standings.get(&ip).copied().filter(is_kept_in_memory)
            }
        }
    }

    /// Persist the standing of an IP address.
    ///
    /// Baryon: in memory, only while it is negative and recent; see
    /// [`store_in_memory`].
    pub(crate) async fn store_standing(&self, ip: IpAddr, standing: PeerStanding) {
        match &self.standings {
            Standings::Disk(database) => database.clone().put(ip, standing).await,
            Standings::Memory(memory) => {
                let mut standings = memory.write().unwrap_or_else(PoisonError::into_inner);
                store_in_memory(&mut standings, ip, standing);
            }
        }
    }

    /// The stored standings that are negative.
    pub(crate) fn all_stored_sanctions(&self) -> HashMap<IpAddr, PeerStanding> {
        match &self.standings {
            Standings::Disk(database) => database
                .iter()
                .filter(|(_, standing)| standing.is_negative())
                .collect(),
            Standings::Memory(memory) => memory
                .read()
                .unwrap_or_else(PoisonError::into_inner)
                .iter()
                .filter(|(_, standing)| is_kept_in_memory(standing))
                .map(|(address, standing)| (*address, *standing))
                .collect(),
        }
    }

    /// Clear the stored standing of an IP address, if any.
    pub(crate) async fn clear_stored_standing(&self, ip: IpAddr) {
        match &self.standings {
            Standings::Disk(database) => {
                if let Some(mut standing) = database.get(ip).await {
                    standing.clear_standing();
                    database.clone().put(ip, standing).await;
                }
            }
            Standings::Memory(memory) => {
                memory
                    .write()
                    .unwrap_or_else(PoisonError::into_inner)
                    .remove(&ip);
            }
        }
    }

    /// Clear all stored standings.
    pub(crate) async fn clear_all_stored_standings(&self) {
        match &self.standings {
            Standings::Disk(database) => {
                let mut batch = WriteBatchAsync::new();
                for (ip, mut standing) in database.iter() {
                    standing.clear_standing();
                    batch.op_write(ip, standing);
                }
                database.clone().batch_write(batch).await;
            }
            Standings::Memory(memory) => {
                memory
                    .write()
                    .unwrap_or_else(PoisonError::into_inner)
                    .clear();
            }
        }
    }

    /// Flush the standings database to disk.
    ///
    /// Baryon: standings in memory have nothing to flush.
    pub(crate) async fn flush(&self) {
        if let Standings::Disk(database) = &self.standings {
            database.clone().flush().await;
        }
    }
}

#[cfg(test)]
mod tests {
    use std::net::Ipv4Addr;
    use std::time::SystemTime;

    use neptune_p2p::peer::NegativePeerSanction;
    use neptune_p2p::peer::PositivePeerSanction;
    use neptune_primitives::network::Network;
    use neptune_wallet::wallet_entropy::WalletEntropy;

    use super::*;
    use crate::application::config::cli_args;
    use crate::tests::shared::files::unit_test_data_directory;
    use crate::tests::shared::globalstate::mock_genesis_global_state;

    fn standing(value: i32) -> PeerStanding {
        PeerStanding::init(
            value,
            Some((NegativePeerSanction::DifferentGenesis, SystemTime::now())),
            None,
            1000,
        )
    }

    #[tokio::test]
    async fn a_standing_above_the_stored_one_is_still_written() {
        let cli = cli_args::Args::default();
        let state = mock_genesis_global_state(0, WalletEntropy::new_random(), cli).await;
        let ip: IpAddr = "203.0.113.10".parse().unwrap();

        state.peers().store_standing(ip, standing(-1000)).await;
        state.peers().store_standing(ip, standing(-600)).await;

        assert_eq!(
            Some(standing(-600).standing),
            state.peers().stored_standing(ip).await.map(|s| s.standing),
            "the later, less negative standing must have been written"
        );
    }

    /// Baryon: a standing last punished `ago`.
    fn punished(value: i32, ago: Duration) -> PeerStanding {
        PeerStanding::init(
            value,
            Some((
                NegativePeerSanction::DifferentGenesis,
                SystemTime::now().checked_sub(ago).unwrap(),
            )),
            None,
            1000,
        )
    }

    /// Baryon: the peers of a node with `--ephemeral-peer-data`, and their
    /// data directory.
    async fn peers_in_memory() -> (DataDirectory, Peers) {
        let data_dir = unit_test_data_directory(Network::BaryonTestnetMock).unwrap();
        let peers = Peers::initialize(&data_dir, true).await.unwrap();
        (data_dir, peers)
    }

    #[tokio::test]
    async fn standings_in_memory_create_no_database() {
        let ip: IpAddr = "203.0.113.10".parse().unwrap();
        let (data_dir, peers) = peers_in_memory().await;
        peers.store_standing(ip, standing(-1000)).await;
        peers.flush().await;
        assert!(!data_dir.banned_ips_database_dir_path().exists());

        // On disk, the same calls create it.
        let disk_dir = unit_test_data_directory(Network::BaryonTestnetMock).unwrap();
        let on_disk = Peers::initialize(&disk_dir, false).await.unwrap();
        on_disk.store_standing(ip, standing(-1000)).await;
        on_disk.flush().await;
        assert!(disk_dir.banned_ips_database_dir_path().exists());
    }

    #[tokio::test]
    async fn a_negative_standing_in_memory_is_refused_on_reconnect() {
        let ip: IpAddr = "203.0.113.10".parse().unwrap();
        let (_data_dir, peers) = peers_in_memory().await;
        peers.store_standing(ip, standing(-1000)).await;

        let stored = peers
            .stored_standing(ip)
            .await
            .expect("a negative standing must be kept");
        assert!(stored.is_bad(), "the returning peer must be refused");
        assert_eq!(1, peers.all_stored_sanctions().len());
    }

    #[tokio::test]
    async fn a_neutral_standing_is_not_kept_in_memory() {
        let ip: IpAddr = "203.0.113.10".parse().unwrap();
        let (_data_dir, peers) = peers_in_memory().await;
        peers.store_standing(ip, PeerStanding::new(1000)).await;
        assert_eq!(None, peers.stored_standing(ip).await);

        // A peer that returns in good standing starts again at 0.
        peers.store_standing(ip, standing(-600)).await;
        assert!(peers.stored_standing(ip).await.is_some());
        let rewarded = PeerStanding::init(
            7,
            None,
            Some((PositivePeerSanction::NewBlockProposal, SystemTime::now())),
            1000,
        );
        peers.store_standing(ip, rewarded).await;
        assert_eq!(None, peers.stored_standing(ip).await);
        assert!(peers.all_stored_sanctions().is_empty());
    }

    #[tokio::test]
    async fn a_standing_punished_49_hours_ago_is_pruned_from_memory() {
        let hours = |count: u64| Duration::from_secs(count * 60 * 60);
        let old: IpAddr = "203.0.113.11".parse().unwrap();
        let recent: IpAddr = "203.0.113.12".parse().unwrap();

        let (_data_dir, peers) = peers_in_memory().await;
        peers
            .store_standing(recent, punished(-1000, hours(47)))
            .await;
        assert!(peers.stored_standing(recent).await.is_some());
        peers.store_standing(old, punished(-1000, hours(49))).await;
        assert_eq!(None, peers.stored_standing(old).await);

        // One kept while it was recent is dropped once it has aged.
        let mut standings = HashMap::from([(old, punished(-1000, hours(49)))]);
        store_in_memory(&mut standings, recent, standing(-10));
        assert!(!standings.contains_key(&old));
        assert!(standings.contains_key(&recent));
    }

    #[test]
    fn standings_in_memory_hold_the_cap_by_dropping_the_oldest_punishment() {
        let address = |index: u32| IpAddr::from(Ipv4Addr::from(0x0a00_0000 + index));
        let cap = u32::try_from(MEMORY_STANDINGS_CAP).unwrap();

        // The standing at `index` was punished `index` seconds ago.
        let mut standings: HashMap<IpAddr, PeerStanding> = (1..=cap)
            .map(|index| {
                let ago = Duration::from_secs(u64::from(index));
                (address(index), punished(-10, ago))
            })
            .collect();
        assert_eq!(MEMORY_STANDINGS_CAP, standings.len());

        store_in_memory(&mut standings, address(0), standing(-10));

        assert_eq!(MEMORY_STANDINGS_CAP, standings.len());
        assert!(standings.contains_key(&address(0)), "the new one is kept");
        assert!(
            !standings.contains_key(&address(cap)),
            "the oldest punishment is dropped"
        );
        assert!(standings.contains_key(&address(cap - 1)));
    }
}
