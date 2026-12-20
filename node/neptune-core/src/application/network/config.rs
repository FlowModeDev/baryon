// Modified by the Baryon project, 2026: whether the address book and the
// black list are loaded and saved, which `--ephemeral-peer-data` turns off;
// the bootstrap entries the actor pins, the network's unless a test gives
// others.

use std::net::IpAddr;
use std::path::PathBuf;

use libp2p::Multiaddr;
use neptune_primitives::network::Network;

use super::address_book::baryon_bootstrap_addresses;
use super::source_limits::SourceLimitsConfig;

pub(crate) const DEFAULT_SUBDIRECTORY: &str = "network/";
pub(crate) const DEFAULT_IDENTITY_FILENAME: &str = "identity.key";
pub(crate) const DEFAULT_ADDRESS_BOOK_FILENAME: &str = "address-book.json";
pub(crate) const DEFAULT_BLACKLIST_FILENAME: &str = "blacklist.json";

#[derive(Debug, Clone)]
pub(crate) struct NetworkConfig {
    /// Which network we are on: Main / Testnet / Regtest / ...
    pub(super) network: Network,

    /// Subdirectory of the data directory where the network-specific data is
    /// stored.
    pub(super) subdirectory: Option<PathBuf>,

    identify_file: Option<PathBuf>,
    address_book_file: Option<PathBuf>,
    blacklist_file: Option<PathBuf>,

    banned_peers: Vec<Multiaddr>,
    pub(super) sticky_peers: Vec<Multiaddr>,

    /// The max. number of peers to connect to.
    pub(super) max_num_peers: usize,

    /// Limits on inbound connections for related IPs.
    pub(super) source_limits: SourceLimitsConfig,

    external_addresses: Vec<Multiaddr>,

    /// Whether to offer relay reservations to peers behind NATs.
    pub(super) relay_server: bool,

    /// Baryon: whether the address book and the black list are loaded from
    /// and saved to their files. If not, they start empty and stay in memory
    /// (`--ephemeral-peer-data`).
    pub(super) persist_peer_data: bool,

    /// Baryon: the bootstrap entries in place of the network's pinned ones;
    /// `None`, the network's, unless a test gives others.
    bootstrap_entries: Option<Vec<Multiaddr>>,
}

impl Default for NetworkConfig {
    fn default() -> Self {
        Self {
            network: Network::default(),
            subdirectory: None,
            identify_file: None,
            address_book_file: None,
            blacklist_file: None,
            banned_peers: vec![],
            sticky_peers: vec![],
            max_num_peers: 10,
            source_limits: SourceLimitsConfig::default(),
            external_addresses: vec![],
            relay_server: true,
            persist_peer_data: true,
            bootstrap_entries: None,
        }
    }
}

impl NetworkConfig {
    pub(crate) fn with_network(mut self, network: Network) -> Self {
        self.network = network;
        self
    }

    pub(crate) fn with_subdirectory(mut self, path: PathBuf) -> Self {
        self.subdirectory = Some(path);
        self
    }

    pub(crate) fn with_max_num_peers(mut self, new_max: usize) -> Self {
        self.max_num_peers = new_max;
        self
    }

    pub(crate) fn with_source_limits(mut self, source_limits: SourceLimitsConfig) -> Self {
        self.source_limits = source_limits;
        self
    }

    pub(crate) fn with_cli_bans(mut self, banned_peers: Vec<Multiaddr>) -> Self {
        self.banned_peers.extend(banned_peers);
        self
    }

    pub(crate) fn with_cli_peers(mut self, sticky_peers: Vec<Multiaddr>) -> Self {
        self.sticky_peers.extend(sticky_peers);
        self
    }

    pub(crate) fn with_relay_server(mut self, enabled: bool) -> Self {
        self.relay_server = enabled;
        self
    }

    /// Baryon: whether the address book and the black list are loaded and
    /// saved; true unless `--ephemeral-peer-data` is given.
    pub(crate) fn with_persist_peer_data(mut self, persist: bool) -> Self {
        self.persist_peer_data = persist;
        self
    }

    /// Baryon: bootstrap entries in place of the network's pinned ones, for
    /// tests while the compiled list is empty.
    #[cfg(test)]
    pub(crate) fn with_bootstrap_entries(mut self, entries: Vec<Multiaddr>) -> Self {
        self.bootstrap_entries = Some(entries);
        self
    }

    /// Baryon: the bootstrap entries that the actor pins and its address
    /// book offers: the network's pinned ones (none on upstream's networks),
    /// unless a test gave others.
    pub(crate) fn bootstrap_entries(&self) -> Vec<Multiaddr> {
        self.bootstrap_entries
            .clone()
            .unwrap_or_else(|| baryon_bootstrap_addresses(self.network))
    }

    /// Overwrite the `external_addresses` field.
    pub(crate) fn with_external_addresses(mut self, external_addresses: Vec<Multiaddr>) -> Self {
        self.external_addresses = external_addresses;
        self
    }

    pub(crate) fn subdirectory(&self) -> PathBuf {
        self.subdirectory
            .clone()
            .unwrap_or_else(|| DEFAULT_SUBDIRECTORY.into())
    }

    pub(crate) fn identity_file(&self) -> PathBuf {
        self.subdirectory().join(
            self.identify_file
                .clone()
                .unwrap_or_else(|| PathBuf::from(DEFAULT_IDENTITY_FILENAME)),
        )
    }

    pub(crate) fn address_book_file(&self) -> PathBuf {
        self.subdirectory().join(
            self.address_book_file
                .clone()
                .unwrap_or_else(|| PathBuf::from(DEFAULT_ADDRESS_BOOK_FILENAME)),
        )
    }

    pub(crate) fn blacklist_file(&self) -> PathBuf {
        self.subdirectory().join(
            self.blacklist_file
                .clone()
                .unwrap_or_else(|| PathBuf::from(DEFAULT_BLACKLIST_FILENAME)),
        )
    }

    pub(crate) fn banned_ips(&self) -> Vec<IpAddr> {
        self.banned_peers
            .iter()
            .filter_map(|ma| {
                ma.iter().find_map(|protocol| match protocol {
                    libp2p::multiaddr::Protocol::Ip4(ipv4_addr) => Some(IpAddr::V4(ipv4_addr)),
                    libp2p::multiaddr::Protocol::Ip6(ipv6_addr) => Some(IpAddr::V6(ipv6_addr)),
                    _ => None,
                })
            })
            .collect()
    }

    pub(crate) fn external_addresses(&self) -> Vec<Multiaddr> {
        self.external_addresses.clone()
    }
}
