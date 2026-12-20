# Baryon: technical paper

**Draft 0.4, 2026-12-20, for the test network.**
Author: the Baryon project. Repository: https://github.com/FlowModeDev/baryon. Licence: Apache License 2.0, like the rest of the repository. Security reports: see `SECURITY.md` in the repository.

> **Notice.** This is a technical description of software under development. It is not an offer of crypto-assets and not a crypto-asset white paper within the meaning of Regulation (EU) 2023/1114 (MiCA) [64]. There is no sale. Test coins have no value and never convert into coins of any later network. There is no main-network date.

> **Status of this document and of the software**
>
> - **Under development.** Baryon is unaudited software under active development. The code it inherits states: "This software uses novel and untested cryptography" [2].
> - **Only a test network exists.** It is private, it uses mock proofs, and it will be reset. No main network exists.
> - **Test coins have no value.** They are not sold, and they never convert into main-network coins.
> - **No main-network date and no final main-network genesis.** The code holds a provisional definition of the main network with placeholder parameters; nothing final will be set until the conditions in Section 9.2 are met.
> - **Nothing is sold.** There is no presale, no premine, and no developer fund, foundation allocation or treasury. This document has not been notified to or approved by any authority.
> - **Provisional identifiers.** The network ids, the address prefix and the protocol strings in the code are provisional and will change in a planned rename (Q5).
> - **Open decisions.** Several design questions are still open (Section 10). Where this paper describes a proposal, or a rule that is specified but not yet built, it says so.

## Abstract

Baryon is a proof-of-work blockchain with hidden amounts and owners. It is a fork of Neptune Cash, a protocol in which spending and block validity are proven with STARKs over Triton VM [1][10]. Baryon inherits Neptune Cash's transaction model, its mutator-set accumulator and its recursive block proofs. As in Neptune Cash, spending an output uses no digital signature: the owner proves knowledge of a hash preimage inside a STARK [4]. The design therefore relies on hash functions, and not on elliptic curves, for theft protection and validity.

Baryon's main change to consensus is its proof of work. On its own networks, the search uses RandomX, a CPU-oriented algorithm [41], instead of Neptune's Tip5 hash. The paper gives the exact rule. RandomX cannot run inside Triton VM, so every node checks the work natively, block by block, and the recursive block proof no longer covers the work of a block's ancestors. That weakens one of Neptune's properties, and the paper states the consequences. Baryon's networks start with no premine and no claims pool: every coin is a block reward [27].

The paper also covers the issuance rules, which the node enforces on the Baryon networks: a halving schedule whose subsidies have a finite sum, a fee burn that consensus counts, and a public emission pool that releases burned and unclaimed coins into later block rewards. It also covers a proposal for protocol upgrades, the network layer, and the security record of the inherited proof stack. That record includes several soundness failures in 2025 and 2026, the latest announced in December 2026 and not yet fixed in a release [48][49][52][69]. Because of it, no main network will start before Triton VM has gone a sustained period without a soundness advisory and an external audit has covered the critical components (Section 9.2).

## 1. Conventions

Numbers in square brackets refer to Section 11. A reference is a public URL or a path in the Baryon repository, https://github.com/FlowModeDev/baryon. Paths are relative to the repository's root and refer to the version of the repository this document is published with. `node/` is the Neptune Cash code base with Baryon's changes. References into the code name the file and, where useful, the function or test; they give no line numbers, because lines move between versions. The design notes under `docs/design/` give the full rules and their derivations; "[68, §3.2]" means section 3.2 of reference 68.

"Neptune" or "upstream" means Neptune Cash and its reference implementation, neptune-core v0.21.0 [1]. Labels Q1 to Q12 mark design questions that are still open; Section 10 lists them. Amounts are given in coins; the smallest unit is 1/(4·10^30) of a coin [37].

## 2. Design goals and threat model

### 2.1 Goals

1. **Hidden amounts and owners from launch.** Transfers hide amounts, senders and receivers on chain. Section 8.3 lists what remains visible, on chain and to peers.
2. **Hash-based assumptions for spending and validity.** Theft protection and the validity of transactions and blocks should rest on hash functions and on the soundness of a transparent proof system, not on the discrete-logarithm problem [4][10].
3. **No new cryptography where existing work fits.** Baryon reuses Neptune Cash's protocol and Triton VM rather than designing its own [1].
4. **A proof-of-work search that runs on ordinary CPUs.** This applies to the search only. Composing a block on a network with real proofs needs a large machine (Sections 3.8 and 8.6).
5. **A launch without premine or sale.** No premine, presale, sale or fund. Every coin is a block reward, and everyone starts mining at a time announced in advance (Section 9).
6. **No privileged keys.** No admin key, alert key or checkpoint signer [67].

### 2.2 Adversaries

- **Chain observers** read every block, now and later.
- **Network observers and malicious peers** see IP addresses, relay or withhold data, and try to exhaust a node's memory or CPU.
- **Majority miners.** RandomX hash power can be rented. On a small network, a rented majority can reorganise the chain (Section 8.4).
- **Provers who exploit a soundness flaw** in the proof system. With hidden amounts, such a flaw could create coins that nobody can see (Section 8.1).
- **A future quantum adversary.** Two cases matter. An adversary may record the chain now and decrypt it later ("harvest now, decrypt later"). Or a quantum computer may become available while the chain is in use.

### 2.3 Quantum computers: the published state

Published 2026 resource estimates for computing 256-bit elliptic-curve discrete logarithms describe machines larger than any that exists: fewer than 500,000 superconducting physical qubits in one estimate [53], and about 19,400 trapped-ion physical qubits at about 25.7 days per attempt in another [54]. No quantum computer has broken a key of cryptographic size; a 2026 demonstration on a 15-bit key was shown to be indistinguishable from random guessing [55]. NIST IR 8547 deprecates quantum-vulnerable signature algorithms (ECDSA, EdDSA, RSA) after 2030 and disallows them under NIST standards after 2035 [56].

For a ledger that hides data with elliptic-curve cryptography, the published concern is long-term confidentiality: data recorded today could be decrypted if such a machine is built later, and an upgrade cannot protect data already published. A Federal Reserve paper states that the "data privacy of the network's previously recorded transactions remains vulnerable" in that case [57].

The March 2026 estimate describes hash-based proof systems (zkSTARKs) as "currently believed to be resistant", while elliptic-curve signatures and commitments are not [53]. The formal basis for treating hash-based succinct arguments as post-quantum is a proof of security in the quantum random-oracle model [58]. That is a result in an idealised model. It is not a proof about Tip5 or about Triton VM's concrete parameters.

Published analyses of SHA-256 mining do not consider quantum mining a credible threat; they project quantum hash rates more than two orders of magnitude below a single ASIC [53][59]. No published estimate for RandomX was found.

### 2.4 Where the design does not rest on hash assumptions

Three inherited parts do not: payment notifications to the default address type use a lattice-based KEM that has had no independent review (Section 3.9); EcHybrid addresses use elliptic curves and are confidential only against classical adversaries [22]; and the peer-to-peer transport (libp2p with Noise) uses classical X25519 key agreement [24]. Section 8.2 summarises all assumptions.

## 3. The base protocol: Neptune Cash

### 3.1 Credits

Baryon's node is a fork of neptune-core v0.21.0, the reference implementation of the Neptune Cash protocol, licensed under Apache-2.0 [1][2]. It was imported unchanged, and Baryon's changes start from there. Each upstream file that Baryon modified says so in its header [2][25]. Everything in this section is Neptune Cash's design, inherited unchanged unless the text says otherwise: the UTXO model, the transaction kernel, the mutator set, Triton VM proofs, recursive block validity, three-step mining and the address keys. Neptune Cash's authors do not endorse Baryon, and nothing here implies that they do.

### 3.2 UTXOs, lock scripts and type scripts

A UTXO is a lock-script hash plus a list of coins. Each coin is a type-script hash and a state, which is a list of field elements that the type script interprets. A UTXO holds at most one coin per type script [3].

Lock scripts decide who may spend a UTXO. Type scripts decide how coin states may change across a transaction; for the native currency they enforce no inflation, no negative amounts, and time locks. Both are Triton VM programs, and a STARK proof attests that they ran to completion without error. A lock script takes the MAST hash of the transaction kernel as input, so its proof is bound to that transaction [3].

The standard lock script is a hash lock. To spend, the owner proves inside the STARK that they know a preimage of a Tip5 digest. No digital signature is involved [4]. For the standard lock, theft protection therefore rests on the hash function and on the soundness of the proof system, not on elliptic curves or lattices. Custom lock scripts could differ.

### 3.3 The transaction kernel

A transaction kernel has these fields: inputs (removal records), outputs (addition records), announcements, the fee, an optional coinbase, a timestamp, the mutator-set hash and a merge bit [5].

The fee, coinbase amount, timestamp, counts, announcements, mutator-set hash and each input's Bloom-filter indices are public. The amounts and contents of the UTXOs spent and created, their owners, and which earlier output an input spends (apart from a range, Section 8.3) stay hidden [5][9].

### 3.4 The mutator set

UTXOs live in a mutator set, an accumulator described by Szepieniec and Værge [7]. It has two parts. The append-only commitment list (AOCL) is a Merkle mountain range of addition records. The sliding-window Bloom filter (SWBF) is an active window plus inactive chunks committed in a second Merkle mountain range [8]. Its stated goal is that nobody who lacks an item's secrets can link the item's addition to its later removal [7][8].

An addition record (an output) is the hash commitment Tip5(Tip5(item, sender_randomness), receiver_digest) [8]. Without the openings it shows neither the amount nor the owner, as long as Tip5 behaves as a hiding commitment; that is a hash assumption.

A removal record (an input) carries 45 absolute SWBF indices, plus the chunks they fall in and their authentication paths. The indices are computed with Tip5 from four things: the item, the sender randomness, the receiver preimage and the output's AOCL leaf index [9]. The same UTXO always gives the same index set. A second spend is therefore rejected: index sets within a block must be unique, and a valid input must not already be marked in the SWBF [9][15].

Parameters: the window holds 2^20 positions, a chunk holds 4,096 positions, the batch size is 8, and each removal has 45 indices. The window moves forward by one chunk every 8 additions [8].

### 3.5 Triton VM, STARKs and Tip5

Transaction and block validity are proven with zk-STARKs over Triton VM, a virtual machine whose arithmetic runs in the prime field p = 2^64 − 2^32 + 1 [10]. STARKs need no trusted setup and rely on hash functions [11], here Tip5 [12]. Neptune uses Triton VM's default STARK parameters everywhere in consensus: a *conjectured* security level of 160 bits against classical adversaries (soundness error 2^−160), with FRI expansion factor 4; the pinned versions are triton-vm 9.1.0 and tasm-lib 9.1.1 [10]. That is a design target that assumes a sound implementation, and two later statements qualify it. The pull request that replaces FRI with STIR states that the FRI parameters in use (80 queries) never reached the 160-bit target, and Neptune's roadmap post of 2026-12-10 gives the current security level as 139 bits [71]. Section 8.1 shows that implementation flaws have also broken soundness in practice. The best public cryptanalysis of Tip5 that was found reaches collisions only for round-reduced versions (3 of 5 rounds) [13].

### 3.6 Transaction validity

A transaction is valid when every input lock script and every type script involved halts gracefully, every input is in the AOCL, and no input is already in the SWBF. Validity (internal consistency, provable by a STARK) is separate from confirmability (no double spend against the current chain, which needs chain state) [5][3].

Only a transaction backed by a single proof can be mined. Such a proof is obtained or kept current by Raise (from a proof collection), Merge (two transactions into one), Update (to a newer mutator set or timestamp) and, since Neptune's hard fork "Delta", Fix and Weld. Each block holds exactly one transaction, the merger of all it confirms, and exactly one block proof [5][15].

