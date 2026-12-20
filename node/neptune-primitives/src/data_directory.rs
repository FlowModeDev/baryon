// Modified by the Baryon project, 2026: in a rehearsal build (the cargo
// feature `rehearsal-genesis`) the Baryon test network's data lives in a
// folder named with the suffix `-rehearsal`.

use std::path::Path;
use std::path::PathBuf;

use anyhow::Context;
use anyhow::Result;
use directories::ProjectDirs;
use serde::Deserialize;
use serde::Serialize;

use crate::network::Network;

// On-disk layout names. These are the single source of truth for the
// directory- and file-names used by the node's databases and block store;
// higher crates re-export them so that the code that opens a database and the
// code that computes its path (here) cannot drift apart.
pub const BLOCK_FILENAME_PREFIX: &str = "blk";
pub const BLOCK_FILENAME_EXTENSION: &str = "dat";
pub const DIR_NAME_FOR_BLOCKS: &str = "blocks";
pub const BANNED_IPS_DB_NAME: &str = "banned_ips";
pub const BLOCK_INDEX_DB_NAME: &str = "block_index";
pub const MUTATOR_SET_DIRECTORY_NAME: &str = "mutator_set";
pub const ARCHIVAL_BLOCK_MMR_DIRECTORY_NAME: &str = "archival_block_mmr";
pub const UTXO_INDEX_DIRECTORY_NAME: &str = "utxo_index";
pub const DATABASE_DIRECTORY_ROOT_NAME: &str = "databases";
pub const WALLET_DIRECTORY: &str = "wallet";
pub const WALLET_DB_NAME: &str = "wallet";
pub const WALLET_OUTPUT_COUNT_DB_NAME: &str = "wallout_output_count_db";

const UTXO_TRANSFER_DIRECTORY: &str = "utxo-transfer";
const RPC_COOKIE_FILE_NAME: &str = ".cookie"; // matches bitcoin-core name.
const DB_MIGRATION_BACKUPS_DIR: &str = "migration_backups";
const NETWORK_SUBDIRECTORY_NAME: &str = "network";

// TODO: Add `rusty_leveldb::Options` and `fs::OpenOptions` here too, since they keep being repeated.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DataDirectory {
    data_dir: PathBuf,
}

impl DataDirectory {
    ///////////////////////////////////////////////////////////////////////////
    ///
    /// The data directory that contains the wallet and blockchain state
    ///
    /// The default varies by operating system, and includes the network, e.g.
    ///
    /// - Linux:   /home/alice/.local/share/neptune/main
    /// - Windows: C:\Users\Alice\AppData\Roaming\neptune\neptune\data\main
    /// - macOS:   /Users/Alice/Library/Application Support/org.neptune.neptune/main
    ///
    /// Baryon: in a rehearsal build the Baryon test network's folder has the
    /// suffix `-rehearsal` ([`Network::has_rehearsal_genesis`]).
    pub fn get(root_dir: Option<PathBuf>, network: Network) -> Result<Self> {
        let project_dirs = root_dir
            .map(ProjectDirs::from_path)
            .unwrap_or_else(|| ProjectDirs::from("org", "neptune", "neptune"))
            .context("Could not determine data directory")?;

        let network_dir = Self::network_directory_name(network);
        let network_path = Path::new(&network_dir);
        let data_dir = project_dirs.data_dir().to_path_buf().join(network_path);

        Ok(DataDirectory { data_dir })
    }

    /// Baryon: the name of the folder that holds a network's data: the
    /// network's name, with the suffix `-rehearsal` for a network that this
    /// build gives a rehearsal genesis
    /// ([`Network::has_rehearsal_genesis`]), so that a rehearsal chain and
    /// its wallet never share a folder with the public test network's. Only
    /// the folder's name changes: the network keeps its name everywhere else.
    fn network_directory_name(network: Network) -> String {
        let name = network.to_string();
        if network.has_rehearsal_genesis() {
            format!("{name}-rehearsal")
        } else {
            name
        }
    }

    /// Create directory if it does not exist
    pub async fn create_dir_if_not_exists(dir: &Path) -> Result<()> {
        let mut dir_builder = tokio::fs::DirBuilder::new();
        dir_builder.recursive(true);

        // The data directory holds wallet secrets and credentials, so deny
        // other users any access. Directories that already exist keep their
        // permissions.
        #[cfg(unix)]
        dir_builder.mode(0o700);

        dir_builder
            .create(dir)
            .await
            .with_context(|| format!("Failed to create data directory {}", dir.display()))
    }

