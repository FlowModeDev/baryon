# Running a test node

This guide builds the Baryon node, runs it on a local test network that starts
from its genesis block, and mines on it.

> - The test network `baryon-testnet-mock` uses **mock proofs**: they attest
>   nothing, and a modified node can forge balances on it. It tests mining,
>   synchronisation and the wallet, not the soundness of proofs.
> - **Test coins have no value.** They are not sold and they never convert into
>   coins of any later network.
> - **There is no public test network yet.** How to join one will be
>   documented here when it exists. Until then, run a node alone or connect
>   only machines of your own.
> - The chain's rules still change, and every change of genesis means starting
>   the chain again (see "When the chain changes").

The binaries, the data directory and the default ports still carry Neptune's
names (`neptune-core`, `neptune-cli`, `~/.local/share/neptune/`, ports
9798-9801). They will change with the rename planned before any public
network.

## 1. What you need

- **Linux on x86-64.** It is the only platform the node has been built and
  tested on. On Windows, WSL2 with Ubuntu may work but is untested. On macOS
  the RandomX wrapper uses the interpreter instead of the JIT compiler, which
  is much slower (`node/baryon-randomx/README.md`).
- **A processor with AES and AVX2** makes RandomX faster; RandomX uses them
  when the processor and the operating system offer them. A graphics card does
  not help: the node's miner uses only the processor.
- **Memory.** The running node needs about 1 GB; the build needs a few GB.
  The miner uses RandomX's light mode, a 256 MiB cache per key.

## 2. Building

Install the build tools (Debian or Ubuntu):

```sh
sudo apt update
sudo apt install -y build-essential clang cmake pkg-config libssl-dev \
  libleveldb-dev libsnappy-dev git curl
```

Install Rust with rustup, in your home directory:

```sh
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y
. "$HOME/.cargo/env"
```

Get the code and build the node (`neptune-core`) and its command-line client
(`neptune-cli`):

```sh
git clone https://github.com/FlowModeDev/baryon.git
cd baryon/node
cargo build --release -p neptune-cash -p neptune-core-cli
```

The build takes tens of minutes. The binaries are in `target/release/`. The
commands below are run from `node/`.

The build compiles the vendored RandomX library with CMake and clang. If clang
cannot find the C++ standard library headers, install the `libstdc++` package
that matches your GCC version (for example `libstdc++-12-dev` on Debian 12 or
Ubuntu 22.04, `libstdc++-14-dev` on newer releases).

## 3. Running a node on a local test network

A node alone, listening only on the loopback address and connecting to nobody:

```sh
./target/release/neptune-core --network baryon-testnet-mock \
  --peer-listen-addr 127.0.0.1 --restrict-peers-to-list
```

- `--network baryon-testnet-mock` selects the Baryon test network. It is also
  the default, but name it: the default can change.
- `--peer-listen-addr 127.0.0.1` keeps any peer port on the loopback address.
  Without it the node listens on every interface (`::`).
- `--restrict-peers-to-list` makes the node connect only to the peers named
  with `--peer` (none here) and implies `--no-incoming`: it accepts no
  connections and takes no part in peer discovery.

The RPC server, which `neptune-cli` talks to, listens on 127.0.0.1 port 9799.

At start-up the node checks its RandomX build against the official test
vectors and logs `RandomX passed its self-check`. If the check fails, the node
does not run.

