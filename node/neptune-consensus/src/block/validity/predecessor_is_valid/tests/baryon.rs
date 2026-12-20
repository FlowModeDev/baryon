//! Tests of the variant of [`PredecessorIsValid`] for the Baryon networks.
//! Added by the Baryon project, 2026.
//!
//! On those networks every node checks the work natively, so the program
//! does not assert the Tip5 threshold of the previous block, and the program
//! applies the Baryon emission (docs/design/emission.md, 4.3): the subsidy
//! without the inherited offset, the burn that the previous block's fee must
//! cover, and its emission pool, which must follow from its predecessor's and
//! which the claim's output carries on. The Baryon networks have no
//! lustration (docs/design/emission.md, 5.3): the variant leaves out
//! upstream's rules 2.o to 2.s, and its rule 2.m asks the six words of the
//! previous block's lustration status to be zero. Everything else must stay
//! as upstream has it, and upstream's own program must not change: the
//! snapshot test in the parent module guards that.

use std::collections::BTreeMap;
use std::collections::BTreeSet;

use neptune_primitives::block_height::NUM_BLOCKS_SKIPPED_BECAUSE_REBOOT;
use tasm_lib::arithmetic::u128::safe_mul::SafeMul as U128SafeMul;
use tasm_lib::prelude::BasicSnippet;

use super::proof_free::chain_with_inputs;
use super::proof_free::lustrating_grandparent;
use super::proof_free::lustrating_status;
use super::proof_free::GRANDPARENT_LUSTRATION_STATUS;
use super::*;

/// The variant of the RandomX networks that skips proof verification, as the
/// proof-free tests of the parent module use upstream's.
fn variant_skipping() -> PredecessorIsValid {
    PredecessorIsValid::skipping_for(Network::BaryonTestnetMock)
}

/// The program's instructions and labels, one per line.
fn program_lines(program: &PredecessorIsValid) -> Vec<String> {
    program
        .program()
        .to_string()
        .lines()
        .map(str::to_owned)
        .collect()
}

/// The pool that the variant asks of a previous block whose predecessor's
/// pool, as the previous block's own claim carries it, is this one:
/// `P + H + B - C`, or `None` if that is negative.
fn required_pool(
    prev_block: &Block,
    prev_prev_pool: NativeCurrencyAmount,
) -> Option<NativeCurrencyAmount> {
    let kernel = &prev_block.body().transaction_kernel;
    let height = prev_block.header().height;
    emission::next_pool(
        prev_prev_pool,
        epochs()
            .in_force_at(height)
            .block_subsidy_with_offset(height, 0),
        emission::block_burn(kernel).unwrap(),
        kernel.coinbase.unwrap_or_default(),
    )
}

/// The words of a pool's encoding.
fn words_of(pool: NativeCurrencyAmount) -> [BFieldElement; 4] {
    pool.encode().try_into().unwrap()
}

/// The block with its PoW field changed, and with Tip5 work for the minimum
/// difficulty if it had it before: the nonce is searched again.
fn with_pow_changed(mut block: Block, change: impl FnOnce(&mut BlockPow)) -> Block {
    let target = Difficulty::MINIMUM.target();
    let had_work = block.hash() <= target;
    let mut pow = block.header().pow;
    change(&mut pow);
    block.set_header_pow(pow);
    let mut rng = StdRng::seed_from_u64(0);
    while had_work && block.hash() > target {
        pow.nonce = rng.random();
        block.set_header_pow(pow);
    }

    block
}

/// The block with these words in its PoW field's pool, and with Tip5 work
/// for the minimum difficulty if it had it before: the nonce is searched
/// again.
fn with_emission_pool_words(block: Block, words: [BFieldElement; 4]) -> Block {
    with_pow_changed(block, |pow| {
        let [first, ..] = pow.path_a[POW_MEMORY_TREE_HEIGHT - 1].values();
        pow.path_a[POW_MEMORY_TREE_HEIGHT - 1] =
            Digest::new([first, words[0], words[1], words[2], words[3]]);
    })
}

/// One of the six words of the lustration status in a PoW field, in the
/// order in which `Pow::lustration_status` reads them: the five words of
/// `path_a[H - 2]`, then word 0 of `path_a[H - 1]`, whose other four words
/// hold the emission pool.
fn lustration_word_mut(pow: &mut BlockPow, index: usize) -> &mut BFieldElement {
    if index < Digest::LEN {
        &mut pow.path_a[POW_MEMORY_TREE_HEIGHT - 2].0[index]
    } else {
        assert_eq!(Digest::LEN, index, "the status has six words");
        &mut pow.path_a[POW_MEMORY_TREE_HEIGHT - 1].0[0]
    }
}

/// The header with the six words of its lustration status at zero, as the
/// Baryon networks ask of every block (rule 2.m; docs/design/emission.md,
/// 5.3). The fixture chain is built for Main's rules: its blocks carry a
/// lustration status, whose counter the fixtures draw from 0 to 999 coins.
/// Building a block solves its Tip5 puzzle, which keeps a status that
/// decodes, so the block keeps these zeros.
fn with_zero_lustration_words(mut header: BlockHeader) -> BlockHeader {
    for index in 0..LustrationStatus::static_length().unwrap() {
        *lustration_word_mut(&mut header.pow, index) = bfe!(0);
    }
    assert!(header.pow.lustration_words_are_zero());

    header
}

/// A fixture previous block that carries this program's claim, with a next
/// body and header for it. It carries the pool the variant asks of it, which
/// other programs ignore, and six zero words of lustration status, which the
/// variant asks of it.
fn prev_block_carrying_claim_of(
    program: &PredecessorIsValid,
    difficulty: Difficulty,
) -> (Block, BlockBody, BlockHeader) {
    let prev_prev_block = random_unproven_block(0);
    let (body, mut header) = next_body_and_header(&prev_prev_block, 0);
    header.difficulty = difficulty;
    let header = with_zero_lustration_words(header);
    let own_claim = own_claim(program, &prev_prev_block, &body, &header);
    let prev_block = unproven_block(header, body, vec![own_claim]);
    let prev_prev_pool = prev_prev_block
        .header()
        .pow
        .emission_pool()
        .unwrap_or_default();
    let pool = required_pool(&prev_block, prev_prev_pool).unwrap();
    let prev_block = with_emission_pool_words(prev_block, words_of(pool));
    assert!(prev_block.header().pow.lustration_words_are_zero());
    let (next_body, next_header) = next_body_and_header(&prev_block, 0);

    (prev_block, next_body, next_header)
}

/// As [`prev_block_carrying_claim_of`] at the minimum difficulty, with the
/// proof-of-work field changed until the block's hash misses the Tip5
/// target of its difficulty.
fn prev_block_without_tip5_work(program: &PredecessorIsValid) -> (Block, BlockBody, BlockHeader) {
    let (mut prev_block, _, _) = prev_block_carrying_claim_of(program, Difficulty::MINIMUM);
    let target = prev_block.header().difficulty.target();
    let mut pow = prev_block.header().pow;
    while prev_block.hash() <= target {
        pow.root.0[0] += bfe!(1);
        prev_block.set_header_pow(pow);
    }
    let (next_body, next_header) = next_body_and_header(&prev_block, 0);

    (prev_block, next_body, next_header)
}

/// A previous block for the variant whose transaction is the fixture's with
/// this change, whose own claim says that its predecessor's pool is this
/// one, and whose header holds the pool's words that `pool_words` makes of
/// the pool the variant asks of it, and six zero words of lustration status;
/// with a next body and header for it.
fn variant_prev_block(
    prev_prev_pool: NativeCurrencyAmount,
    change_kernel: impl FnOnce(TransactionKernel) -> TransactionKernel,
    pool_words: impl FnOnce(Option<NativeCurrencyAmount>) -> [BFieldElement; 4],
) -> (Block, BlockBody, BlockHeader) {
    let prev_prev_block = random_unproven_block(0);
    let kernel = change_kernel(transaction_kernel_and_proof().0.clone());
    let (body, header) = next_body_and_header_with_transaction(
        &prev_prev_block,
        0,
        &kernel,
        &fixture_grandparent().body().mutator_set_accumulator,
    );
    let header = with_zero_lustration_words(header);
    let mut own_claim = own_claim(&variant_skipping(), &prev_prev_block, &body, &header);
    let offset = PredecessorIsValid::output_emission_pool_offset();
    own_claim.output.splice(offset.., prev_prev_pool.encode());
    let prev_block = unproven_block(header, body, vec![own_claim]);
    let words = pool_words(required_pool(&prev_block, prev_prev_pool));
    let prev_block = with_emission_pool_words(prev_block, words);
    assert!(prev_block.header().pow.lustration_words_are_zero());
    let (next_body, next_header) = next_body_and_header(&prev_block, 0);

    (prev_block, next_body, next_header)
}

/// [`variant_prev_block`] with the pool the variant asks of the block.
fn variant_prev_block_with_its_pool(
    prev_prev_pool: NativeCurrencyAmount,
    change_kernel: impl FnOnce(TransactionKernel) -> TransactionKernel,
) -> (Block, BlockBody, BlockHeader) {
    variant_prev_block(prev_prev_pool, change_kernel, |pool| {
        words_of(pool.expect("the test case must have a pool"))
    })
}

/// A previous block for the variant at the activation height, built with
/// this seed, whose header, with six zero words of lustration status,
/// `change_header` may change before its own claim is made under these
/// epochs; with the pool the variant asks of it, and a next body and header
/// for it.
fn variant_prev_block_under(
    seed: u64,
    epochs: &EpochTable,
    change_header: impl FnOnce(&BlockBody, BlockHeader) -> BlockHeader,
) -> (Block, BlockBody, BlockHeader) {
    let prev_prev_block = random_unproven_block(seed);
    let (body, header) = next_body_and_header(&prev_prev_block, seed);
    let header = change_header(&body, with_zero_lustration_words(header));
    let own_claim = own_claim_with_epochs(
        &variant_skipping(),
        &prev_prev_block,
        &body,
        &header,
        epochs,
    );
    let prev_block = unproven_block(header, body, vec![own_claim]);
    let prev_prev_pool = prev_prev_block
        .header()
        .pow
        .emission_pool()
        .unwrap_or_default();
    let pool = required_pool(&prev_block, prev_prev_pool).unwrap();
    let prev_block = with_emission_pool_words(prev_block, words_of(pool));
    let (next_body, next_header) = next_body_and_header(&prev_block, seed);

    (prev_block, next_body, next_header)
}