    /// Open file, create parent directory if it does not exist
    pub async fn open_ensure_parent_dir_exists(file_path: &Path) -> Result<tokio::fs::File> {
        let parent_dir = file_path
            .parent()
            .with_context(|| format!("The parent directory of {:?}", file_path))?;
        Self::create_dir_if_not_exists(parent_dir).await?;

        tokio::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(file_path)
            .await
            .context("open_ensure_parent_dir_exists")
    }

    ///////////////////////////////////////////////////////////////////////////
    ///
    /// The root data directory path
    pub fn root_dir_path(&self) -> PathBuf {
        self.data_dir.clone()
    }

    ///////////////////////////////////////////////////////////////////////////
    ///
    /// The rpc (auth) cookie file path
    pub fn rpc_cookie_file_path(&self) -> PathBuf {
        self.data_dir.join(Path::new(RPC_COOKIE_FILE_NAME))
    }

    /// The block database directory path
    pub fn database_dir_path(&self) -> PathBuf {
        self.data_dir.join(Path::new(DATABASE_DIRECTORY_ROOT_NAME))
    }

    pub fn network_subdirectory(&self) -> PathBuf {
        self.data_dir.join(Path::new(NETWORK_SUBDIRECTORY_NAME))
    }

    ///////////////////////////////////////////////////////////////////////////
    ///
    /// The banned IPs database directory path.
    ///
    /// This directory lives within `DataDirectory::database_dir_path()`.
    pub fn banned_ips_database_dir_path(&self) -> PathBuf {
        self.database_dir_path().join(Path::new(BANNED_IPS_DB_NAME))
    }

    ///////////////////////////////////////////////////////////////////////////
    ///
    /// utxo-transfer path
    ///
    /// for storing off-chain serialized transfer files.
    ///
    /// note: this is not used by neptune-core, but is used/shared by
    ///       neptune-cli, neptune-dashboard
    pub fn utxo_transfer_directory_path(&self) -> PathBuf {
        self.data_dir.join(Path::new(UTXO_TRANSFER_DIRECTORY))
    }

    ///////////////////////////////////////////////////////////////////////////
    ///
    /// The wallet file path
    pub fn wallet_directory_path(&self) -> PathBuf {
        self.data_dir.join(Path::new(WALLET_DIRECTORY))
    }

    /// The wallet database directory path.
    ///
    /// This directory lives within `DataDirectory::database_dir_path()`.
    pub fn wallet_database_dir_path(&self) -> PathBuf {
        self.database_dir_path().join(Path::new(WALLET_DB_NAME))
    }

    /// directory for storing database backups before migrating schema to newer version
    pub fn db_migration_backups_dir_path(&self) -> PathBuf {
        self.database_dir_path()
            .join(Path::new(DB_MIGRATION_BACKUPS_DIR))
    }

    /// returns next unused path for wallet database backup
    ///
    /// This is useful when creating a backup, to avoid overwriting
    /// a previous backup.
    ///
    /// notes:
    /// 1. backup directory is `<wallet_db_name>-schema-v<schema-version>.bak.<count>`
    /// 2. will try up to 1000 backup directory names, incrementing a counter.
    ///
    /// Returns None if:
    /// 1. wallet DB path is the filesystem root
    /// 2. 1000 backup directories already exist
    pub fn wallet_db_next_unused_migration_backup_path(
        &self,
        schema_version: u16,
    ) -> Option<PathBuf> {
        self.db_next_unused_migration_backup_path(WALLET_DB_NAME, schema_version)
    }

    // internal fn. all DBs can be backed up into the same "migration_backups" dir.
    fn db_next_unused_migration_backup_path(
        &self,
        db_name: &str,
        schema_version: u16,
    ) -> Option<PathBuf> {
        let path = self.db_migration_backups_dir_path();
        let max_tries = 1000;

        // increment filename until we find an unused path or exhaust tries.
        (1..=max_tries)
            .map(|i| path.join(format!("{}.schema-v{}.bak.{}", db_name, schema_version, i)))
            .find(|p| !p.exists())
    }

