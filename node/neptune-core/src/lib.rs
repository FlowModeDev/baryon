// Modified by the Baryon project, 2026: on networks whose proof of
// work is RandomX, the node starts RandomX with its self-check and refuses to
// run on a stored tip without valid work; on the Baryon networks it refuses a
// data directory whose chain has another genesis block; it does not run the
// Baryon main network, which has not launched; on the Baryon networks it
// binds no legacy listener (docs/design/test-network.md); with
// `--ephemeral-peer-data` it keeps peer data in memory, and refuses to start
// while peer data files of an earlier run are in the data directory; a
// rehearsal build says so at start.

// recursion limit for macros (e.g. triton_asm!)
#![recursion_limit = "2048"]
#![deny(clippy::shadow_unrelated)]
//
// enables nightly feature async_fn_track_caller for crate feature log-slow-write-lock.
// log-slow-write-lock logs warning when a write-lock is held longer than 100 millis.
// to enable: cargo +nightly build --features log-slow-write-lock
#![cfg_attr(feature = "track-lock-location", feature(async_fn_track_caller))]
//
// If code coverage tool `cargo-llvm-cov` is running with the nightly toolchain,
// enable the unstable “coverage” attribute. This allows using the annotation
// `#[coverage(off)]` to explicitly exclude certain parts of the code from
// being considered as “code under test.” Most prominently, the annotation
// should be added to every `#[cfg(test)]` module. Since the “coverage”
// feature is enable only conditionally, the annotation to use is:
// `#[cfg_attr(coverage_nightly, coverage(off))]`.
//
// See also:
// - https://github.com/Neptune-Crypto/neptune-core/issues/570
// - https://github.com/taiki-e/cargo-llvm-cov#exclude-code-from-coverage
// - https://github.com/rust-lang/rust/issues/84605
#![cfg_attr(coverage_nightly, feature(coverage_attribute))]

// danda: making all of these pub for now, so docs are generated.
// later maybe we ought to split some stuff out into re-usable crate(s)...?
pub mod api;
pub mod application;
pub mod macros;
pub mod prelude;
pub mod protocol;
pub mod state;
pub mod util_types;

#[cfg(test)]
#[cfg_attr(coverage_nightly, coverage(off))]
pub mod tests;

#[cfg_attr(coverage_nightly, coverage(off))]
pub mod bench_helpers;

use std::env;
use std::path::PathBuf;

use anyhow::bail;
use anyhow::Context;
use anyhow::Result;
use application::config::cli_args;
use chrono::DateTime;
use chrono::Local;
use chrono::Utc;
use futures::future;
use futures::Future;
use futures::StreamExt;
use itertools::Itertools;
use neptune_archive::archival_state::ArchivalState;
use neptune_consensus::block::randomx_pow;
use neptune_consensus::block::Block;
use neptune_consensus::consensus_rule_set::ConsensusRuleSet;
use neptune_locks::tokio as sync_tokio;
use neptune_p2p::peer::handshake_data::HandshakeData;
use neptune_primitives::data_directory::DataDirectory;
use neptune_primitives::network::Network;
use neptune_primitives::network::REHEARSAL_GENESIS;
use neptune_wallet::wallet_entropy::WalletEntropy;
use neptune_wallet::wallet_file::WalletFileContext;
use prelude::tasm_lib;
use prelude::triton_vm;
use state::GlobalState;
use tarpc::server;
use tarpc::server::incoming::Incoming;
use tarpc::server::Channel;
use tarpc::tokio_serde::formats::*;
use tokio::net::TcpListener;
use tokio::sync::broadcast;
use tokio::sync::mpsc;
use tokio::time::Instant;
use tracing::debug;
use tracing::error;
use tracing::info;
use tracing::warn;

use crate::application::config::identity::resolve_identity;
use crate::application::json_rpc::server::rpc::RpcServer;
use crate::application::loops::channel::MainToMiner;
use crate::application::loops::channel::MinerToMain;
use crate::application::loops::channel::RPCServerToMain;
use crate::application::loops::main_loop::MainLoopHandler;
use crate::application::loops::peer_loop::channel::MainToPeerTask;
use crate::application::loops::peer_loop::channel::PeerTaskToMain;
use crate::application::network::actor::NetworkActor;
use crate::application::network::actor::NetworkActorChannels;
use crate::application::network::channel::NetworkActorCommand;
use crate::application::network::config::NetworkConfig;
use crate::application::network::source_limits::SourceLimitsConfig;
use crate::application::rpc::server::RPC;
use crate::state::peers::Peers;
use crate::state::wallet::wallet_state::WalletState;
use crate::state::GlobalStateLock;