The node's built-in estimate treats a machine as able to make single proofs, which composing blocks and upgrading proofs need, only with more than 120 GiB of RAM and more than 19 physical cores. A proof collection, the minimum for a transaction the node will share, needs more than 16 GiB and more than 2 cores. A node never broadcasts a transaction backed only by its primitive witness, which would leak secret data [14]. These thresholds are upstream's heuristic; no real-proof block has been composed on a Baryon network. On the test network, whose proofs are mocked, a node started without a proving option makes single proofs whatever its hardware, and nodes do not relay transactions backed by a proof collection, which show the script hashes of the coins they spend (Section 8.3) [75].

### 3.7 The recursive block proof

A block's proof proves one run of the block program, which verifies every claim in the block's appendix. These claims are: the block's transaction is valid; the predecessor is valid (`PredecessorIsValid`); the composer knows the mutator set; and the root of the SWBF update tree over the block's inputs is correct [15].

`PredecessorIsValid` certifies that the previous block is the one the block MMR was last extended with, that the heights agree, that its header follows correctly from its own predecessor's, and that its own block proof verifies. The last point makes validity recursive. The claim also outputs data about the parent, including its hash, timestamp, difficulty, cumulative work and "work since activation". Header rules are checked one block late, because a block's header is set after its proof is made [16].

Upstream calls this *succinct validation*: verifying the tip's recursive proof establishes the validity of the whole chain without replaying history [17]. **On Baryon this holds only in part.** The proof still covers validity, but not proof of work (Section 4.7). Even upstream, a block's proof never covered that block's own work [15].

### 3.8 Mining roles

Mining has three separate steps: *upgrading* improves the proofs of mempool transactions; *composing* merges transactions and proves a block proposal; *guessing* searches for a nonce that gives enough proof of work. Composers may publish proposals without a nonce, and guessers choose which proposal to work on [18]. Upstream, composers and guessers must show that they know the archival mutator set, which counters a miner who withholds one block and publishes its successor [17]. On Baryon, composers still prove that knowledge in an appendix claim, but the RandomX search needs none, so the countermeasure rests on composers alone (Section 4.3). The composer alone sets how the block reward is split with the guesser (Section 5.2) [18][19].

On Baryon, guessing is RandomX (Section 4) and runs on an ordinary CPU with about 256 MiB per cache [65, §3 D8]. On a network with real proofs, composing needs about 120 GiB of RAM according to the upstream implementation [14]. **"Anyone can mine" therefore applies to the guessing role only** (Section 8.6).

### 3.9 Addresses and note encryption

Generation addresses, the default type, deliver payment notifications with a lattice-based key encapsulation mechanism (KEM): the public-key scheme of Section 2.7 of Szepieniec and Vercauteren [20][21]. It works over the cyclotomic ring of degree 64 (polynomials modulo X^64 + 1) with coefficients in the field p = 2^64 − 2^32 + 1, and module rank 4. A ciphertext is 5 ring elements, or 320 field elements. Decapsulation re-encrypts and compares the result, a check in the style of Fujisaki and Okamoto. The shared key is the SHA3-256 hash of the payload, and the notification itself is encrypted with AES-256-GCM [21].

The secret and noise coefficients are not small integers modulo p: each packs four small values into 16-bit lanes, and messages are encoded per lane [21]. By the project's own reading, not checked by a cryptographer, standard module-LWE estimates for "degree 64, rank 4, modulus p" may therefore not apply directly. **No independent analysis of this KEM was found, and its concrete security level is unknown.** Whether to commission a cryptographer's evaluation or to replace the KEM with ML-KEM-1024 is open (Q6). The KEM is in the scope of the external audit required before any main network (Section 9.2).

A break of the note encryption would expose notifications, that is, the UTXO and its amount. It would not by itself allow theft, because spending needs the receiver preimage proven inside the STARK, and the notification does not contain it [9][4]. EcHybrid addresses, also inherited, use elliptic-curve Diffie-Hellman with AES-256-GCM; upstream says they "offer post-quantum theft-prevention but confidentiality only against classical adversaries" [22]. Whether Baryon keeps this address type is not decided (Q11). Notifications also carry a plaintext receiver identifier (Section 8.3).

### 3.10 Lustration

Lustration is a consensus rule. Spending an output whose AOCL leaf index is at or below a recorded threshold must reveal the output's amount in an announcement, and a public counter bounds the total amount that may pass [5][15][23]. Neptune introduced it to detect inflation caused by soundness bugs in earlier proofs [23]. The Baryon networks do not use it; Section 5.5 gives the reasons.

## 4. What Baryon changes

### 4.1 Networks

Baryon adds two networks to the inherited code. Neptune's own networks (main, testnet, testnet-mock, regtest) keep upstream's rules, and no RandomX code runs on them [25][65, §2].

| | `baryon` (main network, not launched) | `baryon-testnet-mock` (test network) |
|---|---|---|
| Network id | its own 32-bit id, which enters the RandomX key (provisional, Q5) | its own 32-bit id (provisional, Q5) |
| Proofs | real STARK proofs | mock proofs |
| Proof of work | RandomX | RandomX |
| RandomX key epoch L | 2048 blocks (placeholder, about 13.9 days) | 64 blocks (about 10.5 hours) |
| Target block interval | 588 s | 588 s |
| Minimum block time | 60 s | 100 ms |
| Difficulty reset | none | to the genesis difficulty after at least 1176 s without a block |
| Genesis difficulty | placeholder | 6000 (the minimum) |
| Launch date | provisional placeholder in the code, not a date | — |

Sources: [25][65, §2]. The ids are provisional. The rename (Q5) may change them, and since the ids enter the RandomX key, every key would change too [65, §2].

The test network uses mock proofs: a proof is accepted when its bytes decode to the "valid mock" marker, whatever claim it is attached to, without running the Triton VM verifier [25][26]. It exercises RandomX mining, key epochs, difficulty control, sync, the emission rules and the wallet. **It does not test proof soundness, privacy proofs or the real cost of composing, and on it a modified node could forge balances** [26].

The main network `baryon` has not been launched. Its launch date and genesis difficulty are placeholders in the code. They will be set only once the conditions in Section 9.2 are met [25]. Until a release sets them, the node refuses to run the main network (`refuse_unlaunched_network` in `node/neptune-core/src/lib.rs`).

### 4.2 Genesis

Neither Baryon network has a premine or a redemption or claims pool: the premine distribution of each is empty, every coin is a block reward, and a test pins this [27]. Each genesis block holds exactly one output, which carries no coins (an empty coin list) and differs per network. It gives each network a mutator set of its own, as Neptune's networks get from their premines, and keeps the accumulator's index arithmetic away from an empty list [27]. It is neither a premine nor a burn.

On a network with real proofs, nobody can spend this output; the construction uses Tip5's two hashing domains [27][28]:

- **Lock script.** Its lock-script hash is a fixed-length-domain Tip5 hash. A lock script's hash is a program digest, which is a variable-length-domain hash. A program that matched it would need a preimage across the two domains.
- **Receiver digest.** Its receiver digest is a variable-length-domain hash of a public tag. Spending needs a receiver preimage r whose fixed-length hash of (r, 0) equals that digest, which is again a cross-domain preimage.

The output is therefore unspendable by construction, *assuming the preimage resistance of Tip5*. On the mock-proof test network, proofs protect no output, this one included [27].

The current test-network genesis digest (Tip5) is `a7d2b65ff71d51a9d672daa83aa08889b9a83363804ac4466fa5e3f969faace08531db9b77857e14`. A known-answer test pins it [27]. The test network will be reset once, together with the rename of the names it inherits (Section 4.10); if the rename changes the network ids, the genesis block and this digest change. On a Baryon network, a node refuses a data directory whose stored chain starts at another genesis [29]. The code contains a provisional definition of the main network, with a placeholder genesis, launch date and difficulty. It is not final: the rename and a genesis beacon will change it, and this paper does not reproduce it. No final main-network genesis will be fixed until the conditions in Section 9.2 are met.

### 4.3 Proof of work: the rule

On the two Baryon networks the proof of work is RandomX. The algorithm is chosen by an exhaustive match on the network with no wildcard arm. A network added upstream later therefore fails to compile until its algorithm is chosen [25][65, §3 D1].

**Notation.** p = 2^64 − 2^32 + 1. A Tip5 digest is five field elements e0..e4, each with its canonical representative in [0, p). LE32(x) and LE64(x) are x as 4 and 8 bytes, in little-endian byte order. enc40(d) = LE64(e0) ‖ LE64(e1) ‖ LE64(e2) ‖ LE64(e3) ‖ LE64(e4), which is 40 bytes. L is the key-epoch length in blocks [65, §2].

**Work rule.** It applies to a block at header height h, with header difficulty D (an integer formed from five 32-bit limbs) and Tip5 block hash X, the existing block hash [65, §2][30]:

1. h ≥ 1. The genesis block carries no work and is accepted by identity only.
2. D ≥ 6000 [31].
3. The key is K = `"Baryon/RandomX/key/v1"` (21 ASCII bytes) ‖ LE32(network id) ‖ LE64(⌊h/L⌋), 33 bytes in total. RandomX allows keys of up to 60 bytes [30][40].
4. The input is M = enc40(X), 40 bytes. Nothing else is hashed.
5. R = RandomX(K, M), 32 bytes: RandomX version 1 in its default configuration (Argon2 salt `"RandomX\x03"`), as implemented by the reference code at commit `befccbf5954075ce169fa6d15859a9f7d6d49090` of branch `v1.x` [41][34]. R does not depend on run-time options such as JIT or interpreter, light or full mode, or large pages.
6. H = Σ R[i]·256^i for i = 0..31, that is, R read as a little-endian 256-bit integer.
7. The work is valid if and only if H · D ≤ 2^256 − 1.

Steps 6 and 7 make the comparison that Monero's `check_hash` makes [44]. Verifier and miner use one function, which is exact and uses no division [65, §3 D4].

**Input.** The Tip5 block hash already commits to the header, body, appendix and proof. So no second serialisation of the block enters consensus, and no block carries a separate hashing blob [65, §3 D2][30]. A side effect is that stock Monero pool miners cannot be pointed at Baryon unchanged. This raises the effort for rented hardware, but it is not a security bound: the miners are open source and can be modified [65, §3 D2].

**No exemptions.** On the Baryon networks every block of height ≥ 1 needs valid work. A test-network block that resets the difficulty must still carry work at its own (reset) difficulty. Mock work is never accepted, and the Tip5 threshold is neither required nor checked [65, §2][32][25]. The unit of difficulty becomes the expected number of RandomX hashes per block. Difficulty control, cumulative work and fork choice by cumulative work are unchanged from upstream [65, §2].

### 4.4 Key schedule

The key is a predefined sequence that depends only on a domain tag, the network id and the epoch number. It contains no chain data and no genesis digest, so any node can check a block's work without access to the chain, including blocks that arrive out of order during sync [65, §3 D3]. The RandomX authors write: "To achieve ASIC resistance, the key K must change and must not be miner-selectable". They recommend chain data as the key, and where that "cannot be used for some reason, use a predefined sequence of keys" [41]. Baryon's key changes every L blocks, and no miner can choose it. The whole sequence is known in advance.

Block 1 commits to the genesis digest through its parent link. A public random string fixed only at the announced start and placed in the genesis block (a *genesis beacon*) would therefore stop anyone from mining ahead of launch, without being part of the key. The beacon is planned but not implemented [65, §8]. The choice between a predefined and a chain-derived key, and the main-network epoch length, are open before any main-network genesis (Q10) [65, §8].

### 4.5 Native checks

Every node checks RandomX work natively for every block, through one helper, `block_has_work`, placed above upstream's exemptions in all four places where upstream judges work: `Block::has_proof_of_work`, `has_proof_of_work_against`, `has_own_proof_of_work`, and `BlockHeaderWithBlockHashWitness::validate_against_parent` [30][32]. On the RandomX networks, `Block::has_proof_of_work` checks what the parent fixes (the height, which selects the key, the difficulty and the cumulative work) before it computes any hash, so a header that breaks these cheap rules costs no cache build [65, §8]. RandomX work runs off the asynchronous runtime's worker threads [30][65, §8].