/// The kernel with one more announcement, of the size that brings its burn
/// weight to this one. Its words are not the lustration flag, and it is not
/// a retirement announcement.
fn with_weight(kernel: TransactionKernel, weight: u64) -> TransactionKernel {
    with_announcement_of_weight(kernel, &[], weight)
}

/// As [`with_weight`], with an announcement whose message starts with these
/// words.
fn with_announcement_of_weight(
    kernel: TransactionKernel,
    leading_words: &[BFieldElement],
    weight: u64,
) -> TransactionKernel {
    let with_message_of = |len: u64| {
        let message = [
            leading_words.to_vec(),
            vec![bfe!(7); usize::try_from(len).unwrap()],
        ]
        .concat();
        let announcements = [
            kernel.announcements.clone(),
            vec![Announcement::new(message)],
        ]
        .concat();
        TransactionKernelModifier::default()
            .announcements(announcements)
            .modify(kernel.clone())
    };
    let base = emission::burn_weight(&with_message_of(0)).unwrap();
    assert!(
        base <= weight,
        "the fixture's weight {base} is above {weight}"
    );
    let kernel = with_message_of(weight - base);
    assert_eq!(Some(weight), emission::burn_weight(&kernel));

    kernel
}

/// The least weight that [`with_weight`] can give this kernel: its weight
/// with one more, empty, announcement.
fn least_weight(kernel: &TransactionKernel) -> u64 {
    let announcements = [
        kernel.announcements.clone(),
        vec![Announcement::new(vec![])],
    ]
    .concat();
    let kernel = TransactionKernelModifier::default()
        .announcements(announcements)
        .modify(kernel.clone());
    emission::burn_weight(&kernel).unwrap()
}

fn with_fee(kernel: TransactionKernel, fee: NativeCurrencyAmount) -> TransactionKernel {
    TransactionKernelModifier::default().fee(fee).modify(kernel)
}

fn with_coinbase(
    kernel: TransactionKernel,
    coinbase: Option<NativeCurrencyAmount>,
) -> TransactionKernel {
    TransactionKernelModifier::default()
        .coinbase(coinbase)
        .modify(kernel)
}

/// The subsidy that the variant allows the fixture's previous blocks, which
/// are at the activation height.
fn fixture_subsidy() -> NativeCurrencyAmount {
    let height = activation_height();
    epochs()
        .in_force_at(height)
        .block_subsidy_with_offset(height, 0)
}

/// The variant accepts the previous block: its Rust shadow and Triton VM
/// agree, and so does the claim the native code computes. Returns that
/// claim. Main's rules, under which the fixture chain is built, know no
/// emission and ask for Main's lustration counter, so they are not asked;
/// the native rules of the Baryon networks have tests of their own
/// (`block::tests`), and some tests here ask those that need no
/// predecessor.
fn assert_variant_accepts(
    prev_block: &Block,
    next_body: &BlockBody,
    next_header: &BlockHeader,
) -> Claim {
    assert_variant_accepts_with_epochs(prev_block, next_body, next_header, &epochs())
}

fn assert_variant_accepts_with_epochs(
    prev_block: &Block,
    next_body: &BlockBody,
    next_header: &BlockHeader,
    epochs: &EpochTable,
) -> Claim {
    let variant = variant_skipping();
    let (claim, nondeterminism) =
        claim_and_nondeterminism(&variant, prev_block, next_body, next_header, epochs);
    let input = PublicInput::new(claim.input.clone());
    let rust_output = variant.run_rust(&input, nondeterminism.clone()).unwrap();
    let tasm_output = variant.run_tasm(&input, nondeterminism).unwrap();
    assert_eq!(rust_output, tasm_output);
    assert_eq!(claim.output, tasm_output);

    claim
}

/// The variant rejects the previous block with this error, in Triton VM,
/// and its Rust shadow fails too.
fn assert_variant_rejects(
    prev_block: &Block,
    next_body: &BlockBody,
    next_header: &BlockHeader,
    error: BlockValidationRule,
) {
    assert_variant_rejects_with_epochs(prev_block, next_body, next_header, &epochs(), error);
}

fn assert_variant_rejects_with_epochs(
    prev_block: &Block,
    next_body: &BlockBody,
    next_header: &BlockHeader,
    epochs: &EpochTable,
    error: BlockValidationRule,
) {
    let variant = variant_skipping();
    let (claim, nondeterminism) =
        claim_and_nondeterminism(&variant, prev_block, next_body, next_header, epochs);
    variant
        .test_assertion_failure(
            PublicInput::new(claim.input),
            nondeterminism,
            &[error.error_id()],
        )
        .unwrap();
}

#[test]
fn every_upstream_network_keeps_upstreams_program() {
    let mut num_upstream_networks = 0;
    for network in Network::all_networks().filter(|network| !network.uses_randomx()) {
        assert_eq!(
            PredecessorIsValid::new(),
            PredecessorIsValid::for_network(network),
            "network {network}"
        );
        // Upstream's lustration rules, in the program and natively.
        assert!(
            PredecessorIsValid::for_network(network).checks_lustration(),
            "network {network}"
        );
        assert!(
            ConsensusRuleSet::uses_lustration(network),
            "network {network}"
        );
        num_upstream_networks += 1;
    }
    assert_eq!(259, num_upstream_networks);
}

#[test]
fn the_randomx_networks_share_one_variant_that_verifies_proofs() {
    let variant = PredecessorIsValid::for_network(Network::Baryon);
    assert_eq!(
        variant,
        PredecessorIsValid::for_network(Network::BaryonTestnetMock)
    );
    assert!(variant.verifies_prev_block_proof);
    assert!(!variant.asserts_prev_block_work);
    assert!(variant.tracks_emission_pool);
    assert_ne!(PredecessorIsValid::new(), variant);

    // No lustration, in the program as in the native rules
    // (docs/design/emission.md, 5.3).
    assert!(!variant.checks_lustration());
    assert!(PredecessorIsValid::new().checks_lustration());
    for network in [Network::Baryon, Network::BaryonTestnetMock] {
        assert!(!ConsensusRuleSet::uses_lustration(network), "{network}");
    }
}

/// The variant bounds a parent's coinbase with the rules of an activated
/// parent, so on the Baryon networks they must reach every mined parent.
#[test]
fn the_emission_rules_reach_every_mined_parent_on_the_baryon_networks() {
    for network in [Network::Baryon, Network::BaryonTestnetMock] {
        assert_eq!(
            BlockHeight::genesis().next(),
            ConsensusRuleSet::epoch_table(network).activation_height(),
            "{network}"
        );
        assert!(PredecessorIsValid::for_network(network).tracks_emission_pool);
    }
}

/// The variant's output is upstream's with the pool's four words after it;
/// every upstream network keeps upstream's length.
#[test]
fn the_variants_output_is_upstreams_and_the_pool() {
    let upstream_len = PredecessorIsValid::new().output_len();
    assert_eq!(
        upstream_len,
        PredecessorIsValid::output_emission_pool_offset()
    );
    assert_eq!(
        upstream_len + NativeCurrencyAmount::static_length().unwrap(),
        PredecessorIsValid::for_network(Network::Baryon).output_len()
    );
    for network in Network::all_networks().filter(|network| !network.is_baryon_family()) {
        assert_eq!(
            upstream_len,
            PredecessorIsValid::for_network(network).output_len(),
            "{network}"
        );
    }
}

/// The native claim and its parsing agree on the pool, and a claim of the
/// other layout does not parse.
#[test]
fn the_variants_claim_carries_the_prev_blocks_pool() {
    let variant = variant_skipping();
    let pool = NativeCurrencyAmount::coins(10) + NativeCurrencyAmount::from_nau(12_345);
    let (prev_block, next_body, next_header) =
        variant_prev_block_with_its_pool(pool, |kernel| kernel);
    let claim = own_claim(&variant, &prev_block, &next_body, &next_header);
    let parsed = variant.parse_output(&claim.output).unwrap();
    assert_eq!(
        prev_block.header().pow.emission_pool().ok(),
        parsed.emission_pool
    );
    assert_eq!(prev_block.hash(), parsed.hash);
    assert!(skipping().parse_output(&claim.output).is_none());

    // A pool in the claim that does not decode as the PoW field's decoder
    // decodes is no pool.
    let offset = PredecessorIsValid::output_emission_pool_offset();
    for words in [
        bfe_array![0, 0, 0, 1u64 << 31],
        bfe_array![0, 1u64 << 32, 0, 0],
    ] {
        let mut forged = claim.output.clone();
        forged.splice(offset.., words);
        let parsed = variant.parse_output(&forged).unwrap();
        assert_eq!(None, parsed.emission_pool);
    }

    let upstream_claim = own_claim(&skipping(), &prev_block, &next_body, &next_header);
    assert!(variant.parse_output(&upstream_claim.output).is_none());
    assert_eq!(
        None,
        skipping()
            .parse_output(&upstream_claim.output)
            .unwrap()
            .emission_pool
    );
}

/// Baryon: the digest cache has one cell per combination of the three
/// compile-time flags, whatever the order in which the programs are asked
/// for their digests.
#[test]
fn hash_cache_matches_program_for_every_flag_combination() {
    let programs = (0..8u8)
        .map(|bits| PredecessorIsValid {
            verifies_prev_block_proof: bits & 1 != 0,
            asserts_prev_block_work: bits & 2 != 0,
            tracks_emission_pool: bits & 4 != 0,
        })
        .collect_vec();
    for program in programs.iter().rev().chain(programs.iter()) {
        assert_eq!(program.program().hash(), program.hash(), "{program:?}");
    }
}