pub const SUCCESS_EXIT_CODE: i32 = 0;
pub const COMPOSITION_FAILED_EXIT_CODE: i32 = 159;
pub const NETWORK_ACTOR_EXITED_EXIT_CODE: i32 = 160;

/// Magic string to ensure other program is Neptune Core
pub const MAGIC_STRING_REQUEST: &[u8; 15] = b"7B8AB7FC438F411";
pub const MAGIC_STRING_RESPONSE: &[u8; 15] = b"Hello Neptune!\n";
const PEER_CHANNEL_CAPACITY: usize = 1000;
const MINER_CHANNEL_CAPACITY: usize = 10;
const RPC_CHANNEL_CAPACITY: usize = 1000;
const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Baryon: the default of `--peer-port`, the legacy listen port, which the
/// Baryon networks do not use (docs/design/test-network.md).
const LEGACY_DEFAULT_PEER_PORT: u16 = 9798;

/// Causes compilation failures on targets where `u32` does not fit within a
/// `usize`.
const _MIN_PTR_WIDTH: () = {
    #[cfg(target_pointer_width = "16")]
    compile_error!("This crate requires a target pointer width of at least 32 bits.");
};

pub const NEPTUNE_BANNER: &str = include_str!("assets/neptune-banner.txt");

pub fn display_banner() {
    println!("{}", NEPTUNE_BANNER);
}

/// Baryon: the main network has not launched. Its genesis block and launch
/// date in this code are placeholders: it waits for 6-12 months without a
/// soundness advisory for Triton VM and for an external audit (the
/// repository's README.md), and the release that sets them lifts this
/// refusal. Until then the node does not run it, so that no chain starts
/// under its name from this code.
fn refuse_unlaunched_network(network: Network) -> Result<()> {
    if network == Network::Baryon {
        bail!(
            "the {network} main network has not launched: its genesis block and launch date \
             in this release are placeholders. Run a test network instead, for example \
             --network baryon-testnet-mock"
        );
    }
    Ok(())
}

/// Baryon: where the proof of work is RandomX, starts the RandomX engine, which
/// first checks itself against the official test vectors. A node whose check
/// fails, or that would hash with the stand-in of tests, does not run
/// (docs/design/randomx.md, D6 and D13).
fn start_randomx(network: Network) -> Result<()> {
    if !network.uses_randomx() {
        return Ok(());
    }
    if network == Network::Baryon && randomx_pow::stand_in_is_compiled() {
        bail!(
            "this build holds the stand-in that tests use in the place of RandomX: it does \
             not run {network}"
        );
    }

    let engine = randomx_pow::start_engine()
        .map_err(|error| anyhow::anyhow!("RandomX did not start: {error}"))?;
    info!(
        "RandomX passed its self-check and runs with {}.",
        engine.implementation
    );
    if let Some(reason) = engine.jit_refused {
        warn!("RandomX runs without its JIT compiler, which this system refused: {reason}");
    }

    Ok(())
}

/// Baryon: a rehearsal build, made with the cargo feature `rehearsal-genesis`,
/// warns at start that its test network is not the public one: it has the
/// genesis of the rehearsal the build was made for, no bootstrap entry, and a
/// data directory of its own. Logged as an error, so that it shows also on a
/// node that logs errors only, such as a seed node.
fn warn_of_rehearsal_genesis() {
    if REHEARSAL_GENESIS {
        let network = Network::BaryonTestnetMock;
        error!(
            "rehearsal genesis: this build was made for a rehearsal. On {network} it has the \
             genesis of a launch at {} ms since the Unix epoch, no bootstrap entry, and data \
             in {network}-rehearsal; it does not join the public test network.",
            network.launch_date().to_millis()
        );
    }
}

/// Baryon: where a node keeps peer data between runs: the address book, the
/// black list and the database of standings by IP address. With
/// `--ephemeral-peer-data` none of them is written.
fn peer_data_paths(data_directory: &DataDirectory) -> [PathBuf; 3] {
    let network_config =
        NetworkConfig::default().with_subdirectory(data_directory.network_subdirectory());
    [
        network_config.address_book_file(),
        network_config.blacklist_file(),
        data_directory.banned_ips_database_dir_path(),
    ]
}

