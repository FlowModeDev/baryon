//! Tests of the variant of [`PredecessorIsValid`] for the Baryon networks.
//! Added by the Baryon project, 2026.
//!
//! On those networks every node checks the work natively, so the program
//! does not assert the Tip5 threshold of the previous block, and the program
//! applies the Baryon emission (docs/design/emission.md, 4.3): the subsidy
//! without the inherited offset, the burn that the previous block's fee must
//! cover, and its emission pool, which must follow from its predecessor's and
//! which the claim's output carries on. Everything else must stay as upstream
//! has it, and upstream's own program must not change: the snapshot test in
//! the parent module guards that.

use std::collections::BTreeMap;
use std::collections::BTreeSet;

use neptune_primitives::block_height::NUM_BLOCKS_SKIPPED_BECAUSE_REBOOT;
use tasm_lib::arithmetic::u128::safe_mul::SafeMul as U128SafeMul;
use tasm_lib::prelude::BasicSnippet;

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

/// The block with these words in its PoW field's pool, and with Tip5 work
/// for the minimum difficulty if it had it before: the nonce is searched
/// again.
fn with_emission_pool_words(mut block: Block, words: [BFieldElement; 4]) -> Block {
    let target = Difficulty::MINIMUM.target();
    let had_work = block.hash() <= target;
    let mut pow = block.header().pow;
    let [first, ..] = pow.path_a[POW_MEMORY_TREE_HEIGHT - 1].values();
    pow.path_a[POW_MEMORY_TREE_HEIGHT - 1] =
        Digest::new([first, words[0], words[1], words[2], words[3]]);
    block.set_header_pow(pow);
    let mut rng = StdRng::seed_from_u64(0);
    while had_work && block.hash() > target {
        pow.nonce = rng.random();
        block.set_header_pow(pow);
    }

    block
}