#[test]
fn each_variant_has_its_own_digest() {
    let programs = [
        PredecessorIsValid::new(),
        skipping(),
        PredecessorIsValid::for_network(Network::Baryon),
        variant_skipping(),
    ];
    let digests = programs.map(|program| program.hash());
    for (i, digest) in digests.iter().enumerate() {
        assert_eq!(programs[i].program().hash(), *digest, "cached digest {i}");
        for other in &digests[i + 1..] {
            assert_ne!(digest, other);
        }
    }
}

#[test]
fn only_upstreams_program_holds_the_tip5_threshold_snippet() {
    let label = MeetsThreshold.entrypoint();
    let upstream = program_lines(&PredecessorIsValid::new());
    let variant = program_lines(&PredecessorIsValid::for_network(Network::Baryon));

    let call = format!("call {label}");
    let definition = format!("{label}:");
    assert_eq!(1, upstream.iter().filter(|line| **line == call).count());
    assert_eq!(
        1,
        upstream.iter().filter(|line| **line == definition).count()
    );
    assert!(
        variant.iter().all(|line| !line.contains(&label)),
        "the variant must not name the threshold snippet"
    );
}

/// The lines of a program by subroutine, with those ahead of the first
/// label under the empty name.
fn subroutines(lines: &[String]) -> BTreeMap<String, Vec<String>> {
    let mut subroutines = BTreeMap::new();
    let mut current = String::new();
    for line in lines {
        match line.strip_suffix(':') {
            Some(label) if !label.contains(' ') => {
                current = label.to_owned();
                let previous = subroutines.insert(current.clone(), vec![]);
                assert!(previous.is_none(), "label {current} is defined twice");
            }
            _ => subroutines
                .entry(current.clone())
                .or_insert_with(Vec::new)
                .push(line.clone()),
        }
    }

    subroutines
}

/// The labels of a program that its code at this label calls, directly or
/// through other calls, and this label.
fn reachable_from(program: &BTreeMap<String, Vec<String>>, start: &str) -> BTreeSet<String> {
    let mut reached = BTreeSet::new();
    let mut to_visit = vec![start.to_owned()];
    while let Some(label) = to_visit.pop() {
        if !reached.insert(label.clone()) {
            continue;
        }
        for line in program.get(&label).into_iter().flatten() {
            if let Some(callee) = line.strip_prefix("call ") {
                to_visit.push(callee.to_owned());
            }
        }
    }

    reached
}

/// The run that `longer` has and `shorter` lacks, if `shorter` is `longer`
/// without one run of lines, and the run is the one that `is_the_run` picks
/// among the ways of writing the difference. (Where the run's ends repeat
/// their surroundings, the same difference can be written with the run
/// shifted.)
fn inserted_run<'a>(
    shorter: &[String],
    longer: &'a [String],
    is_the_run: impl Fn(&[String]) -> bool,
) -> Option<&'a [String]> {
    let run_length = longer.len().checked_sub(shorter.len())?;
    (0..=shorter.len())
        .filter(|&at| longer[..at] == shorter[..at] && longer[at + run_length..] == shorter[at..])
        .map(|at| &longer[at..at + run_length])
        .find(|run| is_the_run(run))
}

/// The lines up to and including this line, which they must hold once, and
/// the lines after it.
fn split_after<'a>(lines: &'a [String], line: &str) -> (&'a [String], &'a [String]) {
    let positions = lines.iter().positions(|other| other == line).collect_vec();
    assert_eq!(1, positions.len(), "`{line}` must occur once");

    lines.split_at(positions[0] + 1)
}