/// Baryon: with `--ephemeral-peer-data`, the node does not start while peer
/// data of an earlier run is in its data directory: it would not be read,
/// and it would stay on disk. The operator removes it; nothing is deleted
/// here.
fn refuse_leftover_peer_data(data_directory: &DataDirectory) -> Result<()> {
    let leftovers = peer_data_paths(data_directory)
        .into_iter()
        .filter(|path| path.exists())
        .collect_vec();
    if !leftovers.is_empty() {
        bail!(
            "--ephemeral-peer-data keeps peer data in memory only, but the data directory \
             holds peer data of an earlier run: {}. Remove it and start again.",
            leftovers.iter().map(|path| path.display()).join(", "),
        );
    }
    Ok(())
}

pub async fn initialize(
    mut cli_args: cli_args::Args,
    injected_wallet_entropy: Option<WalletEntropy>,
) -> Result<MainLoopHandler> {
    async fn spawn(fut: impl Future<Output = ()> + Send + 'static) {
        tokio::spawn(fut);
    }

    // Parse, populate cache and disallow later mutation
    cli_args.second_parse()?;
    let cli_args = cli_args;

    refuse_unlaunched_network(cli_args.network)?;
    info!("Starting neptune-core node on {}.", cli_args.network);
    warn_of_rehearsal_genesis();
    start_randomx(cli_args.network)?;

    // Get data directory (wallet, block database), create one if none exists
    let data_directory = DataDirectory::get(cli_args.data_dir.clone(), cli_args.network)?;
    DataDirectory::create_dir_if_not_exists(&data_directory.root_dir_path()).await?;
    info!("Data directory is {}", data_directory);

    // Baryon: with `--ephemeral-peer-data`, which only the Baryon networks
    // accept, peer data stays in memory.
    if cli_args.ephemeral_peer_data {
        refuse_leftover_peer_data(&data_directory)?;
        info!("Peer data is kept in memory only.");
    }

    // Initialize global state
    let genesis = Block::genesis(cli_args.network);
    let global_state = GlobalState::try_new(
        data_directory.clone(),
        genesis,
        cli_args.clone(),
        injected_wallet_entropy,
    )
    .await?;

    let peers = Peers::initialize(&data_directory, cli_args.ephemeral_peer_data).await?;

    let (rpc_server_to_main_tx, rpc_server_to_main_rx) =
        mpsc::channel::<RPCServerToMain>(RPC_CHANNEL_CAPACITY);
    let mut global_state_lock =
        GlobalStateLock::from_global_state(global_state, rpc_server_to_main_tx.clone(), peers);

    // Ensure archival state is consistent.
    global_state_lock
        .lock_guard_mut()
        .await
        .chain
        .archival_state_mut()
        .recover()
        .await?;

    // Baryon: the genesis of a test network changes while the project is under
    // way; a data directory of another genesis is refused, not continued.
    if cli_args.network.is_baryon_family() {
        let state = global_state_lock.lock_guard().await;
        if state.chain.is_archival_node() {
            let stored_genesis = state
                .chain
                .archival_state()
                .archival_block_mmr
                .ammr()
                .try_get_leaf(0)
                .await;
            let genesis = Block::genesis(cli_args.network).hash();
            if stored_genesis.is_some_and(|stored| stored != genesis) {
                bail!(
                    "the data directory {} holds a chain of another genesis block than this \
                     build's for {}. To start anew, move its \"databases\" and \"blocks\" \
                     directories away; keep \"wallet\", which holds the wallet's secret.",
                    data_directory.root_dir_path().display(),
                    cli_args.network,
                );
            }
        }
    }

    // Construct the broadcast channel to communicate from the main task to peer tasks
    let (main_to_peer_broadcast_tx, _main_to_peer_broadcast_rx) =
        broadcast::channel::<MainToPeerTask>(PEER_CHANNEL_CAPACITY);

    // Add the MPSC (multi-producer, single consumer) channel for peer-task-to-main communication
    let (peer_task_to_main_tx, peer_task_to_main_rx) =
        mpsc::channel::<PeerTaskToMain>(PEER_CHANNEL_CAPACITY);

    if let Some(block_import_directory) =
        global_state_lock.cli().import_blocks_from_directory.clone()
    {
        info!(
            "Importing blocks from directory \"{}\"",
            block_import_directory.to_string_lossy()
        );

        let flush_period = global_state_lock.cli().import_block_flush_period;
        let validate_blocks = !global_state_lock.cli().disable_validation_in_block_import;
        let num_blocks_read = global_state_lock
            .lock_guard_mut()
            .await
            .import_blocks_from_directory(&block_import_directory, flush_period, validate_blocks)
            .await?;
        info!("Successfully imported {num_blocks_read} blocks.");
    }

    // If current tip is invalid, roll back to most recent checkpoint.
    let tip = global_state_lock.lock_guard().await.chain.tip().to_owned();
    if !tip.header().height.is_genesis()
        && tip.validate_block_proof(cli_args.network).await.is_err()
    {
        info!("tip height was {} prior to rollback", tip.header().height);
        let mut state = global_state_lock.lock_guard_mut().await;

        // Rollback to threshold -- or to Genesis block if needed
        let threshold = ConsensusRuleSet::latest_checkpoint(cli_args.network);
        let checkpoint = state
            .chain
            .archival_state()
            .archival_block_mmr
            .ammr()
            .try_get_leaf(threshold.into())
            .await
            .unwrap_or_else(|| state.chain.archival_state().genesis_block().hash());
        info!("Rolling back to checkpoint block {threshold} ... or to genesis block if needed.");

        if let Err(e) = state.set_tip_to_stored_block(checkpoint).await {
            panic!("Could not roll back to checkpoint {threshold}. Fatal error: {e}.");
        }
        info!("Rollback succeeded.");
    }

    // Baryon: where the proof of work is RandomX, the block proof checked above
    // does not vouch for the work (docs/design/randomx.md, D11 and D14).
    if cli_args.network.uses_randomx() {
        let state = global_state_lock.lock_guard().await;
        let stored_tip = state.chain.tip();
        let height = stored_tip.header().height;
        if !height.is_genesis() && !stored_tip.has_own_proof_of_work(cli_args.network) {
            bail!(
                "the stored tip, block {} at height {height}, has no valid RandomX work: the \
                 data directory {} possibly holds blocks of an earlier rule. To start this \
                 network anew, move its \"databases\" and \"blocks\" directories away; keep \
                 \"wallet\", which holds the wallet's secret.",
                stored_tip.hash().to_hex(),
                data_directory.root_dir_path().display(),
            );
        }
        randomx_pow::pin_next_block(cli_args.network, height);
    }

    if !cli_args.triton_vm_env_vars.is_empty() {
        info!(
            "Triton VM environment variables set to: {}",
            cli_args.triton_vm_env_vars
        );
    }

    if !cli_args.whitelisted_composers.is_empty() {
        info!(
            "Whitelisted composers:\n{}",
            cli_args.whitelisted_composers.iter().join("\n")
        );
    }

    // Check if we need to restore the wallet database, and if so, do it.
    info!("Checking if we need to restore UTXOs");
    global_state_lock
        .lock_guard_mut()
        .await
        .restore_monitored_utxos_from_recovery_data()
        .await?;
    info!("UTXO restoration check complete");

    // Set up the libp2p NetworkActor
    info!("Setting up Network Actor");
    let legacy_marker = libp2p::multiaddr::Protocol::Tcp(9798);
    let (legacy_peers, cli_peers_for_network_actor): (Vec<_>, Vec<_>) = cli_args
        .peers
        .iter()
        .cloned()
        .partition(|addr| addr.iter().any(|p| p == legacy_marker));
    for legacy_peer in legacy_peers {
        warn!(
            "Not connecting to {legacy_peer}: outgoing connections over the legacy network \
             stack are no longer supported."
        );
    }
    let network_config = NetworkConfig::default()
        .with_subdirectory(data_directory.network_subdirectory())
        .with_network(cli_args.network)
        .with_max_num_peers(cli_args.max_num_peers)
        .with_source_limits(SourceLimitsConfig {
            max_per_ip: cli_args.max_connections_per_ip,
            max_per_prefix: cli_args.max_connections_per_prefix,
            max_attempts_per_minute: cli_args.max_connection_attempts_per_ip_per_minute,
        })
        .with_cli_bans(cli_args.bans.clone())
        .with_cli_peers(cli_peers_for_network_actor)
        .with_external_addresses(cli_args.own_public_addresses())
        .with_relay_server(!cli_args.disable_relay_server)
        .with_persist_peer_data(!cli_args.ephemeral_peer_data);
    let identity = resolve_identity(
        cli_args
            .identity_file
            .clone()
            .map(PathBuf::from)
            .unwrap_or_else(|| network_config.identity_file()),
        cli_args.incognito,
        cli_args.new_identity,
    )?;
    global_state_lock.lock_guard_mut().await.net.own_peer_id = identity.public().to_peer_id();
    let (channels, network_command_tx, network_event_rx) = NetworkActorChannels::setup(
        peer_task_to_main_tx.clone(),
        main_to_peer_broadcast_tx.clone(),
    );
    let mut actor = NetworkActor::new(
        identity,
        channels,
        global_state_lock.clone(),
        network_config,
    )
    .unwrap_or_else(|e| {
        panic!("Failed to set up network actor: {e}.");
    });
    let mut task_join_handles = vec![];
    let actor_handle = tokio::spawn(async move {
        actor.dial_initial_peers();
        if let Err(e) = actor.run().await {
            error!("Network Actor crashed: {:?}", e);
        }
    });
    task_join_handles.push(actor_handle);

    // Tell libp2p network Actor to listen up.
    let own_listen_addresses = if cli_args.refuses_incoming() {
        vec![]
    } else {
        cli_args.own_listen_addresses()
    };
    debug!(
        "own_listen_address: {}",
        own_listen_addresses.iter().join("; ")
    );
    for own_listen_address in own_listen_addresses {
        if let Err(e) = network_command_tx
            .send(NetworkActorCommand::Listen(own_listen_address))
            .await
        {
            warn!("Could not send Listen message to Network Actor: {e}.");
        }
    }

    // Bind socket to port on this machine, to handle incoming legacy
    // connections.
    // Baryon: the Baryon networks have no legacy listener; their peers connect
    // over libp2p only (docs/design/test-network.md). Upstream's networks
    // keep the listener, and its loopback stand-in when incoming connections
    // are disallowed.
    let incoming_peer_listener = if let Some(incoming_peer_listener) = cli_args.own_listen_port() {
        let ret = TcpListener::bind((cli_args.peer_listen_addr, incoming_peer_listener))
           .await
           .with_context(|| format!("Failed to bind to local TCP port {}:{}. Is an instance of this program already running?", cli_args.peer_listen_addr, incoming_peer_listener))?;
        info!("Now listening for incoming peer-connections");
        Some(ret)
    } else if cli_args.network.is_baryon_family() {
        info!(
            "No legacy peer listener on {}: peers connect over libp2p only",
            cli_args.network
        );
        if cli_args.peer_port != LEGACY_DEFAULT_PEER_PORT {
            info!(
                "--peer-port {} has no effect on {}",
                cli_args.peer_port, cli_args.network
            );
        }
        None
    } else {
        info!("Not accepting incoming peer-connections");
        Some(TcpListener::bind("127.0.0.1:0").await?)
    };

    let tip_height = global_state_lock.lock_guard().await.chain.tip_height();
    info!("Most known canonical block has height {tip_height}");

    // Start mining tasks if requested
    let (miner_to_main_tx, miner_to_main_rx) = mpsc::channel::<MinerToMain>(MINER_CHANNEL_CAPACITY);
    let (main_to_miner_tx, main_to_miner_rx) = mpsc::channel::<MainToMiner>(MINER_CHANNEL_CAPACITY);
    let miner_state_lock = global_state_lock.clone(); // bump arc refcount.
    if global_state_lock.cli().mine() {
        let miner_join_handle = tokio::task::spawn(async move {
            application::loops::mine_loop::mine(
                main_to_miner_rx,
                miner_to_main_tx,
                miner_state_lock,
            )
            .await
            .expect("Error in mining task");
        });
        task_join_handles.push(miner_join_handle);
        info!("Started mining task");
    }

    // Start RPC server for CLI request and more. It's important that this is done as late
    // as possible, so requests do not hang while initialization code runs.
    let mut rpc_listener = tarpc::serde_transport::tcp::listen(
        format!("127.0.0.1:{}", global_state_lock.cli().rpc_port),
        Json::default,
    )
    .await?;
    rpc_listener.config_mut().max_frame_length(usize::MAX);

    let rpc_state_lock = global_state_lock.clone();

    // each time we start neptune-core a new RPC cookie is generated.
    let valid_tokens: Vec<application::rpc::auth::Token> = vec![
        crate::application::rpc::auth::Cookie::try_new(&data_directory)
            .await?
            .into(),
    ];

    let rpc_join_handle = tokio::spawn(async move {
        rpc_listener
            // Ignore accept errors.
            .filter_map(|r| future::ready(r.ok()))
            .map(server::BaseChannel::with_defaults)
            // Limit channels to 5 per IP. 1 for dashboard and a few more for CLI interactions
            .max_channels_per_key(5, |t| t.transport().peer_addr().unwrap().ip())
            // serve is generated by the service attribute. It takes as input any type implementing
            // the generated RPC trait.
            .map(move |channel| {
                let server = application::rpc::server::NeptuneRPCServer::new(
                    rpc_state_lock.clone(),
                    rpc_server_to_main_tx.clone(),
                    data_directory.clone(),
                    valid_tokens.clone(),
                );

                channel.execute(server.serve()).for_each(spawn)
            })
            // Max 10 channels.
            .buffer_unordered(10)
            .for_each(|_| async {})
            .await;
    });
    task_join_handles.push(rpc_join_handle);
    info!("Started RPC server");

    if let Some(addr) = global_state_lock.cli().listen_rpc {
        let listener = TcpListener::bind(addr).await.unwrap();
        let json_rpc_state_lock = global_state_lock.clone();

        let json_rpc_join_handle = tokio::spawn(async move {
            let rpc_server = RpcServer::new(json_rpc_state_lock, None);
            rpc_server.serve_http(listener).await;
        });
        task_join_handles.push(json_rpc_join_handle);

        info!("Started HTTP-JSON RPC server on {}.", addr);
    }

    // Handle incoming connections, messages from peer tasks, and messages from the mining task
    Ok(MainLoopHandler::new(
        incoming_peer_listener,
        global_state_lock,
        main_to_peer_broadcast_tx,
        peer_task_to_main_tx,
        main_to_miner_tx,
        network_command_tx,
        peer_task_to_main_rx,
        miner_to_main_rx,
        rpc_server_to_main_rx,
        network_event_rx,
        task_join_handles,
    ))
}