A failure of the RandomX engine (no memory for a cache or a machine) is never turned into a verdict of "no work", because that would reject a valid block and penalise the honest peer that sent it. A running engine retries once after releasing idle caches and then stops the process; an engine that cannot start stops the node at once [30][65, §3 D6]. A peer can exploit this under memory pressure (Section 8.5). A process-wide manager keeps at most two resident caches of 256 MiB, one for the epoch of the next block on the tip and one for any other epoch, plus, briefly, an evicted cache still in use by a running hash or the miner [65, §3 D8].

### 4.6 The block program variant

RandomX cannot run inside Triton VM, and the emission rules of Section 5 differ from upstream's. Baryon blocks therefore carry the claim of a Baryon variant of the consensus program `PredecessorIsValid`, which checks the previous block. The choice is made at compile time by two flags, `asserts_prev_block_work = !network.uses_randomx()` and `tracks_emission_pool = network.is_baryon_family()`; the second also turns the lustration rules off [16][65, §3 D7][68, §4.3, §5.3]. The variant differs from upstream's program in these ways, and a structural test states every difference [33]:

- **Work.** It does not import `MeetsThreshold` and does not call it for the previous block. It still asserts that the previous block's difficulty is at least 6000.
- **Subsidy.** It computes the previous block's subsidy with `BlockSubsidy::BARYON`, the schedule of Section 5.1 without the inherited offset [37].
- **Burn.** It computes the previous block's burn from the three public counts of its kernel with a snippet of its own, `BurnOfCounts`, asserts that the fee covers it, and pays the guesser the fee minus the burn [37][68, §4.3].
- **Emission pool.** It checks that the pool words in the previous block's header decode, then the coinbase bound, the pool update and the cap of Section 5.3, in the order the native rules use [68, §4.2, §4.3].
- **Lustration.** It checks none of upstream's lustration rules: it does not look for lustration announcements and does not track the threshold or the counter. Its check of the lustration status is stricter instead: where upstream's program asserts that the six status words in the previous block's proof-of-work field decode, the variant asserts that each of them is zero, as the native rules do on the Baryon networks (Section 5.5) [16][68, §5.3].
- **Claim output.** Its claim output carries the previous block's pool after upstream's fields, so it is 4 words longer, and the variant looks for its parent's claim with that length. The six lustration words among upstream's fields are zero [16][68, §4.3, §5.3].

Every other rule of upstream's program is kept. The variant's program digest is consensus-critical, and a snapshot test freezes it [33]:
`8286d6de7ceba8feae5f994287b85bb6bfa7c3c9745eaabb208e72b72fdadd69e1ca42b19d08f4aa`.
The upstream program's digest is unchanged and identical to neptune-core v0.21.0:
`11e0d64596d3b0ac36f8a4f6c842d3a0e36756d10732b6cce133f3fe70f5ed243033dbbbf9c5298e` [33][1].
Changing the variant resets or forks the Baryon networks. The next Triton VM release changes the AIR, and with it the digests of all consensus programs, upstream's included (Section 8.1).

### 4.7 Consequence: the block proof no longer covers past work

On the Baryon networks a block's recursive proof still attests to the validity of all its ancestors, **but not to their proof of work**. Neptune lets a node accept one recursive proof in place of the chain's history. On Baryon, validity is still proven recursively, but work must be checked natively, block by block [65, §2]. Two checks enforce this:

- On RandomX networks, `validate_tip` refuses with an error [32].
- A node refuses to start on a stored tip without valid RandomX work [29].

In addition, light clients must not treat the "work since activation" output of `PredecessorIsValid` as evidence of work [65, §2].

Neptune's sync challenge relied on the tip's recursive proof for the work of a whole fork. On Baryon, a response to the challenge gets its cheap checks, then every proof, then its work; the work is checked natively for the tip and its parent and for ten sampled blocks, five sampled close to the peer's tip and five sampled uniformly between the node's own tip height and the peer's claimed tip height, each together with its parent [36][65, §8]. The challenge therefore samples a fork's work rather than proving it. By the paper's own estimate, if only a fraction f of the fork's blocks in that height range carry valid work, the fork passes the five uniform samples with a probability of at most about f^5, since each sampled block must carry work; because each sampled block's parent is checked too, the probability is lower when the blocks with work are scattered (about f^10 if they are placed at random). Blocks of the fork below the node's own tip height are not sampled. Passing the challenge only lets a peer start a sync: during sync the node checks every block's work natively, in order, against its parent, and once synced it checks each new block natively [65, §3 D12]. The sampling is accepted and recorded as such [65, §8].

### 4.8 The RandomX library

RandomX is the official C++ reference implementation [41], vendored unmodified from the maintenance branch `v1.x` at commit `befccbf5954075ce169fa6d15859a9f7d6d49090` (the head of `v1.x` when it was pinned on 2026-12-13, a commit of 2026-10-25), in its default configuration, with a SHA-256 manifest of the tree [34]. That branch is version 1.2.3 plus backported fixes, among them a use-after-free in `randomx_vm_set_cache` and ignored JIT page-protection errors. It was chosen over `master`, which carries RandomX version 2 behind a flag [65, §3 D5]. A C++ shim lets no exception cross into Rust, and the JIT runs in secure mode (write-xor-execute pages), because the hashed inputs come from other parties' blocks [65, §5].

At every start on a RandomX network, before loading its state, the node checks its RandomX build against two official test vectors (key `"test key 000"`, inputs `"This is a test"` and `"Lorem ipsum dolor sit amet"`), with the production flags and with the portable interpreter. A wrong output stops the node, with no fallback [34][29]. The crate's own tests run all six official vectors under every implementation the machine supports [34]. The library is built and tested only for x86-64 Linux; on macOS the JIT is off and the much slower interpreter is used [65, §5][34].

RandomX is by tevador and The Monero Project (copyright holders named in the tree also include SChernykh and jtgrassie), under the BSD 3-Clause licence. Parts come from the Argon2 reference implementation by Daniel Dinu, Dmitry Khovratovich, Jean-Philippe Aumasson and Samuel Neves, used under CC0. Binaries that contain RandomX reproduce its licence notice [34][41]. Neither the RandomX authors nor the Monero Project endorse Baryon.

### 4.9 The miner

The node's built-in miner (upstream's "guesser") computes RandomX on the CPU, in light mode only in this version: the threads share the 256 MiB cache of the block's key, each owns one RandomX machine, and only the nonce in the proof-of-work field changes. It never allocates the 2 GiB full dataset and never uses large pages [35][34]. RandomX describes light mode as meant for verification [41]. Full-dataset mining, several times faster (about 5 to 10 times by RandomX's reference table, depending on how threads are counted; not measured here), is a follow-up (Q9); until then the default miner is that much slower than a full-dataset miner could be [41][65, §8].

The calls that hand Tip5 puzzles to external miners, including JSON-RPC `get_block_template`, refuse on RandomX networks, because the threshold they would publish is wrong there [35]. A guesser therefore works on proposals received by its own node. An external-miner interface for RandomX does not exist yet (Q9) [65, §8].

### 4.10 Implementation status

**Built.** The RandomX proof of work, the native checks, the miner and the program variant (Sections 4.3 to 4.9); the network protections of Section 8.5 [65, §8]; the emission rules of Section 5 on the Baryon networks, natively and in the program variant: the schedule without the inherited offset, the counted fee burn, the emission pool, and the fee rules of the relay policy, the mempool, the composer, the proof upgrader and the wallet [68, §7.1]; the Baryon networks' rules without lustration (Section 5.5), natively, in the program variant, in the mempool and in the wallet [68, §5.3]; and the supply figures and the new call of Section 5.4 [68, §5.4]. **Not yet built:** the reset of the test chain onto the emission rules [68, §7.1]. The default fee is built: on the Baryon networks a payment made with `send` or `send-to-many` in the command-line client, or with the RPC interfaces, needs no fee, and without one the wallet pays the least fee that covers the burn of a transaction with the inputs it selects, a change output and an on-chain notification for each output [81].

**Tests.** These pass: the RandomX crate's tests, with the official vectors; the RandomX unit tests with a stand-in hash; the snapshot, structural and variant tests of `PredecessorIsValid`, including runs of the variant in Triton VM without proving; integration tests with real RandomX (pinned outputs through Baryon's key and input, and one block mined at the minimum difficulty); and the consensus tests of the emission rules, including 36 randomised cases in which the variant is checked against the native rules [33][65, §6][68, §7.1]. The removal of lustration (Section 5.5) changes the variant, its snapshot and its structural test, and adds tests of its own in every layer; these pass, and so do the three-node rehearsal and the guide's commands on the test network [68, §5.3]. Not yet run: the tests that need real proofs, which need more memory than the test machines have, and part of the node crate's own test suite. The miner and the node's start-up have no automated tests yet. The real-proof path with the variant needs about 120 GiB of memory and has never run [65, §6].

**Measured figures.** These come from one run of a scratch program on 2026-12-13, not a benchmark, on an x86-64 test machine (6 vCPU, 2.3 GHz, not idle) [65, §1]:

| Measurement | Result |
|---|---|
| Building one RandomX cache (Argon2 fill of 256 MiB, AVX2) | 0.63 to 0.66 s |
| Light mode, JIT (secure mode, hardware AES), 1 thread | 39.7 hashes/s |
| Light mode, JIT, 2 threads | 74.1 hashes/s |
| Light mode, interpreter | 2.0 hashes/s |
| Engine start with self-check | 1.8 s |
| Peak resident memory, one cache and two machines | 264 MiB |

These figures describe one machine under load; they are not a performance claim and say nothing about rewards.

**Local runs,** on 127.0.0.1 only, with no outside connections [65, §6]. (1) On the genesis of that time (before the current genesis output), 65 blocks were mined on `baryon-testnet-mock` on two threads of the test machine above, averaging 41 hashes per second under its other load. The chain passed height 64; restarts at heights 4, 18 and 64 kept it; block 64 and the block mined after the last restart used the new key; the node refused `mine-blocks-to-wallet` and `mining_getBlockTemplate`. (2) On the current genesis, one node mined block 1, and a second node received it from its peer, checked its RandomX work and took it as its tip. (3) After the native emission rules were built, a local chain of seven RandomX blocks: a transaction with a zero fee was refused, and after a block that burned part of its fee, the next block's coinbase claimed the subsidy plus the pool's release. None of these runs involved real proofs or a public network.

**Reviews.** The RandomX library was reviewed four times by reading, the native checks and the miner twice, followed by an audit against the design. None found a defect in the consensus rule, the program variant or the cache policy; all findings were minor and applied [65, §9]. The network protections were reviewed, and each of their new rules was shown to catch a deliberately broken copy of itself [65, §9]. The emission specification was reviewed twice, for economics and for consensus, and its figures recomputed independently [68]. **These were internal reviews, not an external audit.**

**The test chain.** The private test chain still runs a build from before the emission rules. Those rules change the Baryon variant's digest, the guesser's reward and the state after every block, so the stored blocks of the test chain will stop validating under the new build. The removal of lustration (Section 5.5) changes the variant's digest again, and its rule that the six lustration words be zero refuses the lustration status that the test chain's blocks carry. The test chain will therefore be reset once, after the last stage of the work and together with the rename of the names it inherits: every node discards its data at the same agreed moment and restarts on the new build. If the rename changes the network ids, the chain restarts from a new genesis block. No node of the test chain runs a build from the intermediate stages [68, §7.1].

## 5. Supply and fees

The rules in this section are decided and built in the node for the Baryon networks; the private test chain still runs a build from before them (Section 4.10) [68, §7.1]. Every figure below is derived in the specification [68]. The figures state protocol limits on issuance, nothing more. Real block times vary, so all durations are approximate.

### 5.1 The schedule and its cap

New coins are created only as block rewards; there is no premine and no sale [27]. On the Baryon networks the subsidy of a block at height n ≥ 1 is