/// The whole difference between the two programs, subroutine by subroutine
/// (docs/design/emission.md, 6.4):
/// - (a) the labels that only upstream's program has are the Tip5 threshold
///   snippet's and its subsidy bound's (rule 2.g), and those of its
///   lustration rules (2.o to 2.s; docs/design/emission.md, 5.3) with the
///   snippet that verifies the lustrated amount, with what only they call;
/// - (b) the labels that only the variant has are its two emission
///   subroutines, its subsidy snippet, and the tasm-lib snippets they import
///   that upstream does not;
/// - (c) the shared subroutines that differ are exactly the ones listed
///   below, each in the way checked here;
/// - (d) every other subroutine is the same in both, which also shows that
///   no static address of upstream's program moved.
#[test]
fn the_variant_is_upstreams_program_with_the_listed_changes() {
    let label = |name: &str| format!("predecessor_is_valid_{name}");
    let upstream = subroutines(&program_lines(&PredecessorIsValid::new()));
    let variant = subroutines(&program_lines(&PredecessorIsValid::for_network(
        Network::Baryon,
    )));

    // (a)
    let threshold = MeetsThreshold.entrypoint();
    let upstream_subsidy = BlockSubsidy::UPSTREAM.entrypoint();
    let coinbase_is_within_subsidy = label("coinbase_is_within_subsidy");
    // The subroutines of rules 2.o to 2.s, which the variant leaves out,
    // labels included.
    let lustration_subroutines = [
        "remember_lustration",
        "rule_2q_prev",
        "rules_2o_2p_2r_prev",
        "lustration_reset_prev",
        "lustration_update_prev",
        "rule_2s_prev",
    ]
    .map(label);
    let verified_lustration_amount = VerifiedLustrationAmount.entrypoint();
    let only_upstream = upstream
        .keys()
        .filter(|label| !variant.contains_key(*label))
        .cloned()
        .collect::<BTreeSet<_>>();
    let expected_only_upstream = [&threshold, &coinbase_is_within_subsidy]
        .into_iter()
        .chain(&lustration_subroutines)
        .flat_map(|start| reachable_from(&upstream, start))
        .filter(|label| !variant.contains_key(label))
        .collect::<BTreeSet<_>>();
    println!("subroutines only in upstream's program: {only_upstream:?}");
    assert_eq!(expected_only_upstream, only_upstream);
    for name in [
        &threshold,
        &upstream_subsidy,
        &coinbase_is_within_subsidy,
        &verified_lustration_amount,
    ]
    .into_iter()
    .chain(&lustration_subroutines)
    {
        assert!(only_upstream.contains(name), "{name}");
    }
    for label in &only_upstream {
        let call = format!("call {label}");
        assert!(variant.values().flatten().all(|line| *line != call));
    }

    // (b)
    let baryon_subsidy = BlockSubsidy::BARYON.entrypoint();
    let block_burn_prev = label("block_burn_prev");
    let emission_pool_prev = label("emission_pool_prev");
    let release = U128ShiftRightStatic::<{ emission::POOL_RELEASE_SHIFT as u8 }>.entrypoint();
    let burn_of_counts = BurnOfCounts.entrypoint();
    let u128_safe_mul = U128SafeMul.entrypoint();
    let new_snippets = [
        burn_of_counts.clone(),
        release.clone(),
        u128_safe_mul.clone(),
        U128SafeAdd.entrypoint(),
        U128Lt.entrypoint(),
    ];
    let only_variant = variant
        .keys()
        .filter(|label| !upstream.contains_key(*label))
        .cloned()
        .collect::<BTreeSet<_>>();
    let mut expected_only_variant = BTreeSet::from([
        baryon_subsidy.clone(),
        block_burn_prev.clone(),
        emission_pool_prev.clone(),
    ]);
    expected_only_variant.extend(
        new_snippets
            .iter()
            .filter(|label| !upstream.contains_key(*label))
            .cloned(),
    );
    println!("subroutines only in the variant: {only_variant:?}");
    assert_eq!(expected_only_variant, only_variant);
    for name in [&burn_of_counts, &release, &u128_safe_mul] {
        assert!(only_variant.contains(name), "{name}");
    }
    let call_burn_of_counts = format!("call {burn_of_counts}");
    assert_eq!(
        1,
        variant[&block_burn_prev]
            .iter()
            .filter(|line| **line == call_burn_of_counts)
            .count()
    );
    let variants_new_code = reachable_from(&variant, &block_burn_prev)
        .union(&reachable_from(&variant, &emission_pool_prev))
        .filter(|label| !upstream.contains_key(*label))
        .cloned()
        .collect::<BTreeSet<_>>();
    assert_eq!(only_variant, variants_new_code);

    // The variant's subsidy snippet is upstream's, with the offset 0 where
    // upstream pushes 21,310 (docs/design/emission.md, 7.1, stage 2). In the form
    // the program prints its immediates.
    let push = |value: u64| format!("push {}", BFieldElement::new(value));
    let upstream_offset = push(NUM_BLOCKS_SKIPPED_BECAUSE_REBOOT);
    assert_eq!(
        1,
        upstream[&upstream_subsidy]
            .iter()
            .filter(|line| **line == upstream_offset)
            .count()
    );
    let without_offset = upstream[&upstream_subsidy]
        .iter()
        .map(|line| {
            if *line == upstream_offset {
                push(0)
            } else {
                line.clone()
            }
        })
        .collect_vec();
    assert_eq!(without_offset, variant[&baryon_subsidy]);

    // (c), (d)
    let changed = variant
        .iter()
        .filter(|(label, lines)| {
            upstream
                .get(*label)
                .is_some_and(|lines_up| lines_up != *lines)
        })
        .map(|(label, _)| label.clone())
        .collect::<BTreeSet<_>>();
    let expected_changed = [
        "proof_of_work_prev",
        "rule_2g_prev",
        "mutator_set_after_prev_block",
        "for_each_announcement",
        "rules_2o_2u_announcements_prev",
        "rule_2m_prev",
        "find_own_claim",
        "prev_block_epoch_rules",
        "write_output",
    ]
    .map(label)
    .into_iter()
    .collect::<BTreeSet<_>>();
    assert_eq!(expected_changed, changed);
    let error_id = |rule: BlockValidationRule| format!("error_id {}", rule.error_id());
    let calls = |name: &str| format!("call {name}");

    // The Tip5 threshold check, which only upstream's has: from the read of
    // the difficulty to the assertion.
    let pow_label = label("proof_of_work_prev");
    let threshold_not_met = format!(
        "error_id {}",
        PowValidationError::ThresholdNotMet.error_id()
    );
    let mut tail = vec!["dup 9".to_owned(); Digest::LEN];
    tail.extend([calls(&threshold), "assert".to_owned(), threshold_not_met]);
    let run = inserted_run(&variant[&pow_label], &upstream[&pow_label], |run| {
        run[0] == "dup 5" && run.ends_with(&tail)
    })
    .expect("the threshold check must be the whole difference");
    println!("only in upstream's `{pow_label}`:\n  {}", run.join("\n  "));
    // Between the two ends: the read of the previous block's difficulty.
    // It has no effect but on the stack and it may fail on a malformed size
    // indicator (error 184); the variant still performs the same read for
    // the minimum-difficulty rule, so no check of the witness is lost.
    let read_difficulty = &run[1..run.len() - tail.len()];
    let pure = [
        "addi", "add", "dup", "pick", "place", "pop", "push", "swap", "lt", "read_mem", "hint",
        "assert", "error_id",
    ];
    for line in read_difficulty {
        let instruction = line.split(' ').next().unwrap();
        assert!(pure.contains(&instruction), "unexpected in the run: {line}");
        assert!(
            !line.starts_with("error_id") || line == "error_id 184",
            "{line}"
        );
    }
    assert_eq!(
        read_difficulty
            .iter()
            .filter(|line| *line == "assert")
            .count(),
        read_difficulty
            .iter()
            .filter(|line| *line == "error_id 184")
            .count(),
    );
    assert!(
        variant[&pow_label]
            .windows(read_difficulty.len())
            .any(|window| window == read_difficulty),
        "the variant must still read the previous difficulty the same way"
    );

    // Rule 2.g is empty: its bound is the pool rule's.
    let rule_2g = label("rule_2g_prev");
    assert_eq!(vec!["return".to_owned()], variant[&rule_2g]);
    assert!(upstream[&rule_2g].contains(&calls(&coinbase_is_within_subsidy)));

    // The burn: the fee must cover it, and the guesser gets the rest.
    let mutator_set_after = label("mutator_set_after_prev_block");
    let mut burn_run = vec!["dup 15".to_owned(), calls(&block_burn_prev)];
    burn_run.extend(["dup 3"; 4].map(str::to_owned));
    burn_run.extend(["dup 11"; 4].map(str::to_owned));
    burn_run.extend([
        calls(&I128Lt.entrypoint()),
        "push 0".to_owned(),
        "eq".to_owned(),
        "assert".to_owned(),
        error_id(BlockValidationRule::BurnNotCovered),
    ]);
    burn_run.extend(["pick 7"; 4].map(str::to_owned));
    burn_run.push(calls(&U128Sub.entrypoint()));
    let run = inserted_run(
        &upstream[&mutator_set_after],
        &variant[&mutator_set_after],
        |run| run == burn_run,
    );
    assert!(run.is_some(), "the burn must be the whole difference");
    let guesser_records = calls(&GuesserFeeAdditionRecords.entrypoint());
    let records_at = variant[&mutator_set_after]
        .iter()
        .position(|line| *line == guesser_records)
        .unwrap();
    assert_eq!(
        burn_run,
        variant[&mutator_set_after][records_at - burn_run.len()..records_at]
    );

    // The announcements: upstream classifies each one and remembers the
    // lustration announcements for rule 2.o; the variant does neither, so an
    // announcement that starts with the lustration flag is an ordinary one
    // there. Rule 2.u stays.
    let for_each = label("for_each_announcement");
    let remember_lustration = label("remember_lustration");
    let mut classification = [
        "dup 2",
        "addi 3",
        "read_mem 2",
        "pop 1",
        "push 0",
        "eq",
        "push 0",
        "eq",
        "swap 1",
    ]
    .map(str::to_owned)
    .to_vec();
    classification.extend([
        format!("push {LUSTRATION_FLAG}"),
        "eq".to_owned(),
        "mul".to_owned(),
        "skiz".to_owned(),
        calls(&remember_lustration),
    ]);
    let run = inserted_run(&variant[&for_each], &upstream[&for_each], |run| {
        run.ends_with(&[calls(&remember_lustration)])
    })
    .expect("the classification of the lustrations must be the whole difference");
    println!("only in upstream's `{for_each}`:\n  {}", run.join("\n  "));
    assert_eq!(classification, run);
    assert!(variant[&for_each].contains(&calls(&label("announcement_is_not_retired"))));

    // The list of the lustration announcements, which the variant does not
    // keep: upstream starts it empty in static memory, where
    // `remember_lustration` appends to it. The variant still allocates that
    // memory, so that no later static address moves, and never uses it.
    let announcement_rules = label("rules_2o_2u_announcements_prev");
    let (new_list_run, rest) = upstream[&announcement_rules].split_at(4);
    assert_eq!(variant[&announcement_rules], rest);
    let list_address = &upstream[&remember_lustration][0];
    assert!(list_address.starts_with("push "), "{list_address}");
    assert_eq!(
        [
            calls(&New.entrypoint()),
            list_address.clone(),
            "write_mem 1".to_owned(),
            "pop 1".to_owned(),
        ],
        new_list_run
    );
    assert!(
        variant.values().flatten().all(|line| line != list_address),
        "the variant must not use the list's static memory"
    );

    // Rule 2.m: both programs read the six words of the previous block's
    // lustration status the same way. Upstream asks that each be a u32, so
    // that the status parses; the variant asks that each be zero, as the
    // native rule 2.m of the Baryon networks does. Then the variant checks
    // the pool's encoding, and keeps the pool in static memory.
    let rule_2m = label("rule_2m_prev");
    let bad_lustration_encoding = error_id(BlockValidationRule::BadLustrationCounterEncoding);
    let lustration_words = LustrationStatus::static_length().unwrap();
    let mut u32_checks = (0..lustration_words)
        .flat_map(|_| {
            ["dup 0", "split", "pop 1", "push 0", "eq", "assert"]
                .map(str::to_owned)
                .into_iter()
                .chain([
                    bad_lustration_encoding.clone(),
                    format!("place {}", lustration_words - 1),
                ])
        })
        .collect_vec();
    u32_checks.extend([
        format!("pop {}", Digest::LEN),
        format!("pop {}", lustration_words - Digest::LEN),
    ]);
    let zero_checks = (0..lustration_words)
        .flat_map(|_| {
            [
                "push 0".to_owned(),
                "eq".to_owned(),
                "assert".to_owned(),
                bad_lustration_encoding.clone(),
            ]
        })
        .collect_vec();
    println!(
        "upstream's `{rule_2m}`:\n  {}\nthe variant's:\n  {}",
        upstream[&rule_2m].join("\n  "),
        variant[&rule_2m].join("\n  ")
    );
    let (upstream_body, upstream_return) =
        upstream[&rule_2m].split_at(upstream[&rule_2m].len() - 1);
    assert_eq!(["return".to_owned()], upstream_return);
    let read_status = upstream_body
        .strip_suffix(u32_checks.as_slice())
        .expect("upstream's 2.m must end with the six u32 checks");
    println!(
        "the read of the status in `{rule_2m}`:\n  {}",
        read_status.join("\n  ")
    );
    assert!(!read_status.contains(&bad_lustration_encoding));
    let pool_run = variant[&rule_2m]
        .strip_prefix(read_status)
        .and_then(|rest| rest.strip_prefix(zero_checks.as_slice()))
        .and_then(|rest| rest.strip_suffix(upstream_return))
        .expect("the variant's 2.m must assert that each word is zero, then check the pool");
    println!(
        "after the zero checks in the variant:\n  {}",
        pool_run.join("\n  ")
    );
    let bad_encoding = error_id(BlockValidationRule::BadEmissionPoolEncoding);
    assert_eq!(
        5,
        pool_run
            .iter()
            .filter(|line| **line == bad_encoding)
            .count()
    );
    assert_eq!(
        pool_run.iter().filter(|line| *line == "assert").count(),
        pool_run
            .iter()
            .filter(|line| line.starts_with("error_id"))
            .count()
    );
    // Its other assertions are those of the read of the previous header's
    // PoW field, the same as in the read of the lustration status.
    let other_error_ids = |lines: &[String], own: &str| {
        lines
            .iter()
            .filter(|line| line.starts_with("error_id") && *line != own)
            .cloned()
            .collect_vec()
    };
    assert_eq!(
        other_error_ids(read_status, &bad_lustration_encoding),
        other_error_ids(pool_run, &bad_encoding)
    );
    // Of the errors of upstream's lustration rules, the variant keeps only
    // 2.m's, which only its six zero checks raise.
    for rule in [
        BlockValidationRule::MissingLustrationAnnouncement,
        BlockValidationRule::BadLustrationCounter,
        BlockValidationRule::BadLustrationAoclThreshold,
        BlockValidationRule::NegativeLustrationCounter,
        BlockValidationRule::LustrationCounterExceedsInitialValue,
    ] {
        let id = error_id(rule);
        assert!(upstream.values().flatten().any(|line| *line == id), "{id}");
        assert!(variant.values().flatten().all(|line| *line != id), "{id}");
    }
    assert_eq!(
        lustration_words,
        variant
            .values()
            .flatten()
            .filter(|line| **line == bad_lustration_encoding)
            .count()
    );
    assert_eq!(
        Some(&"write_mem 4".to_owned()),
        pool_run.iter().rev().nth(1)
    );
    let pure = [
        "addi",
        "add",
        "dup",
        "pick",
        "place",
        "pop",
        "push",
        "swap",
        "lt",
        "eq",
        "split",
        "read_mem",
        "write_mem",
        "hint",
        "assert",
        "error_id",
    ];
    for line in pool_run {
        let instruction = line.split(' ').next().unwrap();
        assert!(pure.contains(&instruction), "unexpected in the run: {line}");
    }

    // The claim of the variant is four words longer.
    let find_own_claim = label("find_own_claim");
    let upstream_len = PredecessorIsValid::new().output_len();
    let differing = upstream[&find_own_claim]
        .iter()
        .zip_eq(&variant[&find_own_claim])
        .filter(|(line_up, line)| line_up != line)
        .collect_vec();
    let push_len = |len: usize| push(u64::try_from(len + 1).unwrap());
    assert_eq!(
        vec![(&push_len(upstream_len), &push_len(upstream_len + 4))],
        differing
    );

    // The rules of the epoch. Right after the mutator set's update, upstream
    // tests whether the previous block resets the lustration status and
    // calls the reset's rules or the update's (2.o to 2.r), where the
    // variant calls the pool rule; at the end, the variant leaves out the
    // call of rule 2.s. Nothing else differs.
    let epoch_rules = label("prev_block_epoch_rules");
    let update_call = calls(&label("mutator_set_update_prev"));
    let (upstream_head, upstream_rest) = split_after(&upstream[&epoch_rules], &update_call);
    let (variant_head, variant_rest) = split_after(&variant[&epoch_rules], &update_call);
    assert_eq!(upstream_head, variant_head);
    let lustration_update_call = calls(&label("lustration_update_prev"));
    let (lustration_run, upstream_tail) = split_after(upstream_rest, &lustration_update_call);
    let lustration_calls = [
        "dup 0".to_owned(),
        "skiz".to_owned(),
        calls(&label("lustration_reset_prev")),
        "push 0".to_owned(),
        "eq".to_owned(),
        "skiz".to_owned(),
        lustration_update_call.clone(),
    ];
    let reset_test = lustration_run
        .strip_suffix(lustration_calls.as_slice())
        .expect("upstream must call the status's reset or its update");
    println!(
        "only in upstream's `{epoch_rules}`, the reset test:\n  {}",
        reset_test.join("\n  ")
    );
    // The test reads the epoch in force, as the rules of the epoch do at
    // their start, and the previous block's height; it calls nothing and
    // writes nothing.
    assert_eq!(variant[&epoch_rules].first(), reset_test.first());
    assert!(reset_test.ends_with(&["eq".to_owned(), "mul".to_owned()]));
    for line in reset_test {
        assert!(
            !line.starts_with("call ") && !line.starts_with("write_"),
            "unexpected in the reset test: {line}"
        );
    }
    let (pool_call, variant_tail) = variant_rest
        .split_first()
        .expect("the variant must call the pool rule");
    assert_eq!(calls(&emission_pool_prev), *pool_call);
    let rule_2s_call = [calls(&label("rule_2s_prev"))];
    let run = inserted_run(variant_tail, upstream_tail, |run| run == rule_2s_call);
    assert!(
        run.is_some(),
        "the call of rule 2.s must be the rest of the difference"
    );

    // The output ends with the pool.
    let write_output = label("write_output");
    let (upstream_body, upstream_return) =
        upstream[&write_output].split_at(upstream[&write_output].len() - 1);
    let output_run = variant[&write_output]
        .strip_prefix(upstream_body)
        .and_then(|rest| rest.strip_suffix(upstream_return))
        .expect("the pool's output must be appended");
    assert_eq!(4, output_run.len());
    assert!(output_run[0].starts_with("push "));
    assert_eq!(["read_mem 4", "pop 1", "write_io 4"], output_run[1..]);
}

