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
9799-9801). They will change with the rename planned before any public
network. Neptune's legacy peer port, 9798, is not used on the Baryon
networks.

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

## 4. The wallet

Run `neptune-cli` in a second terminal, from `node/`, while the node keeps
running in its own. A `neptune-cli` command without `--port` talks to the
node on the default RPC port, 9799.

The node makes a wallet when it starts without one, so after section 3 you
have one already; `generate-wallet` then leaves it alone and says so. To make
the wallet before the node ever starts, so that you can back it up before
you mine:

```sh
./target/release/neptune-cli generate-wallet --network baryon-testnet-mock
```

It prints `New wallet generated.` and the path of `wallet.dat`, in
`~/.local/share/neptune/baryon-testnet-mock/wallet/`. That file holds the
wallet's secret seed. To see the path later:

```sh
./target/release/neptune-cli which-wallet --network baryon-testnet-mock
```

The wallet commands that read files directly (`generate-wallet`,
`which-wallet`, `export-seed-phrase`, `import-seed-phrase`,
`nth-receiving-address` and others) take a `--network` option whose default is
the Baryon test network, `baryon-testnet-mock`. This guide passes it anyway;
that does no harm, and it keeps the commands right for older releases. If the
node runs with `--data-dir <DIR>`, give `neptune-cli` the same option, before
the command name (`neptune-cli --data-dir <DIR> which-wallet ...`).

- **Back it up.** Write down the seed phrase, 18 words:

  ```sh
  ./target/release/neptune-cli export-seed-phrase --network baryon-testnet-mock
  ```

  Or copy the whole `wallet/` directory to another place. The other files in
  that directory help recover outputs whose notifications were not stored on
  chain.
- **Restore it.** Stop the node before you restore. `import-seed-phrase` asks
  for the 18 words, one at a time, and rebuilds the same wallet, with the same
  addresses.
  It refuses to run while the network's `wallet/` or `databases/wallet/`
  directory exists: move both away, or restore into a new data directory with
  `neptune-cli --data-dir <DIR> import-seed-phrase --network baryon-testnet-mock`.

  ```sh
  ./target/release/neptune-cli import-seed-phrase --network baryon-testnet-mock
  ```

- **Keep it secret.** Anyone with `wallet.dat` or the seed phrase can spend
  the wallet's coins. A test wallet holds coins of no value, but do not reuse
  its seed for anything else.

### Receiving addresses

With the node running, this prints a new address of the wallet each time; all
of them lead to the same wallet:

```sh
./target/release/neptune-cli next-receiving-address
```

Without a running node, `nth-receiving-address <n> generation --network
baryon-testnet-mock` prints the wallet's address number `n`. On the test
network an address starts with `nolgay1` (Neptune's prefix `nolga`, then `y`
for this network) and is about 3,500 characters long: always copy it whole.

## 5. Mining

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
- `--guesser-fraction <F>` (default 0.5) sets the share of the block subsidy
  that the composer gives to the guesser. When one node does both, both shares
  go to its own wallet.

In the log, `Guessed at ... RandomX hashes per second` reports the speed and
`Found valid RandomX work` marks each block found.

The target interval is 588 seconds. The difficulty rises while blocks come
faster than that. On `baryon-testnet-mock`, when 1,176 seconds pass without a
block, the next block may return to the minimum difficulty.

To pause mining and resume it without stopping the node:

```sh
./target/release/neptune-cli pause-miner
./target/release/neptune-cli restart-miner
```

## 6. Rewards and balances

Each block your node finds pays the block's reward to the node's wallet: the
block subsidy (128 coins per block for blocks 1 to 160,814), the block's claim
on the emission pool, if any, and the fees of the transactions it includes,
minus the block's burn. Half of every reward, rounded down to the smallest
unit, is locked for three years (an inherited consensus rule). With the
default settings, on a chain without payments, each block found adds four
outputs of about 32 coins to the wallet: two you can spend at once and two
locked for three years.

