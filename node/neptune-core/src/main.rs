// Modified by the Baryon project, 2026: the logger's fixed directives depend
// on the network. On the Baryon networks Kademlia logs errors only and
// quinn-udp is not raised to trace, so that `RUST_LOG` sets its level. With
// `--ephemeral-peer-data` the log shows errors only unless `RUST_LOG` asks
// for more.

use std::process;

use anyhow::Result;
use clap::Parser;
use neptune_cash::application::config::cli_args;
use neptune_cash::display_banner;
use neptune_primitives::network::Network;
use tracing::level_filters::LevelFilter;
use tracing_subscriber::filter::Targets;
use tracing_subscriber::fmt::time::UtcTime;
use tracing_subscriber::prelude::__tracing_subscriber_SubscriberExt;
use tracing_subscriber::util::SubscriberInitExt;
use tracing_subscriber::EnvFilter;
use tracing_subscriber::Layer;
use tracing_throttle::Policy;
use tracing_throttle::TracingRateLimitLayer;

pub fn main() -> Result<()> {
    display_banner();
    let tokio_runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_io()
        .enable_time()
        .build()
        .expect("Could not create tokio runtime");

    let run_result = tokio_runtime.block_on(async {
        // Fetch the CLI arguments
        let args = cli_args::Args::parse();

        #[cfg(not(feature = "tokio-console"))]
        {
            use std::io::Write;
            if args.tokio_console {
                let mut stderr = std::io::BufWriter::new(std::io::stderr().lock());
                writeln!(stderr, "tokio-console support not included in this build.")?;
                writeln!(stderr, "To use the tokio-console command-line argument,")?;
                writeln!(stderr, "please build with the tokio-console feature-flag.")?;
                stderr.flush()?;
                anyhow::bail!("tokio-console not included. Build with tokio-console feature-flag.");
            }

            set_up_logger(
                args.network,
                default_log_level(args.network, args.ephemeral_peer_data),
            );
        }

        #[cfg(feature = "tokio-console")]
        if args.tokio_console {
            console_subscriber::init();
        } else {
            set_up_logger(
                args.network,
                default_log_level(args.network, args.ephemeral_peer_data),
            );
        }

        let mut main_loop_handler = neptune_cash::initialize(args, None).await?;
        main_loop_handler.run().await
    });

    tokio_runtime.shutdown_timeout(tokio::time::Duration::from_secs(10));

    if let Ok(exit_code) = run_result {
        process::exit(exit_code)
    }
    run_result.map(|_| ())
}

/// The directives that fix the log level of upstream crates, whatever
/// `RUST_LOG` says.
///
/// Baryon: on the Baryon networks Kademlia logs errors only, and quinn-udp is
/// not raised to trace, so that `RUST_LOG` sets its level. Upstream's
/// networks keep upstream's directives.
fn log_directives(network: Network) -> Vec<&'static str> {
    if network.is_baryon_family() {
        vec![
            "tarpc=warn",
            "libp2p=error",
            "libp2p_ping=off",
            "libp2p_kad=error",
        ]
    } else {
        vec![
            "tarpc=warn",
            "libp2p=error",
            "libp2p_ping=off",
            "libp2p_kad=warn",
            "quinn_udp=trace",
        ]
    }
}

/// The log level when `RUST_LOG` sets none (or holds no valid directive).
///
/// Baryon: errors only for a node that keeps its peer data in memory
/// (`--ephemeral-peer-data`, a seed node), on the Baryon networks, which
/// alone accept the flag: lines below that level name peers' addresses, and
/// its log may be kept on disk. INFO otherwise, as upstream.
fn default_log_level(network: Network, ephemeral_peer_data: bool) -> LevelFilter {
    if ephemeral_peer_data && network.is_baryon_family() {
        LevelFilter::ERROR
    } else {
        LevelFilter::INFO
    }
}

