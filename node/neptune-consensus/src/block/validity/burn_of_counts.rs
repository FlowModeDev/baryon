//! Added by the Baryon project, 2026: the burn of the Baryon
//! emission, from the public counts of a block's transaction
//! (docs/design/emission.md, 2.1 and 4.3), for the Baryon variant of
//! [`PredecessorIsValid`](super::predecessor_is_valid::PredecessorIsValid).

use tasm_lib::arithmetic::u128::safe_mul::SafeMul as U128SafeMul;
use tasm_lib::prelude::BasicSnippet;
use tasm_lib::prelude::DataType;
use tasm_lib::prelude::Library;
use tasm_lib::triton_vm::prelude::*;

use crate::block::block_validation_error::BlockValidationRule;
use crate::block::emission;
use crate::type_scripts::native_currency_amount::NativeCurrencyAmount;

/// The burn `beta * max(0, w - A0)` of a block whose transaction has these
/// numbers of inputs and outputs and this encoded size of its announcements,
/// where `w = 50 * inputs + 5 * outputs + size`, as
/// [`emission::block_burn`] computes it from the transaction's kernel. None
/// when `counts_burn` is 0: a genesis block has no guesser reward, and burns
/// nothing.
///
/// ```text
/// BEFORE: _ num_inputs num_outputs announcements_size counts_burn
/// AFTER:  _ [burn: u128]
/// ```
///
/// Crashes with error `BurnNotCovered` unless each count, and the weight, is a
/// u32: the weight is computed in the field, where larger counts could wrap
/// around to a small weight. A block that fails this is far above every size
/// limit (docs/design/emission.md, 3.3 item 5), which the native rules check as
/// well. `counts_burn` must be 0 or 1.
#[derive(Debug, Copy, Clone)]
pub(super) struct BurnOfCounts;

impl BasicSnippet for BurnOfCounts {
    fn parameters(&self) -> Vec<(DataType, String)> {
        vec![
            (DataType::U32, "num_inputs".to_string()),
            (DataType::U32, "num_outputs".to_string()),
            (DataType::U32, "announcements_size".to_string()),
            (DataType::Bool, "counts_burn".to_string()),
        ]
    }

    fn return_values(&self) -> Vec<(DataType, String)> {
        vec![(DataType::U128, "burn".to_string())]
    }

    fn entrypoint(&self) -> String {
        "neptune_consensus_block_burn_of_counts".to_string()
    }

    fn code(&self, library: &mut Library) -> Vec<LabelledInstruction> {
        let u128_safe_mul = library.import(Box::new(U128SafeMul));

        // Crashes unless the top of the stack is a u32.
        // BEFORE: _ value
        // AFTER:  _ value
        let is_u32 = triton_asm!(
            dup 0 split pop 1 push 0 eq
            assert error_id {BlockValidationRule::BurnNotCovered.error_id()}
        );

        // The burn per word of weight, such that the stack holds it as
        // `[beta]`.
        let push_beta = NativeCurrencyAmount::from_nau(emission::BURN_NAU_PER_WORD)
            .encode()
            .into_iter()
            .rev()
            .flat_map(|limb| triton_asm!(push { limb }))
            .collect::<Vec<_>>();
        let free_words = emission::BURN_FREE_WORDS;
        let minus_free_words = -i64::try_from(free_words).unwrap();

        triton_asm!(
            // BEFORE: _ num_inputs num_outputs announcements_size counts_burn
            // AFTER:  _ [burn]
            {self.entrypoint()}:
                place 3
                // _ counts_burn num_inputs num_outputs announcements_size

                {&is_u32}
                pick 1 {&is_u32}
                push {emission::BURN_WORDS_PER_OUTPUT} mul add
                // _ counts_burn num_inputs (5 * num_outputs + announcements_size)

                pick 1 {&is_u32}
                push {emission::BURN_WORDS_PER_INPUT} mul add
                // _ counts_burn weight

                {&is_u32}
                dup 0 push {free_words} lt
                // _ counts_burn weight (A0 < weight)

                pick 1 addi {minus_free_words} mul
                // _ counts_burn max(0, weight - A0)

                mul
                // _ burned_words

                push 0 push 0 push 0 pick 3
                {&push_beta}
                call {u128_safe_mul}
                // _ [burn]

                return
        )
    }
}