With the node running:

```sh
./target/release/neptune-cli confirmed-available-balance
./target/release/neptune-cli unconfirmed-available-balance
./target/release/neptune-cli list-coins
./target/release/neptune-cli wallet-status --table
```

- `confirmed-available-balance` is what you can spend now, counted from
  confirmed blocks; time-locked coins are left out.
- `unconfirmed-available-balance` also counts your transactions that are
  still waiting in the mempool.
- `list-coins` lists the available coins, then the time-locked ones with the
  date each unlocks. It labels amounts `NPT`, the unit name inherited from
  Neptune, until the rename.
- `wallet-status --table` shows the wallet's outputs, spent and unspent, with
  their release dates.

After three blocks, `list-coins` ends like this:

```text
total available: 192.00000000 NPT
total time-locked: 192.00000000 NPT
```

## 7. Sending coins

To pay one address, or several at once:

```sh
./target/release/neptune-cli send-to-many <address>:<amount>
./target/release/neptune-cli send-to-many <address>:<amount> <address>:<amount>
```

Amounts and the fee are in coins. The command prints `Successfully created
transaction` and the transaction's id. The transaction waits in the mempool
(`neptune-cli mempool-tx-count`) until a block includes it.

- **The fee covers the burn.** Each block burns part of its fees
  ([docs/design/emission.md](design/emission.md)). Without `--fee`, the wallet
  pays the least fee that covers the burn of the transaction it builds. With
  `--fee`, it refuses a fee that does not pay the burn and names the least
  fee, for example: `fee 0.00000000 does not pay this transaction's burn; the
  least fee is 0.00045490`. Send again with `--fee` at least that amount, or
  without `--fee`.
- **Early coins are spent like any other.** No coin has to reveal its amount
  when it is spent: the Baryon networks do not use Neptune's lustration rule
  (section 5.5 of the [technical paper](paper/baryon-technical-paper.md)), and
  the inherited option `--accept-lustrations` has no effect on them.
- **The receiver sees it after synchronising.** A payment reaches the
  receiver's wallet once it is in a block and the receiver's node has that
  block; their `confirmed-available-balance` then includes it. A payment
  received this way is not time-locked.

To try it alone, follow "A payment between two wallets of your own" at the
end of section 8.

## 8. Several nodes of your own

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

Peers connect over libp2p only: on TCP port 9801 (`--tcp-port`) and with
QUIC on UDP port 9800 (`--quic-port`). On the Baryon networks the node opens
no listener on the legacy port 9798, and `--peer-port` has no effect. The RPC
port, 9799, listens on 127.0.0.1 only. So a firewall in front of a node that
listens needs to let in only TCP port 9801 and UDP port 9800.

Take care with the listening node:

- It does not use `--restrict-peers-to-list` (which would refuse incoming
  connections), so it accepts any peer that can reach it, up to
  `--max-num-peers`.
- The inherited network stack includes libp2p's UPnP support, with no option
  to turn it off yet: a node listening on a local-network address may ask your
  router to forward its port from the internet. Block TCP port 9801 and UDP
  port 9800 at your router or firewall if you do not want the node reachable
  from outside.
- The test network has no bootstrap entry yet. Once a release names the
  project's seed node, a node without `--restrict-peers-to-list` dials it by
  itself. To keep your listening node off the seed, add `--no-bootstrap`. It
  still learns the addresses its peers tell it, so connect it only to nodes
  of your own.

To run two nodes on one machine, give the second its own data directory and
ports, and point `neptune-cli` at its RPC port:

```sh
./target/release/neptune-core --network baryon-testnet-mock \
  --data-dir ~/baryon-node-2 --rpc-port 19799 \
  --quic-port 19800 --tcp-port 19801 \
  --peer-listen-addr 127.0.0.1 --restrict-peers-to-list \
  --peer /ip4/127.0.0.1/tcp/9801
./target/release/neptune-cli --port 19799 block-height
```

