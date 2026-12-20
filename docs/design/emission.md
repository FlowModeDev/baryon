# Baryon emission: halving, counted fee burn, emission pool (design specification)

Design note of the Baryon repository; it describes the code of the commit it ships with.

Status: design specification, final, 2026-12-15. Stages 1-4 of section 7.1 are built (the arithmetic, the subsidy without the offset, the native rules with the relay, the mempool, the composer, the upgrader and the wallet, and the program's variant); stages 5 and 6 are not. Baryon runs only as a test network: there is no sale of coins, and test coins have no value and never convert into coins of any later network. There is no main-network date: the main network waits for 6-12 months without a Triton VM soundness advisory (counted from the release that fixes the defects announced in December 2026) and for an external audit of the Triton AIR, the tasm-lib recursive verifier, the consensus programs and the note-encryption KEM.

The `file:line` references below are to the tree the specification was written against (neptune-core v0.21.0 with the Baryon RandomX changes), not to the code as built, so line numbers may be off by some tens of lines; the functions are named with them, and the "As built" notes of section 7.1 describe what the code does where it departs from the text. Every number in this text is recomputed by `docs/design/emission-check/check_final.py` (Python, no project code; see the README next to it). Code facts come from reading the code. Design choices are marked as such, and so are the places where the design is uncertain.

Short file names used below, all relative to the repository root:

| Name | Path |
|---|---|
| mod.rs | `node/neptune-consensus/src/block/mod.rs` (`state/mod.rs` is `node/neptune-core/src/state/mod.rs`) |
| block_height.rs | `node/neptune-primitives/src/block_height.rs` |
| network.rs | `node/neptune-primitives/src/network.rs` |
| data_directory.rs | `node/neptune-primitives/src/data_directory.rs` |
| block_subsidy.rs | `node/neptune-consensus/src/block/validity/block_subsidy.rs` |
| epoch_table.rs | `node/neptune-consensus/src/block/validity/epoch_table.rs` |
| predecessor_is_valid.rs | `node/neptune-consensus/src/block/validity/predecessor_is_valid.rs` |
| baryon.rs | `node/neptune-consensus/src/block/validity/predecessor_is_valid/tests/baryon.rs` |
| block_primitive_witness.rs | `node/neptune-consensus/src/block/validity/block_primitive_witness.rs` |
| guesser_fee_addition_records.rs | `node/neptune-consensus/src/block/validity/guesser_fee_addition_records.rs` |
| burn_of_counts.rs | `node/neptune-consensus/src/block/validity/burn_of_counts.rs` |
| emission.rs | `node/neptune-consensus/src/block/emission.rs` |
| pow.rs | `node/neptune-consensus/src/block/pow.rs` |
| block_body.rs, block_kernel.rs, block_header.rs, block_appendix.rs, block_validation_error.rs, premine.rs, proof_of_work_puzzle.rs | `node/neptune-consensus/src/block/<name>` |
| consensus_rule_set.rs | `node/neptune-consensus/src/consensus_rule_set.rs` |
| transaction_kernel.rs, lock_script.rs | `node/neptune-consensus/src/transaction/<name>` |
| native_currency_amount.rs, native_currency.rs | `node/neptune-consensus/src/type_scripts/<name>` |
| absolute_index_set.rs | `node/neptune-mutator-set/src/removal_record/absolute_index_set.rs` |
| cli_args.rs | `node/neptune-core/src/application/config/cli_args.rs` |
| main_loop.rs, mine_loop.rs, peer_loop.rs | `node/neptune-core/src/application/loops/<name>` |
| proof_upgrader.rs | `node/neptune-core/src/application/loops/main_loop/proof_upgrader.rs` |
| mock_block_generator.rs | `node/neptune-core/src/application/loops/mine_loop/mock_block_generator.rs` |
| rpc/block_info.rs | `node/neptune-core/src/application/rpc/block_info.rs` |
| json_rpc/server/service.rs | `node/neptune-core/src/application/json_rpc/server/service.rs` |
| api/tx_initiation/... | `node/neptune-core/src/api/tx_initiation/...` |
| wallet_state.rs | `node/neptune-core/src/state/wallet/wallet_state.rs` |
| archival_state.rs | `node/neptune-archive/src/archival_state.rs` |
| mempool.rs | `node/neptune-mempool/src/mempool.rs` |
| composer_parameters.rs, coinbase_distribution.rs, mock_block.rs | `node/neptune-wallet/src/<name>` |
| generation_address.rs, symmetric_key.rs, common.rs | `node/neptune-wallet/src/address/<name>` |
| template.rs | `node/neptune-rpc/api/src/model/mining/template.rs` |

Design goals this implements:

- halving with a finite cap;
- a burn that consensus counts publicly;
- burned coins re-enter issuance over time;
- the Baryon networks drop the 21,310-block offset;
- no recovery of coins from lost wallets in version 1.

Design decisions (2026-12-15):

- **D1. Burn rate.** `beta = 2^-20` coin per unit of weight at the test network's start. The burn is small on purpose: it must not make ordinary transfers expensive, and it must not push wallets towards off-chain notifications (2.1). Raising it is a network upgrade (D4). Simulated figures: about 400 coins a year at 10 transfers per block; at most about 0.83 coin per block; a pool from burns of at most about 217,000 coins; half of a burn back in 3.4 years and 90% in 11 (2.5, 3.2).
- **D2. Release divisor.** `K = 2^18`, a shift. The half-life is about 3.4 years when every block claims its full bound (3.2).
- **D3. Voluntary burn.** No voluntary burn counted by consensus in version 1 (2.7).
- **D4. Parameters.** beta, A0, W_IN, W_OUT, K and CAP are compiled into the Baryon block program. Changing them is a network upgrade, whose method is not decided yet (4.5).
- **D5. Rollout.** The intermediate stages are not deployed to a running test network. The test network is reset once after stage 5, together with the rename of the Neptune names it still carries (binaries, data directory, address prefixes, protocol strings): all data is discarded on every node at the same moment. If the rename changes the network ids, which enter the genesis block and the RandomX keys, the network starts again from a new genesis block (4.4, 7.1). Revised on 2026-12-17: the reset was planned without the rename, and combining the two avoids a second reset.

The design keeps the changes to consensus programs as small as it can.

Summary for an implementer:

| Item | Rule |
|---|---|
| Halving subsidy | `H(n) = (128 coins) >> min(floor(n / 160815), 127)` for heights n >= 1 on Baryon networks |
| Cap | `CAP = 164,674,047,999,999,999,999,999,999,999,994,049,845` nau = 41,168,512 coins minus 5,950,155 nau |
| Burn weight | `w = 50*n_inputs + 5*n_outputs + len(encode(announcements))`, in field elements |
| Block burn | `B = beta * max(0, w - 1024)`, with `beta = 2^-20` coin = 3,814,697,265,625,000,000,000,000 nau per word (D1) |
| Fee rule | `fee >= B` (consensus checks the block's total fee). The guesser receives `fee - B`, half of it time-locked as today |
| Emission pool | `P_n = P_(n-1) + H(n) + B_n - C_n`, with `P_0 = 0`, `0 <= P_n <= CAP` |
| Coinbase bound | `0 <= C_n <= H(n) + (P_(n-1) >> 18)`, so K = 2^18 (D2; half-life about 3.4 years under full claims) |
| Where P lives | four free words of the PoW header field next to the six lustration words (zero on the Baryon networks, 5.3), `path_a[H-1][1..5]`, committed by the block hash |
| Who checks | native `Block::validate` / `validate_except_proof` / `solo_validate_without_proof`, and the Baryon variant of `PredecessorIsValid` for the previous block |
| Parameters | compiled into the Baryon variant and `emission.rs`; a change is a network upgrade (D4) |
| Upstream | upstream's program, its snapshot and the `Epoch` struct stay byte-identical |
| Lustration | none on the Baryon networks: the six lustration words of the PoW field are zero in every block, and the epoch's two lustration fields are zero; the layouts are unchanged (5.3) |
| Rollout | intermediate builds are not deployed to a running test network; one reset after stage 5, together with the rename (D5) |

---

## 1. The schedule

### 1.1 Today's code

- Initial subsidy: `INITIAL_BLOCK_SUBSIDY = NativeCurrencyAmount::coins(128)` (node/neptune-consensus/src/block/mod.rs:123).
- Generation length and offset: `BLOCKS_PER_GENERATION = 160815` and `NUM_BLOCKS_SKIPPED_BECAUSE_REBOOT = 21310` (node/neptune-primitives/src/block_height.rs:47-48).
- `BlockHeight::get_generation` computes `(h + 21310) / 160815` and takes no network argument (block_height.rs:61-66).
- The native subsidy `Block::block_subsidy(height)` (mod.rs:705-720) halves once per `get_generation()`. It ignores the epoch table.
- The TASM snippet `BlockSubsidy` computes `128 coins >> min(((h >> s) + offset + 21310) / 160815 + s, 127)`. The 21,310 is compiled in (node/neptune-consensus/src/block/validity/block_subsidy.rs:1-2, 42-103, the push at 59-60). Its Rust twin is `Epoch::block_subsidy` (epoch_table.rs:99-114).
- Units: 1 coin = 4 * 10^30 nau, `NativeCurrencyAmount(i128)`, `MAX_NAU = 42,000,000 coins` (node/neptune-consensus/src/type_scripts/native_currency_amount.rs:50, 74).

### 1.2 The Baryon schedule (the offset is removed)

Let `COIN = 4 * 10^30`, `H_0 = 128 * COIN = 512 * 10^30 = 2^39 * 5^30` nau, `G = 160,815`. On `Network::Baryon` and `Network::BaryonTestnetMock` (`Network::is_baryon_family()`, node/neptune-primitives/src/network.rs:81-83), for every height `n >= 1`:

```
g(n) = floor(n / G)                 (generation; offset d = 0 on Baryon, 21,310 upstream)
H(n) = H_0 >> min(g(n), 127)        (nau, integer shift = floor division by 2^g)
```

The genesis block (height 0) mints nothing. So:

- Generation 0 holds heights 1 to 160,814: 160,814 mined blocks at 128 coins.
- Generation g >= 1 holds heights `160,815*g` to `160,815*(g+1) - 1`: 160,815 blocks at `H_0 >> g`.
- The subsidy halves at heights 160,815, 321,630, ...
- At 588 s per block (network.rs:174-183), one generation lasts 94,559,220 s, about 2.996 years.

The last non-zero generation is 108. `H_0 >> 108 = floor(512*10^30 / 2^108) = 1` nau and `H_0 >> 109 = 0`. Generation 108 starts at height 17,368,020 (about year 323.6). From height 17,528,835 (about year 326.6) on, `H(n) = 0`.

### 1.3 The exact cap

```
CAP = sum_{n>=1} H(n)
    = 160,814 * H_0  +  160,815 * sum_{g=1}^{108} floor(H_0 / 2^g)
```

Use the identity `sum_{g>=1} floor(x / 2^g) = x - popcount(x)`. Here `popcount(H_0) = popcount(5^30) = 37`, so `sum_{g=1}^{108} floor(H_0/2^g) = H_0 - 37`, and:

```
CAP = 160,814*H_0 + 160,815*(H_0 - 37)
    = 321,629 * H_0 - 5,950,155
    = 164,674,047,999,999,999,999,999,999,999,994,049,845 nau
    = 41,168,512 coins - 5,950,155 nau
```

(321,629 * 128 = 41,168,512, and 160,815 * 37 = 5,950,155.) The same formula with the offset gives upstream's 38,440,832 coins - 5,950,155 nau (139,504 blocks in generation 0). `MAX_NAU - CAP` is 831,488 coins plus 5,950,155 nau. So `CAP < MAX_NAU < 2^127 - 1`, with `2^127 - 1 - CAP` = 5,467,135,460,469,231,731,687,303,715,890,055,882 nau (about 1.37 million coins of headroom in i128).

Share of the cap scheduled by time, at exactly 588 s per block: 16.7% after 1 year, 50.0% after 3 years, 75.0% after 6, 89.6% after 10, 99.0% after 20, 99.9% after 30.

`CAP` becomes a named constant, `BARYON_EMISSION_CAP_NAU`, and a unit test recomputes it from `H` (section 6.1).

### 1.4 Code changes for the schedule

1. **node/neptune-primitives/src/block_height.rs:47-66.** Add `pub fn generation_offset(network: Network) -> u64`, which returns 0 when `network.is_baryon_family()` and `NUM_BLOCKS_SKIPPED_BECAUSE_REBOOT` otherwise. Add `pub fn get_generation_on(&self, network: Network) -> u64`, which computes `(h + offset) / G` with `saturating_add`. Rename `get_generation()` to `get_generation_upstream()`, with upstream semantics and documented as upstream-only, so that the compiler lists every remaining caller for review. Today they are consensus_rule_set.rs:621-622 (moves to `get_generation_on`, item 5), mod.rs:707 (replaced, item 4) and the test helper `mined_supply_slow` (mod.rs:3326-3329, upstream-only). Add a test (6.1) that no Baryon path calls `get_generation_upstream()` or reads `NUM_BLOCKS_SKIPPED_BECAUSE_REBOOT` outside `generation_offset`, `mined_supply` and the non-Baryon branch of `premine_and_claims_pool_for` (premine.rs:293-303); a grep in the review checklist covers the same.
2. **block_subsidy.rs.** Turn `struct BlockSubsidy;` into `struct BlockSubsidy { generation_offset: u64 }` with two constructors:
   - `BlockSubsidy::UPSTREAM` (21,310). Its entrypoint string (`neptune_consensus_block_subsidy`) and instructions must stay byte-identical to today's, which keeps upstream's program digest unchanged.
   - `BlockSubsidy::BARYON` (0), with entrypoint `neptune_consensus_block_subsidy_offset_0`. It keeps the same instruction sequence with `push 0 push 0 call {u64_add}` (one code shape, one audit). Dropping those three instructions would be a little shorter, but it would make a second shape.
3. **epoch_table.rs:99-114.** Add `Epoch::block_subsidy_with_offset(&self, height, generation_offset)`. Keep `Epoch::block_subsidy(height)` as `block_subsidy_with_offset(height, NUM_BLOCKS_SKIPPED_BECAUSE_REBOOT)`. Do **not** change the `Epoch` struct (see 4.5).
4. **mod.rs:705-720.** Replace `Block::block_subsidy(height)` with `Block::block_subsidy(network: Network, height)`, defined as `ConsensusRuleSet::epoch_table(network).in_force_at(height).block_subsidy_with_offset(height, generation_offset(network))`. (As built in stage 2, 2026-12-15: it is `emission::scheduled_subsidy(network, height)`, the closed form, so that no caller builds the epoch table; the test `the_block_subsidy_is_the_epoch_tables` compares the two on every network, and fails the day an epoch with a speedup is added.) This removes a latent split between the native code and TASM (native ignored the epoch table). Changing the signature makes the compiler list every caller. Non-test callers:
   - main_loop.rs:702 (log only)
   - rpc/block_info.rs:126
   - wallet_state.rs:1432 (see 5.2)
   - composer_parameters.rs:198 (see 5.2)
   - mod.rs:1223 and 1630
   - block_primitive_witness.rs:475 (test helper)
5. **consensus_rule_set.rs:619-623.** The assertion uses `get_generation()`. Switch it to `get_generation_on(network)`. On Baryon both give 0 at height 1.
6. **Supply schedule (mod.rs:1666-1770).** `mined_supply` and the functions after it hard-code generation 0 as `G - 21310` blocks. Add `pub fn scheduled_supply(network, height) -> NativeCurrencyAmount = sum_{i=1}^{height} H(i)`, computed exactly per generation with a loop of at most 109 steps and no geometric approximation. Use it on Baryon networks and leave `mined_supply` to upstream.

---

## 2. The burn

### 2.1 What is burned

A **base fee** in the style of EIP-1559 (https://eips.ethereum.org/EIPS/eip-1559), with a constant rate `beta`. It is taken out of the block's fee, which is the guesser's reward.

For a transaction kernel `k` (node/neptune-consensus/src/transaction/transaction_kernel.rs:39-66), the **burn weight** is:

```
w(k) = W_IN * len(k.inputs) + W_OUT * len(k.outputs) + len(encode(k.announcements))
W_IN = 50, W_OUT = 5     (words, i.e. BFieldElements)
```

For a block of height `n >= 1` with kernel `k_n`:

```
B_n = beta * max(0, w(k_n) - A0)        A0 = 1024 words ("free weight")
beta = 2^-20 coin per word = 2^12 * 5^30 nau = 3,814,697,265,625,000,000,000,000 nau   (D1)
```

The genesis block has `B_0 = 0`.

Why this weight:

- **It is public and cheap to read.** The counts are vector lengths. The announcement term is the encoded length of one kernel field, which the program already measures (`field_with_size!`) when it hashes the kernel's MAST leaves.
- **It approximates block space in words.** An input's absolute index set is 4 + 45 = 49 words (node/neptune-mutator-set/src/removal_record/absolute_index_set.rs:32-40). An output is one digest of 5 words. Announcements are counted as encoded.
- **It does not change while a transaction waits.** It deliberately does **not** use the encoded length of the inputs. In blocks those are packed (`RemovalRecordList::try_unpack`, mod.rs:996-1000), and their chunk dictionaries change when a transaction is updated to a newer mutator set. A fee fixed at signing must keep covering the burn.
- **It is subadditive under merging.** Counts add exactly. Merging `k` kernels' announcement vectors saves `k-1` length prefixes. So `w(merge(a, b)) <= w(a) + w(b)`. Section 6 tests this, because the mempool and the composer rely on it.
- **It cannot be avoided.** Every variable-size field of the kernel is counted, so a block's burn follows from what it carries. Who pays it can be shifted (2.2); its total cannot.

**What the weight mostly measures.** An on-chain generation-address notification is about 350 words, so in a normal transfer most of the weight (about 700 of 815 words, 2.5) is notifications. Those notifications let a wallet recover its funds from the seed. The alternative, off-chain notification, risks loss of funds, and in version 1 lost coins never come back (3.3 item 6). At `2^-20` a notification costs about 0.00034 coin of burn, which changes nothing for a wallet. This is one reason for D1. If the rate is ever raised, the same upgrade should lower the per-word weight of announcements or give each output a fixed number of free notification words, so that the burn does not push wallets to off-chain notifications.

Why the free weight A0: the block's fee also carries the composer's share of the subsidy for the guesser (composer_parameters.rs:188-221, `guesser_fraction` default 0.5 in cli_args.rs:401-417). A0 covers a coinbase-only transaction of the default composer, so that no part of the subsidy is burned:

- The solo distribution has 2 outputs (node/neptune-wallet/src/coinbase_distribution.rs:97-102), which is 10 words.
- Two on-chain announcements come to about 2 x 30 words with the default `on-chain-symmetric` policy (cli_args.rs:450-465), or about 2 x 350 words with `on-chain-generation` (a lattice KEM ciphertext is `CIPHERTEXT_SIZE_IN_BFES` = 320 words, imported at generation_address.rs:38, plus about 30 words of header and AES-GCM payload; estimate, see 2.6).

1024 words covers both (about 75 and about 715 words). It does not cover every configured distribution: on these estimates, three or more outputs with generation notifications (about 357 words each) go over A0, and so do more than about 27 outputs with symmetric notifications. The excess is then burned out of the guesser's share (2.2). Below A0, nothing is burned. A0 also leaves a small per-block allowance: whatever the coinbase transaction does not use of the 1024 words (about 310 words after a solo coinbase with generation notifications) carries no burn. Both effects are bounded by `beta * 1024`, about 0.00098 coin per block.

### 2.2 Who pays

- **Consensus checks only the block's total.** The rule is `fee >= B` for the block's merged kernel (2.3). Consensus does not check what each transaction contributed. A composer can include transactions that pay no fee (its own, or ones handed to it privately), or add announcements of its own beyond A0. The burn total cannot be avoided, but anyone in the block may pay it, including, through a smaller `fee - B`, the guesser.
- **Users pay under the default software.** A transaction is relayed, accepted into the mempool and merged by the default composer only if `fee >= beta * w(tx)` (2.4). Then `w(block) - A0 <= sum_i w(tx_i)` whenever the composer's own coinbase transaction weighs at most A0, which holds for the default solo distribution. Under these two conditions `B <= sum of user fees`, and the guesser receives `fee - B >= guesser_share + (user fees - beta * sum w_i) >= guesser_share`: the composer's share is not burned. A composer that adds heavy announcements or outputs beyond A0, or a distribution that does not fit A0 (2.1), pays the excess out of what it passes to the guesser. That is its own choice.
- **Including a relayed transaction never lowers the guesser's reward.** It adds `f >= beta * w` to the fee and at most `beta * w` to the burn. Composers get no new reason to leave transactions out.
- **The guesser** receives less of the user fees than today. The burned coins come back to future blocks' coinbases through the emission pool (section 3). Over years, part of the fee reward moves from the guesser of one block to the composers and guessers of later blocks.

### 2.3 Consensus rules

- **New rule 2.y**, parent-free, so it lives in `solo_validate_without_proof`: `block_burn(kernel)` is computable and `kernel.fee >= B_n`, otherwise `BurnNotCovered`.
- **Guesser reward.** `BlockBody::total_guesser_reward` (block_body.rs:202-211) becomes `total_guesser_reward(network)`. Elsewhere it stays `fee`. On Baryon networks it returns `Err(NegativeFee)` for a negative fee as today, `Err(BurnNotCovered)` when `block_burn` is not computable or `fee < B_n`, and otherwise `fee.checked_sub(B_n)`. It never returns a negative amount, so `guesser_fee_utxos` never builds a negative UTXO; this mirrors the program's assert (4.3). `NativeCurrencyAmount`'s `-` operator panics by design (native_currency_amount.rs:397-403), so `checked_sub` is the only correct form. `BlockKernel::guesser_fee_utxos` (block_kernel.rs:56-78) splits `fee - B_n` exactly as today: half, floored, is time-locked for 3 years (block_kernel.rs:40) and the rest is liquid. The TASM snippet `GuesserFeeAdditionRecords` already takes the reward as a stack argument (guesser_fee_addition_records.rs:22-35). It is **unchanged**, and the Baryon variant passes `fee - B` (4.3).

Plumbing cost (the main engineering cost; no smaller safe alternative was found): the block does not know its network. `total_guesser_reward`, `guesser_fee_utxos`, `guesser_fee_addition_records`, `all_addition_records` and `Block::mutator_set_accumulator_after` (mod.rs:687-696) must take `network: Network`. `mutator_set_update` already does (block_kernel.rs:110-126).

- `mutator_set_accumulator_after()` has 173 call sites in 35 files, mostly tests.
- The other four functions have 41 call sites together.
- `ParentBlockInfo::of_block` (predecessor_is_valid.rs:342-365) calls `mutator_set_accumulator_after()` and has no network. It gains `network`, and so do `PredecessorIsValid::parent_block_info` (573-605) and `claim` / `claim_at` (652-709). Their callers know the network: mod.rs:392-393 and 897, `claim_about` (673-683, used by block_appendix.rs:142), and the tests. `parent_block_info` asserts `self.tracks_emission_pool == network.is_baryon_family()`; this is a check on how the program was chosen, not on block data.

These paths run on blocks that have not been validated (`of_block`, wallet scanning, proposal comparison). Every emission function on them is checked arithmetic that returns `Option` or `Result` (4.2), never a panicking operator.

The change is mechanical and compiler-driven. Inferring the network from block contents, or keeping a process-wide network variable, are both rejected: consensus must not depend on heuristics or on global state that tests share.

### 2.4 Mempool, relay, composer, upgrader, wallet

Each check below applies only when `network.is_baryon_family()`. Define `tx_min_burn_fee(k) = beta * w(k)`, with no free weight for a single transaction.

- **Relay policy.** `CliArgs::relay_transaction` and `relay_link_transaction` (node/neptune-core/src/application/config/cli_args.rs:1018-1062) add `fee >= tx_min_burn_fee(kernel)`. This applies to single-proof transactions too, which are "all relayed" today (cli_args.rs:1058-1060). Callers: peer_loop.rs:2524, 2636, 2745.
- **Mempool.** `Mempool::insert` and `insert_link` (node/neptune-mempool/src/mempool.rs:1298, 1466) refuse such transactions, as defence in depth. The mempool already holds the `network` (mempool.rs:333).
- **Composer.** After merging (`create_block_transaction`, mine_loop.rs:639-657), check `kernel.fee >= block_burn(kernel)`. If the check fails, drop the transaction with the lowest fee density and merge again. This cannot happen while the inputs obey the relay rule and subadditivity holds, but a guard costs nothing.
- **Proof upgrader.** When gobbling (cli_args.rs:290-300; main_loop/proof_upgrader.rs), the upgrader adds an output and an announcement. Gobble at most `fee_old - tx_min_burn_fee(k_new)`, and skip the transaction if that amount is below `min_gobbling_fee`.
- **Wallet.** There is no automatic fee estimate today: the user passes a fee (api/tx_initiation/send.rs, api/tx_initiation/builder/transaction_details_builder.rs:104). The builder must compute `w` from the transaction it is about to prove: its inputs, outputs and announcements, including the change output and its announcement. It must refuse a fee below `max(pctx floor, tx_min_burn_fee)` with an error that states the minimum. The RPC and CLI should offer that minimum as the default fee. The bump-fee path (api/tx_initiation/bump_fee.rs) uses the same minimum. As built (2026-12-20): the default fee is built on the Baryon networks; a payment made with `send` or `send-to-many` in the command-line client, or with the RPC interfaces, may leave out the fee, and the wallet then pays the least fee that covers the burn of the transaction it builds, with its inputs, a change output and an on-chain notification for each output.

### 2.5 How beta was chosen (D1)

**Method.** Set beta to the largest power of two in coins at or below `F_ref / w_ref`, where:

- `F_ref` is the existing default relay minimum for a two-input transaction: `2 x 0.0005 coin` (`min_relay_pctx_fee_per_input`, cli_args.rs:302-311);
- `w_ref` is the measured weight of a reference transfer: 2 inputs, 2 outputs, one generation-address announcement for the recipient and one for the change.

Estimate: `w_ref = 100 + 10 + about (1 + 2*(350+2)) = about 815` words, or about 500 words with a symmetric change notification. So `F_ref / w_ref` is between 1.2e-6 and 2.0e-6 coin per word. The largest power of two at or below the lower end of that range (`w_ref = 815`) is `2^-20` (9.54e-7); the upper end would allow `2^-19`. D1 takes the lower one, so that the burn stays at or below today's minimum for the heavier variant too.

Effects on what a transaction must pay (estimates until 6.1 measures them):

- A 2-input transfer burns about 0.00047-0.00078 coin, at or below today's relay minimum of 0.001 coin. For it, the burn takes up to the whole relay minimum but does not raise it.
- A 1-input transfer with two generation-address notifications (about 765 words) needs about 0.00073 coin, above today's 0.0005 coin floor for one input, by about 46%. With a symmetric change notification (about 445 words) it needs about 0.00042 coin, below the floor.
- Single-proof transactions have no fee floor today (cli_args.rs:1058-1060). They now need `beta * w`, about 0.0004-0.0008 coin for a normal transfer.
- A transaction that relies on a third-party proof upgrader with default settings already pays at least about 0.0167 coin (`min_gobbling_fee` 0.01 divided by `gobbling_fraction` 0.6, cli_args.rs:290-300). The burn is about 5% of that before the upgrade and about 7% after it, because the upgrader adds an output and an announcement.

Effects on the chain (simulated, full claims, 588 s blocks):

- A full block (1,000,000 words minus a proof of about 130,000-160,000 words, mod.rs:100-111, consensus_rule_set.rs:519-531) burns at most about 0.80-0.83 coin. That is under 0.7% of a 128-coin subsidy.
- 10 reference transfers per block (with a generation-notified coinbase) burn about 0.0075 coin per block: about 400 coins a year, about 12,000 coins in 30 years, about 0.03% of the cap. The pool from burns then tends to about 1,960 coins.
- The pool from burns can never exceed about 217,000 coins (`K` times the 0.83-coin maximum), about 0.5% of the cap.

What a higher rate would do (for a later upgrade, D4): a burn of 10 coins per block in full blocks needs a rate about 12 times higher (just under 2^4); a burn of 1 coin per block at 10 transfers per block needs about 134 times (between 2^7 and 2^8). At 2^4 times the rate a reference transfer must pay about 0.012 coin; at 2^8 times, about 0.2 coin. Such a change would also need the announcement weighting of 2.1.

A power of two in coins is an exact integer in nau (`2^-20 coin = 2^12 * 5^30` nau).

**Measurement before the main network.** The announcement sizes are estimates (2.6). The weights of 1-input and 2-input transfers are measured with a unit test (6.1). If they differ much from the estimates, the rate is revisited before the main network's genesis. A dynamic base fee in the style of EIP-1559 (adjusted from block fullness, denominator 8) is left for later. It would need a second counter, and four more free words exist at `path_a[H-3][0..4]` (4.1).

### 2.6 Not sure

- The announcement sizes are estimates from the code (generation_address.rs:439-460, symmetric_key.rs:257-268, common.rs:97-115). The bincode payload of a UTXO plus sender randomness is estimated at about 200 bytes. Measure them.
- The exact BFieldCodec layout of `Vec<Announcement>`: the subadditivity claim assumes one length prefix per vector and one size word per element. Test it, do not assume it.

### 2.7 Voluntary burn counted by consensus: not in version 1 (D3)

Decision D3: no voluntary burn counted by consensus in version 1. Reasons:

- It needs either:
  - (a) a new announcement flag that reveals the opening of one of the transaction's own outputs to `LockScript::burn()` (node/neptune-consensus/src/transaction/lock_script.rs:141-148), together with a new snippet in the Baryon variant that recomputes the commitment and finds it among the outputs. The flag must not collide with `LUSTRATION_FLAG` (transaction_kernel.rs:32) or the retirement flag.
  - or (b) a public `burn` field in the transaction kernel, which changes the kernel's encoding and therefore every transaction and block program.
- Both widen the audit surface, and the fee burn already meets the design goal of a burn that consensus counts publicly.
- Users can still burn as today, by paying to `LockScript::burn()`. Consensus does not count such burns, and the node lists none on Baryon (5.4).

Option (a) can come later as an addition to the Baryon variant, which is a network upgrade (D4); the pool rule (section 3) already takes any counted burn `B_n`.

---

## 3. Burned coins re-enter issuance: the emission pool

### 3.1 Definitions

`P_n` is the public **emission pool** after block n, in nau. `P_0 = 0` (genesis). For each block of height `n >= 1`, with coinbase `C_n` (taken as 0 when the kernel's `coinbase` is `None`) and burn `B_n` from 2.1:

```
K       = 2^18 = 262,144              (release divisor; R_n is a right shift; D2)
R_n     = P_(n-1) >> 18               (release; floor(P_(n-1) / K))
rule:     0 <= C_n <= H(n) + R_n      (replaces "C_n <= H(n)")
update:   P_n = P_(n-1) + H(n) + B_n - C_n
rule:     P_n <= CAP                  (sanity bound; never binds on a sound chain)
```

No better update rule was found: it is the only linear rule that both (a) sends unclaimed subsidy and burns to the pool and (b) makes the identity of 3.3 exact.

Rounding: only the release floors. Its remainder stays in the pool, so no nau is ever created or lost by rounding. When `P < K` (262,143 nau or less, about 6.6e-26 coin) the release is 0 and that remainder stays in the pool for good.

### 3.2 K and the half-life (D2)

If no new burns arrive and miners claim the full bound, `P` shrinks by the factor `(1 - 1/K)` per block. With `K = 2^18`:

- the half-life is `K ln 2`, about 181,704 blocks, about 3.39 years;
- after one generation, 54.1% of the pool is left;
- of a single burn, 50% is back in about 3.4 years, 90% in about 11.2 and 99% in about 22.5; the mean delay is `K` blocks, about 4.9 years.

These figures hold only while every block claims its full bound. A block that claims less leaves the difference in the pool and slows the release (3.3 item 6).

The half-life of exactly one generation needs `K = 1 / (1 - 2^(-1/160815))`, about 232,007.5. A divisor of 232,007 gives 2.996 years and leaves 49.99992% after one generation.

Decision D2: **K = 2^18**. The release is then `u128 >> 18`, done by tasm-lib's `u128::shift_right_static`, an existing library snippet. A divisor of 232,007 needs a division in TASM. tasm-lib 9.1.1 has no u128 division (`src/arithmetic/u128/`: lt, overflowing_add, safe_add, safe_mul, shift_left, shift_left_static, shift_right, shift_right_static, sub). So the program would have to divine the quotient and remainder and check `q*K + r = P, r < K`: about 30 more instructions, two non-deterministic words, and one more audit item. Both choices give a half-life of about three years; matching one generation exactly does not justify the extra code.

At steady state, with an average burn `b` per block and miners claiming the full bound, `P` tends to `K*b` and the release tends to `b`. Burned coins come back at the rate they are burned, smoothed over years. Examples: 0.8 coin burned per block gives a pool of about 209,715 coins in the long run; the 0.83-coin maximum of D1 gives about 217,000 coins (about 0.5% of the cap); 10 reference transfers per block (about 0.0075 coin) give about 1,960 coins.

### 3.3 Invariants and proofs

Let `M(n) = sum_{i=1}^{n} H(i)` (scheduled supply), `I(n) = sum C_i` (minted) and `D(n) = sum B_i` (burned).

1. **The identity `I(n) - D(n) = M(n) - P_n`.** By induction: `P_n - P_(n-1) = H(n) + B_n - C_n`, and `P_0 = 0`.
2. **`P_n >= 0`.** `C_n <= H(n) + R_n` gives `P_n = P_(n-1) - R_n + (H(n) + R_n - C_n) + B_n >= P_(n-1) - R_n >= 0`, because `R_n <= P_(n-1)` when `P_(n-1) >= 0`. The base case is `P_0 = 0`.
3. **Issued minus burned never exceeds the cap.** By 1 and 2, `I(n) - D(n) = M(n) - P_n <= M(n) <= CAP`.
4. **The pool never exceeds the cap on a sound chain.** Every coin in existence came from a coinbase, and every burn removes coins that existed: `fee >= B`, and by the NativeCurrency type script (node/neptune-consensus/src/type_scripts/native_currency.rs:880-938) the fee is paid from inputs plus coinbase. So the total amount of all unspent outputs, `I(n) - D(n)`, is `>= 0`, which gives `P_n <= M(n) <= CAP`. This depends on the soundness of the proofs. The rule `P_n <= CAP` makes the bound hold for the arithmetic even if soundness fails, so overflow never depends on soundness.
5. **Overflow.** All amounts are nau in i128 or u128.
   - `P_(n-1) <= CAP`, by the rule, inductively.
   - `H(n) <= H_0 = 5.12e32`.
   - On a valid block, `w <= 50 * 2^14 + 5 * 2^14 + 1,000,000 = 1,901,120 < 2^21`, because inputs and outputs are capped at 2^14 (mod.rs:111; rules 2.j, 2.k) and the block is capped at 1,000,000 words (consensus_rule_set.rs:500-513, rule 1.e).
   - So `B_n <= beta * 1,901,120`, about 1.81 coins (`< beta * 2^21 = 2 coins < 2^103` nau).
   - Hence `P_(n-1) + H(n) + B_n <= CAP + 130 coins < 2^127 - 1`. The headroom is 1.37 million coins, so no i128 sum overflows.
   - `P_(n-1) + H(n) - C_n >= 0` by the coinbase rule, so no subtraction underflows.
   - `H(n) + R_n <= 128 + CAP/2^18`, about 285.05 coins.
   - **Where the bound on `w` holds.** Natively, rule 2.y runs after 1.e (mod.rs:1200-1203), but `block_burn` is also called on blocks nobody has validated (2.3). So the native functions compute `w` with checked u64 arithmetic and `beta * w'` with checked i128 arithmetic, and return `None` on overflow or when the burn exceeds `MAX_NAU`; rule 2.y and `total_guesser_reward` turn `None` into `BurnNotCovered`. In the program, the burn is computed in `mutator_set_after_prev_block`, before 1.e, 2.j and 2.k run in `prev_block_epoch_rules` (4.3). There the bound comes from those rules later in the same execution, which every mined parent reaches because the activation height is 1 (4.3, Placement). The burn snippet only has to rule out wrap-around in the field: it asserts that each of `n_in`, `n_out` and `L` is a u32, so that `50*n_in + 5*n_out + L < 2^38` is exact, and then that `w < 2^32`.
   - With `w' < 2^32`, `beta * w' < 2^127`, so the u128 multiplication cannot overflow. The TASM still uses tasm-lib's `safe_add` and `safe_mul`, which crash on overflow, and the native code uses `checked_*` with explicit errors. A forged block reaches this arithmetic **before** its proof is checked (mod.rs:910-911, "proof verified last"), so the native code must never panic.
   - `P <= CAP < MAX_NAU`, so `P` is always a valid `NativeCurrencyAmount`.
6. **Coins that come back.** The emission pool releases two kinds of coins: coins burned by the fee rule, and subsidy that a composer left unclaimed. It does **not** recover coins in lost wallets. With the mutator set, consensus cannot tell which outputs are unspent, and spending needs the recipient's receiver preimage (node/neptune-mutator-set/src/removal_record/absolute_index_set.rs:85-117). Lost coins stay where they are, and the cap is not raised to compensate. The default composer always claims the full bound (5.2), so with it the pool is fed almost only by fee burns, which are small (2.5). Under-claiming, not burning, decides the size of the pool when composers depart from that default. In simulation, composers that claim 90% of the bound leave a pool of about 1.7 million coins with a release of about 6.4 coins per block by year 5. A composer that claims only `H`, as upstream-derived or un-updated software would, never takes the release, so burns pile up in the pool until some composer claims them. The invariants hold in both cases, but issuance then differs a lot from the halving table. This is why every Baryon composer path must use `max_coinbase` (5.2) and why the main supply figure is the net issued amount `M(h) - P_h`, read from the chain (5.4).

### 3.4 Effect on miners as the subsidy shrinks

The regime in which the release matters next to the subsidy starts decades before the subsidy ends (after about year 327). `H` is 0.125 coin around year 30. It falls below the burn of 10 reference transfers per block (about 0.0075 coin) from generation 15, about year 45, and is about 0.00012 coin around year 62. From then on, the coinbase bound is mostly `R_n`, the smoothed release of past burns, and the guesser receives `fee - B`.

With full claims the release tends to the average burn `b`, with a mean delay of about 4.9 years (3.2). So the part of the block reward that does not depend on the fees of one block is about as large as the burned share of fees. At `beta = 2^-20` that share is small: about 5-7% of a fee of 0.0167 coin, or about 0.0075 coin per block at 10 transfers per block. Smoothing the reward would soften the variance that gives miners a reason to fork blocks that carry large fees (M. Carlsten, H. Kalodner, S. M. Weinberg and A. Narayanan, "On the Instability of Bitcoin Without the Block Reward", ACM CCS 2016, https://www.cs.princeton.edu/~arvindn/publications/mining_CCS.pdf), but at this rate the effect is small. It becomes material only if the rate is raised (D1, D4). This is inference from the simulation of the pool; no simulation of miner behaviour has been done.

---

## 4. Where the state lives and how it is checked

### 4.1 Storage: the PoW field

- **The free words.** `LustrationStatus { counter: NativeCurrencyAmount, max_lustrating_aocl_leaf_index: u64 }` (pow.rs:28-40) occupies `path_a[H-2][0..5]` and `path_a[H-1][0]` (pow.rs:355-386, `H = POW_MEMORY_TREE_HEIGHT = 29`). The version sits in `path_a[H-3][4]` (pow.rs:389-399). So `path_a[H-1][1..5]` (4 words) and `path_a[H-3][0..4]` (4 words) are free. On the Baryon networks the six lustration words are zero in every block (5.3); they keep their place, so nothing below moves.
- **Where P goes.** Store `P_n` as the BFieldCodec encoding of a `NativeCurrencyAmount` (4 u32 limbs) in `path_a[H-1][1..5]`. In memory these words follow the lustration status directly: the pointer is `path_a + 5*(H-2) + 6`.
- **Commitment.** The PoW field is part of the header, so the header's MAST hash and `Block::hash()` commit to it. On RandomX networks, the work input `X` is that hash (docs/design/randomx.md, section 2, work rule steps 4-5). The miner changes only `pow.nonce`; the composer's lustration status and version, and now `P`, stay (docs/design/randomx.md, D9).
- **A header field instead?** Rejected. It changes `BlockHeader`'s encoding and static length, which upstream's program reads (predecessor_is_valid.rs:237-239, 844-857). That would change upstream's digest.

New code in node/neptune-consensus/src/block/pow.rs, next to `lustration_status` (pow.rs gets an Apache-2.0 change notice like the other modified files; it had none before):

- `pub fn emission_pool(&self) -> Result<NativeCurrencyAmount, PowValidationError>` is a pure decoder of the 4 words. It fails if a limb is 2^32 or more (u128 decoding) or if the result is negative (top bit set; `NativeCurrencyAmount` decodes a u128 and casts it to i128, native_currency_amount.rs:63-69). It does **not** check the cap: that is rule 2.z (4.2), so that the native code and the program reject the same headers with the same errors. New `PowValidationError::CannotParseEmissionPool`, appended after `CannotParseLustrationCounter` (pow.rs:487-492), because the error IDs are `1_000_800 + discriminant` (pow.rs:494-498).
- `pub(super) fn set_emission_pool(&mut self, p)` writes the 4 words and keeps `path_a[H-1][0]`, the last word of the lustration status. The existing `set_lustration_status_raw` already keeps `path_a[H-1][1..5]` (pow.rs:367-377), so the two setters do not disturb each other.
- Every place that builds a PoW field from scratch must copy `P` the way it copies the lustration status and version:
  - `Guesser::new` (pow.rs:200-226). Upstream's Tip5 path does not need it on Baryon, but keep the API symmetrical.
  - `satisfy_mock_pow` (mod.rs:1525-1546)
  - `block_template_invalid_proof_from_witness` (mod.rs:1821-1930)
  - `BlockHeader::template_header`, which starts from `Pow::default()` (block_header.rs:148-180)
  - the test helpers around mod.rs:2286.
- **Genesis.** Its PoW field is all zeros, so `P_0 = 0`. Add a test for each Baryon network that `genesis.header().pow.emission_pool() == Ok(0)`.

### 4.2 Native checks

New module `node/neptune-consensus/src/block/emission.rs` (Baryon-only, with an Apache-2.0 change notice like the other modified files). It holds the constants of 2.1 and 3.1 (D4: compiled in) and these pure functions:

```rust
pub const BARYON_EMISSION_CAP_NAU: i128 = 164_674_047_999_999_999_999_999_999_999_994_049_845;
pub const POOL_RELEASE_SHIFT: u32 = 18;
pub const BURN_NAU_PER_WORD: i128 = 4096 * 931_322_574_615_478_515_625; // 2^12 * 5^30
pub const BURN_WORDS_PER_INPUT: u64 = 50;
pub const BURN_WORDS_PER_OUTPUT: u64 = 5;
pub const BURN_FREE_WORDS: u64 = 1024;

pub fn burn_weight(k: &TransactionKernel) -> Option<u64>;                        // 2.1, checked u64
pub fn block_burn(k: &TransactionKernel) -> Option<NativeCurrencyAmount>;        // beta * max(0, w - A0); None on overflow or > MAX_NAU
pub fn tx_min_burn_fee(k: &TransactionKernel) -> Option<NativeCurrencyAmount>;   // beta * w; same
pub fn pool_release(pool: NativeCurrencyAmount) -> NativeCurrencyAmount;            // pool >> 18 (pool >= 0)
pub fn max_coinbase(network, height, parent_pool) -> NativeCurrencyAmount;          // H + release
pub fn next_pool(parent_pool, subsidy, burn, coinbase) -> Option<NativeCurrencyAmount>; // checked i128; None if it overflows or is < 0; no cap check
```

`ParentBlockInfo` (predecessor_is_valid.rs:316-337) gets `pub emission_pool: Option<NativeCurrencyAmount>`. Its only meaning is "the parent's pool, or `None` if it did not parse"; it says nothing about the layout. The program variant decides the layout, as it does for the lustration status:

- `parent_block_info` (573-605) passes `self.tracks_emission_pool` and `network` to `of_block` (342-365). On the Baryon variant, `of_block` reads the pool with `emission_pool().ok()`; on upstream networks it sets `None`. `parse_output` fills it from the claim for the Baryon layout.
- `encode` (370-390) becomes `encode(&self, tracks_emission_pool: bool)`. With the flag set it appends 4 words after `activation_parent_hash`: the pool's encoding, or 4 zero words when the pool is `None`, just as an absent lustration status takes its width in zeros (373-375). Its length assertion (384-388) compares against the variant's `output_len()`. A Baryon parent with an unparsable pool therefore never produces a short output and never panics; the native rule refuses it through `BadEmissionPoolEncodingOfParent`, and the program through `BadEmissionPoolEncoding` in `rule_2m_prev`.
- `output_len`, `parse_output` and `is_own_claim_about` (521-559, 613-637) become methods of `&self`: the Baryon output is the upstream layout plus 4 words, and every existing offset stays the same. The TASM uses the same `self.output_len()` (4.3, `find_own_claim`).

Changes to the native rules in mod.rs (the existing ones are 2.a to 2.x, and they are numbered in comments). Each applies only when `network.is_baryon_family()`:

- **`solo_validate_without_proof` (mod.rs:1175-1294).**
  - Rule 2.g, lines 1223-1234, keeps `NegativeCoinbase`. Its upper bound becomes the strongest one that needs no parent: `C <= H(n) + (BARYON_EMISSION_CAP_NAU >> 18)`. That keeps `solo_validate` "exactly the subset of `validate`'s rules that does not mention the previous block" (doc at 1143-1157).
  - New 2.y: `block_burn(kernel)` is `Some(B)` and `fee >= B`, otherwise `BurnNotCovered`. Place it after 2.i (1236-1239).
  - New, in the parent-free part of 2.z: `self.header().pow.emission_pool()` decodes, otherwise `BadEmissionPoolEncoding`.
- **`validate_except_proof` (mod.rs:915-1141).** New 2.z, after the lustration block at 1045-1138, which does not run on the Baryon networks (5.3). The three checks run in the same order as in the program (4.3): coinbase bound, then pool equality, then cap.

```rust
let parent_pool = parent.emission_pool.ok_or(BadEmissionPoolEncodingOfParent)?;
let pool = self.header().pow.emission_pool().map_err(|_| BadEmissionPoolEncoding)?;
let subsidy = Block::block_subsidy(network, new_height);
let coinbase = self.body().transaction_kernel.coinbase.unwrap_or_default();
if coinbase > max_coinbase(network, new_height, parent_pool) { return Err(CoinbaseTooBig); } // 2.g on Baryon
let burn = block_burn(&self.body().transaction_kernel).ok_or(BurnNotCovered)?;              // Some after 2.y
let expected = next_pool(parent_pool, subsidy, burn, coinbase).ok_or(EmissionPoolMismatch)?;
if pool != expected { return Err(EmissionPoolMismatch); }
if pool.to_nau() > BARYON_EMISSION_CAP_NAU { return Err(EmissionPoolAboveCap); }
```

`next_pool` returns `None` only on i128 overflow or a negative result. Neither can happen after the coinbase check with a parent pool at or below `CAP`, but both are still checked; a header cannot match a result that does not exist, so `None` is reported as `EmissionPoolMismatch`.

New `BlockValidationError` variants are appended **after** `TipWithoutAncestorsOnRandomX` (block_validation_error.rs:173-181), in this order:

- `BurnNotCovered`
- `BadEmissionPoolEncoding`
- `BadEmissionPoolEncodingOfParent`
- `EmissionPoolMismatch`
- `EmissionPoolAboveCap`

Their TASM error IDs are `1_000_700 + discriminant` (192-194). The file's own header (lines 1-4) says new variants must go last; its change notice is extended to name them.

**Error IDs of the two implementations.** For a block that breaks exactly one rule, the native code and the program report the same error. A block that breaks several may get different errors, as with the existing rules: the program runs 1.f, 1.b, 1.a, 2.g, 2.h, 2.i and 2.c in `rules_for_mined_parent` (predecessor_is_valid.rs:2760-2797), then the burn in `mutator_set_after_prev_block`, then 0.b-0.f, 1.e, 2.j and 2.k in `prev_block_epoch_rules`; the native code runs 0.b-0.f earlier, then 1.e before 2.y. For example, an oversize block with `fee < B` is `MaxSize` natively and `BurnNotCovered` in the program. Both refuse it. The agreement tests (6.2) compare error IDs only for inputs that break one rule, and accept or reject for all inputs. As built (stage 4), the variant's own order is: `rules_for_mined_parent` without 2.g (whose subroutine is empty in the variant); the burn in `mutator_set_after_prev_block`; `rule_2m_prev`, the lustration status and then the pool's encoding; then, in `prev_block_epoch_rules`, 0.b-0.f, 2.t, the lustration rules and `emission_pool_prev` (2.g, the pool's sum, the cap), before 1.e, 2.f, 2.j-2.l and 2.s. Since the removal of lustration (5.3), `rule_2m_prev` checks that the six lustration words are zero before the pool's encoding, and the variant runs neither those lustration rules nor 2.s. So a block whose coinbase is above `H + (CAP >> 18)` and whose fee is below its burn is `CoinbaseTooBig` natively (2.g runs before 2.y in `solo_validate_without_proof`) and `BurnNotCovered` in the program; both refuse it.

`validate_tip` stays refused on RandomX networks (mod.rs:852-857). Every Baryon block is therefore validated with its parent, through `validate`.

### 4.3 The Baryon variant of `PredecessorIsValid`

`PredecessorIsValid` checks the previous block N. It finds the fields of N's predecessor in N's own claim output, which N's proof vouches for (docstring at 256-292). So `P_(N-1)` must be in that output: hence the 4 appended words.

**New compile-time flag.** `tracks_emission_pool: bool` in `PredecessorIsValid` (294-310), next to `asserts_prev_block_work`. `for_network` (413-418) sets it to `network.is_baryon_family()`. `new()` keeps both flags upstream's, so upstream's program is byte-identical. Since the removal of lustration, the flag also turns the lustration rules off (5.3).

**The digest cache.** `PredecessorIsValid::hash()` (2940-2953) caches digests in four `OnceLock` cells keyed on `(verifies_prev_block_proof, asserts_prev_block_work)`. With a third flag it must have one cell per combination of all three (eight cells, or a cache keyed on the whole struct). Otherwise two different programs share a cell, and whichever is hashed earlier in a process wins: the required claim's digest would depend on the order of calls, with no error. docs/design/randomx.md, D7, set the same requirement for the second flag. A test (6.4) checks that every combination's cached digest equals `program().hash()`.

**Allocations and imports.** `burn_prev_alloc`, then `pool_prev_alloc` directly after it, and the new imports (tasm-lib's u128 `shift_right_static::<18>`, `safe_mul`, `safe_add`, `lt`, and `BlockSubsidy::BARYON` in place of upstream's `BlockSubsidy`) exist only when `tracks_emission_pool` is set. They come after every existing allocation and import, that is after the conditional `MeetsThreshold` import (808-812), except `BlockSubsidy::BARYON`, which takes upstream's import slot (756) with its own label. `kmalloc` addresses depend on allocation order (725-788), so an allocation placed earlier would shift every later static address and change many subroutines. The variant's existing imports (`I128Lt` at 755, `U128Sub` at 764) are reused.

TASM changes, all under `if self.tracks_emission_pool`, with the `match`/`Vec::new()` pattern already used for `prev_block_meets_threshold` (2399-2420):

| Subroutine (label suffix) | Where | Change in the variant |
|---|---|---|
| `block_burn_prev` (**new**) | called from `mutator_set_after_prev_block` | Reads `n_in` (inputs length word), `n_out` and the size `L` of `announcements` (`field_with_size!`) from the previous kernel (`prev_block_txk`, as in 1694-1695 and 1907-1908). Asserts that each of `n_in`, `n_out` and `L` is a u32 (`split`, high limb 0), so that `w = 50*n_in + 5*n_out + L < 2^38` is computed in the field without wrap-around; then asserts `w < 2^32`. Both asserts use error `BurnNotCovered`; a block that fails them also fails 1.e, 2.j or 2.k, which run later in the same execution and give the real bounds (3.3 item 5). Computes `w' = (A0 < w) ? w - A0 : 0` (u32 `lt`), multiplies by `1 - prev_block_is_genesis` (the flag stored at 2846-2847 before the call at 2851), then `B = u128 safe_mul(w', beta)`. Writes `B` to `burn_prev_alloc` (kmalloc 4). |
| `mutator_set_after_prev_block` (1737-1770) | changed | After reading `[fee]` (1742-1743): call `block_burn_prev`, assert `!(fee < B)` with `I128Lt` (already imported at 755) and error `BurnNotCovered`, then `fee - B` with `U128Sub` (imported at 764), and pass that to `guesser_fee_addition_records` (unchanged snippet). The fee is non-negative here: `rule_2i_prev` ran before it in `rules_for_mined_parent` (2787), and genesis has fee 0. |
| `rule_2g_prev` (1921-1932) | emptied | The bound moves to `emission_pool_prev`, which needs `P_(N-1)`. With it go `coinbase_is_within_subsidy` (1787-1811) and the upstream `BlockSubsidy` import. The variant keeps no code it never calls, as at 808-812. |
| `rule_2m_prev` (2442-2456) | extended | Also reads the 4 pool words after the lustration status and asserts that each is a u32 (`split`, high limb 0) and that the top limb is below 2^31 (a non-negative amount), with error `BadEmissionPoolEncoding`. This is exactly the native decoder of 4.1. It runs for every previous block, genesis included (its zeros pass), and stores the 4 words in `pool_prev_alloc` (kmalloc 4) for `emission_pool_prev` and `write_output`. Since the removal of lustration (5.3), its lustration part asserts that each of the six status words is zero (`push 0 eq assert`, error `BadLustrationCounterEncoding`) in place of upstream's six u32 checks. |
| `find_own_claim` (1302-1336) | one constant | The output-length constant `push {Self::output_len() + 1}` (1329) becomes `push {self.output_len() + 1}`, which is upstream's number plus 4 in the variant and unchanged in upstream's program. Without it the variant never finds its parent's claim, and every block from height 2 fails with `AppendixMissingClaim`. |
| `emission_pool_prev` (**new**) | called in `prev_block_epoch_rules` (2252-2335) right after the lustration calls at 2308-2309, where `*prev_claim_output` is on the stack; since the removal of lustration (5.3), which takes those calls out of the variant, right after `call mutator_set_update_prev` | Reads `P_(N-1)` from the claim output. `*prev_claim_output` points at the `Vec`'s length word (as in `work_since_activation_prev`, 1464, and `activation_parent_prev`, 1480-1488), so the 4 pool words are at `*prev_claim_output + 1 + upstream_output_len` and the three after it: `dup 0 addi {upstream_output_len + 4} read_mem 4 pop 1`. Reads `P_N` from `pool_prev_alloc`, `C_N` from the previous kernel (0 if `None`; `rule_2h_prev` has already asserted u32 limbs and a non-negative sign), `H(N)` by `call {BlockSubsidy::BARYON}` with `*epoch` from `prev_epoch_alloc` and the previous height (as in 1796-1798), and `B_N` from `burn_prev_alloc`. Asserts in this order, the order of the native 2.z: `!(H + (P_(N-1) >> 18) < C_N)` with error `CoinbaseTooBig` (u128 `shift_right_static` 18, `safe_add`, `lt`); `P_(N-1) + H + B - C == P_N` (`safe_add` twice, `sub`, then 4-word equality) with error `EmissionPoolMismatch`; `!(CAP < P_N)` with error `EmissionPoolAboveCap`. |
| `write_output` (2693-2721) | extended | After the activation parent hash, writes the previous block's `P_N` (4 words) to stdout from `pool_prev_alloc`: `push {pool_prev_alloc.read_address()} read_mem 4 pop 1 write_io 4`. At that point the PoW field can no longer be reached, because `write_prev_block_header_fields` has consumed `*w`; `rule_2m_prev` fills the allocation for every previous block, genesis included. |
| `BlockSubsidy` | import | `BlockSubsidy::BARYON` (offset 0), with its own entrypoint label. |

- **New error IDs.** `BurnNotCovered`, `BadEmissionPoolEncoding`, `EmissionPoolMismatch` and `EmissionPoolAboveCap` get new IDs. `CoinbaseTooBig` keeps its upstream ID: the rule tightens on the coinbase alone, and its meaning on Baryon is "above `H + R`".
- **Placement.** `prev_block_epoch_rules` runs only when the previous height is at or above activation and the previous block is not genesis (2366-2371). On the Baryon networks the activation height is 1 (`epsilon_activation_block_height`, consensus_rule_set.rs:241-247, `_ => BlockHeight::genesis().next()`), so every mined parent reaches `emission_pool_prev`, 1.e, 2.j and 2.k. Add a Rust assertion in `for_network` (or in `ConsensusRuleSet::epoch_table`) that the activation height is 1 whenever `tracks_emission_pool` is set, plus a test. Otherwise a mined parent below activation would escape the coinbase bound once `rule_2g_prev` is emptied, and the burn snippet would lose the bounds it relies on.
- **Block 2.** It checks block 1, reading `P_0` from block 1's claim output. Block 1's program wrote genesis's pool (zeros) there. No special case is needed.
- **The Rust shadow** of the program (the `#[cfg(test)]` implementation, predecessor_is_valid.rs:3060-3490; 2.g at 3164-3167, 2.m at 3200-3205, the mutator set after at 3477-3485) gets the same changes under `self.tracks_emission_pool`.
- **Non-determinism.** No new divined tokens: the shift avoids division, and `nondeterminism()` (150-204) is unchanged.
- **Cost.** About 100-150 instructions per execution, which is negligible next to the STARK verification in the same program.

### 4.4 The frozen digest

- **The Baryon variant's digest changes.** It is frozen by `test_program_snapshot!(PredecessorIsValid::for_network(Network::Baryon), "a3ff092c...")` in node/neptune-consensus/src/block/validity/predecessor_is_valid/tests/baryon.rs:302-307. The new digest is recorded once, after the TASM and the Rust shadow agree.
- **Upstream's snapshot does not change.** `PredecessorIsValid::new()`, `"11e0d645..."` at predecessor_is_valid.rs:8111-8114, must pass untouched. Any diff there is a bug.
- **Every Baryon block's claim changes**, and so do its guesser reward and the mutator set after it. Stored blocks of a test network that ran an earlier build stop validating under the new build. The genesis block itself does not change: it carries no claim, and its pool words are zeros. So the emission rules alone need only a **data reset**, all data after genesis discarded on every node at the same moment, not a new genesis. The test network's reset is combined with the rename, which changes the genesis block if it changes the network ids (D5, 7.1). Nothing of a live chain needs migrating.
- **The structural test** `the_variant_is_upstreams_program_without_the_tip5_threshold_check` (baryon.rs:149-220) allowed exactly one differing subroutine. It is replaced by a test that states the exact set of differences (6.4).

### 4.5 The epoch table and parameter changes (D4)

**No new `Epoch` fields in version 1.** `Epoch` (epoch_table.rs:12-90) and `EpochTable` are shared with upstream:

- upstream's program reads them through `field!` offsets;
- it allocates and walks the table with `EpochTable::static_length()` (predecessor_is_valid.rs:735, 648);
- the table is part of the claim input (472-485).

Adding a field changes upstream's code and claim, which the upstream snapshot forbids. Decision D4: beta, A0, W_IN, W_OUT, K and CAP are constants compiled into the Baryon variant, the way `asserts_prev_block_work` is compiled in. The native code uses the same constants from `emission.rs`. Changing any of them is a network upgrade.

**Before the main network's genesis.** The network-upgrade method is not decided yet. It has two options for these parameters: a new program digest per epoch, which needs no table field, or a Baryon-only parameter table appended to the Baryon variant's claim input. If it is the table, it **must exist before the main network's genesis**, because adding it later changes the claim encoding. The constants stay until the upgrade method is decided.

---

## 5. Guesser, composer, lustration, supply statistics

### 5.1 Guesser

The guesser fee records keep their shape: two UTXOs, the locked half `floor(r/2)` with a 3-year lock and the liquid rest (block_kernel.rs:56-78). Only `r` changes, from `fee` to `fee - B`.

Callers that compare or display guesser rewards use `total_guesser_reward(network)`:

- proposal selection (peer_loop.rs:3052; state/mod.rs:1739, 1776, 1805, 1826)
- main_loop.rs:995
- proof_of_work_puzzle.rs:62
- the mining template RPC (node/neptune-rpc/api/src/model/mining/template.rs:57)
- `relative_guesser_reward` (mod.rs:1628-1633), which divides by `max_coinbase` instead of `block_subsidy`.

These are not consensus code, but they must not overstate what the guesser gets. On a proposal whose fee does not cover its burn they get `Err(BurnNotCovered)` and treat the proposal as invalid.

### 5.2 Composer

- **The coinbase.** In `prepare_coinbase_transaction_stateless` (composer_parameters.rs:188-221), the coinbase becomes `max_coinbase(network, next_height, parent_pool)`, with `parent_pool = latest_block.header().pow.emission_pool()` on Baryon networks. The function already receives `latest_block` and `network`. `tx_outputs` (77-142) splits it as today, at least half time-locked. The time-lock rule of the NativeCurrency type script applies to the whole transaction output and is unchanged (native_currency.rs:925-931).
- **Every composer path.** All coinbases are built by that function: the mining loop (mine_loop.rs:594), the mock block generator (mine_loop/mock_block_generator.rs:103) and the wallet's mock blocks (node/neptune-wallet/src/mock_block.rs:95). Tests that build coinbases from `INITIAL_BLOCK_SUBSIDY` directly (for example in the test module of state/mod.rs, 7617-7711) are reviewed when they run on Baryon networks. A composer that claims less than `max_coinbase` is valid but distorts issuance (3.3 item 6).
- **The header.** `BlockPrimitiveWitness::header` (block_primitive_witness.rs:80-118), which already writes the lustration status where the network has a lustration rule (on the Baryon networks it writes none, so the six words stay zero, 5.3), also writes `P_n = next_pool(P_parent, H(n), block_burn(kernel), coinbase)` with `set_emission_pool`. The block template code in mod.rs:281-330 needs no other change.
- **The wallet's off-chain recovery of composer UTXOs** (wallet_state.rs:1420-1440) uses `Block::block_subsidy(height)` to re-derive them. It must use the block's actual coinbase (`new_block.coinbase_amount()`, mod.rs:726-733). This is more correct anyway, because the claimed coinbase now includes the release.

### 5.3 Lustration

**The Baryon networks have no lustration** (decided 2026-12-20; technical paper, section 5.5 and Q4). This applies to the chain that starts at the test network's reset (7.1, stage 6); the private test chain, which runs an earlier build, keeps the inherited rule until then. Upstream's networks keep lustration unchanged: the same heights, the same rules, and upstream's program with its digest `11e0d645...`.

**Why.**

- Inherited unchanged, lustration would start at block 1, with the counter `premine (0) + 128 coins * reset height (1)` (`lustration_counter_initial`, consensus_rule_set.rs). A spent output shows only a range of AOCL leaves, derived from its Bloom-filter indices (absolute_index_set.rs `aocl_range`), and the wallet and the consensus rules require lustration whenever that range reaches the threshold (input_selector.rs, mod.rs 2.p-2.s). So every output of AOCL batch 0 would have to lustrate, and an output of batch b with probability (1 - b/256)^45: in practice the outputs of the earliest few hundred blocks. Their amounts add up to far more than 128 coins, so once the counter was used up, the remaining early outputs that must lustrate could no longer be spent; and each lustrated spend publishes its amount.
- Neptune introduced the rule to detect inflation caused by soundness bugs in earlier proofs (technical paper, section 3.10). On a Baryon network the threshold would be set once, at block 1, and never reset, so the rule would only ever concern those earliest outputs.
- Zero status words alone do not turn the rule off. The rule tests `aocl_range_min <= threshold`, so a threshold of 0 still catches every input of batch 0, and with a counter of 0 the mempool and the block rules would refuse those inputs. So the switch is a network rule, and the six words become fixed.

**The switch.** `ConsensusRuleSet::uses_lustration(network)` is false exactly on `Baryon` and `BaryonTestnetMock`. It returns `Network::uses_lustration()` (`node/neptune-primitives/src/network.rs`), an exhaustive match without a wildcard arm, as `Network::pow_algorithm()` is, so a network that upstream adds later is a compile error at merge time and not a silent default. `first_lustration_block(network)` returns `Option<BlockHeight>`, which is `None` there, so `lustration_rule` and `lustration_counter_initial` are `None` and `resets_lustration_status` is false at every height. The native layers read the switch directly or through these functions; the block program reads it through its compile-time flag (below).

**The PoW field.** The layout stays the same on every network: the status in `path_a[H-2][0..5]` and `path_a[H-1][0]`, the pool in `path_a[H-1][1..5]` (4.1), and in the claim output the six status words before the pool. So the pool, the claim's length and every offset stay where they are.

- On the Baryon networks rule 2.m requires the six status words to be zero in every block. `Pow::lustration_words_are_zero` (pow.rs) reads the six raw words without decoding them, so that the native rule and the program check the same words.
- A block that breaks it is refused with the existing `BadLustrationCounterEncoding`: the error IDs are `1_000_700 + discriminant`, so a new variant in the middle of the enum would move upstream's IDs and upstream's digest.
- Zero rather than "decodes": a fixed neutral encoding, no header bits left that no rule reads, and six constant words in every claim.
- No writer changes. The genesis and template headers start with zero words, the composer writes a status only where `lustration_rule` is `Some`, and the RandomX miner changes only the nonce.

**Native rules (mod.rs).** In `validate_except_proof` the block of rules 2.m to 2.s runs only where `first_lustration_block` is `Some` and the height has reached it; 2.z after it is unchanged. In `solo_validate_without_proof`, on the Baryon networks, 2.m is the check of the zero words, at every height. `validate_except_proof` calls the solo checks, so both paths have it.

**The epoch table.** The Baryon epoch has `lustration_counter_initial = 0` and `resets_lustration_status = 0` (`ConsensusRuleSet::epoch_table`; epoch_table.rs). The `Epoch` layout is unchanged, because upstream's program reads its fields by offset (4.5). The table is part of every claim's input, so every Baryon claim changes.

**The program variant.** The flag `tracks_emission_pool` (4.3) also turns lustration off: `checks_lustration()` is its negation, so no flag is added and the digest cache keeps its eight cells. In the variant:

- `for_each_announcement` does not classify lustration announcements (2.o), and `prev_block_announcement_rules` keeps no list of them. Rule 2.u stays.
- `prev_block_epoch_rules` makes none of the lustration calls (the status's reset, its update and 2.s), so `emission_pool_prev` follows `call mutator_set_update_prev`.
- `rule_2m_prev` asserts that each of the six words is zero (`push 0 eq assert`, error `BadLustrationCounterEncoding`), then checks the pool's encoding as before. It runs for every previous block; the genesis words are zero.
- `write_output`, `ParentBlockInfo::of_block` and `encode` are unchanged: for a valid Baryon block they give six zero status words.
- The allocation for the lustration list stays, so that no later static address moves (4.3, allocations).
- The witness pushes the tokens of 2.o only when the program checks lustration, and the Rust shadow follows the TASM.

The variant's digest changes (7.1, stage 4).

**Mempool, peer loop, wallet and RPC.** The peer loop gives the mempool no lustration status on the Baryon networks, and `tx_admission::admissible` ignores one there. `BlockchainState::lustration_status()` and `lustration_threshold()` are `None`, so the input selector takes every input, the transaction builder adds no lustration announcement, and the default fee counts no lustration words. `BlockInfo` reports no lustration status there. The API fields `accept_lustrations` and `contains_lustrations` stay for compatibility, and `--accept-lustrations` has no effect on the Baryon networks.

**Announcements.** An announcement with `LUSTRATION_FLAG` on a Baryon network is an ordinary announcement: it counts in the burn's weight (2.1), and no rule refuses it.

### 5.4 Supply statistics and RPCs

On Baryon networks (decided 2026-12-19, at stage 5 of the plan in 7.1):

| Statistic | Upstream (archival_state.rs) | Baryon definition |
|---|---|---|
| scheduled supply at tip h | `Block::mined_supply` (block/mod.rs), with the offset | `M(h) = scheduled_supply(network, h)`, exact |
| net issued (claimed minus burned) | not available | `M(h) - P_h`, exact, read from the tip header; it equals `sum C_i - D(h)`. Signed, since a mock-proof network attests nothing. **The main supply figure**: unlike `M(h)`, it stays right when composers under-claim (3.3 item 6) |
| `max_supply` | mined supply after 130 generations minus known burns | `BARYON_EMISSION_CAP_NAU`, exact; burns are not subtracted, because they come back through the emission pool |
| `circulating_supply` | heuristic liquid plus released | an estimate, `max(0, (M(h) - P_h) - L(h))`; see below |
| `burned_supply` | known burns list | `D(h) = sum_{i<=h} block_burn(kernel_i)` over the tip's ancestry; payments to the burn lock script are not counted |
| `known_burns` | upstream main-network list, not network-checked | empty on Baryon networks |

- **The locked estimate `L(h)`** sums, over the last `G = 161,004` blocks, the per-block estimate `l_i = floor((fee_i - B_i) / 2) + floor(max(0, C_i - fee_i) / 2)`.
  - `G` is `ceil(94,670,208 s / 588 s)`, the 3-year lock over the target interval (`emission::BARYON_LOCK_WINDOW_BLOCKS`).
  - The fee term is the guesser's locked half. The coinbase term is a lower bound for the composer's: it pays the guesser's share `g` as its coinbase transaction's fee and locks half of `C - g`, and `g <= fee` when no merged transaction has a negative fee.
  - The draft of this section summed `C_i / 2 + floor((fee_i - B_i) / 2)`, which counts `g` twice: 32 coins a block in generation 0 at the default guesser fraction, about 5.15M coins over `G` blocks.
  - The window assumes 588 s blocks. The locks end at timestamps, so where blocks come slower the estimate still counts locks that have ended. A search by timestamp (about log2(h) header reads) is a possible refinement.
- **Totals.** Archival nodes keep, for each stored block and under its digest, the cumulative `D` and `sum l_i` of its ancestry (`BlockIndexKey::EmissionTotals`), in the same batch as the block's record; the genesis block's are zero and never stored.
  - Kept per digest, the totals are right on every branch, so a reorganisation recomputes nothing. `L(h)` is the tip's total minus that of the canonical block at `h - G`: one block-MMR leaf and one read.
  - Coins minted are not stored: they follow as `(M(h) - P_h) + D(h)`, and since burned coins are minted again they could grow past the largest amount.
  - The totals are `u128`, added with checks. Nothing walks the ancestry and nothing fills old blocks: a block whose parent has no totals gets none, and every figure that needs them is unknown. Stage 6 deletes `databases/`, so no migration is needed.
- **Unknown is never zero.** A figure that cannot be computed is `None` in the archive and an error over the RPCs: tarpc `RpcError::Failed`, JSON-RPC `RpcError::EmissionFiguresUnknown`. The supply calls also fail on a node that is not archival.
- **New RPC `emission_status`**, in tarpc and as JSON-RPC `chain_emissionStatus` in the default Chain namespace. It reads the tip header alone and is `None` off the Baryon networks. It returns:
  - the height, the pool `P_h`, `M(h)`, `M(h) - P_h` and `CAP`;
  - the next block's `H`, release and `max_coinbase`;
  - the height of the next change of the subsidy, as a height, not a countdown;
  - whether the network's proofs are mocked;
  - beta, A0, W_IN, W_OUT and K.

  The CLI shows it as `neptune-cli emission-status`, with a note at the top where proofs are mocked. The three supply commands keep one number on stdout and write that note to stderr.
- **`BlockInfo`** gains `emission_pool`, `burn`, `pool_release` (of the parent's pool) and `max_coinbase` (`H` plus that release).
  - They are set only on the Baryon networks, zero at genesis: elsewhere a PoW field of zeros decodes as a pool of zero, and Tip5 path words as arbitrary amounts.
  - Its `expected_coinbase_amount` is `max_coinbase` there, with no fallback to the subsidy.
  - The serde shape changes, so the CLI and the node must come from the same build.
- **Field names** describe mechanisms. No public field is named `circulating_supply`, `total_supply` or `max_supply`, and no new one contains "supply"; the upstream method names stay local.
- **Tests.** The JSON-RPC test `supply_methods_return_reasonable_results` stays an upstream-network test. Its Baryon twin checks the definitions on a chain that burns and claims nothing, then claims.

---

## 6. Tests

### 6.1 Unit tests of the arithmetic (emission.rs)

The names below are the plan's. `node/neptune-consensus/src/block/emission.rs` holds the tests under its own names (for example `scheduled_supply_matches_the_slow_sum`, `invariant_holds_over_chains`, `burn_weight_is_subadditive_when_kernels_are_merged`, `the_coinbase_bound_is_the_subsidy_plus_the_release`), and the decoder's test is `emission_pool_decoder_refuses_what_is_not_an_amount` in `pow.rs`. Two are not built yet: `burn_weight_is_stable_under_mutator_set_update` and `reference_transfer_weight`, the measurement behind D1, which comes before any main network (7.1, stage 6).

Schedule and cap:

- `cap_is_the_sum_of_the_schedule`: `sum_{g} blocks(g) * (H_0 >> g) == BARYON_EMISSION_CAP_NAU`, and it also equals `321_629 * H_0 - 5_950_155` and `41_168_512 coins - 5_950_155 nau`.
- `cap_fits`: `CAP < MAX_NAU`, and `CAP + H_0 + beta * 1_901_120 < i128::MAX`.
- `baryon_schedule_boundaries`:
  - `H(1) = H(160_814) = 128 coins`, `H(160_815) = 64`, `H(321_630) = 32`;
  - `H(108*G) = 1 nau`, `H(109*G - 1) = 1 nau`, `H(109*G) = 0`;
  - `H(BFieldElement::MAX) = 0`;
  - upstream networks unchanged: `H(139_504) = 128`, `H(139_505) = 64`.
- `scheduled_supply_matches_slow_sum` for random heights, and `scheduled_supply(huge) == CAP`.
- `no_baryon_path_uses_the_upstream_offset`: for random heights, every Baryon subsidy and supply function agrees with `get_generation_on(network)`; together with the grep of 1.4 item 1.

Pool:

- `pool_release_floors`: release of `K - 1` is 0, release of `K` is 1. Vector: `P = 10 coins + 12_345` nau gives release `152_587_890_625_000_000_000_000_000`.
- `next_pool_vector`: with that `P`, `H = 128 coins`, `w = 2_024` (`B = 3_814_697_265_625_000_000_000_000_000`) and `C = H + R = 512_000_152_587_890_625_000_000_000_000_000`, the result is `P_n = 40_003_662_109_375_000_000_000_000_012_345`.
- `coinbase_one_nau_above_bound_is_refused`: `C = H + R + 1`.
- `next_pool_does_not_check_the_cap` (the cap is 2.z's), and `next_pool_never_negative_under_the_bound` (a property test over random `P <= CAP`, `C <= H + R`, `B <= beta * 2^21`).
- `invariant_holds_over_random_chains`: a property test over 10^4 random blocks (random claims at or below the bound, random weights) asserting `sum C - sum B == M(n) - P_n` and `0 <= P_n <= CAP` at every step.
- `emission_pool_decoder`: a limb of 2^32 and a top limb of 2^31 or more are refused; `CAP + 1` decodes.

Burn:

- `burn_vectors`: `w <= 1024` gives `B = 0`; `w = 1025` gives `B = beta`; `beta = 2^12 * 5^30 = COIN >> 20`.
- `burn_is_checked`: `block_burn` and `tx_min_burn_fee` return `None`, and never panic, for weights near `u64::MAX` and for burns above `MAX_NAU`.
- `burn_weight_is_subadditive_under_merge`: a property test over random kernels with `merge`.
- `burn_weight_is_stable_under_mutator_set_update`.
- `reference_transfer_weight`: builds real transfers with generation and symmetric notifications: 2 inputs and 2 outputs, and 1 input and 2 outputs. It prints `w` and `tx_min_burn_fee` for each. It asserts that the 2-input transfers stay at or below the default relay minimum, and only reports the 1-input ones (2.5 expects the generation-notified one above the 1-input floor). This measures the estimates behind D1.

### 6.2 Rust against TASM (property tests, VM execution only, no proving)

- `BlockSubsidy::BARYON` in the VM against `Epoch::block_subsidy_with_offset(h, 0)` against `Block::block_subsidy(Baryon, h)`, for random `h` and the boundaries above. `BlockSubsidy::UPSTREAM` keeps its existing tests (block_subsidy.rs:110-330).
- `block_burn_prev` against `block_burn` for random previous kernels, including empty announcements, the maximum counts and genesis (`B = 0`). Also a kernel whose length words would wrap in the field (for example `n_in` near `p / 50`): the program must crash, never compute a small `w`.
- `emission_pool_prev` against the native 2.z: random `(P_(N-1), C_N, fee, kernel shape, P_N)` around each boundary (`C = H + R` and `+1`, `P_N` off by one nau either way, `P_N = CAP` and `CAP + 1`, a pool limb of `2^32`, a top limb of `2^31`). The two must always agree on accept or reject, and on the error ID for every input that breaks one rule (4.2).
- The Rust shadow against the TASM for the whole variant, with the existing specification harness (`TritonProgramSpecification`) on the fixtures used by the upstream tests.

### 6.3 Block-level tests (native, on BaryonTestnetMock, with the program run in the VM where the fixtures allow)

- A block whose `fee = B - 1 nau` is refused: `BurnNotCovered` from `solo_validate` and from `validate`, and the same ID from the variant when it checks that block as the parent. `total_guesser_reward(Baryon)` returns `Err(BurnNotCovered)` for it, and `ParentBlockInfo::of_block` does not panic.
- `fee = B` is accepted. The guesser UTXOs total `fee - B`, and `mutator_set_accumulator_after(network)` matches the variant's claim output.
- `coinbase = H + R + 1 nau` is refused (`CoinbaseTooBig`); `H + R` is accepted. With a parent pool of 0 and `coinbase = H + 1`, it is refused.
- A header with `P_n` one nau too high, or one too low, is refused (`EmissionPoolMismatch`). A non-u32 limb, or a top limb of 2^31 or more (a negative pool), gives `BadEmissionPoolEncoding`, natively and in the program.
- A parent with `P = CAP` (forged in a fixture) and a child with `coinbase = 0` whose header carries the correct `P = CAP + H + B` is refused with `EmissionPoolAboveCap`, natively and in the program (the decoder no longer checks the cap, 4.1).
- A Baryon parent whose pool does not decode: its `ParentBlockInfo` encodes 4 zero words, the output has the variant's length, and the child is refused with `BadEmissionPoolEncodingOfParent`.
- A short mock chain (5 blocks, including one with heavy announcements) satisfies `P_h` = the native recomputation and `sum C - sum B = M(h) - P_h`.
- The composer's template satisfies `coinbase = max_coinbase` and header `P` = `next_pool`. The RandomX miner leaves `P` untouched: compare the PoW fields before and after a guess, apart from the nonce.
- `genesis.header().pow.emission_pool() == Ok(0)` on both Baryon networks.
- No lustration on the Baryon networks (5.3): no height has a lustration rule, a reset or a counter, and the epoch's two lustration fields are zero. Genesis and block 1 carry six zero lustration words, block 1 next to a pool that decodes. A block that spends inputs of AOCL batch 0 with no lustration announcement is valid, natively (`solo_validate` and `validate`) and in the program, where upstream's program refuses it with `MissingLustrationAnnouncement`. A block with any one of the six words set to 1, or to 2^32, is refused with `BadLustrationCounterEncoding`, natively and in the program. A block with a `LUSTRATION_FLAG` announcement is valid, and the announcement counts in the burn. On BaryonTestnetMock the mempool admits early inputs even when it is given a lustration status, and `BlockchainState::lustration_status()` is `None`. Upstream's lustration tests stay unchanged.
- Upstream networks: every existing test in neptune-consensus passes unchanged, which shows that no Baryon rule leaks into them. A Main-network block with `fee < beta * w` is still valid.
- Mempool and relay: a Baryon transaction with `fee < beta * w` is refused, and the same transaction is accepted on `Network::Main`. The upgrader's gobbled transaction keeps `fee >= beta * w(new)`.

### 6.4 What the variant's snapshot and structural tests must show

- `test_program_snapshot!(PredecessorIsValid::new(), "11e0d645...")` is unchanged and passes.
- `test_program_snapshot!(PredecessorIsValid::for_network(Network::Baryon), <new digest>)` holds. The commit message explains the change.
- `hash_cache_matches_program_for_every_flag_combination`: for each of the eight combinations of the three flags, in two different orders within one process, `hash()` equals `program().hash()`.
- A rewrite of baryon.rs:149-220, `the_variant_is_upstreams_program_with_the_listed_changes`. It must show:
  - (a) the labels only upstream has are exactly `MeetsThreshold`'s, `coinbase_is_within_subsidy` and upstream `BlockSubsidy`'s;
  - (b) the labels only the variant has are exactly `block_burn_prev`, `emission_pool_prev` and the offset-0 `BlockSubsidy` entrypoint, plus the tasm-lib snippets they import, listed by name (`u128` `shift_right_static`, `safe_mul`, `safe_add`, `lt`);
  - (c) the shared subroutines that differ are exactly `proof_of_work_prev` (the threshold run, checked as today), `rule_2g_prev` (now empty), `mutator_set_after_prev_block`, `rule_2m_prev`, `find_own_claim` (only the output-length constant, upstream's plus 4), `prev_block_epoch_rules` (one added call) and `write_output`. Each has a check of the inserted run in the style of the existing one;
  - (d) every other subroutine is identical. This holds only if `burn_prev_alloc` and `pool_prev_alloc` come after every existing allocation (4.3), so that no existing static address moves.
- `every_upstream_network_keeps_upstreams_program` (baryon.rs:64) still passes. A new test shows that `PredecessorIsValid::for_network(Baryon)`'s output length is upstream's plus 4, and that it is unchanged for every upstream network.
- Since the removal of lustration (5.3), the lists of (a) to (c) also hold the lustration code that the variant leaves out or empties: `VerifiedLustrationAmount` and the lustration subroutines, and the changed `for_each_announcement`, `prev_block_announcement_rules` and `rule_2m_prev` (six zero asserts in place of upstream's six u32 asserts). The check of `prev_block_epoch_rules` is rewritten, because its difference is no longer one inserted call. (d) still holds, because the lustration list keeps its allocation. The tests of the program variants also assert the value of `checks_lustration()`.

Memory note: running the program in Triton VM is cheap. Producing real proofs needs about 120 GiB of memory. Every test above runs the VM or native code only.

---

## 7. Implementation plan and technical-paper text

### 7.1 Stages (each one testable on its own)

**Rollout rule (D5).** Stages 2, 3 and 4 each change consensus for `baryon-testnet-mock`: stage 2 the variant's digest (the new `BlockSubsidy` entrypoint), stage 3 the guesser reward, the mutator set after each block and the pool rule, stage 4 the digest again. A node of a running test network that ran one of these builds would stop validating its stored blocks, and two nodes on different stages would split by consensus. So the stages are not deployed to a running test network; they are built and tested in local test data directories only. After stage 5, the test network is reset once (stage 6).

1. **Pure arithmetic.** emission.rs constants and functions, `generation_offset` / `get_generation_on` and the rename to `get_generation_upstream`, `scheduled_supply`, and the tests of 6.1. No consensus wiring. Done when the cap, boundary and invariant tests pass.
2. **Offset removal.**
   - Parametric `BlockSubsidy`, `Epoch::block_subsidy_with_offset`, `Block::block_subsidy(network, h)` and its callers.
   - The Baryon variant imports `BlockSubsidy::BARYON` in its existing `rule_2g_prev`.
   - Tests: 6.2 subsidy agreement, the upstream snapshot unchanged, a new interim Baryon snapshot, and the structural test updated for the changed import.
3. **Pool and burn, natively.**
   - PoW accessors, `ParentBlockInfo.emission_pool` and the variant-driven output layout (native claim computation), rules 2.y and 2.z, the new error variants.
   - The network threaded into the guesser reward functions, `of_block`, `parent_block_info` and `claim`, the composer coinbase and header, and the wallet recovery fix.
   - The mempool, relay, upgrader and wallet fee floor.
   - Tests: 6.1 burn tests and the native parts of 6.3. A BaryonTestnetMock chain (mock proofs) runs end to end in a local test directory at this stage, isolated from any running test network: its own data directory, `--restrict-peers-to-list` with no `--peer`, `--peer-listen-addr` set to the loopback address, and its own peer and RPC ports. Its claim outputs are computed natively, and the TASM program does not yet write the pool, so **no real-proof network may run between stage 3 and stage 4**.
   - As built (2026-12-15): the claim output's layout (the pool after `activation_parent_hash`, `encode`/`parse_output`/`output_len` driven by the variant, `find_own_claim`'s constant) moves to stage 4, together with the program that must write it: changed alone, it would make the variant's own claim unfindable by the stage-3 program, whose tests run it. Until then `ParentBlockInfo.emission_pool` comes from the parent's header, natively, and rule 2.z reads it there. The program, and its Rust shadow, also still pay the guesser the whole fee where the native rules pay the fee minus the burn: on a network with real proofs, a block with a burn would leave its successor unprovable until stage 4. No such network runs (the test network uses mock proofs, and D5 keeps stages 2-5 off it). The relay floor, the mempool's refusal and the composer's filter share `emission::tx_pays_its_burn`; the upgrader takes at most `emission::gobble_limit` (the fee minus the burn of the transaction plus `GOBBLER_WORDS_BOUND` = 405 words); the wallet refuses a fee below `tx_min_burn_fee` before proving, with `CreateTxError::FeeBelowBurn`, for a chained link too; the node records none of its own transactions that fail the floor (`RecordTransactionError::FeeBelowBurn`, which also covers transactions an RPC client built), and a consolidation raises its fee to the floor of its inputs, its output and that output's notification (`emission::NOTIFICATION_WORDS_BOUND` = 400 words, which the wallet's test `an_onchain_notification_fits_its_burn_bound` measures for every key type). The RPC and the CLI do not yet offer the minimum as the default fee. Both composers filter transactions that do not pay their own burns before their fallbacks, so the composer's own nop (one word, fee zero) is never filtered out, and refuse a block transaction that does not cover its burn. Wherever the node compares guesser rewards (a block proposal's notification, the work the guesser is on, the share against `minimum_guesser_fraction`) it uses the fee minus the burn; the share is taken against the subsidy plus the release of the parent's pool, which `relative_guesser_reward` recovers from the block's own pool as `P - H - B + C`. Two items of 2.3/4.1/4.2 are not built: `parent_block_info` does not assert `tracks_emission_pool == network.is_baryon_family()`, which matters only once the claim layout depends on the flag (stage 4); and the upstream guessers, Tip5's `Guesser::new` and `Block::satisfy_mock_pow` (the regtest API), do not copy the pool into the PoW field they build. Neither runs on a network whose proof of work is RandomX, where the guesser changes only the nonce and so keeps the pool the composer wrote; the regtest API's blocks have no RandomX work and fail there anyway.
4. **The TASM variant.** `block_burn_prev`, `emission_pool_prev` and the changed subroutines of 4.3 (including `find_own_claim`), the three-flag digest cache, the Rust shadow, the activation-height assertion. Tests: 6.2, 6.4 and the VM parts of 6.3. The final Baryon digest is recorded here.
   - As built (2026-12-16): the claim's output carries the previous block's pool after upstream's fields: `ParentBlockInfo::encode(tracks_emission_pool)`, and `output_len`, `parse_output` and `is_own_claim_about` are methods of the program, so a claim is read in its own program's layout (`validate_tip` too); `parent_block_info` asserts that the program tracks the pool exactly on the Baryon networks, and `for_network` that their activation height is 1. In the variant, `block_burn_prev` reads the three counts of the previous kernel and calls a snippet of its own, `BurnOfCounts` (node/neptune-consensus/src/block/validity/burn_of_counts.rs), which asserts that each count and the weight are u32s (error `BurnNotCovered`) and returns `beta * max(0, w - A0)`, or 0 for a genesis parent; the snippet has its own tests: random kernels against `emission::block_burn`, the free weight's edges, and counts that would wrap the field, which no full witness can reach because the witness audit runs earlier. `emission_pool_prev` reads the coinbase, then the predecessor's pool from the claim, then the subsidy, so that every operand is within reach of the stack; its checks run in the order of 2.z. The tests of the variant (`predecessor_is_valid/tests/baryon.rs`) reuse the upstream fixture chain, whose blocks stay within the free weight, with the native claims computed for a Baryon network; the predecessor's pool is forged in the previous block's own claim, which the program that skips proof verification accepts as data. They compare the program, its Rust shadow and the native claim on: fees at, above and one nau below the burn at three weights; coinbases at `H + R`, one nau above it, none, and above `H` with an empty pool; pools one nau off, at the cap and above it; pool words that do not decode; a genesis parent of high weight; several seeds, and previous blocks built under epoch tables whose lustration fields differ, which the variant all accepts alike because it ignores those fields, while it refuses a header whose lustration status is not zero, even one that decodes (5.3); and 36 random cases, six per rule, against the native rules (`emission::max_coinbase`, `next_pool`, the cap). The fixtures carry six zero lustration words. The structural test states every difference from upstream's program. The variant's digest, with the lustration rules removed as 5.3 describes, is `8286d6de7ceba8feae5f994287b85bb6bfa7c3c9745eaabb208e72b72fdadd69e1ca42b19d08f4aa`; upstream's (`11e0d645...`) is unchanged. Not built, as in stage 3: the Tip5 guesser and `satisfy_mock_pow` do not copy the pool into the PoW field they build (no RandomX network uses them).
5. **Statistics and RPCs.** `emission_status`, `BlockInfo` fields, Baryon `max_supply`, `circulating_supply` and `burned_supply`, an empty `known_burns`. Tests: the Baryon twin of the supply RPC test.
6. **Data reset of the test network (D5).**
   - On every node of the test network at the same moment: stop the node, delete the `blocks/` and `databases/` directories of its `baryon-testnet-mock` data directory (node/neptune-primitives/src/data_directory.rs:18-25), install the stage-5 build, restart. The `wallet/` directory may stay (`wallet.dat` holds the seed; its randomness files then refer to the discarded chain and may be deleted); the wallet database goes with `databases/`. As with docs/design/randomx.md, D14, the start-up rollback must not be relied on, because it leaves old blocks and wallet state behind.
   - Together with the rename (D5). If the rename changes the network ids, the genesis block and every RandomX key change in the same reset, and the network starts from a new genesis block.
   - Test coins have no value and never convert; the reset discards them.
   - The same reset carries the removal of lustration (5.3). Its rule 2.m refuses the lustration status that the stored blocks of a running test network carry, so no node of that network runs the build before the reset.
   - Before the main network: the measurement of 2.5 and 6.1, the new snippets in the external audit's scope (`block_burn_prev`, `emission_pool_prev`, the changed `mutator_set_after_prev_block`, `rule_2m_prev`, `find_own_claim`, `write_output`, `BlockSubsidy::BARYON`, and the lustration changes of 5.3 in `for_each_announcement`, `prev_block_announcement_rules` and `prev_block_epoch_rules`), and the choice of the network-upgrade method of 4.5.

Estimated size: stage 3 is the largest because of the network plumbing; stage 4 is the most delicate.

### 7.2 The technical paper

Section 5 of the technical paper, `docs/paper/baryon-technical-paper.md`, describes these rules for readers who do not need the derivations.

---

## 8. Open questions

The parameters are decided (D1-D5). What remains open:

1. **The size of the burn.** D1 keeps it small: about 0.0004-0.0008 coin per transfer (a 1-input transfer with two Generation notifications needs about 0.00073, above today's 0.0005 floor); about 400 coins a year at 10 transfers per block; at most about 0.83 coin per block; a pool from burns of at most about 217,000 coins; half of a burn back in about 3.4 years and 90% in about 11. Most of a transfer's weight is on-chain payment notifications (2.1): a higher rate should come with a lower weight for announcements, or a free allowance of notification words per output, so that the burn does not push wallets towards off-chain notification. Whether the burn should take a larger share of every fee is open until the main network's genesis; after it, a change is a network upgrade (2.5 gives the effect of higher rates).
2. **The moment of the test-network reset.** Every node deletes its chain data at the same moment (7.1, stage 6), once stage 5 is ready.

Points for the implementer: the announcement sizes behind beta (2.6) are to be measured; the subadditivity of the weight is to be tested; the cost of threading `network` through the guesser-reward functions is accepted as the cost of keeping upstream untouched.
