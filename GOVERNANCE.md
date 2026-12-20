# Governance

This document describes how the Baryon project makes decisions and how the
rules of a Baryon network can change. It describes the project as it is today,
with one maintainer, and the arrangement it aims for.

## Principles

- **Nobody controls the network.** The node holds no administrator key, alert
  key, checkpoint server or kill switch for the Baryon networks. What was
  checked in the code:
  - The only checkpoints, sets of historical block claims accepted without
    verifying their proofs, are upstream's, for Neptune's main network and its
    `testnet-0` (`CHECKPOINT_MAIN` and `CHECKPOINT_TESTNET_0` in
    `node/neptune-consensus/src/proof_abstractions/verifier.rs`, loaded only
    for those two networks by `accept_checkpoint` in
    `node/neptune-archive/src/archival_state.rs`). On the Baryon networks the
    latest checkpoint is the genesis block
    (`ConsensusRuleSet::latest_checkpoint` in
    `node/neptune-consensus/src/consensus_rule_set.rs`).
  - The node's source contains no alert messages, administrator keys or remote
    switches.
  - The list of bootstrap peers is empty for the Baryon networks
    (`baryon_bootstrap_peers` in `node/neptune-primitives/src/network.rs`),
    so a node joins only through the peers its operator names with
    `--peer`, and learns further peers from those it reaches. The test
    network will get one entry, the project's seed node, pinned to the seed's
    key; `--no-bootstrap` makes a node skip it.
  - The release configuration installs no updater
    (`install-updater = false` in `node/dist-workspace.toml`).
- **Every node enforces the rules itself.** In its default configuration a
  node checks every block and transaction it accepts, including the RandomX
  work of every block. Two inherited paths skip checks, and only the node's own
  operator can use them: block import with
  `--disable-validation-in-block-import` and the `set_tip` RPC.
- **Rules change only on nodes whose operators install the change.** No
  release, signal or message can change the rules a running node enforces.
- **Anyone may fork the code.** The Apache License 2.0 allows it. A fork should
  use its own name and network ids.
- **The project's creator has no special rights on the network.** The creator
  mines under the same rules as everyone else and, on a main network, only from
  a start time announced in advance. There is no premine, no developer
  allocation and no sale.

## Roles

- **Contributors** open issues, review, write code, tests and documents.
  Anyone can be a contributor.
- **Maintainers** review and merge pull requests, cut releases and moderate
  the project's spaces. Today there is one maintainer. The goal is several:
  once there are two, no maintainer merges their own change alone, and release
  rights are shared. Contributors with a record of careful review are invited
  to become maintainers.
- **Node operators** decide which release their nodes run, and with it which
  rules they enforce.
- **Miners** produce blocks under the rules of the nodes that accept them.
  Under the upgrade proposal they also signal readiness for a change; they do
  not decide it.

## Decision process

Ordinary changes (bug fixes, tests, documentation, changes that do not alter
validity) go through a pull request and review.

A change to consensus rules, the emission, the proof of work, the peer
protocol or a consensus program's digest follows these steps:

1. **A Baryon Proposal (BP-n).** A written proposal, numbered in order, in a
   pull request: the motivation, the exact rule, the effect on existing nodes
   and data, the security argument with sources, and how it activates.
2. **Public discussion** on the proposal's pull request, open long enough for
   operators and miners to read it.
3. **A reference implementation with tests**, including tests that the rules of
   the other networks stay unchanged.
4. **Review** by maintainers and other contributors; changes to consensus
   programs also by someone who did not write them.
5. **Release.** The change ships in a release with its activation rule.
6. **Activation**, as described in [docs/design/upgrades.md](docs/design/upgrades.md):
   only on nodes that run the release.

A proposal can be withdrawn or rejected at any step. Rejection and its reasons
are recorded on the proposal.

## Protocol upgrades

The upgrade method is a proposal, not yet built, and must be built before any
main network: [docs/design/upgrades.md](docs/design/upgrades.md). In short:

- Ordinary upgrades are announced as Baryon Proposals. Miners signal readiness
  in the block header's version field, counted over windows of 2,048 blocks.
  A change locks in when 90% of a window's blocks signal it on the main
  network, and activates at least four windows later. A proposal that does not
  lock in within about a year times out.
- Signalling measures hash power, not the agreement of users. The proposal,
  its review and the operators' choice to install a release stay decisive.
- Emergency fixes, for example a soundness fix in Triton VM, ship as a release
  with a fixed activation height announced in advance. They too take effect
  only on nodes whose operators install them. There is no remote switch.
- Before a main network, the block program must become upgradeable.

## Releases

Releases are tagged in this repository. Reproducible builds, and signatures by
several independent builders who each rebuild a release from source, are a
goal; they are not in place yet. Until they are, build from source.

## The repository

The repository may move to an organisation with several administrators. Mirrors
are welcome. The source of truth is the repository named in this document and
in [README.md](README.md).

## Changes to this document

Changes to this document follow the same process as a consensus change:
a proposal in a pull request, public discussion, review and a merge.