/// Time a fn call.  Duration is returned as a float in seconds.
pub fn time_fn_call<O>(f: impl FnOnce() -> O) -> (O, f64) {
    let start = Instant::now();
    let output = f();
    let elapsed = start.elapsed();
    let total_time = elapsed.as_secs() as f64 + f64::from(elapsed.subsec_nanos()) / 1e9;
    (output, total_time)
}

/// Time an async fn call.  Duration is returned as a float in seconds.
pub async fn time_fn_call_async<F, O>(f: F) -> (O, f64)
where
    F: std::future::Future<Output = O>,
{
    let start = Instant::now();
    let output = f.await;
    let elapsed = start.elapsed();
    let total_time = elapsed.as_secs() as f64 + f64::from(elapsed.subsec_nanos()) / 1e9;
    (output, total_time)
}

/// Converts a UTC millisecond timestamp (millis since 1970 UTC) into
/// a `DateTime<Local>`, ie local-time.
///
/// # Return Value
///
/// Returns `None` if
///  - the given argument cannot be converted to an `i64`, or
///  - the given argument, after conversion to `i64`, is out of range (whatever
///    that means).
pub fn utc_timestamp_to_localtime<T>(timestamp: T) -> Option<DateTime<Local>>
where
    T: TryInto<i64>,
    <T as TryInto<i64>>::Error: std::fmt::Debug,
{
    let millis: i64 = timestamp.try_into().ok()?;
    let utc = DateTime::<Utc>::from_timestamp_millis(millis)?;
    Some(utc.with_timezone(&Local))
}