The node keeps its chain and wallet in `~/.local/share/neptune/baryon-testnet-mock/`.
To use another place, pass `--data-dir <DIR>` with an absolute path (the
node adds the network's name below it).

## 4. Mining

Add the mining flags:

```sh
./target/release/neptune-core --network baryon-testnet-mock \
  --peer-listen-addr 127.0.0.1 --restrict-peers-to-list \
  --tx-proving-capability=singleproof --compose --guess --guesser-threads 4
```

- `--compose` makes the node build its own block proposals, and `--guess`
  makes it search for RandomX work on them. Together the node mines alone.
- `--tx-proving-capability=singleproof` is required with `--compose`; the node
  refuses to start otherwise. On the test network proofs are mocked, so this
  needs no special hardware. With real proofs, composing a block needs about
  120 GiB of memory.
- `--guesser-threads <N>` sets how many threads search for work. Without it
  the node uses every available core; leave one or two free for the rest of
  the computer.

In the log, `Guessed at ... RandomX hashes per second` reports the speed and
`Found valid RandomX work` marks each block found.

The target interval is 588 seconds. The difficulty rises while blocks come
faster than that. On `baryon-testnet-mock`, when 1,176 seconds pass without a
block, the next block may return to the minimum difficulty.

Each block reward is paid to the node's wallet. Half of it, rounded down to
the smallest unit, is locked for three years (an inherited consensus rule), so
the available balance is about half of what was mined.

In another terminal, from `node/`:

```sh
./target/release/neptune-cli block-height
./target/release/neptune-cli wallet-status
./target/release/neptune-cli confirmed-available-balance
./target/release/neptune-cli next-receiving-address
```

## 5. Several nodes of your own

To connect machines you control, one node listens and the others connect to
it.

On the machine that listens, give its address on your local network:

```sh
./target/release/neptune-core --network baryon-testnet-mock \
  --peer-listen-addr <its local address> \
  --tx-proving-capability=singleproof --compose --guess
```

On each other machine:

```sh
./target/release/neptune-core --network baryon-testnet-mock \
  --peer-listen-addr 127.0.0.1 --restrict-peers-to-list \
  --peer /ip4/<address of the listening node>/tcp/9801 \
  --tx-proving-capability=singleproof --compose --guess
```

Port 9801 is the default libp2p TCP port (`--tcp-port`). Connections are made
over libp2p only; an address on the legacy port 9798 is not dialed.

Take care with the listening node:

- It does not use `--restrict-peers-to-list` (which would refuse incoming
  connections), so it accepts any peer that can reach it, up to
  `--max-num-peers`.
- The inherited network stack includes libp2p's UPnP support, with no option
  to turn it off yet: a node listening on a local-network address may ask your
  router to forward its port from the internet. Block ports 9798-9801 at your
  router or firewall if you do not want the node reachable from outside.

To run two nodes on one machine, give the second its own data directory and
ports, and point `neptune-cli` at its RPC port:

```sh
./target/release/neptune-core --network baryon-testnet-mock \
  --data-dir ~/baryon-node-2 --peer-port 19798 --rpc-port 19799 \
  --quic-port 19800 --tcp-port 19801 \
  --peer-listen-addr 127.0.0.1 --restrict-peers-to-list \
  --peer /ip4/127.0.0.1/tcp/9801
./target/release/neptune-cli --port 19799 block-height
```

Here the node on the default ports must listen on 127.0.0.1 without
`--restrict-peers-to-list`.

When nodes lose their connection, each keeps mining alone; when they meet
again, they synchronise and keep the chain with the most work.

## 6. The wallet

When it starts without a wallet, the node creates one in
`~/.local/share/neptune/baryon-testnet-mock/wallet/`. The file `wallet.dat`
there holds the wallet's secret seed. To see the path:

```sh
./target/release/neptune-cli which-wallet --network baryon-testnet-mock
```

The wallet commands that read files directly (`which-wallet`,
`export-seed-phrase`, `nth-receiving-address` and others) take a `--network`
option whose default is upstream's main network: pass
`--network baryon-testnet-mock` to them.

- **Back it up.** Copy the whole `wallet/` directory to another place, or write
  down the seed phrase (`neptune-cli export-seed-phrase --network baryon-testnet-mock`).
  The other files in that directory help recover outputs whose notifications
  were not stored on chain.
- **Keep it secret.** Anyone with `wallet.dat` or the seed phrase can spend
  the wallet's coins. A test wallet holds coins of no value, but do not reuse
  its seed for anything else.

## 7. Stopping the node

```sh
./target/release/neptune-cli shutdown
```

Pressing Ctrl+C in the node's terminal also stops it cleanly.

## 8. When the chain changes

A change of the test network's genesis or rules starts a new chain. A node
refuses to start on a data directory that holds a chain of another genesis
block, and says so. To start anew, stop the node, move the `databases/` and
`blocks/` directories of its data directory away, and start it again. Keep
`wallet/`: it holds the wallet's secret.

Coins of a discarded chain are gone. They had no value and they do not carry
over.
