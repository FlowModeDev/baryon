<!-- Modified by the Baryon project, 2026: replaced upstream's README. -->

# Baryon node

This folder holds the Baryon node. It is a fork of
[Neptune Core](https://github.com/Neptune-Crypto/neptune-core), the reference
implementation of the [Neptune Cash](https://neptune.cash/) protocol, imported at
release v0.21.0. The crate names, the binaries (`neptune-core`, `neptune-cli`,
`neptune-dashboard`) and most of the code are upstream's; every file that Baryon
changed and that can hold a comment says so at its top.

## What Baryon changes

The changes apply on Baryon's own networks (`baryon-testnet-mock`, the default, and
`baryon`, a placeholder). Neptune's networks keep upstream's rules.

- **Proof of work.** Blocks carry RandomX CPU proof of work instead of Tip5 guessing.
  The rule, its key and input, and the reasons for each choice are in
  `docs/design/randomx.md`; the hashing crate is `baryon-randomx/`.
- **Emission.** The block subsidy halves on a fixed schedule and the total issuance has
  a finite cap. Part of each block's fee is burned, and consensus counts the burn from
  the public counts of the transaction. Burned coins, and coins that a block leaves
  unclaimed, go to the emission pool, which pays them back to later blocks. The
  definition and the arithmetic are in `docs/design/emission.md`.
- **No premine.** The genesis blocks of the Baryon networks hold no premine and no
  redemption fund.

## Status

Baryon is under development and runs only on test networks. There is no main network
and no date for one. On the test network, proofs are mocked: blocks carry no real
STARK proofs. Test coins have no value, are not sold, and never convert into coins of
any future network.

The main network waits for Triton VM to go 6 to 12 months without a soundness advisory,
counted from the release that fixes the defects announced in December 2026, and for an
external audit of the Triton AIR, the tasm-lib recursive verifier, the consensus
programs and the note-encryption KEM.

## Documentation

- `../README.md`: the project overview.
- `../docs/`: the design notes and the technical paper.
- `docs/`: upstream's book on Neptune Core, which describes upstream's networks.

## Building

On Linux x86-64, from this folder:

```shell
cargo build --release
```

The build needs `cmake`, `clang`, a C++ toolchain (for example `build-essential` on
Debian or Ubuntu) and `libssl-dev`. `rust-toolchain.toml` names the Rust release that
the node is built and tested with. Other platforms are not supported yet.

## Licence

Apache License 2.0; see `LICENSE`. Most of this code was written by the authors of
Neptune Core, whose copyright and notices are kept. The vendored RandomX tree has its
own licence; see `baryon-randomx/THIRD-PARTY-NOTICES.md`.