#[cfg(feature = "log-lock_events")]
pub(crate) fn current_thread_id() -> u64 {
    // workaround: parse thread_id debug output into a u64.
    // (because ThreadId::as_u64() is unstable)
    let thread_id_dbg: String = format!("{:?}", std::thread::current().id());
    let nums_u8 = &thread_id_dbg
        .chars()
        .filter_map(|c| {
            if c.is_ascii_digit() {
                Some(c as u8)
            } else {
                None
            }
        })
        .collect::<Vec<u8>>();
    let nums = String::from_utf8_lossy(nums_u8).to_string();

    nums.parse::<u64>().unwrap()
}

// This is a callback fn passed to AtomicRw, AtomicMutex
// and called when a lock event occurs.  This way
// we can track which threads+tasks are acquiring
// which locks for reads and/or mutations.
pub(crate) fn log_tokio_lock_event_cb(lock_event: sync_tokio::LockEvent) {
    #[cfg(feature = "log-lock_events")]
    log_tokio_lock_event(&lock_event);

    match lock_event.acquisition() {
        #[cfg(feature = "log-slow-read-lock")]
        sync_tokio::LockAcquisition::Read => log_slow_locks(&lock_event, "read"),
        #[cfg(feature = "log-slow-write-lock")]
        sync_tokio::LockAcquisition::Write => log_slow_locks(&lock_event, "write"),

        _ => {}
    }
}