#[cfg(test)]
#[cfg_attr(coverage_nightly, coverage(off))]
mod tests {
    use rand::rngs::StdRng;
    use rand::RngExt;
    use rand::SeedableRng;
    use tasm_lib::pop_encodable;
    use tasm_lib::push_encodable;
    use tasm_lib::snippet_bencher::BenchmarkCase;
    use tasm_lib::test_helpers::test_assertion_failure;
    use tasm_lib::test_helpers::test_rust_equivalence_given_execution_state;
    use tasm_lib::traits::closure::Closure;
    use tasm_lib::traits::closure::ShadowedClosure;
    use tasm_lib::traits::rust_shadow::RustShadow;
    use tasm_lib::traits::rust_shadow::RustShadowError;
    use tasm_lib::InitVmState;

    use super::*;
    use crate::block::block_body::BlockBody;
    use crate::transaction::announcement::Announcement;
    use crate::transaction::transaction_kernel::TransactionKernelModifier;

    type Counts = (BFieldElement, BFieldElement, BFieldElement, BFieldElement);

    impl Closure for BurnOfCounts {
        /// The counts, then `counts_burn`, which is on top of the stack.
        type Args = Counts;

        fn rust_shadow(&self, stack: &mut Vec<BFieldElement>) -> Result<(), RustShadowError> {
            let (num_inputs, num_outputs, announcements_size, counts_burn) =
                pop_encodable::<Self::Args>(stack)?;
            let not_covered =
                || RustShadowError::AssertionError(BlockValidationRule::BurnNotCovered.error_id());
            let as_u32 =
                |word: BFieldElement| u32::try_from(word.value()).map_err(|_| not_covered());
            let weight = u64::from(as_u32(num_inputs)?) * emission::BURN_WORDS_PER_INPUT
                + u64::from(as_u32(num_outputs)?) * emission::BURN_WORDS_PER_OUTPUT
                + u64::from(as_u32(announcements_size)?);
            let weight = u32::try_from(weight).map_err(|_| not_covered())?;
            let burned_words =
                u64::from(weight).saturating_sub(emission::BURN_FREE_WORDS) * counts_burn.value();
            let burn =
                u128::from(burned_words) * u128::try_from(emission::BURN_NAU_PER_WORD).unwrap();
            push_encodable(stack, &burn);

            Ok(())
        }

        /// Counts whose weight is a u32.
        fn pseudorandom_args(&self, seed: [u8; 32], _: Option<BenchmarkCase>) -> Self::Args {
            let mut rng = StdRng::from_seed(seed);
            (
                bfe!(rng.random_range(0..1_u64 << 25)),
                bfe!(rng.random_range(0..1_u64 << 28)),
                bfe!(rng.random_range(0..1_u64 << 30)),
                bfe!(u64::from(rng.random_bool(0.5))),
            )
        }

        /// The edges of the free weight, the largest weights that are u32s,
        /// and a genesis block's.
        fn corner_case_args(&self) -> Vec<Self::Args> {
            let a0 = emission::BURN_FREE_WORDS;
            let max = u64::from(u32::MAX);
            let largest_inputs = max / emission::BURN_WORDS_PER_INPUT;
            let largest_outputs = max / emission::BURN_WORDS_PER_OUTPUT;
            let mut args = vec![];
            for counts_burn in [0, 1] {
                for (inputs, outputs, size) in [
                    (0, 0, 0),
                    (0, 0, a0),
                    (0, 0, a0 + 1),
                    (20, 4, a0 - 1020),
                    (20, 4, a0 - 1019),
                    (2, 2, 3_000),
                    (0, 0, max),
                    (largest_inputs, 0, 0),
                    (0, largest_outputs, 0),
                    (largest_inputs, 0, max % emission::BURN_WORDS_PER_INPUT),
                ] {
                    args.push((bfe!(inputs), bfe!(outputs), bfe!(size), bfe!(counts_burn)));
                }
            }
            args
        }
    }

    /// The burn that the snippet computes from these counts.
    fn burn_in_the_vm(counts: Counts) -> u128 {
        let stack = BurnOfCounts.set_up_test_stack(counts);
        let final_state = test_rust_equivalence_given_execution_state(
            &ShadowedClosure::new(BurnOfCounts),
            InitVmState::with_stack(stack),
        );
        let mut final_stack = final_state.op_stack.stack.clone();
        pop_encodable::<u128>(&mut final_stack).unwrap()
    }