    /// The wallet output count database directory path.
    ///
    /// This directory lives within `DataDirectory::database_dir_path()`.
    pub fn wallet_output_count_database_dir_path(&self) -> PathBuf {
        self.database_dir_path()
            .join(Path::new(WALLET_OUTPUT_COUNT_DB_NAME))
    }

    ///////////////////////////////////////////////////////////////////////////
    ///
    /// The mutator set database directory path.
    ///
    /// This directory lives within `DataDirectory::database_dir_path()`.
    pub fn mutator_set_database_dir_path(&self) -> PathBuf {
        self.database_dir_path()
            .join(Path::new(MUTATOR_SET_DIRECTORY_NAME))
    }

    /// Where snapshots of the mutator set database are kept while peers
    /// download them.
    pub fn mutator_set_snapshot_dir_path(&self) -> PathBuf {
        self.database_dir_path().join("mutator_set_snapshot")
    }

    /// Where a mutator set received from a peer is kept until it is
    /// validated and adopted.
    pub fn mutator_set_import_dir_path(&self) -> PathBuf {
        self.database_dir_path().join("mutator_set_import")
    }

    ///////////////////////////////////////////////////////////////////////////
    ///
    /// The archival block MMR database directory path
    ///
    /// This directory lives within `DataDirectory::database_dir_path()`.
    pub fn archival_block_mmr_dir_path(&self) -> PathBuf {
        self.database_dir_path()
            .join(Path::new(ARCHIVAL_BLOCK_MMR_DIRECTORY_NAME))
    }

    ///////////////////////////////////////////////////////////////////////////
    ///
    /// The UTXO index database directory path
    ///
    /// This directory lives within `DataDirectory::database_dir_path()`.
    pub fn utxo_index_dir_path(&self) -> PathBuf {
        self.database_dir_path()
            .join(Path::new(UTXO_INDEX_DIRECTORY_NAME))
    }

    ///////////////////////////////////////////////////////////////////////////
    ///
    /// The block body directory.
    ///
    /// This directory lives within `DataDirectory::root_dir_path()`.
    pub fn block_dir_path(&self) -> PathBuf {
        self.data_dir.join(Path::new(DIR_NAME_FOR_BLOCKS))
    }

    /// The block index database directory path.
    ///
    /// This directory lives within `DataDirectory::database_dir_path()`.
    pub fn block_index_database_dir_path(&self) -> PathBuf {
        self.database_dir_path()
            .join(Path::new(BLOCK_INDEX_DB_NAME))
    }

    /// The file path that contains block(s) with `file_index`.
    ///
    /// Note that multiple blocks can be stored in one block file.
    ///
    /// This directory lives within `DataDirectory::block_dir_path()`.
    pub fn block_file_path(&self, file_index: u32) -> PathBuf {
        let prefix = BLOCK_FILENAME_PREFIX;
        let extension = BLOCK_FILENAME_EXTENSION;
        let block_file_name = format!("{prefix}{file_index}.{extension}");

        self.block_dir_path().join(Path::new(&block_file_name))
    }
}

impl std::fmt::Display for DataDirectory {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.data_dir.display())
    }
}

#[cfg(test)]
#[cfg_attr(coverage_nightly, coverage(off))]
mod tests {
    use super::*;
    use crate::network::REHEARSAL_GENESIS;

    /// Baryon: a network's data folder has the network's name, except the
    /// test network's in a rehearsal build, which has a suffix.
    #[test]
    fn data_folders_are_named_after_their_network() {
        for network in Network::all_networks() {
            let expected = if REHEARSAL_GENESIS && network == Network::BaryonTestnetMock {
                "baryon-testnet-mock-rehearsal".to_string()
            } else {
                network.to_string()
            };
            assert_eq!(expected, DataDirectory::network_directory_name(network));

            let data_directory =
                DataDirectory::get(Some(PathBuf::from("/data-directory-test")), network).unwrap();
            assert_eq!(
                Some(expected.as_str()),
                data_directory
                    .root_dir_path()
                    .file_name()
                    .and_then(|name| name.to_str()),
                "network {network}"
            );
        }
        assert_eq!(
            "baryon-testnet-mock",
            Network::BaryonTestnetMock.to_string()
        );
    }
}