/// The variant accepts the previous block without Tip5 work. Main's host is
/// not asked, as it is not for the variant's other fixtures: its rules ask
/// the block for the lustration counter of Main's chain, where the variant
/// asks for six zero words. The native rules of the Baryon networks that
/// need no predecessor agree.
#[test]
fn prev_block_without_tip5_work_passes_the_variant() {
    let variant = variant_skipping();
    let (prev_block, next_body, next_header) = prev_block_without_tip5_work(&variant);
    assert!(prev_block.hash() > prev_block.header().difficulty.target());

    assert_variant_accepts(&prev_block, &next_body, &next_header);
    assert_eq!(
        Ok(()),
        prev_block
            .solo_validate_without_proof(prev_block.header().timestamp, Network::BaryonTestnetMock)
    );
}

#[test]
fn prev_block_without_tip5_work_still_fails_upstreams_program() {
    let upstream = skipping();
    let (prev_block, next_body, next_header) = prev_block_without_tip5_work(&upstream);

    assert_rejects(
        &upstream,
        &prev_block,
        &next_body,
        &next_header,
        PowValidationError::ThresholdNotMet.error_id(),
    );
}

/// As [`prev_block_without_tip5_work_passes_the_variant`], for a previous
/// block with Tip5 work.
#[test]
fn prev_block_with_tip5_work_passes_the_variant_too() {
    let variant = variant_skipping();
    let (prev_block, next_body, next_header) =
        prev_block_carrying_claim_of(&variant, Difficulty::MINIMUM);
    assert!(prev_block.hash() <= prev_block.header().difficulty.target());

    assert_variant_accepts(&prev_block, &next_body, &next_header);
    assert_eq!(
        Ok(()),
        prev_block
            .solo_validate_without_proof(prev_block.header().timestamp, Network::BaryonTestnetMock)
    );
}

#[test]
fn prev_block_with_difficulty_below_the_minimum_fails_the_variant() {
    let variant = variant_skipping();
    let below_minimum =
        Difficulty::from_biguint(BigUint::from(Difficulty::MINIMUM) - 1u32).unwrap();
    let (prev_block, next_body, next_header) =
        prev_block_carrying_claim_of(&variant, below_minimum);

    assert_rejects(
        &variant,
        &prev_block,
        &next_body,
        &next_header,
        PowValidationError::ThresholdNotMet.error_id(),
    );
}

/// A rule that the program checks ahead of the work, and one it checks
/// after: the variant keeps both.
#[test]
fn the_variant_keeps_the_rules_around_the_work_check() {
    let variant = variant_skipping();

    let (mut prev_block, _, _) = prev_block_carrying_claim_of(&variant, Difficulty::MINIMUM);
    let version = prev_block.header().version;
    prev_block.set_header_version_in_pow_only(version + bfe!(1));
    let (next_body, next_header) = next_body_and_header(&prev_block, 0);
    assert_rejects(
        &variant,
        &prev_block,
        &next_body,
        &next_header,
        BlockValidationRule::VersionMismatch.error_id(),
    );

    // A previous block that carries upstream's claim in place of the
    // variant's: the variant looks for the claim of its own digest. The
    // block has six zero words of lustration status, which the variant asks
    // of it ahead of the claim, so Main's host, whose rules ask for Main's
    // lustration counter, is not asked.
    let (prev_block, next_body, next_header) =
        prev_block_carrying_claim_of(&skipping(), Difficulty::MINIMUM);
    assert_variant_rejects(
        &prev_block,
        &next_body,
        &next_header,
        BlockValidationRule::AppendixMissingClaim,
    );
}

/// The fixture blocks stay within the free weight, the previous block and its
/// predecessor alike: they burn nothing, so the variant and the native rules
/// of the Baryon networks give their guessers the whole fee, as Main does, and
/// the fixture chain's mutator sets are the same under both.
#[test]
fn the_fixture_blocks_burn_nothing() {
    let (prev_block, next_body, next_header) =
        prev_block_carrying_claim_of(&variant_skipping(), Difficulty::MINIMUM);
    for block in [&prev_block, &fixture_grandparent()] {
        let kernel = &block.body().transaction_kernel;
        assert!(emission::burn_weight(kernel).unwrap() <= emission::BURN_FREE_WORDS);
        assert_eq!(
            Some(NativeCurrencyAmount::zero()),
            emission::block_burn(kernel)
        );
        assert_eq!(
            block.mutator_set_accumulator_after(Network::Main),
            block.mutator_set_accumulator_after(Network::BaryonTestnetMock)
        );
    }

    assert_variant_accepts(&prev_block, &next_body, &next_header);
}

/// 2.y: a fee that covers the burn of the previous block's weight passes,
/// and the guesser's reward, by which the claim's mutator set is computed,
/// is the fee less the burn. The weights straddle the free weight.
#[test]
fn prev_block_whose_fee_covers_its_burn_passes_and_its_guesser_gets_the_rest() {
    for weight in [
        emission::BURN_FREE_WORDS,
        emission::BURN_FREE_WORDS + 1,
        emission::BURN_FREE_WORDS + 977,
    ] {
        let kernel = with_weight(transaction_kernel_and_proof().0.clone(), weight);
        let burn = emission::block_burn(&kernel).unwrap();
        assert_eq!(
            burn.to_nau(),
            i128::from(weight - emission::BURN_FREE_WORDS) * emission::BURN_NAU_PER_WORD
        );
        for fee in [burn, burn + NativeCurrencyAmount::from_nau(12_345)] {
            let (prev_block, next_body, next_header) =
                variant_prev_block_with_its_pool(NativeCurrencyAmount::zero(), |kernel| {
                    with_fee(with_weight(kernel, weight), fee)
                });
            let claim = assert_variant_accepts(&prev_block, &next_body, &next_header);

            let mutator_set_offset = PredecessorIsValid::output_mutator_set_offset();
            let in_claim = &claim.output[mutator_set_offset..mutator_set_offset + Digest::LEN];
            let after_baryon = prev_block
                .mutator_set_accumulator_after(Network::BaryonTestnetMock)
                .unwrap()
                .hash();
            assert_eq!(after_baryon.values(), in_claim);
            assert_eq!(
                fee.checked_sub(&burn).unwrap(),
                prev_block
                    .body()
                    .total_guesser_reward(Network::BaryonTestnetMock)
                    .unwrap()
            );
            if !burn.is_zero() {
                let after_main = prev_block
                    .mutator_set_accumulator_after(Network::Main)
                    .unwrap()
                    .hash();
                assert_ne!(after_main, after_baryon, "the burn must change the reward");
            }
        }
    }
}

