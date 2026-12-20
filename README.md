<div align="center">

<h1 align="center"><img src="docs/assets/banner.svg" width="100%" alt="Baryon: experimental proof-of-work node, a fork of Neptune Core v0.21.0"></h1>

<br>

<a href="#status"><img src="docs/assets/badge-network.svg" height="26" alt="Network: test only"></a>
<a href="#status"><img src="docs/assets/badge-audit.svg" height="26" alt="Audit: none yet"></a>
<a href="LICENSE"><img src="docs/assets/badge-licence.svg" height="26" alt="Licence: Apache-2.0"></a>
<br>
<a href="docs/design/randomx.md"><img src="docs/assets/badge-pow.svg" height="26" alt="Proof of work: RandomX"></a>
<a href="docs/paper/baryon-technical-paper.md"><img src="docs/assets/badge-proofs.svg" height="26" alt="Proofs: STARK over Triton VM"></a>
<a href="node/rust-toolchain.toml"><img src="docs/assets/badge-rust.svg" height="26" alt="Rust 1.100.1, pinned in node/rust-toolchain.toml"></a>

<br>

<a href="#status"><kbd>&nbsp;STATUS&nbsp;</kbd></a>&nbsp;
<a href="#get-baryon-and-keep-it"><kbd>&nbsp;GET&nbsp;BARYON&nbsp;</kbd></a>&nbsp;
<a href="#what-baryon-is"><kbd>&nbsp;WHAT&nbsp;IT&nbsp;IS&nbsp;</kbd></a>&nbsp;
<a href="#how-it-works"><kbd>&nbsp;HOW&nbsp;IT&nbsp;WORKS&nbsp;</kbd></a>&nbsp;
<a href="#quick-start"><kbd>&nbsp;QUICK&nbsp;START&nbsp;</kbd></a>&nbsp;
<a href="#wallet-mining-and-rewards"><kbd>&nbsp;WALLET&nbsp;</kbd></a>&nbsp;
<a href="#documentation"><kbd>&nbsp;DOCS&nbsp;</kbd></a>&nbsp;
<a href="#security"><kbd>&nbsp;SECURITY&nbsp;</kbd></a>

</div>

<br>