H(n) = ⌊H_0 / 2^g(n)⌋, with g(n) = ⌊n / 160,815⌋ and H_0 = 128 coins = 512·10^30 units,

computed in the smallest unit (1 coin = 4·10^30 units) [68, §1.2][37]. The genesis block creates no coins [27]. A *generation* of 160,815 blocks lasts about 3.0 years at the 588-second target interval. Generation 0 holds the 160,814 blocks from height 1 to 160,814, and the subsidy halves at heights 160,815, 321,630 and so on. It is 0.125 coin per block around year 30. The last non-zero subsidy, one smallest unit, is paid in generation 108, which starts at height 17,368,020 (about year 323.6); from height 17,528,835 (about year 326.6) the subsidy is zero. There is no tail emission [68, §1.2].

Neptune Cash adds an offset of 21,310 blocks, left from its 2025 chain restart, to the height before it counts generations. The Baryon networks drop it; Neptune's own networks keep it [68, §1.2][37].

The sum of all subsidies is

CAP = 160,814 × H_0 + 160,815 × (H_0 − 37) = 321,629 × H_0 − 5,950,155 units,

that is **41,168,512 coins minus 5,950,155 of the smallest unit** (164,674,047,999,999,999,999,999,999,999,994,049,845 units). The second term uses the identity Σ_{g≥1} ⌊x / 2^g⌋ = x − popcount(x), with popcount(H_0) = 37 [68, §1.3]. CAP is 831,488 coins plus 5,950,155 units below the protocol's limit on amounts of 42,000,000 coins [37]. A unit test recomputes CAP from the schedule [37][68, §6.1].

Table 1 gives the share of CAP that the schedule assigns to the blocks mined by a given time, if every block took exactly 588 s. It is arithmetic from the schedule, not a forecast; the amount actually minted can be lower when composers leave part of their bound unclaimed (Section 5.3).

*Table 1. Share of CAP scheduled by time, at exactly 588 s per block [68, §1.3].*

| Time after launch | Share of CAP scheduled |
|---|---|
| 1 year | 16.7% |
| 3 years | 50.0% |
| 6 years | 75.0% |
| 10 years | 89.6% |
| 20 years | 99.0% |
| 30 years | 99.9% |

### 5.2 Fees, the counted burn and time locks

The composer claims the coinbase and passes a share to the guesser through the block's transaction fee; the share is 0.5 by default, and guessers can refuse proposals below a minimum fraction, also 0.5 by default [19]. Fee and coinbase are public kernel fields, while output amounts are hidden [5], so a burn taken from the fee can be counted publicly without affecting privacy.

**The burn.** On the Baryon networks every block burns a part of its fee, like EIP-1559's base fee [60] but at a constant rate. The *weight* of a transaction kernel counts 50 per input, 5 per output and the encoded size of its announcements, in field elements; all three are public [5][68, §2.1]. A block whose kernel has weight w burns

B = β × max(0, w − 1,024), with β = 2^−20 coin per unit of weight,

which is exactly 3,814,697,265,625,000,000,000,000 of the smallest unit per unit of weight. The genesis block burns nothing. A block whose fee is below B is invalid. The burn is taken from the fee, which is the reward of the guesser, the miner who finds the block's proof of work: the guesser receives fee − B [68, §2.1, §2.3][37].

The weight approximates block space: an input's index set is 49 field elements and an output is a 5-element digest [68, §2.1][9]. It leaves out the encoded size of the inputs on purpose, because that size changes when a waiting transaction is updated to a newer mutator set; a fee fixed when the transaction is made therefore keeps covering the burn. Every variable-size field of the kernel is counted, so a block's burn follows from what the block carries [68, §2.1].

**Who pays.** Consensus checks only the block's total fee, not what each transaction contributed. Nodes running the default software relay a transaction, accept it into their mempool and merge it into a block only if its fee covers β times its own weight, and the default wallet refuses to make a transaction whose fee does not [68, §2.2, §2.4, §7.1]. So with the default software the share of the subsidy passed to the guesser is not burned, as long as the composer's own reward transaction stays within the 1,024 free units, which the default one does. A composer that adds weight of its own, or includes transactions that pay less, pays the excess out of what it passes to the guesser: the burn total follows from the block's contents, but anyone in the block may pay it [68, §2.2]. The 1,024 free units per block also mean that a small part of each block carries no burn; the burn so avoided is at most about 0.001 coin per block.

**Size.** β is small on purpose. By the specification's estimates, which are to be measured before any main network [68, §2.5]:

- a transfer with two inputs and two outputs burns about 0.00047 to 0.00078 coin, at or below today's default relay minimum of 0.001 coin for two inputs;
- a transfer with one input and two outputs, both with Generation-address notifications, needs about 0.00073 coin, about 46% above today's minimum of 0.0005 coin for one input;
- single-proof transactions, which have no fee minimum upstream, now need β × w, about 0.0004 to 0.0008 coin for a normal transfer;
- a full block burns at most about 0.83 coin, and ten two-input transfers with Generation-address notifications per block burn about 0.0075 coin per block, about 400 coins a year.

Most of a normal transfer's weight is on-chain payment notifications, which let a wallet recover its funds from the seed (Section 8.3); one to a Generation address is about 350 units, and at β it costs about 0.00034 coin of burn. A higher rate should come with a lower weight for announcements, or a free allowance of notification words per output, so that the burn does not push wallets towards off-chain notification [68, §2.1].

**The coinbase and time locks.** On the Baryon networks a block may claim a coinbase C with 0 ≤ C ≤ H(n) + ⌊P / 2^18⌋, where P is the emission pool after its parent (Section 5.3); the default composer claims the full bound [68, §3.1, §5.2]. When a transaction carries a coinbase, the native-currency type script requires at least half of the total output amount to be time-locked for at least 3 years [19]. That rule is unchanged, and it now applies to a coinbase that includes the pool's release. The guesser receives fee − B in two outputs; half of it, rounded down, is time-locked for 3 years [19][68, §5.1].

### 5.3 The emission pool