/// A fixture previous block that carries this program's claim, with a next
/// body and header for it. It carries the pool the variant asks of it, which
/// other programs ignore.
fn prev_block_carrying_claim_of(
    program: &PredecessorIsValid,
    difficulty: Difficulty,
) -> (Block, BlockBody, BlockHeader) {
    let prev_prev_block = random_unproven_block(0);
    let (body, mut header) = next_body_and_header(&prev_prev_block, 0);
    header.difficulty = difficulty;
    let own_claim = own_claim(program, &prev_prev_block, &body, &header);
    let prev_block = unproven_block(header, body, vec![own_claim]);
    let prev_prev_pool = prev_prev_block
        .header()
        .pow
        .emission_pool()
        .unwrap_or_default();
    let pool = required_pool(&prev_block, prev_prev_pool).unwrap();
    let prev_block = with_emission_pool_words(prev_block, words_of(pool));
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
/// the pool the variant asks of it; with a next body and header for it.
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
    let mut own_claim = own_claim(&variant_skipping(), &prev_prev_block, &body, &header);
    let offset = PredecessorIsValid::output_emission_pool_offset();
    own_claim.output.splice(offset.., prev_prev_pool.encode());
    let prev_block = unproven_block(header, body, vec![own_claim]);
    let words = pool_words(required_pool(&prev_block, prev_prev_pool));
    let prev_block = with_emission_pool_words(prev_block, words);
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
/// this seed, whose header `change_header` may change before its own claim
/// is made under these epochs; with the pool the variant asks of it, and a
/// next body and header for it.
fn variant_prev_block_under(
    seed: u64,
    epochs: &EpochTable,
    change_header: impl FnOnce(&BlockBody, BlockHeader) -> BlockHeader,
) -> (Block, BlockBody, BlockHeader) {
    let prev_prev_block = random_unproven_block(seed);
    let (body, header) = next_body_and_header(&prev_prev_block, seed);
    let header = change_header(&body, header);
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
    let with_message_of = |len: u64| {
        let message = vec![bfe!(7); usize::try_from(len).unwrap()];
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
/// emission, so they are not asked; the native rules of the Baryon networks
/// have tests of their own (`block::tests`).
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
    let variant = variant_skipping();
    let (claim, nondeterminism) =
        claim_and_nondeterminism(&variant, prev_block, next_body, next_header, &epochs());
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

/// The whole difference between the two programs, subroutine by subroutine
/// (docs/design/emission.md, 6.4):
/// - (a) the labels that only upstream's program has are the Tip5 threshold
///   snippet's and its subsidy bound's (rule 2.g), with what only they call;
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
    let only_upstream = upstream
        .keys()
        .filter(|label| !variant.contains_key(*label))
        .cloned()
        .collect::<BTreeSet<_>>();
    let expected_only_upstream = reachable_from(&upstream, &threshold)
        .union(&reachable_from(&upstream, &coinbase_is_within_subsidy))
        .filter(|label| !variant.contains_key(*label))
        .cloned()
        .collect::<BTreeSet<_>>();
    println!("subroutines only in upstream's program: {only_upstream:?}");
    assert_eq!(expected_only_upstream, only_upstream);
    for name in [&threshold, &upstream_subsidy, &coinbase_is_within_subsidy] {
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

    // Rule 2.m: the pool's encoding, appended, then kept in static memory.
    let rule_2m = label("rule_2m_prev");
    let (upstream_body, upstream_return) =
        upstream[&rule_2m].split_at(upstream[&rule_2m].len() - 1);
    assert_eq!(["return".to_owned()], upstream_return);
    let pool_run = variant[&rule_2m]
        .strip_prefix(upstream_body)
        .and_then(|rest| rest.strip_suffix(upstream_return))
        .expect("the pool's check must be appended");
    println!("appended to `{rule_2m}`:\n  {}", pool_run.join("\n  "));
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
    // PoW field, the same as in upstream's read of the lustration status.
    let other_error_ids = |lines: &[String], own: &str| {
        lines
            .iter()
            .filter(|line| line.starts_with("error_id") && *line != own)
            .cloned()
            .collect_vec()
    };
    let bad_lustration_encoding = error_id(BlockValidationRule::BadLustrationCounterEncoding);
    assert_eq!(
        other_error_ids(upstream_body, &bad_lustration_encoding),
        other_error_ids(pool_run, &bad_encoding)
    );
    assert_eq!(
        6,
        upstream_body
            .iter()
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

    // The pool rule, after the lustration rules.
    let epoch_rules = label("prev_block_epoch_rules");
    let pool_call = [calls(&emission_pool_prev)];
    let run = inserted_run(&upstream[&epoch_rules], &variant[&epoch_rules], |run| {
        run == pool_call
    })
    .expect("the pool rule's call must be the whole difference");
    assert_eq!(pool_call, run);
    let call_at = variant[&epoch_rules]
        .iter()
        .position(|line| *line == pool_call[0])
        .unwrap();
    assert_eq!(
        calls(&label("lustration_update_prev")),
        variant[&epoch_rules][call_at - 1]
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

#[test]
fn prev_block_without_tip5_work_passes_the_variant() {
    let variant = variant_skipping();
    let (prev_block, next_body, next_header) = prev_block_without_tip5_work(&variant);
    assert!(prev_block.hash() > prev_block.header().difficulty.target());

    assert_accepts(&variant, &prev_block, &next_body, &next_header);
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

#[test]
fn prev_block_with_tip5_work_passes_the_variant_too() {
    let variant = variant_skipping();
    let (prev_block, next_body, next_header) =
        prev_block_carrying_claim_of(&variant, Difficulty::MINIMUM);
    assert!(prev_block.hash() <= prev_block.header().difficulty.target());

    assert_accepts(&variant, &prev_block, &next_body, &next_header);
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
    // variant's: the variant looks for the claim of its own digest.
    let (prev_block, next_body, next_header) =
        prev_block_carrying_claim_of(&skipping(), Difficulty::MINIMUM);
    assert_rejects(
        &variant,
        &prev_block,
        &next_body,
        &next_header,
        BlockValidationRule::AppendixMissingClaim.error_id(),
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
/// guesser reward; its pool is its PoW field's, zero.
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
/// fixture chain built with several seeds, and on a previous block at a
/// lustration reset, the branch of the lustration rules that the other
/// fixtures do not take.
#[test]
fn the_variant_agrees_with_its_shadow_on_more_fixture_chains() {
    for seed in 0..4 {
        let (prev_block, next_body, next_header) =
            variant_prev_block_under(seed, &epochs(), |_, header| header);
        assert_variant_accepts(&prev_block, &next_body, &next_header);
    }

    let resetting_epochs = EpochTable::new(&[Epoch {
        resets_lustration_status: bfe!(1),
        ..activation_epoch()
    }]);
    let (prev_block, next_body, next_header) =
        variant_prev_block_under(0, &resetting_epochs, |body, mut header| {
            header.pow.set_lustration_status(LustrationStatus {
                counter: lustration_counter_initial(),
                max_lustrating_aocl_leaf_index: body.max_aocl_leaf_index(),
            });
            header
        });
    assert_variant_accepts_with_epochs(&prev_block, &next_body, &next_header, &resetting_epochs);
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
    "0de868c92babd2a23e844851d05c04d802f9ede930ea28709f5ba01ddc0ebadcec460b3c9758a53a"
);