Baryon is an experimental proof-of-work cryptocurrency node. It is a fork of
[Neptune Core](https://github.com/Neptune-Crypto/neptune-core), the reference
implementation of Neptune Cash, and keeps its privacy model: amounts, senders
and receivers are hidden on chain by default, and spending and block validity
are proven with STARK proofs over
[Triton VM](https://github.com/TritonVM/triton-vm).
This privacy has limits. For example, an observer connected to many nodes can
often tell which node sent a payment. Section 8.3 of the
[technical paper](docs/paper/baryon-technical-paper.md) lists them.
Baryon changes the proof of work and the issuance rules.

## Status

> [!WARNING]
> - **Under development and unaudited.** The code it inherits states: "This
>   software uses novel and untested cryptography"
>   ([Neptune Core's README at v0.21.0](https://github.com/Neptune-Crypto/neptune-core/blob/v0.21.0/README.md)).
> - **Test networks only.** The only network that runs is a test network with
>   mocked proofs (`baryon-testnet-mock`). Mocked proofs attest nothing: on
>   such a network a modified node can forge balances. Its chain is reset when
>   its rules change.
> - **No main network and no date for one.** A main network waits for two
>   conditions: (1) Triton VM has gone 6 to 12 months without a soundness
>   advisory, counted from the release that fixes the soundness defects
>   announced in December 2026
>   ([announcement](https://talk.neptune.cash/t/467),
>   [fix under review](https://github.com/TritonVM/triton-vm/pull/455));
>   (2) an external audit has covered the Triton VM AIR, the tasm-lib recursive
>   verifier, the consensus programs and the note-encryption KEM.
> - **Test coins have no value.** They are not sold and they never convert into
>   coins of any later network.
> - **Nothing is sold.** There is no premine, no developer allocation and no
>   sale of any kind.

## Get Baryon and keep it

> [!IMPORTANT]
> **There is nothing to buy.** Baryon coins come into existence only as block
> rewards, paid to whoever mines a block. The project sells nothing, takes no
> payment, and holds no coins or keys for anyone.

| Question | Answer |
|---|---|
| **How do I get Baryon?** | Mine it. Build the node, start it on the test network and let it mine with your processor ([quick start](#quick-start)). Each block it finds pays its reward into your wallet. |
| **Where do I open a wallet?** | On your own computer, in the node. The node makes a wallet when it starts without one; `neptune-cli generate-wallet --network baryon-testnet-mock` makes one before that. |
| **Where are my coins kept?** | In that wallet, on your computer. Its 18-word seed phrase is the wallet: `neptune-cli export-seed-phrase --network baryon-testnet-mock` shows it. Write it down and keep it offline. Whoever has it can spend the coins; without it, a lost computer loses them. `neptune-cli import-seed-phrase` rebuilds the wallet from it. |
| **How do I see and use them?** | With the node running, `neptune-cli confirmed-available-balance` shows what you can spend: half of every reward is locked for three years. `neptune-cli next-receiving-address` gives an address to receive at, and `neptune-cli send-to-many` pays ([wallet, mining and rewards](#wallet-mining-and-rewards)). |
| **Is there an app, a website or a phone wallet?** | No. The wallet is the node's own, used with `neptune-cli`. A site, an app or a person that offers Baryon for sale, or to keep it for you, does not come from this project. |

> [!NOTE]
> Today these are **test coins** on a test chain that runs on your computer.
> There is no public network yet, so they exist only on your machine and on the
> machines you connect yourself. Test coins have no value, a reset of the chain
> discards them, and they never become coins of a later main network.

## What Baryon is

<img src="docs/assets/supply.svg" width="100%" alt="Issuance at a glance: a subsidy of 128 coins per block for blocks 1 to 160,814; the subsidy halves every 160,815 blocks, about 3 years at the target interval of 588 seconds; each block may claim the emission pool divided by 2^18 on top of its subsidy; no premine and no developer allocation.">

- **Private transactions, inherited from Neptune.** Amounts, senders and
  receivers are hidden on chain by default. Transactions and blocks carry
  STARK proofs produced with Triton VM; the mutator set hides which outputs a
  transaction spends. See section 3 of the
  [technical paper](docs/paper/baryon-technical-paper.md). The main limits,
  all listed in its section 8.3:
  - The node has no Tor or similar relay. A node sends a new payment straight
    to its peers, so an observer connected to many nodes can often tell
    which node sent it.
  - A receiver identifier links the payments sent to one address.
  - A mining node's rewards go to a fixed address, so the blocks that one
    wallet mined can be grouped.
  - The peers that relay a payment before it is in a block can usually tell
    its change from the payment, and they can still tell after the block.
    A transaction backed by a proof collection also shows them the script
    hashes of the coins it spends; the test network does not relay such
    transactions.
  - An input hides only among outputs of about the same age.
  - The seed node that a test-network release will name is to keep its peer
    data in memory only. Like every peer, it sees which IP address announced
    each payment to it, and through its relay it sees who reaches whom. See
    section 11 of the [guide](docs/running-a-test-node.md#11-what-the-seed-keeps).
- **RandomX mining on ordinary processors.** On the Baryon networks the proof
  of work is [RandomX](https://github.com/tevador/RandomX), an algorithm
  designed for general-purpose CPUs, instead of Neptune's Tip5 hash. In its
  default configuration every node checks the work of every block natively. RandomX cannot run inside Triton VM,
  so on Baryon a block's proof no longer vouches for the work of its ancestors.
  The rule and its consequences: [docs/design/randomx.md](docs/design/randomx.md).
- **Issuance.** New coins are created only as block rewards. Block 1 to block
  160,814 receive 128 coins each, and the subsidy halves every 160,815 blocks
  (about 3 years at the target interval of 588 seconds). All subsidies
  together come to 41,168,512 coins minus 5,950,155 of the smallest unit
  (1 coin = 4 × 10^30 units).
- **A counted fee burn.** Each block burns part of its fees: 2^-20 coin for
  each unit of public weight above 1,024 (50 per input, 5 per output, plus the
  encoded size of the announcements). Consensus counts the burn; a block whose
  fee does not cover it is invalid.
- **The emission pool.** Burned coins, and subsidy that a block leaves
  unclaimed, enter a public pool recorded in every block header. Each block may
  claim, on top of its subsidy, the pool divided by 2^18, so the pool is paid
  back to later blocks slowly (a pool that receives nothing more halves in
  about 3.4 years when every block claims its full amount). Coins minted minus
  coins burned never exceed the sum of the subsidies, provided the proofs are
  sound. Details and proofs: [docs/design/emission.md](docs/design/emission.md).
- **Time locks, inherited.** Half of every block reward and of every fee
  reward, rounded down to the smallest unit, is locked for three years.
- **No premine.** The Baryon networks start with no premine and no claims pool
  (`node/neptune-consensus/src/block/premine.rs`).

> [!NOTE]
> The binaries, the data directory, the default ports and the address prefix
> still carry Neptune's names (`neptune-core`, `neptune-cli`,
> `~/.local/share/neptune/`). They will be renamed before any public network;
> the network ids and the name itself are provisional.

## How it works

<p align="center">
<img src="docs/assets/how-it-works.svg" width="100%" alt="Diagram in two lanes. Consensus: wallets prove transactions with STARK proofs, composers assemble blocks, guessers search RandomX, and every node, in its default configuration, checks the RandomX work natively and verifies the proofs. Emission: each block burns part of its fees into the emission pool, which is recorded in every block header and also receives subsidy a block leaves unclaimed; each block may claim the pool divided by 2^18 on top of its subsidy.">
</p>

<details>
<summary>The diagram in words</summary>

- **Consensus.** Wallets prove transactions with STARK proofs; composers
  assemble blocks; guessers search RandomX. In its default configuration every
  node checks the RandomX work of every block natively and verifies the proofs.
- **Emission.** Each block burns part of its fees. Burned coins, and subsidy
  that a block leaves unclaimed, enter the emission pool, recorded in every
  block header. Each block may claim the pool divided by 2^18 on top of its
  subsidy, so the pool is paid back to later blocks slowly.

</details>

## Quick start

**`01` Build.** Built and tested on Linux x86-64 only. `node/rust-toolchain.toml` pins the
Rust release, which rustup installs on the initial build. On Debian or Ubuntu:

```sh
sudo apt install -y build-essential clang cmake pkg-config libssl-dev \
  libleveldb-dev libsnappy-dev git curl
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y
. "$HOME/.cargo/env"

git clone https://github.com/FlowModeDev/baryon.git
cd baryon/node
cargo build --release -p neptune-cash -p neptune-core-cli
```

**`02` Run.** Run a local test node that mines on its own chain, starting from genesis, with
no peers:

```sh
./target/release/neptune-core --network baryon-testnet-mock \
  --peer-listen-addr 127.0.0.1 --restrict-peers-to-list \
  --tx-proving-capability=singleproof --compose --guess --guesser-threads 2
```

**`03` Query.** In another terminal:

```sh
./target/release/neptune-cli block-height
./target/release/neptune-cli confirmed-available-balance
./target/release/neptune-cli shutdown
```

> [!TIP]
> The full guide, with the wallet and running several of your own nodes
> together: [docs/running-a-test-node.md](docs/running-a-test-node.md). There is
> no public test network yet.

## Wallet, mining and rewards

<img src="docs/assets/wallet-flow.svg" width="100%" alt="Four steps on a test network. 01 Wallet: generate it and back up its seed phrase. 02 Mine: compose and guess with RandomX on your processor. 03 Rewards: half of each reward is locked for three years. 04 Send: pay an address with a fee.">

> [!NOTE]
> There is no public test network yet: you mine on a local chain of your own,
> alone or between machines of your own. Test coins have no value, and a reset
> of the chain discards them.

**`01` Wallet.** The node makes a wallet when it starts without one, so after
the quick start you have one. To make it before the node ever starts, and to
write down its seed phrase (18 words), from `node/`:

```sh
./target/release/neptune-cli generate-wallet --network baryon-testnet-mock
./target/release/neptune-cli export-seed-phrase --network baryon-testnet-mock
```

`generate-wallet` leaves an existing wallet alone and says so.
`import-seed-phrase` rebuilds the same wallet from the 18 words.

**`02` Mine.** Start the node as in the quick start, if you stopped it:
`--compose` builds blocks and `--guess` searches RandomX on `--guesser-threads`
threads.
`neptune-cli pause-miner` and `neptune-cli restart-miner` pause and resume it.

**`03` Rewards.** Each block the node finds pays its reward to the node's
wallet; half of every reward is locked for three years. With the node running:

```sh
./target/release/neptune-cli confirmed-available-balance
./target/release/neptune-cli list-coins
```

**`04` Send.** `neptune-cli next-receiving-address` gives an address of your
wallet. To pay an address:

```sh
./target/release/neptune-cli send-to-many <address>:<amount>
```

Without `--fee`, the wallet pays the least fee that covers the transaction's
burn. A fee you choose yourself must cover the burn too: the wallet refuses a
lower one and names the least fee.

Each step in detail, with restoring a wallet and paying a second wallet of your
own: [docs/running-a-test-node.md](docs/running-a-test-node.md).

## Documentation

| Document | Contents |
|---|---|
| [docs/paper/baryon-technical-paper.md](docs/paper/baryon-technical-paper.md) | Technical paper (draft): the base protocol, what Baryon changes, security considerations |
| [docs/design/randomx.md](docs/design/randomx.md) | The RandomX proof-of-work rule, its key schedule and the library integration |
| [docs/design/randomx-upstream-branches.md](docs/design/randomx-upstream-branches.md) | What RandomX's `master` branch fixed that the pinned `v1.x` tree has not, commit by commit |
| [docs/design/emission.md](docs/design/emission.md) | Halving schedule, cap, fee burn and the emission pool |
| [docs/design/emission-check/](docs/design/emission-check/) | Independent recomputation of the emission arithmetic |
| [docs/design/upgrades.md](docs/design/upgrades.md) | Proposal for protocol upgrades (not built) |
| [docs/design/test-network.md](docs/design/test-network.md) | The test network's difficulty rule, ports, bootstrap entry, chain tag and peer options |
| [docs/running-a-test-node.md](docs/running-a-test-node.md) | Building, running and mining on a local test network; the wallet, rewards and payments; what the seed of a public test network will keep |
| [node/](node/) | The node: Neptune Core v0.21.0 with Baryon's changes |
| [GOVERNANCE.md](GOVERNANCE.md) | How decisions are made and how rules change |
| [CONTRIBUTING.md](CONTRIBUTING.md) | How to contribute |
| [SECURITY.md](SECURITY.md) | How to report a vulnerability |
| [CODE_OF_CONDUCT.md](CODE_OF_CONDUCT.md) | Conduct in the project's spaces |

> [!NOTE]
> Documents under `node/` that come from Neptune Core unchanged (for example
> `node/docs/` and `node/CHANGELOG.md`) describe Neptune Cash and its networks,
> not Baryon.

## Contributing and forks

Issues and pull requests are welcome; see [CONTRIBUTING.md](CONTRIBUTING.md).
Changes to consensus rules follow the process in [GOVERNANCE.md](GOVERNANCE.md).

The Apache License 2.0 allows anyone to fork this code. A fork should use its
own name and its own network ids, so that its nodes and Baryon's do not mistake
each other's chains.

## Security

> [!IMPORTANT]
> Report vulnerabilities privately, as described in [SECURITY.md](SECURITY.md).
> Do not open a public issue for them. Only test networks exist, and their coins
> have no value.

## Licence and credits

Baryon's own code and documents and Neptune Core are under the Apache License
2.0 ([LICENSE](LICENSE)). The vendored RandomX tree is under the BSD 3-Clause
licence, with Argon2 and BLAKE2 parts under CC0; [NOTICE](NOTICE) lists every
third-party part and its licence.

- **Neptune Core** (`node/`, except `node/baryon-randomx/`) is the upstream
  that Baryon forks, imported at v0.21.0 and licensed under Apache-2.0. Its
  licence file names no copyright holder; its crate metadata names Triton
  Software as author. Every
  upstream file that Baryon modified states so in its header, except
  `node/Cargo.lock`, which cargo generates.
- **RandomX** (`node/baryon-randomx/vendor/RandomX/`), by tevador and
  contributors, is vendored unmodified under the BSD 3-Clause licence, with
  parts from the Argon2 reference implementation. See
  `node/baryon-randomx/THIRD-PARTY-NOTICES.md`.
- Triton VM, tasm-lib and twenty-first are dependencies fetched by cargo under
  their own licences.

<br>

<div align="center">
<img src="docs/assets/footer.svg" width="100%" alt="">

<sub>baryon-testnet-mock · test networks only · unaudited · Apache-2.0</sub>

</div>