    fn counts(inputs: u64, outputs: u64, size: u64, counts_burn: bool) -> Counts {
        (
            bfe!(inputs),
            bfe!(outputs),
            bfe!(size),
            bfe!(u64::from(counts_burn)),
        )
    }

    #[test]
    fn rust_shadow_agrees_with_tasm() {
        ShadowedClosure::new(BurnOfCounts).test();
    }

    /// The burn of random kernels, as the native rules compute it, and none
    /// for a genesis block. Each kernel gets one more announcement of a random
    /// size, so that most of them weigh more than the free weight.
    #[test]
    fn agrees_with_the_native_burn_on_random_kernels() {
        let mut rng = StdRng::seed_from_u64(0);
        let mut num_burning = 0;
        for _ in 0..40 {
            let kernel = rng.random::<BlockBody>().transaction_kernel;
            let message = vec![bfe!(7); rng.random_range(0..3_000)];
            let announcements = [
                kernel.announcements.clone(),
                vec![Announcement::new(message)],
            ]
            .concat();
            let kernel = TransactionKernelModifier::default()
                .announcements(announcements)
                .modify(kernel);
            let (inputs, outputs, size) = (
                kernel.inputs.len() as u64,
                kernel.outputs.len() as u64,
                kernel.announcements.encode().len() as u64,
            );
            let native = emission::block_burn(&kernel).unwrap();
            let burn = burn_in_the_vm(counts(inputs, outputs, size, true));
            assert_eq!(native.to_nau(), i128::try_from(burn).unwrap());
            assert_eq!(0, burn_in_the_vm(counts(inputs, outputs, size, false)));
            num_burning += usize::from(burn > 0);
        }
        println!("kernels with a burn: {num_burning} of 40");
        assert!(num_burning >= 20, "{num_burning}");
    }

    #[test]
    fn the_free_weight_burns_nothing_and_each_word_above_it_burns_beta() {
        let a0 = emission::BURN_FREE_WORDS;
        let beta = u128::try_from(emission::BURN_NAU_PER_WORD).unwrap();
        assert_eq!(0, burn_in_the_vm(counts(0, 0, a0, true)));
        assert_eq!(beta, burn_in_the_vm(counts(0, 0, a0 + 1, true)));
        assert_eq!(beta, burn_in_the_vm(counts(20, 5, a0 - 1024, true)));
        assert_eq!(0, burn_in_the_vm(counts(20, 4, a0 - 1020, true)));
        assert_eq!(1_000 * beta, burn_in_the_vm(counts(0, 0, a0 + 1_000, true)));
    }

    /// Each count must be a u32 and so must the weight, so that the weight
    /// cannot wrap around the field to a small one: the snippet crashes, for
    /// a genesis block too.
    #[test]
    fn counts_or_weights_beyond_a_u32_crash() {
        let p = BFieldElement::P;
        let max = u64::from(u32::MAX);
        let wrapping_inputs = p.div_ceil(emission::BURN_WORDS_PER_INPUT);
        let wrapping_outputs = p.div_ceil(emission::BURN_WORDS_PER_OUTPUT);
        assert!(
            (bfe!(wrapping_inputs) * bfe!(emission::BURN_WORDS_PER_INPUT)).value()
                < emission::BURN_WORDS_PER_INPUT
        );
        assert!(
            (bfe!(wrapping_outputs) * bfe!(emission::BURN_WORDS_PER_OUTPUT)).value()
                < emission::BURN_WORDS_PER_OUTPUT
        );
        for counts_burn in [true, false] {
            for (inputs, outputs, size) in [
                (1 << 32, 0, 0),
                (0, 1 << 32, 0),
                (0, 0, 1 << 32),
                (wrapping_inputs, 0, 0),
                (0, wrapping_outputs, 0),
                (p - 1, 0, 0),
                (max, 0, 0),
                (0, max, 0),
                (max / emission::BURN_WORDS_PER_INPUT + 1, 0, 0),
                (0, max / emission::BURN_WORDS_PER_OUTPUT + 1, 0),
                (1, 1, max),
            ] {
                let stack =
                    BurnOfCounts.set_up_test_stack(counts(inputs, outputs, size, counts_burn));
                test_assertion_failure(
                    &ShadowedClosure::new(BurnOfCounts),
                    InitVmState::with_stack(stack),
                    &[BlockValidationRule::BurnNotCovered.error_id()],
                );
            }
        }
    }
}