Here the node on the default ports must listen on 127.0.0.1 without
`--restrict-peers-to-list`.

### A payment between two wallets of your own

On one machine, restart your mining node without `--restrict-peers-to-list`,
so that a second node can connect to it:

```sh
./target/release/neptune-cli shutdown
./target/release/neptune-core --network baryon-testnet-mock \
  --peer-listen-addr 127.0.0.1 \
  --tx-proving-capability=singleproof --compose --guess --guesser-threads 4
```

Start the second node as above, with `--data-dir ~/baryon-node-2` and the
ports 19799-19801; it makes its own wallet. Then, in another terminal:

```sh
./target/release/neptune-cli --port 19799 next-receiving-address
./target/release/neptune-cli send-to-many <that address>:1
./target/release/neptune-cli --port 19799 confirmed-available-balance
```

The `--port 19799 next-receiving-address` command asks the second node for an
address of its wallet. `send-to-many` pays 1 coin to it from your mining
node's wallet. Once a block includes the payment and the second node has that
block, the last command shows it.

When nodes lose their connection, each keeps mining alone; when they meet
again, they synchronise and keep the chain with the most work.

## 9. Stopping the node

```sh
./target/release/neptune-cli shutdown
```

Pressing Ctrl+C in the node's terminal also stops it cleanly.

## 10. When the chain changes

A change of the test network's genesis or rules starts a new chain. A node
refuses to start on a data directory that holds a chain of another genesis
block, and says so. To start anew, stop the node, move the `databases/` and
`blocks/` directories of its data directory away, and start it again. Keep
`wallet/`: it holds the wallet's secret.

Coins of a discarded chain are gone. They had no value and they do not carry
over.

## 11. What the seed keeps

There is no public test network yet. When there is one, a release will name
one seed node, run by the project, that new nodes dial to join. This section
says what that seed will keep and what it can see.

The seed will run with `--ephemeral-peer-data`. Then it keeps peer data in
memory only, and loses it whenever it restarts:

- the peers connected to it, while they are connected: IP address and port,
  peer id, connection times and version;
- its address book: up to 1,000 peer ids, with the addresses each one
  announces, its versions and when it was seen;
- the IP addresses it saw each peer connect from, for up to 2,000 peer ids;
- bans, which last 48 hours, at most 10,000 of them;
- bad standings of IP addresses, kept for 48 hours after the last offence,
  at most 10,000 of them;
- the routing table of its peer discovery (Kademlia);
- relay reservations, for an hour each;
- the transactions waiting in its mempool.

On disk it keeps its identity key, the chain, the wallet that every node
makes, and the cookie for its RPC port. With `--ephemeral-peer-data` its log
holds errors only, and the log is to be kept for a short time; a rare error
line can name a peer.

What others can learn through the seed:

- **Your addresses.** Your node tells its peers the addresses it listens on.
  Anyone can ask the seed's peer discovery for the peer ids and addresses it
  knows.
- **Who reaches whom.** A node that cannot be reached directly can be reached
  through a relay: every node offers one unless it runs with
  `--disable-relay-server`, and the seed is to offer it. The seed then sees
  which peer connects to which through it.
- **Who sent a payment.** Like every peer, the seed sees which IP address
  announced each payment to it (section 7.4 of the
  [technical paper](paper/baryon-technical-paper.md)).

The seed's host restarts from time to time, for instance for system updates.
Each restart loses the seed's bans and standings. Nodes dial the seed again
once it is back; a node whose dials keep failing waits longer between them,
two minutes at the start and at most an hour.

Any node on the Baryon networks can use `--ephemeral-peer-data`. Without it,
a node keeps its address book and black list in `network/address-book.json`
and `network/blacklist.json` in its data directory, and the standings of IP
addresses in `databases/banned_ips`. With it, the node refuses to start while
any of these exists, and names them: move them away, then start it again.