/// Configure logger to use ISO-8601, of which rfc3339 is a subset. Install
/// global collector configured based on RUST_LOG env var. Accepted `RUST_LOG`
/// values are `trace`, `debug`, `info`, `warn`, and `error`.
///
/// Baryon: `default_level` applies when `RUST_LOG` sets no level; see
/// [`default_log_level`].
fn set_up_logger(network: Network, default_level: LevelFilter) {
    // Use the log level set by the environment (which defaults to INFO) for
    // messages logged in this crate. In upstream crates, hardcode it.
    let mut env_filter = EnvFilter::builder()
        .with_default_directive(default_level.into())
        .from_env_lossy();
    for directive in log_directives(network) {
        env_filter = env_filter.add_directive(directive.parse().unwrap());
    }

    // Throttle bounce messages to no more than 1 per 20s per connection.
    let bounce_throttle = TracingRateLimitLayer::builder()
        .with_policy(Policy::token_bucket(1.0, 0.05).unwrap())
        .build()
        .unwrap();

    let bounce_layer = tracing_subscriber::fmt::layer()
        .with_timer(UtcTime::rfc_3339())
        .with_thread_ids(true)
        .with_filter(Targets::new().with_target("net::bounce", LevelFilter::WARN))
        .with_filter(bounce_throttle);

    // Throttle abrupt closure messages to no more than 1 per 20s per peer.
    let abrupt_closure_throttle = TracingRateLimitLayer::builder()
        .with_policy(Policy::token_bucket(1.0, 0.05).unwrap())
        .build()
        .unwrap();

    let abrupt_closure_layer = tracing_subscriber::fmt::layer()
        .with_timer(UtcTime::rfc_3339())
        .with_thread_ids(true)
        .with_filter(Targets::new().with_target("net::abrupt_closure", LevelFilter::TRACE))
        .with_filter(abrupt_closure_throttle);

    // Let everything not filtered through
    let main_layer = tracing_subscriber::fmt::layer()
        .with_timer(UtcTime::rfc_3339())
        .with_thread_ids(true)
        .with_filter(
            Targets::new()
                .with_target("net::bounce", LevelFilter::OFF)
                .with_target("net::abrupt_closure", LevelFilter::OFF)
                .with_default(LevelFilter::TRACE),
        );

    tracing_subscriber::registry()
        .with(env_filter)
        .with(bounce_layer)
        .with(abrupt_closure_layer)
        .with(main_layer)
        .init();
}

#[cfg(test)]
mod tests {
    use tracing_subscriber::filter::Directive;

    use super::*;

    #[test]
    fn upstream_networks_keep_their_log_directives() {
        for network in [
            Network::Main,
            Network::Testnet(0),
            Network::TestnetMock,
            Network::RegTest,
        ] {
            assert_eq!(
                vec![
                    "tarpc=warn",
                    "libp2p=error",
                    "libp2p_ping=off",
                    "libp2p_kad=warn",
                    "quinn_udp=trace",
                ],
                log_directives(network),
                "{network}"
            );
        }
    }

    #[test]
    fn baryon_test_network_logs_no_quinn_udp_trace_and_kademlia_errors_only() {
        let directives = log_directives(Network::BaryonTestnetMock);
        assert!(!directives.iter().any(|d| d.starts_with("quinn_udp")));
        assert!(directives.contains(&"libp2p_kad=error"));
        assert!(!directives.contains(&"libp2p_kad=warn"));
        assert_eq!(log_directives(Network::Baryon), directives);
    }

    /// Baryon: without `RUST_LOG`, a node with `--ephemeral-peer-data` on
    /// the Baryon networks logs errors only; every other node logs at INFO,
    /// as upstream.
    #[test]
    fn a_node_that_keeps_peer_data_in_memory_logs_errors_only_by_default() {
        for network in [Network::BaryonTestnetMock, Network::Baryon] {
            assert_eq!(LevelFilter::ERROR, default_log_level(network, true));
            assert_eq!(LevelFilter::INFO, default_log_level(network, false));
        }
        for network in [
            Network::Main,
            Network::Testnet(0),
            Network::TestnetMock,
            Network::RegTest,
        ] {
            for ephemeral_peer_data in [false, true] {
                assert_eq!(
                    LevelFilter::INFO,
                    default_log_level(network, ephemeral_peer_data),
                    "{network}"
                );
            }
        }
    }

    #[test]
    fn every_log_directive_parses() {
        for network in [Network::Main, Network::BaryonTestnetMock] {
            for directive in log_directives(network) {
                assert!(directive.parse::<Directive>().is_ok(), "{directive}");
            }
        }
    }
}
