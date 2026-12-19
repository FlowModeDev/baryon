# Baryon

Baryon is an experimental proof-of-work cryptocurrency node. It is a fork of
[Neptune Core](https://github.com/Neptune-Crypto/neptune-core), the reference
implementation of Neptune Cash, and keeps its privacy model: amounts, senders
and receivers are hidden by default, within the limits listed in section 8.3 of
the [technical paper](docs/paper/baryon-technical-paper.md), and spending and
block validity are proven with STARK proofs over
[Triton VM](https://github.com/TritonVM/triton-vm).
Baryon changes the proof of work and the issuance rules.

> **Status**
>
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

## What Baryon is

- **Private transactions, inherited from Neptune.** Amounts, senders and
  receivers are hidden by default, with known limits: a receiver identifier
  links the payments sent to one address, and an input hides only among
  outputs of about the same age (technical paper, section 8.3). Transactions
  and blocks carry STARK proofs
  produced with Triton VM; the mutator set hides which outputs a transaction
  spends. See section 3 of the
  [technical paper](docs/paper/baryon-technical-paper.md).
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

The binaries, the data directory, the default ports and the address prefix
still carry Neptune's names (`neptune-core`, `neptune-cli`,
`~/.local/share/neptune/`). They will be renamed before any public network;
the network ids and the name itself are provisional.

## Quick start

Built and tested on Linux x86-64 only. `node/rust-toolchain.toml` pins the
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

Run a local test node that mines on its own chain, starting from genesis, with
no peers:

```sh
./target/release/neptune-core --network baryon-testnet-mock \
  --peer-listen-addr 127.0.0.1 --restrict-peers-to-list \
  --tx-proving-capability=singleproof --compose --guess --guesser-threads 2
```

In another terminal:

```sh
./target/release/neptune-cli block-height
./target/release/neptune-cli confirmed-available-balance
./target/release/neptune-cli shutdown
```

The full guide, with the wallet and running several of your own nodes
together: [docs/running-a-test-node.md](docs/running-a-test-node.md). There is
no public test network yet.

## Documentation

| Document | Contents |
|---|---|
| [docs/paper/baryon-technical-paper.md](docs/paper/baryon-technical-paper.md) | Technical paper (draft): the base protocol, what Baryon changes, security considerations |
| [docs/design/randomx.md](docs/design/randomx.md) | The RandomX proof-of-work rule, its key schedule and the library integration |
| [docs/design/randomx-upstream-branches.md](docs/design/randomx-upstream-branches.md) | What RandomX's `master` branch fixed that the pinned `v1.x` tree has not, commit by commit |
| [docs/design/emission.md](docs/design/emission.md) | Halving schedule, cap, fee burn and the emission pool |
| [docs/design/emission-check/](docs/design/emission-check/) | Independent recomputation of the emission arithmetic |
| [docs/design/upgrades.md](docs/design/upgrades.md) | Proposal for protocol upgrades (not built) |
| [docs/running-a-test-node.md](docs/running-a-test-node.md) | Building, running and mining on a local test network |
| [node/](node/) | The node: Neptune Core v0.21.0 with Baryon's changes |
| [GOVERNANCE.md](GOVERNANCE.md) | How decisions are made and how rules change |
| [CONTRIBUTING.md](CONTRIBUTING.md) | How to contribute |
| [SECURITY.md](SECURITY.md) | How to report a vulnerability |
| [CODE_OF_CONDUCT.md](CODE_OF_CONDUCT.md) | Conduct in the project's spaces |

Documents under `node/` that come from Neptune Core unchanged (for example
`node/docs/` and `node/CHANGELOG.md`) describe Neptune Cash and its networks,
not Baryon.

## Contributing and forks

Issues and pull requests are welcome; see [CONTRIBUTING.md](CONTRIBUTING.md).
Changes to consensus rules follow the process in [GOVERNANCE.md](GOVERNANCE.md).

The Apache License 2.0 allows anyone to fork this code. A fork should use its
own name and its own network ids, so that its nodes and Baryon's do not mistake
each other's chains.

## Security

Report vulnerabilities privately, as described in [SECURITY.md](SECURITY.md).
Do not open a public issue for them. Only test networks exist, and their coins
have no value.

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