/// 2.y: a fee one nau short of the burn fails, at the free weight's edge
/// and above it.
#[test]
fn prev_block_whose_fee_misses_its_burn_by_one_nau_fails() {
    for weight in [
        emission::BURN_FREE_WORDS + 1,
        emission::BURN_FREE_WORDS + 977,
    ] {
        let kernel = with_weight(transaction_kernel_and_proof().0.clone(), weight);
        let fee =
            NativeCurrencyAmount::from_nau(emission::block_burn(&kernel).unwrap().to_nau() - 1);
        let (prev_block, next_body, next_header) = variant_prev_block(
            NativeCurrencyAmount::zero(),
            |kernel| with_fee(with_weight(kernel, weight), fee),
            |_| words_of(NativeCurrencyAmount::zero()),
        );
        assert_eq!(
            Err(BlockValidationError::BurnNotCovered),
            prev_block
                .body()
                .total_guesser_reward(Network::BaryonTestnetMock)
        );

        assert_variant_rejects(
            &prev_block,
            &next_body,
            &next_header,
            BlockValidationRule::BurnNotCovered,
        );
    }
}

/// 2.g, 2.z: the coinbase may claim the subsidy and the release of the
/// predecessor's pool, and no more.
#[test]
fn prev_block_may_claim_the_subsidy_and_the_release_and_no_more() {
    let prev_prev_pool = NativeCurrencyAmount::coins(10) + NativeCurrencyAmount::from_nau(12_345);
    let release = emission::pool_release(prev_prev_pool);
    assert_eq!(
        NativeCurrencyAmount::from_nau(152_587_890_625_000_000_000_000_000),
        release
    );
    let most = fixture_subsidy() + release;

    let (prev_block, next_body, next_header) =
        variant_prev_block_with_its_pool(prev_prev_pool, |kernel| {
            with_coinbase(kernel, Some(most))
        });
    let claim = assert_variant_accepts(&prev_block, &next_body, &next_header);
    let offset = PredecessorIsValid::output_emission_pool_offset();
    assert_eq!(
        prev_block.header().pow.emission_pool().unwrap().encode(),
        claim.output[offset..]
    );

    let too_much = most + NativeCurrencyAmount::from_nau(1);
    let (prev_block, next_body, next_header) =
        variant_prev_block_with_its_pool(prev_prev_pool, |kernel| {
            with_coinbase(kernel, Some(too_much))
        });
    assert_variant_rejects(
        &prev_block,
        &next_body,
        &next_header,
        BlockValidationRule::CoinbaseTooBig,
    );

    // With nothing in the pool, nothing is released.
    let (prev_block, next_body, next_header) = variant_prev_block(
        NativeCurrencyAmount::zero(),
        |kernel| {
            with_coinbase(
                kernel,
                Some(fixture_subsidy() + NativeCurrencyAmount::from_nau(1)),
            )
        },
        |_| words_of(NativeCurrencyAmount::zero()),
    );
    assert_variant_rejects(
        &prev_block,
        &next_body,
        &next_header,
        BlockValidationRule::CoinbaseTooBig,
    );

    // No coinbase claims nothing, and the subsidy stays in the pool.
    let (prev_block, next_body, next_header) =
        variant_prev_block_with_its_pool(prev_prev_pool, |kernel| with_coinbase(kernel, None));
    assert_eq!(
        prev_prev_pool + fixture_subsidy(),
        prev_block.header().pow.emission_pool().unwrap()
    );
    assert_variant_accepts(&prev_block, &next_body, &next_header);
}

/// 2.z: the previous block's pool must be its predecessor's plus the
/// subsidy and the burn, less the coinbase, to the nau.
#[test]
fn prev_block_whose_pool_is_one_nau_off_fails() {
    let prev_prev_pool = NativeCurrencyAmount::coins(10) + NativeCurrencyAmount::from_nau(12_345);
    let weight = emission::BURN_FREE_WORDS + 1000;
    let change_kernel = |kernel: TransactionKernel| {
        let kernel = with_weight(kernel, weight);
        let burn = emission::block_burn(&kernel).unwrap();
        with_fee(kernel, burn)
    };
    let (prev_block, next_body, next_header) =
        variant_prev_block_with_its_pool(prev_prev_pool, change_kernel);
    assert_variant_accepts(&prev_block, &next_body, &next_header);

    for off_by in [1, -1] {
        let (prev_block, next_body, next_header) =
            variant_prev_block(prev_prev_pool, change_kernel, |pool| {
                words_of(pool.unwrap() + NativeCurrencyAmount::from_nau(off_by))
            });
        assert_variant_rejects(
            &prev_block,
            &next_body,
            &next_header,
            BlockValidationRule::EmissionPoolMismatch,
        );
    }
}

/// 2.m: the pool's words must decode as the native decoder decodes them:
/// u32 limbs and no sign bit.
#[test]
fn prev_block_whose_pool_does_not_decode_fails() {
    let max_limb = u64::from(u32::MAX);
    for words in [
        bfe_array![1u64 << 32, 0, 0, 0],
        bfe_array![0, 0, 1u64 << 32, 0],
        bfe_array![0, 0, 0, 1u64 << 31],
        bfe_array![0, 0, 0, max_limb],
        bfe_array![0, 0, 0, BFieldElement::MAX],
    ] {
        let (prev_block, next_body, next_header) =
            variant_prev_block(NativeCurrencyAmount::zero(), |kernel| kernel, |_| words);
        assert!(prev_block.header().pow.emission_pool().is_err());

        // The native claim about such a block has the variant's length, and
        // zeros for the pool (docs/design/emission.md, 4.2): no proof of it
        // can exist, as the program refuses the block.
        let variant = variant_skipping();
        let claim = own_claim(&variant, &prev_block, &next_body, &next_header);
        assert_eq!(variant.output_len(), claim.output.len());
        let offset = PredecessorIsValid::output_emission_pool_offset();
        assert_eq!(vec![bfe!(0); 4], claim.output[offset..]);
        assert_variant_rejects(
            &prev_block,
            &next_body,
            &next_header,
            BlockValidationRule::BadEmissionPoolEncoding,
        );
    }

    // The largest pool that decodes passes the decoding, and fails the
    // pool's sum, which it does not meet.
    let words = bfe_array![max_limb, max_limb, max_limb, (1u64 << 31) - 1];
    let (prev_block, next_body, next_header) =
        variant_prev_block(NativeCurrencyAmount::zero(), |kernel| kernel, |_| words);
    assert!(prev_block.header().pow.emission_pool().is_ok());
    assert_variant_rejects(
        &prev_block,
        &next_body,
        &next_header,
        BlockValidationRule::EmissionPoolMismatch,
    );
}

/// 2.z: the pool may reach the cap and not exceed it, even when it follows
/// from its predecessor's.
#[test]
fn prev_block_whose_pool_is_above_the_cap_fails() {
    let cap = NativeCurrencyAmount::from_nau(emission::BARYON_EMISSION_CAP_NAU);
    let subsidy = fixture_subsidy();

    let (prev_block, next_body, next_header) =
        variant_prev_block_with_its_pool(cap.checked_sub(&subsidy).unwrap(), |kernel| {
            with_coinbase(kernel, None)
        });
    assert_eq!(cap, prev_block.header().pow.emission_pool().unwrap());
    assert_variant_accepts(&prev_block, &next_body, &next_header);

    let (prev_block, next_body, next_header) =
        variant_prev_block_with_its_pool(cap, |kernel| with_coinbase(kernel, None));
    assert_eq!(
        cap + subsidy,
        prev_block.header().pow.emission_pool().unwrap()
    );
    assert_variant_rejects(
        &prev_block,
        &next_body,
        &next_header,
        BlockValidationRule::EmissionPoolAboveCap,
    );
}

/// A genesis parent burns nothing, whatever its weight, as it has no
/// guesser reward; its pool is its PoW field's, zero. The variant's rule 2.m
/// runs for a genesis parent too, and its six lustration words are zero.
#[test]
fn genesis_parent_passes_the_variant_without_a_burn() {
    let variant = variant_skipping();
    let main_genesis = fixture_genesis();
    let heavy_kernel = with_weight(
        main_genesis.body().transaction_kernel.clone(),
        emission::BURN_FREE_WORDS + 5000,
    );
    assert!(heavy_kernel.fee.is_zero());
    assert!(!emission::block_burn(&heavy_kernel).unwrap().is_zero());
    let body = BlockBody::new(
        heavy_kernel,
        main_genesis.body().mutator_set_accumulator.clone(),
        main_genesis.body().lock_free_mmr_accumulator.clone(),
        main_genesis.body().block_mmr_accumulator.clone(),
    );
    let genesis = Block::new(
        *main_genesis.header(),
        body,
        main_genesis.appendix().clone(),
        main_genesis.proof.clone(),
    );
    assert_eq!(
        Ok(NativeCurrencyAmount::zero()),
        genesis.header().pow.emission_pool()
    );
    assert!(genesis.header().pow.lustration_words_are_zero());

    let kernel = TransactionKernelModifier::default()
        .inputs(vec![])
        .outputs(vec![])
        .modify(transaction_kernel_and_proof().0.clone());
    let mutator_set = genesis.body().mutator_set_accumulator.clone();
    let (next_body, next_header) =
        next_body_and_header_with_transaction(&genesis, 0, &kernel, &mutator_set);
    let epochs = epochs();
    let claim = variant.claim(
        next_body.mast_hash(),
        &next_header,
        &genesis,
        genesis.hash(),
        &epochs,
        ConsensusRuleSet::HardforkDelta,
        Network::BaryonTestnetMock,
    );
    let nondeterminism = witness_for(&genesis, &next_body).nondeterminism_under(&variant, &epochs);
    let input = PublicInput::new(claim.input.clone());
    let rust_output = variant.run_rust(&input, nondeterminism.clone()).unwrap();
    let tasm_output = variant.run_tasm(&input, nondeterminism).unwrap();
    assert_eq!(rust_output, tasm_output);
    assert_eq!(claim.output, tasm_output);
    assert_eq!(
        Some(NativeCurrencyAmount::zero()),
        variant.parse_output(&claim.output).unwrap().emission_pool
    );
}