Burned coins, and any subsidy a block leaves unclaimed, enter a public *emission pool* P (`emission_pool` in the code; unrelated to Neptune's claims pool of Section 4.2, which Baryon does not have). Every block header records the pool after that block in four unused words of its proof-of-work field, which the block hash commits to [68, §4.1][37]. With P_0 = 0 at genesis, a block of height n ≥ 1 with coinbase C_n and burn B_n must satisfy [68, §3.1]:

- **coinbase bound:** 0 ≤ C_n ≤ H(n) + ⌊P_{n−1} / 2^18⌋;
- **update:** P_n = P_{n−1} + H(n) + B_n − C_n;
- **sanity bound:** P_n ≤ CAP.

Only the release ⌊P_{n−1} / 2^18⌋ is rounded down; the remainder stays in the pool, so rounding creates or loses no unit [68, §3.1]. Every node checks the pool of every block against its parent's, and each block's proof attests to the pool of its predecessor (Section 4.6). On the test network the proofs are mocked and attest nothing (Section 4.1).

**Release over time.** If every block claims its full bound and no new burns arrive, the pool shrinks by a factor of 1 − 2^−18 per block, so it halves in about 181,704 blocks, about 3.4 years. Of a single burn, half is released again within about 3.4 years, 90% within about 11.2 and 99% within about 22.5; the mean delay is 2^18 blocks, about 4.9 years. With a steady burn of b per block the pool tends to 2^18 × b and the release per block tends to b, so the coins burned are released at the rate they are burned, smoothed over years. At β = 2^−20 the part of the pool fed by burns stays below about 217,000 coins, 2^18 times the largest burn of a full block [68, §3.2].

These figures hold only while every block claims its full bound. A block that claims less leaves the difference in the pool and slows the release, and under-claiming, not burning, then decides the size of the pool. In the specification's simulation, composers that claim 90% of the bound leave a pool of about 1.7 million coins by year 5, and a composer that claims only H(n) never takes the release [68, §3.3]. The bound below holds in every case.

**The bound.** Let M(n) = H(1) + … + H(n) be the scheduled supply, and I(n) and D(n) the sums of the coinbases and of the burns of blocks 1 to n. Then [68, §3.3]:

1. I(n) − D(n) = M(n) − P_n, by induction from the update rule and P_0 = 0.
2. P_n ≥ 0: the coinbase bound and B_n ≥ 0 give P_n ≥ P_{n−1} − ⌊P_{n−1} / 2^18⌋ ≥ 0.
3. So the coins minted as coinbases minus the coins burned, I(n) − D(n), never exceed M(n) ≤ CAP.
4. P_n ≤ M(n) ≤ CAP as long as I(n) − D(n) ≥ 0, which holds when the proofs are sound: every burn is paid from a fee, and every fee from inputs or a coinbase. The sanity bound keeps P at or below CAP even if soundness fails, so the pool arithmetic cannot overflow.

Every node enforces these rules for every block, and each block's proof enforces them for its predecessor. Coinbases, burns and the pool are public, and every node checks the coinbase bound and the update natively for every block, so items 1 to 3 do not depend on the proofs. They bound the coins that enter through coinbases, not coins created through a flaw in the proofs that keep amounts private. A soundness failure would allow hidden creation of coins (Section 8.1), which is why no main network starts before the gate of Section 9.2. On the mock-proof test network nothing prevents such forgery (Section 4.1).

### 5.4 Supply figures, parameters, and what is not done

**Supply figures (built for the test networks).** On the Baryon networks a node reports [68, §5.4]:

- the scheduled supply M(h) at the tip h, computed exactly;
- the net issued amount M(h) − P_h, coins claimed by coinbases minus coins burned, read from the tip header. It is the main supply figure, because unlike M(h) it stays right when composers under-claim;
- CAP as the emission cap; burns are not subtracted from it, because the pool releases them again;
- the burned total D(h), the sum of the block burns over the tip's ancestry (archival nodes only);
- a circulating figure, an estimate kept to the node's own interfaces: the net issued amount minus an estimate of the amount still time-locked, never below zero. The estimate sums, over the last 161,004 blocks (three years at the target interval), half of each block's fee after the burn, which the guesser locks, and half of what its coinbase claims beyond the block's fee, a lower bound for the half the composer locks. It assumes blocks at the target interval;
- through a new call, the pool, the next block's subsidy, release and maximum coinbase, the height of the next change of the subsidy, whether the network's proofs are mocked, and the parameters below.

A figure the node cannot compute is reported as unknown, never as zero. The node keeps the totals per block, so a reorganisation changes nothing that was stored. The node's former "burned supply" statistic read a hand-written list of burns on Neptune's main network, which on Baryon finds nothing; on Baryon that list is empty, and D(h) replaces it [68, §5.4]. These figures are node-local accounting, not consensus [38], and on a network with mocked proofs nothing attests them.

**Parameters.** β, the 1,024 free units, the weights 50 and 5, the release divisor 2^18 and CAP are constants compiled into the Baryon block program and into the node [37][68, §4.5]. Changing any of them is a network upgrade, whose method is open (Q3, Section 6.2).

**Not in version 1.**

- **No recovery of lost coins.** The pool releases burned and unclaimed coins only. Coins in wallets whose keys are lost are not recovered, and the cap is not raised to compensate [68, §3.3]. Spending an output needs its owner's receiver preimage [9], and consensus cannot see which outputs remain unspent [7]. Ergo's storage rent, which lets miners charge or spend outputs idle for four years, works because Ergo's outputs and amounts are public [61]; here it would need openings escrowed to miners, which would break privacy. In this paper's assessment, the designs that could work, an expiry with a duty to refresh (a generalised lustration) or demurrage, are hard on holders (cold storage, inheritance), reveal amounts and greatly enlarge the audit.
- **No voluntary burn counted by consensus.** Sending coins to a lock script that always fails remains possible [4], but the amount is hidden like any other output, so consensus does not count it and it does not enter the pool. A counted voluntary burn, in which a transaction reveals the opening of one of its own outputs to that lock script, would widen the audit; it could be added later as a network upgrade [68, §2.7].

### 5.5 Lustration on Baryon

**The Baryon networks have no lustration (Q4, decided).** No spend has to reveal its amount, and neither the native rules nor the block program track a lustration threshold or counter; the wallet spends the earliest outputs like any other [23][73]. Neptune's own networks keep the rule unchanged [23]. On the Baryon networks, the six words of the proof-of-work field that hold the lustration status on Neptune's networks must be zero in every block, and a block with any other value there is invalid [73]. The layout of the field is unchanged, so the emission pool keeps its four words (Section 5.3), and the claim output of the block program keeps its length, with its six lustration words at zero (Section 4.6) [16][37]. In the epoch table that every block proof commits to (Section 6.1), the two lustration fields, the counter's initial value and the reset flag, are zero on the Baryon networks; the table's layout is unchanged as well, because upstream's program reads its fields by position [23][39]. An announcement marked as a lustration is an ordinary announcement on these networks: it counts in the burn like any other, and no rule reads it [68, §5.3]. These rules apply to the chain that starts at the test network's reset; the private test chain, which runs an earlier build, keeps the inherited rule until then (Section 4.10).

The reasons lie in the rule's scope on a new chain. Inherited unchanged, lustration would start at block 1, with a counter of 128 coins: one block subsidy, since there is no premine or claims pool [23]. A spent output does not reveal its AOCL leaf index, only a range of leaves derived from its 45 Bloom-filter indices, so the rule would bind every output whose range could reach back to block 1 [73]. That is every output of AOCL batch 0 (leaves 0 to 7: on a chain whose blocks carry only coinbase outputs, the genesis block, block 1 and most of block 2), and an output of batch b (8 leaves each) with probability (1 − b/256)^45: about 84% for b = 1, 41% for b = 5 and 17% for b = 10, and none from batch 256 on [73]. Spends of the outputs of the earliest few hundred blocks would thus often have to reveal their amounts, which add up to far more than 128 coins; each such spend lowers the counter, and a block that would take it below zero is invalid [73]. Once 128 coins had been revealed, the remaining early outputs that must lustrate could no longer be spent. A counter that covers every output that may have to lustrate, the other option on record, would not strand them, but each of their spends would still publish its amount. Neptune introduced the rule to detect inflation caused by soundness bugs in earlier proofs (Section 3.10) [23]; on a Baryon network its threshold would be set once, at block 1, so the rule would only ever concern the outputs of the earliest few hundred blocks.

## 6. Upgrades

### 6.1 How rules change today

The consensus rules for a block are chosen by height. Both Baryon networks use the newest inherited rule set from block 1 and do not yet have a fork table of their own [39]. Network parameters and program digests sit in an epoch table that every block proof commits to. The table holds at most 8 epochs, and appending an epoch is a hard fork, so every node must switch at once [39].

The block program looks for its parent's proof claim under its own program digest and a fixed proof version. Any change to that program therefore breaks the recursive chain of proofs at the switch [39]. On Baryon this costs less than upstream, because Baryon does not sync from one tip proof anyway (Section 4.7). What is lost is the succinct validity attestation for blocks before the switch.

The header carries a version field. Its only rule is that it must equal its copy stored in the proof-of-work field, and miners can already set it with a command-line option documented as usable for signalling [32][19]. No Baryon test yet shows that a non-zero version is accepted on a RandomX network.

### 6.2 Proposal (not built)

The upgrade method is a proposal, described in `docs/design/upgrades.md` [66], and nothing of it is built (Q3). In outline:

- **Normal upgrades** would activate at a height once miners have signalled support in the block header's version field and a threshold has been reached, in the style of BIP9 and BIP8, counted by height [62][63][66]. Signalling by miners does not decide for anyone else: each node operator decides which release to run, and a node that does not run the new release does not follow the new rules.
- **Emergencies** would use a release with a fixed activation height on short notice, with no alert key, admin key or privileged checkpoint signer; none exists in the code today [66][67].
- **Before any main-network genesis,** the block program must become upgradeable (the parent's program digest and proof version per epoch, and room for more than 8 epochs), and the meaning of the version field must be fixed [66]. The emission parameters of Section 5 are not in the epoch table, which upstream's program shares: they are constants compiled into the Baryon block program, so changing one is a network upgrade. The upgrade method may give each epoch a new program digest, which needs no new field, or append a Baryon-only parameter table to the claim input; such a table would have to exist before the main network's genesis, because adding it later changes the encoding of every block's claim [68, §4.5]. This helps only with changes that keep the Triton VM proof version; a soundness fix that changes it would still need a reset or an explicit checkpoint decision.
- **Process, needing no code:** public written proposals, time between a release and the start of signalling, and reproducible builds signed by several people [66][67]. None of this exists yet.

### 6.3 Limits of signalling

With few miners, a threshold measures hash power, not users' agreement. Most Baryon changes will be hard forks. For those, signalling coordinates the switch but does not protect nodes that have not upgraded [66].

## 7. The network

### 7.1 Separation from Neptune

The Baryon networks are separated from Neptune's on the wire by network name in libp2p identify, the Kademlia protocol id and the handshake [24]. Blocks cannot cross between them: the RandomX key contains the network id, the work rule differs and the genesis blocks differ [25][27]. The transport, the `/neptune/` prefix, the agent string and the default ports are still Neptune's until the rename (Q5). On the Baryon networks the node opens no listener on Neptune's legacy peer port 9798: peers connect over libp2p only, on TCP port 9801 and QUIC on UDP port 9800 [82, §2][83].

Nodes with the same network name but another genesis block or other rules are kept apart by a chain tag. The tag is 16 hexadecimal characters of a Tip5 hash of the network id, the genesis digest, a rules epoch, the difficulty rule, the proof-of-work parameters, the native constants of block validity and the digests of the consensus programs [82, §4][83]. On the Baryon networks it is part of the Kademlia protocol id and of the identify protocol version, and the handshake carries it. A node refuses a peer whose tag differs or is missing, so nodes of an old test chain are refused at connection [24][83]. The tag is a filter for honest nodes that run stale rules or another chain, not a security control: a peer states its own tag and can copy any public one. Only the validation of blocks keeps a foreign chain out [82, §4].

### 7.2 Peer discovery and seeds

The inherited address book holds bootstrap peers only for Neptune's networks. Baryon's bootstrap entries are compiled into the node. The test network will have one: the project's seed node, at its IPv4 address and TCP port 9801, pinned to the seed's libp2p peer id, so that libp2p refuses any other key at that address [82, §3][83]. The list is still empty, because the seed's key has not been made; today a Baryon node joins only through explicit `--peer` arguments, and learns further peers from those it reaches [24]. A node dials a pinned entry at start and again whenever the connection is lost, and it dials the addresses it learns from peers pinned to the peer id it learned them from [82, §3]. `--no-bootstrap` makes a node skip the compiled entries; `--restrict-peers-to-list` makes it dial only its `--peer` entries [83]. A node started with `--evict-for-newcomers`, an option meant for the seed, makes room for a new peer when all its peer slots are taken: it disconnects a peer from the address prefix that holds the most slots, at most once every 10 seconds and at most once every 10 minutes for newcomers of one prefix [82, §7][83]. The swarm also cannot dial DNS addresses yet [24]. One seed run by the project is a single point of failure for new nodes that are given no `--peer` entry. The aim is bootstrap entries and DNS seeds run by at least three independent operators, so that the network does not depend on any single operator's servers [67]. None of these seeds exists yet.

### 7.3 Test networks

Today only a private test chain runs, with no public port.

A public test network will follow once these prerequisites are met: the seed's bootstrap entry in a release; the unreleased neptune-core security fixes of December 2026 merged [72]; and the remaining RandomX items for a public test network (Q9) [65, §8]. The pinned bootstrap entry and the refusal of old test chains at connection are built (Sections 7.1 and 7.2). A release is refused unless its client reports the pinned genesis digest of the test network, no rehearsal build and at least one pinned bootstrap entry [82, §9]. The Rust toolchain is pinned (`node/rust-toolchain.toml`).

The test network's coins have no value, are not sold and never convert into main-network coins. The chain will be reset once, when the last stage of the emission work is built, together with the rename (Section 4.10) [68, §7.1]; if the rename changes the network ids, which enter the RandomX key and the genesis [65, §8], it restarts from a new genesis. Later consensus changes, among them the next Triton VM release (Section 8.1), may reset it again. The test network resets its difficulty after 1176 s without a block, which the main network does not [25]. Hash rates and signal counts seen on it would not reflect a main network.

### 7.4 Network-level privacy

The node has no Tor, SOCKS5 or Dandelion-style broadcast. It connects to peers directly over IP [24]. A node announces each new payment of its own wallet to all its peers at once, with no delay; when the payment's proof must be raised before it can be shared, the node announces it as soon as the proof is ready [74]. A peer that receives the announcement can fetch the transaction's kernel and proof, and the nodes that relay it announce it to their own peers [14][74]. The node that announces a transaction earliest is therefore normally its sender, and a peer or network observer connected to many nodes can often link a transaction to the IP address that sent it. Transport through Tor or SOCKS5 is planned, with no date (Q7).

A transaction that waits in the mempool must be updated to the new mutator set after every block, and each update is announced again to all peers [74]. The update changes the inputs' removal data and the mutator-set hash but keeps the outputs and announcements, so it can be linked to the original transaction [74]. Under the main network's settings (that network has not been launched), a node by default updates only the transactions it sent or took a fee from. A sender that makes single proofs therefore announces its payment again after each block, until it is confirmed. A payment backed by a proof collection is announced again after each block by its sender until a proof upgrader raises it; after that, the upgrader updates and announces it [74]. On the test network, whose proofs are mocked, every node that makes single proofs, which includes every node started without a proving option, updates every single-proof transaction it holds after each block and passes the update on [74][75]. There the updates do not come from the sender alone; whether their timing still points to the sender has not been measured.

By default a node keeps the same network identity, its libp2p peer ID, across restarts, stored in its data directory, so peers can recognise it even when its IP address changes. `--incognito` uses a new identity for each run, and `--new-identity` replaces the stored one [79]. The node also includes libp2p's UPnP support, with no option to turn it off yet: a node listening on a local-network address may ask the router to forward its port from the internet, so block the node's ports at the router or firewall if it should not be reachable [79].

### 7.5 Running without the project

The code has no admin key, no alert key and no runtime service that the node needs. Checkpoints exist only for upstream networks [67]. Several things are still missing: independent seed operators, at least two maintainers with release rights, multi-party release signatures, reproducible builds and a public disclosure process; `GOVERNANCE.md` describes the rules the project intends to follow for them [67].

## 8. Security considerations and limitations

### 8.1 Soundness record of the inherited proof stack

Amounts and spending rules are enforced only inside the proofs. With hidden amounts, a soundness bug in the proof system could let someone create coins that nobody can see. A finite issuance holds only as long as the proofs are sound [23]. The inherited proof stack has a public record of soundness failures, and of other advisories:

| Date | Event |
|---|---|
| July 2025 | An inflation bug, after which Neptune Cash restarted from a new genesis [52] |
| January 2026 | RUSTSEC-2026-0004: the Triton VM verifier "failed to correctly sample randomness in the FRI sub-protocol", and "Malicious provers can exploit this to craft proofs for arbitrary statements". It was followed by a rollback to block 23,400 [48][52] |
| June 2026 | Soundness fixes in the recursive verifier of tasm-lib and in Triton VM; upstream's code describes the latter as a "soundness issue in Triton VM's sponge_mem_absorb instruction, as well as other under-constrained trace values", and records that "all past proofs have been found to be unsound" [23][52]. One of these defects was published on 2026-08-18 as GHSA-vjf8-9fx6-mv6x, "Triton VM Soundness Vulnerability due to Missing Constraint", fixed in triton-vm 4.0.0 [50] |
| 2026-09-15 | Two neptune-core network denial-of-service advisories, GHSA-5v7x-m7m4-7w4g (High) and GHSA-6h2v-q9jc-qm2q (Moderate), fixed in 0.17.1; not soundness defects [51] |
| 2026-10-05 | GHSA-6649-f4rh-52g9, critical: "Program-hashing sponge capacity unconstrained in Hash Table initial row allows forged program attestation", fixed in triton-vm 8.0.0 [49] |
| December 2026 | On 2026-12-07 Neptune's developers announced soundness breaks in Triton VM that need a hard fork to fix [69]. The fixes are in open pull requests to triton-vm and tasm-lib [70]. By the paper's reading of those pull requests, two of the defects are soundness defects that change the AIR: an execution that runs past the end of a program can be proven to halt under that program's digest (rated high by the maintainers), and `recurse` or `recurse_or_return` on an empty jump stack restarts the program instead of crashing (rated low to medium). A third defect is one of completeness (programs that begin with `merkle_step` or `merkle_step_mem` cannot be proven), and a fourth is fixed on the VM side without changing the AIR. All affect triton-vm 9.1.0, the latest release. On 2026-12-17 none of the fixes is merged or released, and no advisory has been published |

The pinned triton-vm 9.1.0 and neptune-core 0.21.0 are later than the fixed versions of the advisories up to October 2026 [10][1]. They are affected by the December 2026 defects. The release that fixes them is stacked on a change that replaces FRI with STIR as the low-degree test and changes the proof version [71], so it brings new cryptographic code as well as the fixes. Because the AIR changes, the digests of all consensus programs and every proof change: for Baryon, as for Neptune, that release is a hard fork, and it must be merged and tested again before any network with real proofs.

No published external audit report of neptune-core, tasm-lib or Triton VM was found. Upstream's README warns: "If a catastrophic vulnerability is discovered in the protocol, it might be restarted from genesis" [2]. Baryon inherits these risks, and this record is the reason for the main-network gate (Section 9.2).

### 8.2 Summary of assumptions

| Component | Relies on | Status |
|---|---|---|
| Theft protection (standard lock) | Tip5 preimage resistance; STARK soundness | Inherited; Tip5 cryptanalysis reaches 3 of 5 rounds [13] |
| Transaction and block validity | Soundness of Triton VM STARKs and of the recursive verifier | Conjectured 160-bit (classical) target [10], stated as 139 bits by upstream in December 2026 [71]; repeated soundness failures, two defects unfixed in a release (8.1) |
| Hiding of outputs | Tip5 as a hiding commitment; mutator-set design [7] | Inherited |
| Payment notifications (Generation) | Lattice KEM, unreviewed | Open (Q6) [21] |
| Payment notifications (EcHybrid) | Elliptic-curve Diffie-Hellman | Classical confidentiality only [22] |
| Transport | Noise with X25519 | Classical; no Tor (Q7) [24] |
| Proof of work | RandomX v1 | Earlier versions were audited in 2019 [41]; later changes, including the vendored 1.2.3 and its backported fixes, and Baryon's integration have no external audit |
| Genesis output unspendable | Tip5 preimage resistance across domains | By construction [27][28] |
| Emission bound | Native checks of public fields; STARK soundness for hidden amounts | Items 1-3 of Section 5.3 hold without the proofs; item 4 needs soundness |

### 8.3 Limits of privacy

These items remain visible. Some are on the chain; others are seen only by the peers that relay a transaction before it enters a block. Where an item differs by network, "the main network" means the code's settings for it; that network has not been launched.

- **Public kernel fields:** the fee, the timestamp, the coinbase amount, and the numbers of inputs, outputs and announcements [5]. The burn and the emission pool follow from them and are public too (Section 5).
- **Receiver identifier.** Each on-chain notification to a Generation address carries the address's receiver identifier in plaintext. It is derived from the key seed and is the same for every payment, so an observer can link and count all on-chain notifications sent to one address, though not read their amounts. On-chain notification is the default; off-chain notification avoids the link, but a lost notification means the funds cannot be recovered from the seed [6].
- **The mining key.** A mining node pays its guessing and proof-upgrading rewards to one fixed key of its wallet, the key of index 0, or to the single address given with `--mining-address`. By default its composing rewards go to the key of index 0 as well [76]. On the test network the composer's notifications are always on-chain, and its outputs go to the key of index 0 unless a coinbase distribution is set through the RPC interface; `--mining-address` and `--fee-notification` do not change them [76]. Every block header carries the receiver digest and the lock-script hash of the guesser's address in clear, so anyone can group the blocks that one wallet guessed [19][76]. By default the composer's reward also carries an on-chain notification to the key of index 0, with that key's fixed receiver identifier, so the blocks that one wallet composed can be grouped too. Upstream's code says that with on-chain notifications "fees to the same composer can be linked together as such" [76]. When one node both composes and guesses a block, the two groups are joined.
- **IP addresses and network identity,** visible to peers. The node that announces a payment earliest is normally its sender; a node keeps the same peer ID across restarts by default; and UPnP may open a port on the router (Section 7.4).
- **Script hashes in proof collections.** A transaction backed by a proof collection carries the lock-script and type-script hashes of the coins it spends, and every node that relays it or raises its proof sees them [14][75]. Anyone who knows a Generation address can compute its lock-script hash and so recognise spends from it [4]. The type-script hashes show the kinds of coin spent, such as a time-locked reward [75]. Blocks carry only merged single proofs, so the hashes stay on the relay path. On the main network a machine with more than 16 GiB of RAM and more than 2 physical cores makes such transactions by default (Section 3.6), and peers relay them when the fee is high enough. On the test network a node makes them only when its operator asks for them, and nodes running the default software neither fetch nor relay them [74][75].
- **Change, seen by relaying peers.** Every peer that relays a transaction sees its outputs and notifications in the order the wallet made them, and the updates after each block keep that order (Section 7.4) [74][77]. The wallet puts the change output last and sends change to a viewing address, whose on-chain notification carries the type marker 82; a payment to a Generation address, the default receiving address, carries the marker 79 [77]. A relaying peer can therefore usually tell the change from the payment. With an off-chain notification for the change the marker is absent, but the change is still the last output [77]. The outputs keep their commitments when merged into a block, so such a peer can still pick out the change in the block [78].
- **Order and type markers in a block.** When a composer merges transactions, the node shuffles the merged outputs and announcements with a seed that only the composer knows (random on the test network, derived from the composer's wallet with real proofs), so the block does not show which output is change [78]. The rules accept any order, so the shuffle comes from the default software, not from consensus. The type markers stay readable, so a block shows how many notifications of each type it holds. By default a composer merges at most one waiting transaction into a block on the main network and up to 20 on the test network [78]. The shuffle cannot hide what relaying peers saw before the merge.
- **Chained payments.** The node's Rust programming interface can also pay with outputs that are not yet confirmed. Such a transaction lists in its kernel the commitments of the unconfirmed outputs it spends, which ties it to the transaction that created them. The command-line client, the dashboard and the RPC interfaces do not make such payments [80].
- **The position of a spent output in the output history.**

The last item needs explaining. Each of an input's 45 public indices equals batch_index × 4096 plus a relative index in [0, 2^20), where batch_index = ⌊AOCL leaf index / 8⌋ [9][8]. Anyone can therefore bound the spent output's batch offset (batch_index × 4096) to [max index − 2^20 + 1, min index]. Upstream's design notes call this "the index set's partial linkage to the item's batch window" [9]. A nullifier scheme whose candidate set is the whole AOCL has been discussed upstream but not built [9].

How large is the window? Write N = 2^20 and n = 45. The interval above has width N − (max − min) positions, where max − min is the spread of the 45 relative indices. Since every relative index lies in [0, N), that width is never more than N positions, which is 256 batches (N / 4096) or 2,048 outputs. Its typical size follows from a standard property of order statistics: for n independent uniform samples on [0, N), the expected smallest is about N/(n + 1) and the expected largest about nN/(n + 1), so the expected spread is about N(n − 1)/(n + 1) and the expected width about 2N/(n + 1) = 2·2^20/46 ≈ 45,600 positions, about 11 batches or 89 outputs. This is the paper's own derivation under idealised assumptions (the relative indices treated as independent and uniform, a ledger far from genesis, no knowledge of which candidates are already spent). It is not a measurement, and experts on the mutator set have not reviewed it.

In practice, therefore, an input hides among the outputs created at about the same position, and so at about the same time, as the one it spends, not among all outputs. How many blocks that covers depends on outputs per block, which has not been measured on any network. Timing and amounts revealed elsewhere can narrow the set further.

### 8.4 Proof of work: majority attacks and the limits of RandomX

RandomX describes itself as "a proof-of-work (PoW) algorithm that is optimized for general-purpose CPUs", using random code execution "together with several memory-hard techniques to minimize the efficiency advantage of specialized hardware" [41]. Its design document argues that "a CPU-bound algorithm is more egalitarian and allows more participants to join the network" [42]. These are the RandomX authors' stated goals, not properties Baryon claims. RandomX was audited in 2019 by Trail of Bits, X41 D-SEC, Kudelski Security and QuarksLab, coordinated by OSTIF; in the authors' words, "None of the audits found any critical vulnerabilities, but several changes in the algorithm and the code were made" [41]. Those audits did not cover Baryon's wrapper, shim or build script.

**No rule in Baryon bounds an attacker who rents a majority of the hash power.** RandomX hash power can be rented. Small proof-of-work chains have been reorganised repeatedly: MIT DCI recorded more than 40 reorganisations at least 6 blocks deep on smaller chains in 2019 and 2020, some of them using rented hash rate [46]. On Monero itself, a peer-reviewed analysis of a 2025 hostile mining campaign found "elevated orphaning and deeper reorganizations", though no sustained majority [47]. A CPU-oriented algorithm does not by itself prevent such attacks.

The RandomX authors recommend that each project choose a unique configuration "to prevent network attacks from hashpower rental services" [43]. Baryon uses the default configuration for now, so that the official vectors check every build. The choice is open before any main-network genesis (Q10) [65, §8]. The answers on record are reorganisation limits and a stake-based finality layer added later by hard fork (Q8). Neither exists, and the finality layer is research with no timeline [65, §8].

On quantum computers and proof of work, see Section 2.3. No published estimate of a quantum search for RandomX was found.

### 8.5 Baryon-specific risks

1. **Loss of succinct work verification** (Section 4.7). Light clients cannot trust a tip proof for work.
2. **Sync challenge.** The challenge samples rather than proves a fork's work (Section 4.7). If only a fraction f of a fork's blocks between the node's tip height and the peer's claimed tip carry work, the fork passes with a probability of at most about f^5 (blocks below the node's tip height are not sampled); passing lets a peer start a sync, during which every block's work is checked natively, so it costs the node time and bandwidth but does not make a fork without work its tip [36][65, §3 D12, §8]. The sampling is accepted and recorded.
3. **Work checks provoked by peers.** A peer that sends headers from epochs whose cache is not resident can make a node build RandomX caches (about 0.65 s and 256 MiB each on the test machine of Section 4.10). The node limits this: cheap header rules run before any hash; a block that cannot become the tip under the fork-choice rule is neither requested nor checked; a block sent unasked must lie within the reach of fork reconciliation (100 blocks by default) and link to its parent before its work is checked; an unrequested batch of blocks is refused; a sync-challenge response gets its cheap checks and its proofs verified before its work, one response at a time across all peers; and RandomX work runs off the asynchronous runtime's worker threads [65, §8]. What remains, accepted and recorded: on the mock-proof network a peer can still make the node check up to 22 hashes per challenge response, one response at a time, at a penalty to its standing for each response, and can alternate among the few epochs within reconciliation reach; under memory pressure a cache build that fails twice still stops the process by design (Section 4.5) [65, §8].
4. **Verification cost.** Verifying a RandomX hash in light mode is not cheap. RandomX and Monero issue reports put it between milliseconds and about a second depending on hardware, and without a cheaper pre-check, a well-formed fake block costs its sender nothing to send [45].
5. **A C++ JIT running on untrusted input.** The mitigations are the measures of Section 4.8: unmodified upstream code pinned to a maintenance commit with backported fixes, the JIT in secure mode, no exceptions across the language boundary, and a self-check at every start. These are measures, not guarantees.
6. **Platform divergence.** RandomX's ARM and RISC-V JIT compilers produced a wrong hash in rare cases until a 2026 fix, according to RandomX's release notes (https://github.com/tevador/RandomX/releases). For a consensus rule, that means a risk of a chain split between architectures. Only x86-64 Linux is built and tested [65, §5].
7. **Other gaps.** Some upstream checks gated on Neptune's main network (the guard against mining with no peers, and two difficulty sanity checks in the sync challenge) do not yet apply to Baryon [65, §8]. There is no external-miner interface or full-dataset mining (Section 4.9).

### 8.6 Mining roles and centralisation

CPU mining covers only the RandomX search. On a network with real proofs, each block also needs a composer, and composing needs about 120 GiB of RAM according to upstream [14]. Making the proof collection that a shared transaction needs takes more than 16 GiB [14]. Composers choose which transactions enter blocks and set the guesser's share. Two questions are open: who composes, and how home miners get block proposals without depending on one composer (Q12).

## 9. The launch

### 9.1 No premine and no sale

No premine, no presale, no sale of any kind and no developer fund: the zero premine is in the code [27], and the absence of any sale is a project rule. Every coin is a block reward, and the developers mine under the same rules as everyone else, starting no earlier than the start time, which will be announced in advance; the genesis timestamp is a placeholder today [25]. A genesis beacon is proposed so that no chain can be prepared ahead of launch (Q10; Section 4.4) [65, §8]. An ordinary x86-64 Linux computer can run the RandomX search with about 256 MiB of memory; other platforms are untested or slower (Section 4.8) [65, §5]. Composing a main-network block needs about 120 GiB (Section 8.6): "anyone can mine" applies to the search, not to composing.

### 9.2 The gate

**No main-network date and no final main-network genesis until both conditions hold:**

1. Triton VM has gone 6 to 12 months without a soundness advisory.
2. An external audit has covered the Triton AIR, the tasm-lib recursive verifier, the consensus programs (including Baryon's variant of `PredecessorIsValid` with its emission rules, the RandomX wrapper, the C++ shim and the build script) and the note-encryption KEM [65, §8][68, §7.1].

Every upstream soundness fix must be merged as it appears. The clock of condition 1 restarts at every soundness advisory. Because of the defects announced in December 2026 (Section 8.1), it restarts again, and it is counted from the Triton VM release that carries their fixes. That release did not exist on 2026-12-17. Because it also replaces FRI with STIR, the audit of condition 2 must cover the new low-degree test too. The audit has not been commissioned. The gate therefore has no date.

### 9.3 The path

The recorded steps, with no dates and subject to change, are: the gate above; every upstream soundness fix merged, including the Triton VM release with the December 2026 fixes; a test network with real proofs on a machine with about 128 GB of memory; the transfer weights behind the burn rate measured; all consensus changes, the emission rules and the removal of lustration (Sections 5 and 5.5) among them, inside the audit scope; an upgrade method (Q3), which would need to be in place before genesis; the rename (Q5); the open RandomX items (Q9, Q10); and the remaining node tests. The node refuses to start on the main-network definition, whose parameters are placeholders, until a release sets them.

## 10. Open questions

| Label | Question | Options on record | Status |
|---|---|---|---|
| Q1 | Burn rate | β = 2^−20 coin per unit of weight (about 0.0004 to 0.0008 coin per transfer, at most about 0.83 coin per block; Section 5.2), or a higher rate chosen before the main network's genesis; after it, a change is a network upgrade | Rate set and built; may be revised before main-network genesis |
| Q2 | Test-chain reset | The moment at which every node of the private test chain discards its data, once the last stage of the emission work and the rename are built (Section 4.10) | To be agreed |
| Q3 | Upgrade method | Miner signals in the version field and activation at a height after a threshold (BIP9/BIP8 style), node operators choosing their release; emergency releases at a fixed height; an upgradeable block program before genesis [66] | Proposal; nothing implemented |
| Q4 | Lustration | Remove it from the consensus rules on the Baryon networks (chosen; Section 5.5), or keep it with a counter that covers every output that may have to lustrate (the 128-coin counter strands early outputs beyond it) | Decided: removed on the Baryon networks |
| Q5 | Rename | Network ids, address prefix, protocol strings; the network ids enter the RandomX key, so every key and the test chain change | Open |
| Q6 | Note-encryption KEM | Cryptographer's evaluation, or replacement with ML-KEM-1024 | Open |
| Q7 | Network-level privacy | Tor or SOCKS5 transport | Planned, no date |
| Q8 | Majority attacks | Direction chosen: mining at launch, a stake-based finality layer later by hard fork; its design is research, with no timeline, and no staking rewards are described here | Research |
| Q9 | Before a public test network | Full-dataset mining; external-miner interface; re-measure the 64-block test epoch and the reset rule [65, §8] | Open |
| Q10 | Before main-network genesis | Unique or default RandomX configuration; RandomX version 2 and a release tag; genesis beacon; genesis difficulty; key schedule and epoch length; reproducible builds; self-check on every release target [65, §8] | Open |
| Q11 | EcHybrid addresses | Keep, discourage or remove | Not decided |
| Q12 | Composer access | Who composes on a real-proof network, and how guessers get proposals without depending on one composer | Open |

## 11. References

Paths are relative to the root of https://github.com/FlowModeDev/baryon.

**A. Neptune Cash and its dependencies**

1. Neptune Cash reference implementation, neptune-core v0.21.0. https://github.com/Neptune-Crypto/neptune-core/tree/v0.21.0
2. `node/LICENSE` (Apache License 2.0); `node/Cargo.toml`; upstream's README at v0.21.0, https://github.com/Neptune-Crypto/neptune-core/blob/v0.21.0/README.md (the warnings quoted in this paper).
3. `node/docs/src/consensus.md`; `node/docs/src/consensus/utxo.md`; `node/neptune-consensus/src/transaction/utxo.rs`.
4. `node/neptune-consensus/src/transaction/lock_script.rs`; `node/neptune-wallet/src/address/generation_address.rs`.
5. `node/neptune-consensus/src/transaction/transaction_kernel.rs`; `node/docs/src/consensus/transaction.md`.
6. `node/neptune-wallet/src/address/common.rs`; `node/docs/src/neptune-core/utxo_notification.md`.
7. A. Szepieniec, T. Værge, "Mutator Sets and their Application to Scalable Privacy", IACR ePrint 2023/1208. https://eprint.iacr.org/2023/1208
8. `node/neptune-mutator-set/src/mutator_set_accumulator.rs`; `node/neptune-mutator-set/src/lib.rs`; `node/neptune-mutator-set/src/addition_record.rs`; `node/neptune-mutator-set/src/shared.rs` (`WINDOW_SIZE`, `CHUNK_SIZE`, `BATCH_SIZE`, `NUM_TRIALS`).
9. `node/neptune-mutator-set/src/removal_record/absolute_index_set.rs`; `node/neptune-mutator-set/src/removal_record.rs`; `node/docs/src/consensus/succinct-mutator-set-update.md`.
10. Triton VM. https://triton-vm.org/ and https://github.com/TritonVM/triton-vm (crate triton-vm 9.1.0: `src/lib.rs:1-6`, `src/stark.rs:100-111, 2392-2396`); `node/Cargo.lock` (triton-vm 9.1.0, tasm-lib 9.1.1); `node/neptune-consensus/src/proof_abstractions/verifier.rs`.
11. E. Ben-Sasson, I. Bentov, Y. Horesh, M. Riabzev, "Scalable Zero Knowledge with No Trusted Setup", CRYPTO 2019. https://www.iacr.org/archive/crypto2019/116940201/116940201.pdf
12. Tip5 hash function, IACR ePrint 2023/107. https://eprint.iacr.org/2023/107
13. Round-reduced cryptanalysis of Tip5, IACR ePrint 2024/1900. https://eprint.iacr.org/2024/1900
14. `node/neptune-core/src/application/config/parser/mod.rs`; `node/neptune-core/src/application/config/cli_args.rs`; https://github.com/Neptune-Crypto/neptune-core/issues/426; `node/neptune-p2p/src/peer/transfer_transaction.rs`; `node/neptune-p2p/src/peer/transaction_notification.rs`.
15. `node/docs/src/consensus/block.md`.
16. `node/neptune-consensus/src/block/validity/predecessor_is_valid.rs` (`PredecessorIsValid`, `for_network`).
17. `node/docs/src/consensus/succinctness.md`.
18. `node/docs/src/consensus/mining.md`.
19. `node/neptune-consensus/src/block/block_kernel.rs`; `node/neptune-consensus/src/block/block_body.rs` (`total_guesser_reward`); `node/neptune-consensus/src/block/validity/guesser_fee_addition_records.rs`; `node/neptune-consensus/src/block/mod.rs`; `node/neptune-consensus/src/type_scripts/native_currency.rs`; `node/neptune-wallet/src/composer_parameters.rs`; `node/neptune-core/src/application/config/cli_args.rs` (`guesser_fraction`, `minimum_guesser_fraction`, `guesser_version`).
20. A. Szepieniec, F. Vercauteren, "Lattice-Based Cryptography in Miden VM", IACR ePrint 2022/1041. https://eprint.iacr.org/2022/1041
21. twenty-first 3.2.0, `src/math/lattice.rs:333-380, 410-426, 632-668, 750-810`, https://github.com/Neptune-Crypto/twenty-first; `node/Cargo.lock`; `node/neptune-wallet/src/address/generation_address.rs`; `node/docs/src/neptune-core/keys.md`.
22. `node/docs/src/neptune-core/keys.md` (EcHybrid addresses).
23. `node/neptune-consensus/src/consensus_rule_set.rs` (`HardforkGamma` and the lustration counter; `uses_lustration`, `first_lustration_block` and `epoch_table`, which leave the Baryon networks without lustration); `node/neptune-consensus/src/block/premine.rs`.
24. `node/neptune-core/src/application/network/actor.rs`; `node/neptune-p2p/src/peer/handshake_data.rs`; `node/neptune-core/src/application/network/address_book.rs`.

**B. Baryon's changes**

25. `node/neptune-primitives/src/network.rs` (`pow_algorithm`, `uses_randomx`, `is_baryon_family`, `launch_date`, `genesis_difficulty`, `minimum_block_time`, `target_block_interval`).
26. `node/neptune-consensus/src/proof_abstractions/verifier.rs`; `node/neptune-consensus/src/transaction/validity/neptune_proof.rs`.
27. `node/neptune-consensus/src/block/premine.rs` (`premine_and_claims_pool_for`, `genesis_marker_for`, test `baryon_genesis_markers_and_digests_are_these`); `node/neptune-consensus/src/block/mod.rs`.
28. twenty-first 3.2.0, `src/tip5/mod.rs:703-704, 743-744, 1000-1001`, `src/tip5/digest.rs:228-230`; triton-isa 9.1.0, `src/program.rs:397-400`.
29. `node/neptune-core/src/lib.rs` (`start_randomx`, the refusal of a data directory of another genesis and of a stored tip without work).
30. `node/neptune-consensus/src/block/randomx_pow.rs` (`block_has_work`); `node/neptune-consensus/src/block/randomx_pow/engine.rs` (`off_the_async_workers`).
31. `node/neptune-primitives/src/difficulty_control.rs`.
32. `node/neptune-consensus/src/block/mod.rs` (`has_proof_of_work`, `has_proof_of_work_against`, `has_own_proof_of_work`, `validate_tip`); `node/neptune-consensus/src/block/block_header.rs` (`validate_against_parent`).
33. `node/neptune-consensus/src/block/validity/predecessor_is_valid/tests/baryon.rs` (the variant's snapshot; `the_variant_is_upstreams_program_with_the_listed_changes`; `the_variant_agrees_with_the_native_emission_rules_on_random_cases`); `node/neptune-consensus/src/block/validity/predecessor_is_valid.rs` (upstream's snapshot).
34. `node/baryon-randomx/src/lib.rs`; `node/baryon-randomx/src/ffi.rs`; `node/baryon-randomx/vendor/RandomX.COMMIT`; `node/baryon-randomx/vendor/RandomX.sha256`; `node/baryon-randomx/THIRD-PARTY-NOTICES.md`.
35. `node/neptune-core/src/application/loops/mine_loop/randomx_guesser.rs`; `node/neptune-core/src/application/rpc/server.rs`; `node/neptune-core/src/application/json_rpc/server/service.rs`.
36. `node/neptune-p2p/src/peer.rs` (`SyncChallenge::generate`, `shows_work`).
37. `node/neptune-consensus/src/block/emission.rs` (the constants, `scheduled_subsidy`, `block_burn`, `max_coinbase`, `next_pool`); `node/neptune-consensus/src/block/validity/block_subsidy.rs` (`BlockSubsidy::BARYON`); `node/neptune-consensus/src/block/validity/burn_of_counts.rs`; `node/neptune-consensus/src/block/pow.rs` (`emission_pool`); `node/neptune-primitives/src/block_height.rs`; `node/neptune-consensus/src/type_scripts/native_currency_amount.rs`.
38. `node/neptune-archive/src/archival_state.rs` (`burned_supply`, `known_burns`).
39. `node/neptune-consensus/src/consensus_rule_set.rs`; `node/neptune-consensus/src/block/validity/epoch_table.rs`; `node/neptune-consensus/src/block/validity/predecessor_is_valid.rs`.

**C. RandomX and proof of work**

40. RandomX specification. https://github.com/tevador/RandomX/blob/master/doc/specs.md
41. RandomX, https://github.com/tevador/RandomX, at commit https://github.com/tevador/RandomX/tree/befccbf5954075ce169fa6d15859a9f7d6d49090 (`README.md`, `LICENSE`); vendored copy at `node/baryon-randomx/vendor/RandomX/`.
42. RandomX design document. https://github.com/tevador/RandomX/blob/master/doc/design.md
43. RandomX configuration document. https://github.com/tevador/RandomX/blob/master/doc/configuration.md
44. Monero, `src/cryptonote_basic/difficulty.cpp` (`check_hash`). https://github.com/monero-project/monero/blob/master/src/cryptonote_basic/difficulty.cpp
45. https://github.com/tevador/RandomX/issues/258; https://github.com/monero-project/monero/issues/8827
46. MIT Digital Currency Initiative, 51% attacks. https://www.dci.mit.edu/projects/51-percent-attacks
47. Analysis of the 2025 hostile mining campaign on Monero. https://arxiv.org/abs/2512.01437

**D. Advisories and incident reports up to October 2026**

48. RUSTSEC-2026-0004. https://rustsec.org/advisories/RUSTSEC-2026-0004.html
49. GHSA-6649-f4rh-52g9. https://github.com/TritonVM/triton-vm/security/advisories/GHSA-6649-f4rh-52g9 ; advisory list: https://github.com/TritonVM/triton-vm/security/advisories
50. GHSA-vjf8-9fx6-mv6x. https://github.com/advisories/GHSA-vjf8-9fx6-mv6x
51. https://github.com/Neptune-Crypto/neptune-core/security/advisories/GHSA-5v7x-m7m4-7w4g ; https://github.com/Neptune-Crypto/neptune-core/security/advisories/GHSA-6h2v-q9jc-qm2q
52. Neptune Cash blog (posts of 2025-07-05, 2026-01-21, 2026-06-22). https://neptune.cash/blog/

**E. Quantum computing context**

53. Resource estimate for breaking 256-bit elliptic-curve discrete logarithms, March 2026. https://arxiv.org/abs/2603.28846 (v2: https://arxiv.org/html/2603.28846v2)
54. Trapped-ion resource estimate, September 2026. https://eprint.iacr.org/2026/1916
55. https://algassert.com/post/2601
56. NIST IR 8547. https://nvlpubs.nist.gov/nistpubs/ir/2026/NIST.IR.8547.pdf
57. Federal Reserve, "Harvest Now Decrypt Later: Examining Post-Quantum Cryptography and the Data Privacy Risks for Distributed Ledger Networks". https://www.federalreserve.gov/econres/feds/harvest-now-decrypt-later-examining-post-quantum-cryptography-and-the-data-privacy-risks-for-distributed-ledger-networks.htm
58. A. Chiesa, P. Manohar, N. Spooner, "Succinct Arguments in the Quantum Random Oracle Model", TCC 2019, IACR ePrint 2019/834. https://eprint.iacr.org/2019/834
59. Analysis of quantum proof-of-work mining, 2026. https://arxiv.org/abs/2606.14484

**F. Other designs and regulation**

60. EIP-1559. https://eips.ethereum.org/EIPS/eip-1559
61. Ergo storage rent. https://docs.ergoplatform.com/mining/rent/
62. BIP 9. https://github.com/bitcoin/bips/blob/master/bip-0009.mediawiki
63. BIP 8. https://github.com/bitcoin/bips/blob/master/bip-0008.mediawiki
64. Regulation (EU) 2023/1114 (MiCA). https://eur-lex.europa.eu/eli/reg/2023/1114/oj

**G. Baryon design notes and project rules (in the repository)**

65. `docs/design/randomx.md`: RandomX mining on the Baryon networks (§1 status and measurements, §2 consensus definition, §3 decisions D1-D14, §5 library crate, §6 tests, §8 open items, §9 reviews).
66. `docs/design/upgrades.md`: proposal for protocol upgrades (not built).
67. `GOVERNANCE.md`: how the project is run, releases, seeds and privileged keys.
68. `docs/design/emission.md`: the emission specification (§1 schedule and cap, §2 burn, §3 emission pool and its invariants, §4 where the state lives and how it is checked, §5 guesser, composer, lustration and supply figures, §6 tests, §7.1 stages and what is built).

**H. Reports of December 2026**

69. Neptune Cash, "Dev Update 7 December 2026", posted 2026-12-07. https://talk.neptune.cash/t/467
70. triton-vm pull request #455, "Audit Fixes", https://github.com/TritonVM/triton-vm/pull/455 ; tasm-lib pull request #174, https://github.com/TritonVM/tasm-lib/pull/174
71. triton-vm pull request #452 (STIR in place of FRI), https://github.com/TritonVM/triton-vm/pull/452 ; Neptune Cash roadmap post of 2026-12-10, https://talk.neptune.cash/t/469
72. neptune-core pull request #1005 (security fixes on `master`, not released on 2026-12-17). https://github.com/Neptune-Crypto/neptune-core/pull/1005
73. `node/neptune-mutator-set/src/removal_record/absolute_index_set.rs` (`aocl_range`); `node/neptune-mutator-set/src/shared.rs` (`WINDOW_SIZE`, `CHUNK_SIZE`, `BATCH_SIZE`, `NUM_TRIALS`); `node/neptune-core/src/api/tx_initiation/builder/input_selector.rs` (inputs that must lustrate, on a network with lustration); `node/neptune-consensus/src/block/mod.rs` (lustration checks 2.m to 2.s, and on the Baryon networks rule 2.m, which requires the six status words to be zero); `node/neptune-consensus/src/block/pow.rs` (`lustration_status`, `lustration_words_are_zero`).

**I. Wallet, relay and mining code**

74. `node/neptune-core/src/application/loops/main_loop.rs` (`broadcast_own_transaction`, `handle_updated_mempool_txs`); `node/neptune-core/src/application/loops/main_loop/proof_upgrader.rs`; `node/neptune-core/src/application/loops/peer_loop.rs` (the handling of `TransactionNotification` and `TransactionRequest`); `node/neptune-mempool/src/mempool.rs` (`update_with_block`); `node/neptune-consensus/src/transaction/mod.rs` (`new_with_updated_mutator_set_records_given_proof`).
75. `node/neptune-consensus/src/transaction/validity/proof_collection.rs` (`lock_script_hashes`, `type_script_hashes`); `node/neptune-core/src/application/config/cli_args.rs` (`relay_transaction`); `node/neptune-core/src/application/config/parser/mod.rs` (`derive_proving_capability`); `node/neptune-mempool/src/mempool.rs` (`update_with_block`); `node/neptune-consensus/src/type_scripts/time_lock.rs`.
76. `node/neptune-wallet/src/wallet_entropy.rs` (`guesser_fee_key`, `composer_fee_key`, `prover_fee_address`); `node/neptune-consensus/src/block/block_header.rs` (`guesser_receiver_data`); `node/neptune-consensus/src/block/guesser_receiver_data.rs`; `node/neptune-core/src/state/mod.rs` (`mining_rewards_address`, `composer_parameters`); `node/neptune-core/src/state/wallet/wallet_state.rs` (`composer_parameters`, and the comment on the keys of index 0, quoted in Section 8.3); `node/neptune-wallet/src/composer_parameters.rs`; `node/neptune-wallet/src/fee_notification_policy.rs`; `node/neptune-core/src/application/loops/mine_loop.rs` (`mock_compose_block`); `node/neptune-core/src/state/mining/mining_state.rs` (`set_coinbase_distribution`).
77. `node/neptune-core/src/api/tx_initiation/builder/transaction_details_builder.rs`; `node/neptune-wallet/src/transaction_output.rs` (`addition_records`, `announcements`); `node/neptune-wallet/src/transaction_details.rs` (`announcements`); `node/neptune-wallet/src/address/viewing_address.rs` (`VIEWING_ADDRESS_FLAG_U8`); `node/neptune-wallet/src/address/generation_address.rs` (`GENERATION_FLAG_U8`); `node/neptune-wallet/src/change_policy.rs`; `node/neptune-core/src/state/wallet/wallet_state.rs` (`CHANGE_KEY_TYPE`); `node/neptune-core-cli/src/main.rs`; `node/neptune-dashboard/src/send_screen.rs`.
78. `node/neptune-consensus/src/transaction/validity/tasm/single_proof/merge_branch.rs`; `node/neptune-consensus/src/block/block_transaction.rs` (`merge`, `merge_appending`); `node/neptune-wallet/src/wallet_entropy.rs` (`shuffle_seed`); `node/neptune-core/src/application/loops/mine_loop.rs` (`mock_compose_block`); `node/neptune-core/src/application/loops/mine_loop/mock_block_generator.rs`; `node/neptune-core/src/application/config/cli_args.rs` (`compose_mergers`).
79. `node/neptune-core/src/application/config/identity.rs` (`resolve_identity`); `node/neptune-core/src/application/config/cli_args.rs` (`incognito`, `new_identity`, `identity_file`); `node/neptune-core/src/application/network/actor.rs` (the UPnP behaviour).
80. `node/neptune-core/src/api/tx_initiation/send.rs` (`send_chained`, `send_chained_link`); `node/neptune-consensus/src/chaintx/link_kernel.rs` (`thruputs`).
81. `node/neptune-core/src/api/tx_initiation/initiator.rs` (`default_fee`, `select_inputs_with_default_fee`); `node/neptune-core-cli/src/command/payment.rs`.
82. `docs/design/test-network.md`: the test network's difficulty rule, ports, bootstrap entry, chain tag, peer-data and admission options, rehearsal builds and release gate (§2 no legacy listener, §3 the bootstrap entry, §4 the chain tag, §7 room for newcomers, §9 the release gate).
83. `node/neptune-consensus/src/block/chain_tag.rs` (`chain_tag`); `node/neptune-p2p/src/peer/handshake_data.rs` (the tag in the handshake); `node/neptune-primitives/src/network.rs` (`baryon_bootstrap_peers`); `node/neptune-core/src/application/network/actor.rs` (`pinned_bootstrap_entries_to_dial`, `make_room_for_newcomer`, `peer_to_evict_for_newcomer`); `node/neptune-core/src/application/config/cli_args.rs` (`own_listen_port`, `no_bootstrap`, `evict_for_newcomers`); `node/neptune-core/src/lib.rs` (no legacy listener on the Baryon networks).