// notes:
//   1. this feature is very verbose in the logs.
//   2. It's not really needed except when debugging lock acquisitions
//   3. tracing-tests causes a big mem-leak for tests with this.
#[cfg(feature = "log-lock_events")]
pub(crate) fn log_tokio_lock_event(lock_event: &sync_tokio::LockEvent) {
    use std::ops::Sub;

    let tokio_id = match tokio::task::try_id() {
        Some(id) => format!("{}", id),
        None => "?".to_string(),
    };

    let location_str = match lock_event.location() {
        Some(l) => format!("\n\t|-- acquirer: {}", l),
        None => String::default(),
    };
    let waited_for_acquire_str = match (lock_event.try_acquire_at(), lock_event.acquire_at()) {
        (Some(t), Some(a)) => format!(
            "\n\t|-- waited for acquire: {} secs",
            a.sub(t).as_secs_f32()
        ),
        _ => String::default(),
    };
    let held_str = match lock_event.acquire_at() {
        Some(t) if matches!(lock_event, sync_tokio::LockEvent::Release { .. }) => {
            format!("\n\t|-- held: {} secs", t.elapsed().as_secs_f32())
        }
        _ => String::default(),
    };

    let info = lock_event.info();

    tracing::trace!(
            ?lock_event,
            "{} tokio lock `{}` of type `{}` for `{}` by\n\t|-- thread {}, (`{}`)\n\t|-- tokio task {}{}{}{}\n\t|--",
            lock_event.event_type_name(),
            info.name().unwrap_or("?"),
            info.lock_type(),
            lock_event.acquisition(),
            current_thread_id(),
            std::thread::current().name().unwrap_or("?"),
            tokio_id,
            location_str,
            waited_for_acquire_str,
            held_str,
    );
}