/// The variant agrees with its Rust shadow and with the native claim on the
/// fixture chain built with several seeds.
#[test]
fn the_variant_agrees_with_its_shadow_on_more_fixture_chains() {
    for seed in 0..4 {
        let (prev_block, next_body, next_header) =
            variant_prev_block_under(seed, &epochs(), |_, header| header);
        assert_variant_accepts(&prev_block, &next_body, &next_header);
    }
}

/// Main's table, whose activation epoch has these two lustration fields,
/// which only upstream's lustration rules read.
fn epochs_with_lustration_fields(
    counter_initial: NativeCurrencyAmount,
    resets_lustration_status: bool,
) -> EpochTable {
    EpochTable::new(&[Epoch {
        lustration_counter_initial: counter_initial,
        resets_lustration_status: bfe!(u64::from(resets_lustration_status)),
        ..activation_epoch()
    }])
}

/// Main's table with a lustration reset at its activation height, where the
/// fixtures' previous blocks are.
fn epochs_resetting_lustration() -> EpochTable {
    epochs_with_lustration_fields(activation_epoch().lustration_counter_initial, true)
}

/// The Baryon networks' tables have zero in both lustration fields of each
/// epoch, and the activation epoch of `Network::Baryon` is Main's with those
/// two fields at zero, at height 1 in place of Main's activation height. So
/// the variant, run on the fixtures under Main's table with those fields at
/// zero, runs under the epoch of `Network::Baryon`, moved to the fixtures'
/// height.
#[test]
fn the_baryon_epoch_is_mains_without_lustration() {
    for network in [Network::Baryon, Network::BaryonTestnetMock] {
        let table = ConsensusRuleSet::epoch_table(network);
        assert_ne!(0, table.epochs().count(), "{network}");
        for epoch in table.epochs() {
            assert_eq!(
                NativeCurrencyAmount::zero(),
                epoch.lustration_counter_initial,
                "{network}"
            );
            assert_eq!(bfe!(0), epoch.resets_lustration_status, "{network}");
        }
    }

    let baryon_epoch =
        ConsensusRuleSet::epoch_table(Network::Baryon).in_force_at(BlockHeight::genesis().next());
    assert_eq!(
        epochs_with_lustration_fields(NativeCurrencyAmount::zero(), false),
        EpochTable::new(&[Epoch {
            height: activation_epoch().height,
            ..baryon_epoch
        }])
    );
}

/// The variant ignores the epoch's lustration fields, which only upstream's
/// lustration rules read. A previous block with six zero words of
/// lustration status passes under Main's table; under that table with both
/// fields at zero, which is the epoch of `Network::Baryon` at the fixtures'
/// height; and under that table with a lustration reset at the previous
/// block, where upstream's rules would ask the block for the reset's status.
/// The table is part of every claim's input, so each table has a previous
/// block of its own, built with the same seed. Their outputs agree but for
/// the previous block's hash and the mutator set after it, whose guesser
/// outputs take that hash as their sender randomness.
#[test]
fn the_variant_ignores_the_epochs_lustration_fields() {
    let tables = [
        epochs(),
        epochs_with_lustration_fields(NativeCurrencyAmount::zero(), false),
        epochs_resetting_lustration(),
    ];
    for (i, table) in tables.iter().enumerate() {
        for other in &tables[i + 1..] {
            assert_ne!(table, other);
        }
    }

    let mutator_set_offset = PredecessorIsValid::output_mutator_set_offset();
    let status_words = Digest::LEN..PredecessorIsValid::output_timestamp_offset();
    let mut hashes = vec![];
    let mut outputs_without_hashes = vec![];
    for table in &tables {
        let (prev_block, next_body, next_header) =
            variant_prev_block_under(0, table, |_, header| header);
        assert!(prev_block.header().pow.lustration_words_are_zero());
        let claim =
            assert_variant_accepts_with_epochs(&prev_block, &next_body, &next_header, table);
        let output = &claim.output;
        assert_eq!(
            vec![bfe!(0); status_words.len()],
            output[status_words.clone()]
        );
        hashes.push(prev_block.hash());
        outputs_without_hashes.push(
            [
                &output[Digest::LEN..mutator_set_offset],
                &output[mutator_set_offset + Digest::LEN..],
            ]
            .concat(),
        );
    }
    assert!(hashes.iter().all_unique());
    assert!(outputs_without_hashes.iter().all_equal());
}

/// A previous block at a lustration reset that carries the status that
/// upstream's rules ask of it there: the epoch's initial counter, and its
/// own last AOCL leaf index as the threshold. The status decodes, but its
/// words are not zero: the variant rejects the block under its rule 2.m,
/// with the error of a status that does not parse, and so does the native
/// rule 2.m of the Baryon networks.
#[test]
fn prev_block_with_upstreams_status_at_a_reset_fails_the_variant() {
    let resetting = epochs_resetting_lustration();
    let (prev_block, next_body, next_header) =
        variant_prev_block_under(0, &resetting, |body, mut header| {
            header.pow.set_lustration_status(LustrationStatus {
                counter: activation_epoch().lustration_counter_initial,
                max_lustrating_aocl_leaf_index: body.max_aocl_leaf_index(),
            });
            header
        });
    let pow = prev_block.header().pow;
    assert!(pow.lustration_status().is_ok());
    assert!(!pow.lustration_words_are_zero());

    assert_variant_rejects_with_epochs(
        &prev_block,
        &next_body,
        &next_header,
        &resetting,
        BlockValidationRule::BadLustrationCounterEncoding,
    );
    assert_eq!(
        Err(BlockValidationError::BadLustrationCounterEncoding),
        prev_block
            .solo_validate_without_proof(prev_block.header().timestamp, Network::BaryonTestnetMock)
    );
}

/// 2.m: each of the six words of the previous block's lustration status
/// must be zero. Set to 1, the status still decodes, which is all that
/// upstream's rule asks; set to 2^32, it does not. The variant rejects both,
/// and so does the native rule 2.m of the Baryon networks, with the same
/// error.
#[test]
fn prev_block_with_a_non_zero_lustration_word_fails() {
    let network = Network::BaryonTestnetMock;
    let (prev_block, _, _) =
        variant_prev_block_with_its_pool(NativeCurrencyAmount::zero(), |kernel| kernel);
    let now = prev_block.header().timestamp;
    assert!(prev_block.header().pow.lustration_words_are_zero());
    assert_eq!(Ok(()), prev_block.solo_validate_without_proof(now, network));

    for index in 0..LustrationStatus::static_length().unwrap() {
        for word in [1, 1u64 << 32] {
            let spoiled = with_pow_changed(prev_block.clone(), |pow| {
                *lustration_word_mut(pow, index) = bfe!(word);
            });
            let pow = spoiled.header().pow;
            assert!(!pow.lustration_words_are_zero(), "word {index} at {word}");
            assert_eq!(
                word == 1,
                pow.lustration_status().is_ok(),
                "word {index} at {word}"
            );
            assert_eq!(
                prev_block.header().pow.emission_pool(),
                pow.emission_pool(),
                "word {index} at {word}"
            );

            let (next_body, next_header) = next_body_and_header(&spoiled, 0);
            assert_variant_rejects(
                &spoiled,
                &next_body,
                &next_header,
                BlockValidationRule::BadLustrationCounterEncoding,
            );
            let native_error = spoiled.solo_validate_without_proof(now, network);
            assert_eq!(
                Err(BlockValidationError::BadLustrationCounterEncoding),
                native_error,
                "word {index} at {word}"
            );
        }
    }
}

/// The grandparent of a lustration chain as `lustrating_grandparent` makes
/// it, with the fixture grandparent's transaction in place of the generated
/// one. The generated one may weigh more than the burn's free weight; its
/// burn would then change the mutator set after it on the Baryon networks,
/// whereas the chain's transaction is built on the one of Main's rules. The
/// fixture grandparent's transaction burns nothing.
fn lustrating_grandparent_burning_nothing(
    generated_header: BlockHeader,
    generated_body: BlockBody,
    appendix: BlockAppendix,
) -> Block {
    let body = BlockBody::new(
        unrelated_transaction_kernel_and_proof().0.clone(),
        generated_body.mutator_set_accumulator.clone(),
        generated_body.lock_free_mmr_accumulator.clone(),
        generated_body.block_mmr_accumulator.clone(),
    );
    lustrating_grandparent(generated_header, body, appendix)
}

/// A previous block whose two inputs must lustrate under upstream's rules,
/// as its predecessor's lustration status has it, and which carries no
/// announcement: upstream's program rejects it for the missing lustration,
/// and so do Main's native rules. The variant accepts the block with the
/// same predecessor and body, its own claim, six zero words and its pool;
/// its Rust shadow and the native claim agree, and so do the native rules
/// of the Baryon networks that need no predecessor.
#[test]
fn prev_block_spending_unannounced_lustrating_inputs_passes_the_variant() {
    let status = lustrating_status(lustration_counter_initial());
    GRANDPARENT_LUSTRATION_STATUS.set(Some(status));
    let ((upstream_prev_block, upstream_next_body, upstream_next_header), inputs) =
        chain_with_inputs(2, lustrating_grandparent_burning_nothing, |_, kernel| {
            TransactionKernelModifier::default()
                .announcements(vec![])
                .modify(kernel)
        });
    assert!(upstream_prev_block
        .body()
        .transaction_kernel
        .announcements
        .is_empty());
    assert_eq!(2, inputs.len());
    for input in &inputs {
        let (range_start, _) = input.absolute_index_set().aocl_range().unwrap();
        assert!(range_start <= status.max_lustrating_aocl_leaf_index);
    }
    assert_rejects(
        &skipping(),
        &upstream_prev_block,
        &upstream_next_body,
        &upstream_next_header,
        BlockValidationRule::MissingLustrationAnnouncement.error_id(),
    );

    let grandparent =
        predecessor_of(&upstream_prev_block).expect("the chain's grandparent must be known");
    assert_eq!(
        grandparent.mutator_set_accumulator_after(Network::Main),
        grandparent.mutator_set_accumulator_after(Network::BaryonTestnetMock)
    );
    let body = upstream_prev_block.body().clone();
    let header = with_zero_lustration_words(*upstream_prev_block.header());
    let own_claim = own_claim(&variant_skipping(), &grandparent, &body, &header);
    let prev_block = unproven_block(header, body, vec![own_claim]);
    let prev_prev_pool = grandparent.header().pow.emission_pool().unwrap_or_default();
    let pool = required_pool(&prev_block, prev_prev_pool).unwrap();
    let prev_block = with_emission_pool_words(prev_block, words_of(pool));
    assert!(prev_block.header().pow.lustration_words_are_zero());
    let (next_body, next_header) = next_body_and_header(&prev_block, 0);

    assert_variant_accepts(&prev_block, &next_body, &next_header);
    assert_eq!(
        Ok(()),
        prev_block
            .solo_validate_without_proof(prev_block.header().timestamp, Network::BaryonTestnetMock)
    );
}

