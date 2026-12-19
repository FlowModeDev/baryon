# Protocol upgrades (proposal)

**Status: a proposal. None of this is built.** It must be built, reviewed and
tested before any Baryon main network exists. Only test networks run today,
and their rules change through releases and chain resets.

This document proposes how the rules of a Baryon network change: how a change
is proposed, how miners signal that they are ready, how a change activates, how
emergency fixes ship, and what must change in the consensus code beforehand.
[GOVERNANCE.md](../../GOVERNANCE.md) describes the roles and the decision
process around it.

## How rules are chosen today

- `ConsensusRuleSet::infer_from(network, height)` picks the rule set by network
  and block height (`node/neptune-consensus/src/consensus_rule_set.rs`). Both
  Baryon networks use the last rule set from height 1.
- Every block's claim has an epoch table as public input. It holds at most 8
  epochs (`NUM_EPOCHS` in `node/neptune-consensus/src/block/validity/epoch_table.rs`),
  and appending an epoch is a hard fork.
- The block program (`PredecessorIsValid`) looks for its parent's claim under
  its own program digest and a fixed proof version. Any change to the block
  program therefore breaks the chain of recursive proofs at the change.
- The block header has a `version` field. Under the current rules it must equal
  its copy inside the proof-of-work field (`solo_validate_without_proof` in
  `node/neptune-consensus/src/block/mod.rs`, through
  `ConsensusRuleSet::requires_version_in_pow`); nothing else constrains it. The
  miner sets it: the node's `--guesser-version` option writes it when the node
  guesses (`node/neptune-core/src/application/config/cli_args.rs`).
- The emission parameters (the burn rate, the free weight, the weights per
  input and output, the release divisor and the cap) are compiled into the
  Baryon block program and the node ([emission.md](emission.md)). Changing any
  of them is a network upgrade.

## 1. Baryon Proposals

Every change to consensus starts as a Baryon Proposal, numbered BP-1, BP-2 and
so on, submitted as a pull request. A proposal states:

- the motivation and the exact rule, precise enough to implement twice;
- whether it is a soft fork (it only narrows what is valid) or a hard fork (it
  makes valid something that was not);
- its effect on existing nodes, wallets, stored data and the block program's
  digest;
- the security argument, with sources;
- its activation: a signalled deployment (sections 2 and 3) with its bit, start
  height and timeout, or a fixed height (section 4), and whether the release
  enforces activation at the timeout.

A proposal is discussed in public, implemented with tests, reviewed and
released, as GOVERNANCE.md describes. At least a month should pass between the
release that carries a deployment and the start of its signalling, so that
operators can review and install it.

## 2. Miner signalling

Signals go in the block header's `version` field, which exists today and which
the miner already sets. The scheme follows Bitcoin's version bits:
[BIP9](https://github.com/bitcoin/bips/blob/master/bip-0009.mediawiki) and
[BIP8](https://github.com/bitcoin/bips/blob/master/bip-0008.mediawiki), counted
by block height as in BIP8.

- **Bits.** A version value whose top three bits (of 32) are `001` carries up
  to 29 signal bits; each deployment is assigned one bit. The exact layout is
  part of what must be fixed before a main network (section 6).
- **Windows.** Signals are counted over windows of 2,048 blocks, about 13.9
  days at the target interval of 588 seconds. On the main network this is also
  the RandomX key epoch.
- **States.** Each deployment moves through the BIP9/BIP8 states, evaluated at
  window boundaries: *defined* until its start height; *started* while
  signalling is counted; *locked in* once a window reaches the threshold;
  *active* from its activation height; *failed* if the timeout passes without
  lock-in.
- **Threshold.** Lock-in needs 90% of a window's blocks (at least 1,844 of
  2,048) on the main network. Test networks use a lower threshold, and may use
  shorter windows, so that deployments can be exercised.
- **Activation.** At least 4 windows after the window that locked in, so that
  operators who have not upgraded get about eight weeks of notice.
- **Timeout.** About a year after the start height (27 windows, 55,296 blocks).

## 3. The operators' choice

- Miners only signal readiness. Their signals change nothing by themselves.
- The rules change only on nodes that run a release implementing the
  deployment. A node that has not upgraded keeps enforcing the old rules: after
  a soft fork it still follows the chain; after a hard fork it stays on the old
  chain. For a hard fork, signalling coordinates the switch and protects no
  node that has not upgraded.
- A release may enforce activation at the timeout (BIP8's "lock in on timeout")
  only if its proposal says so, so that operators know when they install it.

## 4. Emergency fixes

Some defects cannot wait for signalling, for example a soundness fix in Triton
VM: an unsound proof system lets someone create coins that nobody can see.

- An emergency fix ships as a release with a fixed activation height, announced
  in advance and set as early as operators can reasonably upgrade.
- Operators still choose to install it. It takes effect only on nodes that run
  it.
- There is no remote switch, alert key or other way to change or stop nodes
  from outside.
- The fix is documented as a Baryon Proposal, written at the same time or right
  after, with the reason signalling was skipped.

## 5. What signalling measures

- **Hash power, not agreement.** A version-bit threshold counts blocks, so it
  measures the share of hash power that signals. With few miners it can be
  reached by a few parties. The proposal, its public review and each operator's
  choice to install a release stay decisive.
- **No coin-holder voting in version 1.** Amounts are hidden, so a vote
  weighted by holdings would need each voter to prove, in zero knowledge, how
  much they hold, without revealing which outputs are theirs or allowing the
  same coins to vote twice. No such mechanism exists in the code, and none is
  planned for version 1.

## 6. What must change in the consensus code before a main network

- **An upgradeable block program.** The block program must accept a parent
  whose claim was made by a different program: the parent's program digest and
  proof version per epoch, taken from the epoch table rather than fixed in the
  program. The epoch table must hold more than 8 epochs, or be extensible
  without a change to the claim's encoding.
- **The meaning of the version field.** The layout of section 2 (which bits
  signal, which values are valid, what the field may hold besides signals)
  must be fixed in consensus, together with the deployment parameters' format.
- **Parameters.** If the emission parameters are to change through a table in
  the claim instead of a new program digest, that table must exist before the
  main network's genesis, because adding it later changes the claim's encoding.

All three are consensus changes, and the external audit that a main network
waits for must cover them.