#[cfg(any(feature = "log-slow-read-lock", feature = "log-slow-write-lock"))]
pub(crate) fn log_slow_locks(event: &sync_tokio::LockEvent, read_or_write: &str) {
    use std::ops::Sub;
    if matches!(event, sync_tokio::LockEvent::Acquire { .. }) {
        if let (Some(try_acquire_at), Some(acquire_at), Some(location)) =
            (event.try_acquire_at(), event.acquire_at(), event.location())
        {
            let duration = acquire_at.sub(try_acquire_at);
            let env_var = format!(
                "LOG_SLOW_{}_LOCK_ACQUIRE_THRESHOLD",
                read_or_write.to_uppercase()
            );
            let max_duration_secs = match std::env::var(env_var) {
                Ok(t) => t.parse().unwrap(),
                Err(_) => 0.1,
            };

            if duration.as_secs_f32() > max_duration_secs {
                tracing::warn!(
                    "{}-lock held for {} seconds. (exceeds max: {} secs)  location: {}",
                    read_or_write,
                    duration.as_secs_f32(),
                    max_duration_secs,
                    location
                );
            }
        }
    }

    if let (Some(acquired_at), Some(location)) = (event.acquire_at(), event.location()) {
        let duration = acquired_at.elapsed();
        let env_var = format!("LOG_SLOW_{}_LOCK_THRESHOLD", read_or_write.to_uppercase());
        let max_duration_secs = match std::env::var(env_var) {
            Ok(t) => t.parse().unwrap(),
            Err(_) => 0.1,
        };

        if duration.as_secs_f32() > max_duration_secs {
            tracing::warn!(
                "{}-lock held for {} seconds. (exceeds max: {} secs)  location: {}",
                read_or_write,
                duration.as_secs_f32(),
                max_duration_secs,
                location
            );
        }
    }
}

const LOG_TOKIO_LOCK_EVENT_CB: sync_tokio::LockCallbackFn = log_tokio_lock_event_cb;

/// for logging how long a scope takes to execute.
///
/// If an optional threshold value is provided then nothing will be
/// logged unless execution duration exceeds the threshold.
/// In that case a tracing::warn!() is logged.
///
/// If no threshold value is provided then a tracing::debug!()
/// is always logged with the duration.
///
/// for convenience see macros:
///  crate::macros::log_slow_scope,
///  crate::macros::log_scope_duration,
#[derive(Debug, Clone)]
pub struct ScopeDurationLogger<'a> {
    start: Instant,
    description: &'a str,
    log_slow_fn_threshold: Option<f64>,
    location: &'static std::panic::Location<'static>,
}
impl<'a> ScopeDurationLogger<'a> {
    #[track_caller]
    pub fn new(description: &'a str, log_slow_fn_threshold: Option<f64>) -> Self {
        Self {
            start: Instant::now(),
            description,
            log_slow_fn_threshold,
            location: std::panic::Location::caller(),
        }
    }

    #[track_caller]
    pub fn new_with_threshold(description: &'a str, log_slow_fn_threshold: f64) -> Self {
        Self::new(description, Some(log_slow_fn_threshold))
    }

    #[track_caller]
    pub fn new_default_threshold(description: &'a str) -> Self {
        Self::new_with_threshold(
            description,
            match env::var("LOG_SLOW_SCOPE_THRESHOLD") {
                Ok(t) => t.parse().unwrap(),
                Err(_) => 0.001,
            },
        )
    }