/// An announcement that starts with the lustration flag is an ordinary one
/// in the variant: the variant accepts the previous block that carries it,
/// and the announcement's words count in the burn, which the fee must
/// cover. The native rules of the Baryon networks that need no predecessor
/// agree.
#[test]
fn prev_block_with_a_lustration_flag_announcement_passes_and_its_words_count_in_the_burn() {
    let network = Network::BaryonTestnetMock;
    let weight = emission::BURN_FREE_WORDS + 977;
    let flagged = |kernel| with_announcement_of_weight(kernel, &[LUSTRATION_FLAG], weight);
    let kernel = flagged(transaction_kernel_and_proof().0.clone());
    let announcement = kernel.announcements.last().unwrap();
    assert_eq!(Some(&LUSTRATION_FLAG), announcement.message.first());
    let burn = emission::block_burn(&kernel).unwrap();
    assert_eq!(
        i128::from(weight - emission::BURN_FREE_WORDS) * emission::BURN_NAU_PER_WORD,
        burn.to_nau()
    );

    let (prev_block, next_body, next_header) =
        variant_prev_block_with_its_pool(NativeCurrencyAmount::zero(), |kernel| {
            with_fee(flagged(kernel), burn)
        });
    assert_variant_accepts(&prev_block, &next_body, &next_header);
    assert_eq!(
        Ok(()),
        prev_block.solo_validate_without_proof(prev_block.header().timestamp, network)
    );

    let short_of_the_burn = NativeCurrencyAmount::from_nau(burn.to_nau() - 1);
    let (prev_block, next_body, next_header) = variant_prev_block(
        NativeCurrencyAmount::zero(),
        |kernel| with_fee(flagged(kernel), short_of_the_burn),
        |_| words_of(NativeCurrencyAmount::zero()),
    );
    assert_variant_rejects(
        &prev_block,
        &next_body,
        &next_header,
        BlockValidationRule::BurnNotCovered,
    );
    assert_eq!(
        Err(BlockValidationError::BurnNotCovered),
        prev_block.solo_validate_without_proof(prev_block.header().timestamp, network)
    );
}

/// A case of the emission rules for the previous block: its predecessor's
/// pool, its transaction's weight, fee and coinbase, and its own pool, in
/// nau.
#[derive(Debug, Clone, Copy)]
struct EmissionCase {
    prev_prev_pool: i128,
    weight: u64,
    fee: i128,
    coinbase: Option<i128>,
    pool: i128,
}

impl EmissionCase {
    /// The rules among 2.y, 2.g, the pool's sum and the cap that the case
    /// breaks, as the native code decides them (`emission`), for a previous
    /// block of the fixtures' height, in the program's order.
    fn broken_rules(&self) -> Vec<BlockValidationRule> {
        let network = Network::BaryonTestnetMock;
        let height = activation_height();
        let prev_prev_pool = NativeCurrencyAmount::from_nau(self.prev_prev_pool);
        let burn = NativeCurrencyAmount::from_nau(
            i128::from(self.weight.saturating_sub(emission::BURN_FREE_WORDS))
                * emission::BURN_NAU_PER_WORD,
        );
        let coinbase = NativeCurrencyAmount::from_nau(self.coinbase.unwrap_or(0));
        let mut broken = vec![];
        if NativeCurrencyAmount::from_nau(self.fee) < burn {
            broken.push(BlockValidationRule::BurnNotCovered);
        }
        if coinbase > emission::max_coinbase(network, height, prev_prev_pool) {
            broken.push(BlockValidationRule::CoinbaseTooBig);
        }
        let subsidy = emission::scheduled_subsidy(network, height);
        let expected = emission::next_pool(prev_prev_pool, subsidy, burn, coinbase);
        if expected != Some(NativeCurrencyAmount::from_nau(self.pool)) {
            broken.push(BlockValidationRule::EmissionPoolMismatch);
        }
        if self.pool > emission::BARYON_EMISSION_CAP_NAU {
            broken.push(BlockValidationRule::EmissionPoolAboveCap);
        }
        broken
    }

    /// The pool that follows from the rest of the case, if it is one.
    fn expected_pool(&self) -> Option<i128> {
        let burn = i128::from(self.weight.saturating_sub(emission::BURN_FREE_WORDS))
            * emission::BURN_NAU_PER_WORD;
        let pool =
            self.prev_prev_pool + fixture_subsidy().to_nau() + burn - self.coinbase.unwrap_or(0);
        (pool >= 0).then_some(pool)
    }
}

/// Random cases around each boundary of the emission rules, six of each
/// kind: within all rules; a fee below the burn; a coinbase above the subsidy
/// and the release; a pool one nau above, or below, its sum; a pool above the
/// cap.
fn random_emission_cases() -> Vec<EmissionCase> {
    let subsidy = fixture_subsidy().to_nau();
    let cap = emission::BARYON_EMISSION_CAP_NAU;
    let least = least_weight(&transaction_kernel_and_proof().0);
    let burn_of = |weight: u64| {
        i128::from(weight.saturating_sub(emission::BURN_FREE_WORDS)) * emission::BURN_NAU_PER_WORD
    };
    let mut rng = StdRng::seed_from_u64(7);
    let mut cases = vec![];
    for kind in 0..6 {
        for _ in 0..6 {
            let weight = if kind == 1 {
                rng.random_range(emission::BURN_FREE_WORDS + 1..=2_500)
            } else {
                rng.random_range(least..=2_500)
            };
            let burn = burn_of(weight);
            let prev_prev_pool = match rng.random_range(0..3) {
                0 => 0,
                1 => rng.random_range(0..=NativeCurrencyAmount::coins(250).to_nau()),
                _ => rng.random_range(0..=cap - subsidy - burn),
            };
            let most = subsidy + (prev_prev_pool >> emission::POOL_RELEASE_SHIFT);
            let mut case = EmissionCase {
                prev_prev_pool,
                weight,
                fee: burn + rng.random_range(0..=1_000_000),
                coinbase: match rng.random_range(0..4) {
                    0 => None,
                    1 => Some(0),
                    2 => Some(most),
                    _ => Some(rng.random_range(0..=most)),
                },
                pool: 0,
            };
            match kind {
                1 => case.fee = burn - 1 - rng.random_range(0..burn),
                2 => case.coinbase = Some(most + 1 + rng.random_range(0..1_000)),
                5 => {
                    case.coinbase = None;
                    case.prev_prev_pool = cap - subsidy - burn + 1 + rng.random_range(0..subsidy);
                }
                _ => {}
            }
            let expected = case.expected_pool().unwrap_or(0);
            case.pool = match kind {
                3 => expected + 1,
                4 if expected > 0 => expected - 1,
                4 => expected + 1,
                _ => expected,
            };
            cases.push(case);
        }
    }
    cases
}

/// 2.y, 2.g and 2.z of the variant against the native rules, on random
/// cases around each boundary (docs/design/emission.md, 6.2): the program
/// accepts exactly the cases that the native rules accept, and fails a case
/// that breaks one rule with that rule's error, and a case that breaks
/// several with one of theirs.
#[test]
fn the_variant_agrees_with_the_native_emission_rules_on_random_cases() {
    assert_eq!(
        emission::scheduled_subsidy(Network::BaryonTestnetMock, activation_height()),
        fixture_subsidy()
    );
    let cases = random_emission_cases();
    let mut num_by_count = [0; 5];
    for case in cases {
        let broken = case.broken_rules();
        num_by_count[broken.len()] += 1;
        let fee = NativeCurrencyAmount::from_nau(case.fee);
        let coinbase = case.coinbase.map(NativeCurrencyAmount::from_nau);
        let (prev_block, next_body, next_header) = variant_prev_block(
            NativeCurrencyAmount::from_nau(case.prev_prev_pool),
            |kernel| with_coinbase(with_fee(with_weight(kernel, case.weight), fee), coinbase),
            |_| words_of(NativeCurrencyAmount::from_nau(case.pool)),
        );
        if broken.is_empty() {
            assert_variant_accepts(&prev_block, &next_body, &next_header);
            continue;
        }
        let variant = variant_skipping();
        let (claim, nondeterminism) =
            claim_and_nondeterminism(&variant, &prev_block, &next_body, &next_header, &epochs());
        let error_ids = broken.iter().map(|rule| rule.error_id()).collect_vec();
        variant
            .test_assertion_failure(PublicInput::new(claim.input), nondeterminism, &error_ids)
            .unwrap_or_else(|error| panic!("{case:?} breaks {broken:?}: {error}"));
    }
    println!("cases by the number of rules they break: {num_by_count:?}");
    assert!(num_by_count[0] >= 6 && num_by_count[1] >= 20);
}

// The digest of the program whose claim every block of a RandomX network
// carries. It is consensus-critical there: a change resets those networks.
test_program_snapshot!(
    PredecessorIsValid::for_network(Network::Baryon),
    "8286d6de7ceba8feae5f994287b85bb6bfa7c3c9745eaabb208e72b72fdadd69e1ca42b19d08f4aa"
);