    #[track_caller]
    pub fn new_without_threshold(description: &'a str) -> Self {
        Self::new(description, None)
    }
}

impl Drop for ScopeDurationLogger<'_> {
    fn drop(&mut self) {
        let elapsed = self.start.elapsed();
        let duration = elapsed.as_secs_f64();

        if let Some(threshold) = self.log_slow_fn_threshold {
            if duration >= threshold {
                let msg = format!(
                    "executed {} in {} secs.  exceeds slow fn threshold of {} secs.  location: {}",
                    self.description, duration, threshold, self.location,
                );

                tracing::debug!("{}", msg);
            }
        } else {
            let msg = format!(
                "executed {} in {} secs.  location: {}",
                self.description, duration, self.location,
            );

            tracing::debug!("{}", msg);
        }
    }
}

/// recursively copy source dir to destination
pub(crate) fn copy_dir_recursive(source: &PathBuf, destination: &PathBuf) -> std::io::Result<()> {
    if !source.is_dir() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::NotADirectory,
            format!("not a directory: {}", source.display()),
        ));
    }
    std::fs::create_dir_all(destination).inspect_err(|e| {
        error!(
            "error creating directory {}: '{e}'. source: {}",
            destination.to_string_lossy(),
            source.to_string_lossy()
        );
    })?;
    let entries = std::fs::read_dir(source).inspect_err(|e| {
        error!(
            "error reading directory {}: '{e}'. source: {}",
            destination.to_string_lossy(),
            source.to_string_lossy()
        );
    })?;
    for entry in entries {
        let entry = entry?;
        let dest_path = &destination.join(entry.file_name());

        let entry = entry.path();
        if entry.is_dir() {
            copy_dir_recursive(&entry, dest_path).inspect_err(|e| {
                error!(
                    "error in recursive call: '{e}'. source: {}, entry: {}, dest_path: {}",
                    source.to_string_lossy(),
                    entry.to_string_lossy(),
                    dest_path.to_string_lossy()
                );
            })?;
        } else {
            std::fs::copy(entry.clone(), dest_path).inspect_err(|e| {
                error!(
                    "error copying: '{e}'. source: {}, entry: {}, dest_path: {}",
                    source.to_string_lossy(),
                    entry.to_string_lossy(),
                    dest_path.to_string_lossy()
                );
            })?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod unlaunched_network_tests {
    use super::*;

    #[test]
    fn the_baryon_main_network_is_refused_and_every_other_network_runs() {
        assert!(refuse_unlaunched_network(Network::Baryon).is_err());
        for network in [
            Network::BaryonTestnetMock,
            Network::Main,
            Network::TestnetMock,
            Network::RegTest,
            Network::Testnet(0),
        ] {
            assert!(refuse_unlaunched_network(network).is_ok(), "{network}");
        }
    }
}

#[cfg(test)]
mod leftover_peer_data_tests {
    use super::*;
    use crate::tests::shared::files::unit_test_data_directory;

    #[test]
    fn peer_data_paths_are_the_three_the_node_writes() {
        let data_directory = unit_test_data_directory(Network::BaryonTestnetMock).unwrap();
        let root = data_directory.root_dir_path();
        assert_eq!(
            [
                root.join("network").join("address-book.json"),
                root.join("network").join("blacklist.json"),
                root.join("databases").join("banned_ips"),
            ],
            peer_data_paths(&data_directory)
        );
    }

    #[test]
    fn each_leftover_is_refused_by_name_and_kept() {
        let empty = unit_test_data_directory(Network::BaryonTestnetMock).unwrap();
        assert!(refuse_leftover_peer_data(&empty).is_ok());

        // The address book and the black list are files, the standings a
        // database directory.
        for (index, is_directory) in [(0, false), (1, false), (2, true)] {
            let data_directory = unit_test_data_directory(Network::BaryonTestnetMock).unwrap();
            let leftover = peer_data_paths(&data_directory)[index].clone();
            if is_directory {
                std::fs::create_dir_all(&leftover).unwrap();
            } else {
                std::fs::create_dir_all(leftover.parent().unwrap()).unwrap();
                std::fs::write(&leftover, "{}").unwrap();
            }

            let error = refuse_leftover_peer_data(&data_directory)
                .unwrap_err()
                .to_string();
            assert!(
                error.contains(&leftover.display().to_string()),
                "the refusal must name {}: {error}",
                leftover.display()
            );
            assert!(
                leftover.exists(),
                "the refusal must not delete {}",
                leftover.display()
            );
        }
    }
}
