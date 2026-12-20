//! provides flexible APIs for creating and sending neptune transactions.

// Modified by the Baryon project, 2026: a fee that does not pay
// the burn is refused before proving, for a chained link too
// (docs/design/emission.md, 2.4); a payment without a fee pays the least fee
// that covers the burn of its weight (public test network, default fee); its
// test pays without accepting lustrations, which the Baryon networks do not
// have (docs/design/emission.md, 5.3).
//!
//! [TransactionInitiator] wraps the [builder](super::builder) API.
//!
//! The builder API is a bit more verbose but is also easy to use.
//!
//! This API is callable by rust users of this crate as well as the RPC server.
//!
//! The intent is to present the same (or similar) API for both rust usage and
//! RPC usage when creating transactions.
//!
//! see [tx_initiation](super) for other APIs.

use std::sync::Arc;

use itertools::Itertools;
use neptune_consensus::block::emission;
use neptune_consensus::block::pow::LustrationStatus;
use neptune_consensus::chaintx::link_tx::LinkTx;
use neptune_consensus::consensus_rule_set::ConsensusRuleSet;
use neptune_consensus::proof_abstractions::tasm::program::TritonVmProofJobOptions;
use neptune_consensus::proof_abstractions::triton_vm_job_queue::vm_job_queue;
use neptune_consensus::transaction::announcement::Announcement;
use neptune_consensus::transaction::lock_script::LockScript;
use neptune_consensus::transaction::transaction_proof::TransactionProofType;
use neptune_consensus::transaction::transparent_input::TransparentInput;
use neptune_consensus::transaction::utxo::Utxo;
use neptune_consensus::transaction::Transaction;
use neptune_consensus::transaction::TransactionProof;
use neptune_consensus::type_scripts::native_currency_amount::NativeCurrencyAmount;
use neptune_mempool::transaction_kernel_id::TransactionKernelId;
use neptune_primitives::timestamp::Timestamp;
use neptune_wallet::chained_transaction_details::ChainedTransactionDetails;
use neptune_wallet::chained_transaction_details::ThruputInput;
use neptune_wallet::change_policy::ChangePolicy;
use neptune_wallet::transaction_details::TransactionDetails;
use neptune_wallet::transaction_output::TxOutput;
use neptune_wallet::transaction_output::TxOutputList;
use neptune_wallet::unlocked_utxo::TxInputs;
use num_traits::CheckedAdd;
use num_traits::CheckedSub;
use num_traits::Zero;
use tasm_lib::prelude::Digest;
use tasm_lib::twenty_first::math::bfield_codec::BFieldCodec;
use tracing::trace;

use super::error;
use crate::api::tx_initiation::builder::input_selector::InputSelectionPolicy;
use crate::api::tx_initiation::builder::input_selector::InputSelector;
use crate::api::tx_initiation::builder::transaction_builder::TransactionBuilder;
use crate::api::tx_initiation::builder::transaction_details_builder::TransactionDetailsBuilder;
use crate::api::tx_initiation::builder::transaction_proof_builder::TransactionProofBuilder;
use crate::api::tx_initiation::builder::triton_vm_proof_job_options_builder::TritonVmProofJobOptionsBuilder;
use crate::api::tx_initiation::builder::tx_artifacts_builder::TxCreationArtifactsBuilder;
use crate::api::tx_initiation::builder::tx_output_list_builder::OutputFormat;
use crate::api::tx_initiation::builder::tx_output_list_builder::TxOutputListBuilder;
use crate::api::tx_initiation::error::CreateTxError;
use crate::application::loops::main_loop::proof_upgrader::CastJob;
use crate::application::loops::main_loop::proof_upgrader::ChainJob;
use crate::application::loops::main_loop::proof_upgrader::FixJob;
use crate::application::loops::main_loop::proof_upgrader::ForgeJob;
use crate::application::loops::main_loop::proof_upgrader::UpdateLinkJob;
use crate::application::loops::main_loop::proof_upgrader::SEARCH_DEPTH_FOR_BLOCKS_FOR_MS_UPDATE;
use crate::state::transaction::chained_tx_artifacts::ChainedTxArtifacts;
use crate::state::transaction::link_tx_artifacts::LinkTxArtifacts;
use crate::state::transaction::tx_creation_artifacts::TxCreationArtifacts;
use crate::state::wallet::input_candidate::InputCandidate;
use crate::state::StateLock;
use crate::GlobalStateLock;

/// provides an API for building and sending neptune transactions.
#[derive(Debug)]
pub struct TransactionInitiator {
    pub(super) global_state_lock: GlobalStateLock,
}

impl From<GlobalStateLock> for TransactionInitiator {
    fn from(global_state_lock: GlobalStateLock) -> Self {
        Self { global_state_lock }
    }
}

/// A mempool transaction a chained transaction spends an unconfirmed output of.
///
/// A standard predecessor must be cast into the chain pipeline before it can
/// be chained onto; a link predecessor is chained onto directly.
enum ChainPredecessor {
    Standard(Box<Transaction>),
    Link(Box<LinkTx>),
}

impl TransactionInitiator {
    /// Return all spendable inputs in the wallet.
    pub async fn input_candidates(&self, timestamp: Timestamp) -> Vec<InputCandidate> {
        let state = self.global_state_lock.lock_guard().await;
        let current_height = state.chain.tip().header().height;
        let validator = state.utxo_validator();
        let wallet_status = state.wallet_state.get_wallet_status(&validator).await;
        let spendable_inputs = wallet_status.spendable_inputs(timestamp);
        spendable_inputs
            .into_iter()
            .map(|synced_utxo| InputCandidate::from_synced_utxo(synced_utxo, current_height))
            .collect()
    }

    /// Get enough inputs to cover spend_amount.
    ///
    /// Enfoce selection policy.
    ///
    /// see [InputSelectionPolicy] for a description of available policies.
    ///
    /// see [InputSelector] for details.
    pub async fn select_inputs(
        &self,
        policy: InputSelectionPolicy,
        spend_amount: NativeCurrencyAmount,
        timestamp: Timestamp,
        lustration_threshold: Option<u64>,
    ) -> Result<Vec<InputCandidate>, error::CreateTxError> {
        InputSelector::new(lustration_threshold)
            .input_candidates(self.input_candidates(timestamp).await)
            .policy(policy)
            .spend_amount(spend_amount)
            .build()
    }

    /// generate a list of outputs from a list of [OutputFormat].
    ///
    /// note that the outputs can be expressed in tuple format, so long
    /// as there exists a suitable From adapter on `OutputFormat`.
    ///
    /// Each output may use either `OnChain` or `OffChain` notifications.
    ///
    /// See [TxOutputListBuilder] for details.
    pub async fn generate_tx_outputs(
        &self,
        outputs: impl IntoIterator<Item = impl Into<OutputFormat>>,
    ) -> TxOutputList {
        TxOutputListBuilder::new()
            .outputs(outputs)
            .build(&self.global_state_lock.clone().into())
            .await
    }

    /// generates [TransactionDetails] from inputs and outputs
    ///
    /// see [TransactionDetailsBuilder] for details.
    pub async fn generate_tx_details(
        &mut self,
        inputs: TxInputs,
        outputs: TxOutputList,
        change_policy: ChangePolicy,
        fee: NativeCurrencyAmount,
        timestamp: Timestamp,
    ) -> Result<TransactionDetails, error::CreateTxError> {
        TransactionDetailsBuilder::new()
            .timestamp(timestamp)
            .inputs(inputs)
            .outputs(outputs)
            .fee(fee)
            .change_policy(change_policy)
            .build(&mut self.global_state_lock.clone().into())
            .await
    }

    /// generates a witness proof from [TransactionDetails]
    ///
    /// a witness proof is sufficient for initiating a transaction
    /// although it will not actually be broadcast to peer until
    /// neptune-core can upgrade it to a `ProofCollection`.
    ///
    /// this function should return immediately.
    ///
    /// see [builder::transaction_proof_builder](super::builder::transaction_proof_builder) for details.
    pub fn generate_witness_proof(&self, tx_details: Arc<TransactionDetails>) -> TransactionProof {
        let primitive_witness = tx_details.primitive_witness();
        TransactionProof::Witness(primitive_witness)
    }

    /// assembles transaction details and a proof into a transaction.
    ///
    /// note: normally assemble_transaction_artifacts() should be preferred
    /// because its output can be directly used as input for
    /// record_and_broadcast_transaction().
    ///
    /// see [TransactionBuilder] for details.
    pub fn assemble_transaction(
        &self,
        transaction_details: &TransactionDetails,
        transaction_proof: TransactionProof,
    ) -> Result<Transaction, error::CreateTxError> {
        TransactionBuilder::new()
            .transaction_details(transaction_details)
            .transaction_proof(transaction_proof)
            .build()
    }

    /// assembles transaction details and a proof into transaction artifacts.
    ///
    /// see [TransactionBuilder] for details.
    pub fn assemble_transaction_artifacts(
        &self,
        transaction_details: TransactionDetails,
        transaction_proof: TransactionProof,
    ) -> Result<TxCreationArtifacts, error::CreateTxError> {
        let transaction = TransactionBuilder::new()
            .transaction_details(&transaction_details)
            .transaction_proof(transaction_proof)
            .build()?;

        TxCreationArtifactsBuilder::new()
            .transaction(transaction)
            .transaction_details(transaction_details)
            .build()
    }

    /// records a transaction into the wallet, mempool, and begins
    /// preparing to broadcast to peers.
    ///
    /// This is the core API that needs to be called in order for a neptune-core
    /// node to send a transaction.
    ///
    /// Note that in a typical scenario, the transaction will not be broadcast
    /// or confirmed into a block right away. The proof must be upgraded first.
    ///
    /// Those with a powerful machine have the option to upgrade the proof
    /// themself before calling this method, in which case the transaction will
    /// be broadcast and available for confirmation right away.
    ///
    /// see [Transaction Initiation Sequence](super#transaction-initiation-sequence)
    pub async fn record_and_broadcast_transaction(
        &mut self,
        tx: &TxCreationArtifacts,
    ) -> Result<(), error::SendError> {
        // may have been checked before, but just in case.
        self.worker().check_rate_limit().await?;

        // note: acquires write-lock.
        // note: tx is validated internally.
        self.global_state_lock.record_own_transaction(tx).await?;

        // note: cheap arc clone of tx.
        self.worker()
            .broadcast_transaction(tx.transaction.clone())
            .await?;

        tracing::info!(
            "transaction accepted for sending!  recorded tx and initiated broadcast sequence:\n{}",
            tx.details
        );

        Ok(())
    }

    /// returns the type of proof that the queried transaction (in mempool)
    /// presently has.
    ///
    /// returns an error if the transaction is not in the mempool.
    pub async fn proof_type(
        &self,
        txid: TransactionKernelId,
    ) -> Result<TransactionProofType, error::UpgradeProofError> {
        self.global_state_lock
            .lock_guard()
            .await
            .mempool()
            .get(txid)
            .map(|tx| (&tx.proof).into())
            .ok_or(error::UpgradeProofError::TxNotInMempool)
    }

    fn worker(&self) -> super::private::TransactionInitiatorPrivate {
        super::private::TransactionInitiatorPrivate::new(self.global_state_lock.clone())
    }

    /// Build and broadcast a regular transaction.
    ///
    /// Baryon: with no `fee`, the node pays the least fee that covers the
    /// burn of the transaction's weight, on the Baryon networks only; on other
    /// networks a fee is required (public test network, default fee).
    pub async fn send(
        &mut self,
        outputs: impl IntoIterator<Item = impl Into<OutputFormat>>,
        change_policy: ChangePolicy,
        fee: Option<NativeCurrencyAmount>,
        timestamp: Timestamp,
        accept_lustrations: bool,
    ) -> Result<TxCreationArtifacts, error::SendError> {
        let transparent = false;
        self.send_inner(
            outputs,
            change_policy,
            fee,
            timestamp,
            transparent,
            accept_lustrations,
        )
        .await
    }

    /// Build and broadcast a *transparent* transaction.
    ///
    /// While transactions are private by default, an initiator can opt to make
    /// it transparent. In this case, the transaction contains an announcement
    /// containing the consumed and produced UTXOs along with the commitment
    /// randomness.
    ///
    /// Baryon: the fee stays required, since the transparency announcement is
    /// not covered by the bound of the default fee.
    pub async fn send_transparent(
        &mut self,
        outputs: impl IntoIterator<Item = impl Into<OutputFormat>>,
        change_policy: ChangePolicy,
        fee: NativeCurrencyAmount,
        timestamp: Timestamp,
    ) -> Result<TxCreationArtifacts, error::SendError> {
        // Lustrations are always accepted on transparent transactions, since
        // all inputs are public anyway.
        let accept_lustrations = true;
        self.send_inner(
            outputs,
            change_policy,
            Some(fee),
            timestamp,
            true,
            accept_lustrations,
        )
        .await
    }

    /// Verify, between the proving steps of a chained send, that proving on
    /// is still worthwhile: every predecessor must still sit in the mempool.
    ///
    /// A vanished predecessor is unrecoverable -- mined away, double-spent,
    /// or replaced, the thruput it resolves can never confirm. A moved tip,
    /// by contrast, is no reason to stop: every kernel in the chain still
    /// agrees on the old mutator set, and the result is one `Update`-class
    /// proof away from the new tip.
    ///
    /// Proof construction can take a long time, so the world may well move
    /// while a step runs; checking costs one read lock.
    async fn chained_send_still_viable(
        &self,
        predecessor_txids: &[TransactionKernelId],
    ) -> Result<(), error::SendError> {
        let state = self.global_state_lock.lock_guard().await;
        if let Some(gone) = predecessor_txids
            .iter()
            .find(|txid| !state.mempool().contains(**txid))
        {
            return Err(error::SendError::Chained(format!(
                "predecessor transaction {gone} left the mempool while proving"
            )));
        }

        Ok(())
    }

    /// Build and broadcast a chained transaction, paying with unconfirmed
    /// funds: UTXOs created by transactions that sit in the mempool but are
    /// not yet confirmed by any block.
    ///
    /// Internally this runs the chain pipeline on this node alone: the
    /// unconfirmed UTXOs become thruputs of a forged link transaction, the
    /// predecessor transactions are cast into the pipeline and chained on --
    /// cut-through cancelling each thruput against the predecessor output it
    /// spends -- and the resolved link is fixed into an ordinary
    /// `SingleProof`-backed transaction. Only that final transaction is
    /// recorded and broadcast; no link transaction leaves the node.
    pub async fn send_chained(
        &mut self,
        outputs: impl IntoIterator<Item = impl Into<OutputFormat>>,
        change_policy: ChangePolicy,
        fee: NativeCurrencyAmount,
        timestamp: Timestamp,
    ) -> Result<ChainedTxArtifacts, error::SendError> {
        let (link, details, consensus_rule_set, proof_job_options, predecessor_txids) = self
            .build_chained_link(outputs, change_policy, fee, timestamp)
            .await?;
        let job_queue = vm_job_queue();

        if !link.kernel.thruputs.is_empty() {
            return Err(error::SendError::Chained(
                "chained transaction has unresolved thruputs".into(),
            ));
        }
        self.chained_send_still_viable(&predecessor_txids).await?;
        let transaction = FixJob {
            link_tx: link,
            consensus_rule_set,
        }
        .upgrade(job_queue, proof_job_options)
        .await
        .map_err(|err| error::SendError::Chained(err.to_string()))?;

        self.chained_send_still_viable(&predecessor_txids).await?;
        let tx_artifacts = ChainedTxArtifacts {
            transaction: Arc::new(transaction),
            details: Arc::new(details),
        };
        self.global_state_lock
            .record_own_chained_transaction(&tx_artifacts)
            .await?;
        self.worker()
            .broadcast_transaction(tx_artifacts.transaction.clone())
            .await?;

        Ok(tx_artifacts)
    }

    /// Like [`Self::send_chained`], but the result stays a [`LinkTx`]: the
    /// chain pipeline runs without the final `Fix`, and the chained,
    /// cut-through link transaction is inserted into the mempool and shared
    /// with peers. Whoever finalizes the chain pays for the `Fix`; unresolved
    /// thruputs are not an error here.
    pub async fn send_chained_link(
        &mut self,
        outputs: impl IntoIterator<Item = impl Into<OutputFormat>>,
        change_policy: ChangePolicy,
        fee: NativeCurrencyAmount,
        timestamp: Timestamp,
    ) -> Result<LinkTxArtifacts, error::SendError> {
        let (link, details, _consensus_rule_set, _proof_job_options, predecessor_txids) = self
            .build_chained_link(outputs, change_policy, fee, timestamp)
            .await?;

        self.chained_send_still_viable(&predecessor_txids).await?;
        let tx_artifacts = LinkTxArtifacts {
            link_tx: Arc::new(link),
            details: Arc::new(details),
        };
        self.global_state_lock
            .record_own_link_transaction(&tx_artifacts)
            .await?;
        self.worker()
            .broadcast_link_transaction(tx_artifacts.link_tx.clone())
            .await?;

        Ok(tx_artifacts)
    }

    /// The shared front of [`Self::send_chained`] and
    /// [`Self::send_chained_link`]: select unconfirmed inputs, build the link
    /// witness, forge, chain with every predecessor, and -- if blocks arrived
    /// while proving -- re-target the chained link at the current mutator
    /// set.
    async fn build_chained_link(
        &mut self,
        outputs: impl IntoIterator<Item = impl Into<OutputFormat>>,
        change_policy: ChangePolicy,
        fee: NativeCurrencyAmount,
        timestamp: Timestamp,
    ) -> Result<
        (
            LinkTx,
            ChainedTransactionDetails,
            ConsensusRuleSet,
            TritonVmProofJobOptions,
            Vec<TransactionKernelId>,
        ),
        error::SendError,
    > {
        self.private().check_proceed_with_send(Some(fee)).await?;

        let (
            link_primitive_witness,
            details,
            predecessors,
            consensus_rule_set,
            proof_job_options,
            predecessor_txids,
        ) = {
            let write_lock = self.global_state_lock.lock_guard_mut().await;
            let state_lock = StateLock::WriteGuard(write_lock);

            let tx_outputs = TxOutputListBuilder::new()
                .outputs(outputs)
                .build(&state_lock)
                .await;
            let spend_amount = tx_outputs
                .total_native_coins()
                .checked_add(&fee)
                .ok_or(CreateTxError::TotalSpendTooLarge)?;

            let StateLock::WriteGuard(mut gsm) = state_lock else {
                unreachable!()
            };
            let network = gsm.cli().network;
            let block_height = gsm.chain.tip().header().height;
            let mutator_set_accumulator = gsm.chain.tip_mutator_set_after();
            let tip_mutator_set_hash = mutator_set_accumulator.hash();

            // Select unconfirmed incoming UTXOs whose creating transaction is
            // a tip-synced, proof-backed mempool member -- on either
            // pipeline: single-proof transactions are cast into the chain,
            // link transactions are chained onto directly.
            let mut selected: Vec<(TransactionKernelId, ThruputInput)> = vec![];
            let mut selected_amount = NativeCurrencyAmount::zero();
            for (predecessor_txid, incoming_utxo) in
                gsm.wallet_state.mempool_incoming_utxos_with_txid()
            {
                if selected_amount >= spend_amount {
                    break;
                }
                if incoming_utxo.is_guesser_fee || !incoming_utxo.utxo.can_spend_at(timestamp) {
                    continue;
                }
                let predecessor_is_chainable = match gsm.mempool().get(predecessor_txid) {
                    Some(predecessor) => {
                        matches!(predecessor.proof, TransactionProof::SingleProof(_))
                            && predecessor.kernel.mutator_set_hash == tip_mutator_set_hash
                    }
                    None => gsm
                        .mempool()
                        .get_link(predecessor_txid)
                        .is_some_and(|link| {
                            link.proof.is_proof()
                                && link.kernel.kernel.mutator_set_hash == tip_mutator_set_hash
                        }),
                };
                if !predecessor_is_chainable {
                    continue;
                }
                let Some(spending_key) = gsm
                    .wallet_state
                    .find_spending_key_for_utxo(&incoming_utxo.utxo)
                else {
                    continue;
                };

                selected_amount += incoming_utxo.utxo.get_native_currency_amount();
                selected.push((
                    predecessor_txid,
                    ThruputInput {
                        incoming_utxo: incoming_utxo.clone(),
                        lock_script_and_witness: spending_key.lock_script_and_witness(),
                    },
                ));
            }
            if selected_amount < spend_amount {
                return Err(CreateTxError::InsufficientFunds {
                    requested: spend_amount,
                    available: selected_amount,
                }
                .into());
            }

            let mut tx_outputs = tx_outputs;
            let change_amount = selected_amount
                .checked_sub(&spend_amount)
                .expect("selected amount covers spend amount");
            if change_amount.is_positive() {
                let change_output = match change_policy {
                    ChangePolicy::ExactChange => {
                        return Err(CreateTxError::NotExactChange.into());
                    }
                    ChangePolicy::RecoverToNextUnusedKey { key_type, medium } => {
                        let key = gsm.wallet_state.next_unused_spending_key(key_type).await;
                        TransactionDetailsBuilder::create_change_output(
                            &gsm.wallet_state,
                            block_height,
                            change_amount,
                            key,
                            medium,
                        )
                    }
                    ChangePolicy::RecoverToProvidedKey { key, medium } => {
                        TransactionDetailsBuilder::create_change_output(
                            &gsm.wallet_state,
                            block_height,
                            change_amount,
                            (*key).clone(),
                            medium,
                        )
                    }
                    ChangePolicy::Burn => TxOutput::no_notification_as_change(
                        Utxo::new_native_currency(LockScript::burn().hash(), change_amount),
                        Digest::default(),
                        Digest::default(),
                    ),
                };
                tx_outputs.push(change_output);
            }

            let details = ChainedTransactionDetails {
                thruput_inputs: selected
                    .iter()
                    .map(|(_, thruput)| thruput.clone())
                    .collect(),
                tx_outputs,
                fee,
                timestamp,
                mutator_set_accumulator,
                network,
            };

            // The reference validation is the integrity gate: under mock proofs,
            // nothing else checks the kernel this pipeline produces.
            let link_primitive_witness = details.link_primitive_witness();
            link_primitive_witness
                .validate()
                .await
                .map_err(|err| error::SendError::Chained(err.to_string()))?;

            // Baryon: refuse, before any proving, a fee that does not pay the
            // burn of this link's own weight; the predecessors it chains with
            // pay theirs (docs/design/emission.md, 2.4).
            if network.is_baryon_family() {
                let minimum = emission::tx_min_burn_fee(&link_primitive_witness.kernel.kernel);
                if let Some(minimum) = minimum.filter(|minimum| fee < *minimum) {
                    return Err(CreateTxError::FeeBelowBurn { fee, minimum }.into());
                }
            }

            let predecessors: Vec<ChainPredecessor> = selected
                .iter()
                .map(|(txid, _)| *txid)
                .unique()
                .map(|txid| {
                    if let Some(transaction) = gsm.mempool().get(txid) {
                        ChainPredecessor::Standard(Box::new(transaction.clone()))
                    } else {
                        ChainPredecessor::Link(Box::new(
                            gsm.mempool()
                                .get_link(txid)
                                .expect("selected predecessor must be in mempool")
                                .clone(),
                        ))
                    }
                })
                .collect();

            let consensus_rule_set = ConsensusRuleSet::infer_from(network, block_height);
            let proof_job_options = gsm.cli().as_proof_job_options();

            let predecessor_txids: Vec<TransactionKernelId> =
                selected.iter().map(|(txid, _)| *txid).unique().collect();

            (
                link_primitive_witness,
                details,
                predecessors,
                consensus_rule_set,
                proof_job_options,
                predecessor_txids,
            )
        };

        // Run the chain pipeline, one upgrade job at a time, checking between
        // the (potentially long-running) steps that the chain is still worth
        // proving.
        let job_queue = vm_job_queue();
        self.chained_send_still_viable(&predecessor_txids).await?;
        let mut link = ForgeJob {
            link_primitive_witness,
            consensus_rule_set,
        }
        .upgrade(job_queue.clone(), proof_job_options.clone())
        .await
        .map_err(|err| error::SendError::Chained(err.to_string()))?;
        for predecessor in predecessors {
            self.chained_send_still_viable(&predecessor_txids).await?;
            let predecessor_link = match predecessor {
                ChainPredecessor::Link(link_tx) => *link_tx,
                ChainPredecessor::Standard(transaction) => CastJob {
                    transaction: *transaction,
                    consensus_rule_set,
                }
                .upgrade(job_queue.clone(), proof_job_options.clone())
                .await
                .map_err(|err| error::SendError::Chained(err.to_string()))?,
            };
            link = ChainJob {
                left: link,
                right: predecessor_link,
                shuffle_seed: rand::random(),
                consensus_rule_set,
            }
            .upgrade(job_queue.clone(), proof_job_options.clone())
            .await
            .map_err(|err| error::SendError::Chained(err.to_string()))?;
        }
        // If blocks arrived while proving, re-target the chain at the current
        // mutator set -- repeatedly, since blocks may keep arriving while the
        // update itself proves. The predecessors still being in the mempool
        // means the chain's inputs are still unspent, so the update must
        // succeed. Peers only accept tip-synced link transactions, so a
        // shared link must leave this loop synced.
        loop {
            let lookup = {
                let state = self.global_state_lock.lock_guard().await;
                if state.chain.tip_mutator_set_after().hash() == link.kernel.kernel.mutator_set_hash
                {
                    break;
                }
                let inputs = link
                    .kernel
                    .kernel
                    .inputs
                    .iter()
                    .map(|removal_record| removal_record.absolute_indices)
                    .collect::<Vec<_>>();
                state
                    .chain
                    .archival_state()
                    .catch_up_to_tip(
                        link.kernel.kernel.mutator_set_hash,
                        &inputs,
                        SEARCH_DEPTH_FOR_BLOCKS_FOR_MS_UPDATE,
                    )
                    .await
            };
            let Some((old_mutator_set_accumulator, catch_up)) = lookup else {
                return Err(error::SendError::Chained(
                    "could not find mutator-set path from chained link to tip".into(),
                ));
            };

            self.chained_send_still_viable(&predecessor_txids).await?;
            link = UpdateLinkJob {
                link_tx: link,
                old_mutator_set_accumulator,
                catch_up,
                consensus_rule_set,
            }
            .upgrade(job_queue.clone(), proof_job_options.clone())
            .await
            .map_err(|err| error::SendError::Chained(err.to_string()))?;
        }

        Ok((
            link,
            details,
            consensus_rule_set,
            proof_job_options,
            predecessor_txids,
        ))
    }

    /// Build a transaction and broadcast it.
    async fn send_inner(
        &mut self,
        outputs: impl IntoIterator<Item = impl Into<OutputFormat>>,
        change_policy: ChangePolicy,
        fee: Option<NativeCurrencyAmount>,
        timestamp: Timestamp,
        transparent: bool,
        accept_lustrations: bool,
    ) -> Result<TxCreationArtifacts, error::SendError> {
        tracing::info!("send: recording tx");

        let input_policy =
            InputSelectionPolicy::default().set_lustration_acceptance(accept_lustrations);
        let tx_creation_artifacts = self
            .construct_transaction_mutable_state(
                outputs,
                change_policy,
                fee,
                timestamp,
                transparent,
                input_policy,
            )
            .await?;

        if tx_creation_artifacts.details.contains_lustrations() && !accept_lustrations {
            return Err(error::SendError::Tx(
                error::CreateTxError::RequiresLustration,
            ));
        }

        self.record_and_broadcast_transaction(&tx_creation_artifacts)
            .await?;

        tracing::info!("send: all done!");

        Ok(tx_creation_artifacts)
    }

    /// Private, inner function for building a transaction. Should not be
    /// exposed since it relies on very domain-specific knowledge about locks
    /// and the mutation of global state, and since it may panic if used
    /// incorrectly.
    ///
    /// This function *must* hold the same lock in order to avoid race
    /// conditions during the construction of a transaction.
    ///
    /// Baryon: with no `fee`, the fee is the default fee of
    /// [`select_inputs_with_default_fee`], on the Baryon networks and for
    /// transactions that are not transparent only.
    ///
    /// # Panics
    /// - If a lock type imcompatible with the selected [`ChangePolicy`] is
    ///   used.
    async fn construct_transaction_inner<'a>(
        mut state_lock: StateLock<'a>,
        outputs: impl IntoIterator<Item = impl Into<OutputFormat>>,
        change_policy: ChangePolicy,
        fee: Option<NativeCurrencyAmount>,
        timestamp: Timestamp,
        transparent: bool,
        input_selection_policy: InputSelectionPolicy,
    ) -> Result<TxCreationArtifacts, error::SendError> {
        assert!(
            !change_policy.requires_state_mutation()
            || !matches!(state_lock, StateLock::ReadGuard(_)),
            "If change policy requires state mutation, then a read lock does not work for this function.");
        let tx_outputs = TxOutputListBuilder::new()
            .outputs(outputs)
            .build(&state_lock)
            .await;

        let current_height = state_lock.gs().chain.tip().header().height;
        let validator = state_lock.gs().utxo_validator();
        let lustration_threshold = state_lock.gs().chain.lustration_threshold();
        let wallet_status = state_lock
            .gs()
            .wallet_state
            .get_wallet_status(&validator)
            .await;
        let spendable_inputs = wallet_status.spendable_inputs(timestamp);
        let input_candidates: Vec<InputCandidate> = spendable_inputs
            .into_iter()
            .map(|synced_utxo| InputCandidate::from_synced_utxo(synced_utxo, current_height))
            .collect();

        // select inputs
        let (selected_inputs, fee) = {
            let select_inputs = |spend_amount: NativeCurrencyAmount| {
                trace!("spend_amount: {spend_amount}");
                InputSelector::new(lustration_threshold)
                    .input_candidates(input_candidates.clone())
                    .policy(input_selection_policy)
                    .spend_amount(spend_amount)
                    .build()
            };
            match fee {
                Some(fee) => (select_inputs(tx_outputs.total_native_coins() + fee)?, fee),

                // Baryon: the default fee (public test network, default fee).
                // A transparent transaction's extra announcement is not
                // covered by its bound, and other networks keep their rules.
                None => {
                    let network = state_lock.cli().network;
                    if transparent || !network.is_baryon_family() {
                        return Err(error::CreateTxError::FeeRequired.into());
                    }
                    let lustration_status = state_lock.gs().chain.lustration_status();
                    select_inputs_with_default_fee(
                        tx_outputs.total_native_coins(),
                        tx_outputs.len(),
                        lustration_status,
                        select_inputs,
                    )?
                }
            }
        };
        trace!("selected {} inputs for transaction.", selected_inputs.len());

        let unlocked_inputs = state_lock.gs().unlock_inputs(selected_inputs).await;

        // generate tx details (may add change output). Mutates wallet state
        // depending on the chosen change policy.
        let tx_details = TransactionDetailsBuilder::new()
            .timestamp(timestamp)
            .inputs(unlocked_inputs)
            .outputs(tx_outputs)
            .fee(fee)
            .change_policy(change_policy)
            .transparent(transparent)
            .build(&mut state_lock)
            .await?;

        let block_height = state_lock.gs().chain.tip().header().height;
        let network = state_lock.cli().network;
        let proof_job_options = state_lock.cli().as_proof_job_options();

        // Release lock ASAP
        drop(state_lock);

        // Baryon: refuse, before any proving, a fee that does not pay the
        // burn of the transaction's weight (docs/design/emission.md, 2.4).
        if network.is_baryon_family() {
            let kernel = tx_details.primitive_witness().kernel;
            let minimum = emission::tx_min_burn_fee(&kernel);
            if let Some(minimum) = minimum.filter(|minimum| fee < *minimum) {
                return Err(error::CreateTxError::FeeBelowBurn { fee, minimum }.into());
            }
        }

        let consensus_rule_set = ConsensusRuleSet::infer_from(network, block_height);

        // The target proof-type is set to the lowest possible value here,
        // since we don't want the client (CLI or dashboard) to hang while
        // producing proofs. Instead, we let (a task started by) main loop
        // handle the proving.
        let target_proof_type = TransactionProofType::PrimitiveWitness;
        tracing::info!("send: creating primitive witness for:\n{}", tx_details);

        // use cli options for building proof, but override proof-type
        let options = TritonVmProofJobOptionsBuilder::new()
            .template(&proof_job_options)
            .proof_type(target_proof_type)
            .build();

        // generate proof
        let proof = TransactionProofBuilder::new()
            .consensus_rule_set(consensus_rule_set)
            .transaction_details(&tx_details)
            .job_queue(vm_job_queue())
            .proof_job_options(options)
            .build()
            .await?;

        // create transaction
        let transaction = TransactionBuilder::new()
            .transaction_details(&tx_details)
            .transaction_proof(proof)
            .build()?;

        // assemble transaction artifacts
        let tx_creation_artifacts = TxCreationArtifactsBuilder::new()
            .transaction_details(tx_details)
            .transaction(transaction)
            .build()?;

        Ok(tx_creation_artifacts)
    }

    /// Build a transaction without broadcasting it or inserting it into the
    /// mempool.
    ///
    /// This function does not mutate the global state, so it only needs a read
    /// lock. This function should *only* be used if you know that the
    /// transaction initialization is guaranteed to not mutate the global state.
    ///
    /// # Panics
    /// - If the selected [`ChangePolicy`] requires mutation of the global
    ///   state.
    pub(crate) async fn construct_transaction_immutable_state(
        &self,
        outputs: impl IntoIterator<Item = impl Into<OutputFormat>>,
        change_policy: ChangePolicy,
        fee: Option<NativeCurrencyAmount>,
        timestamp: Timestamp,
        transparent: bool,
        input_selection_policy: InputSelectionPolicy,
    ) -> Result<TxCreationArtifacts, error::SendError> {
        self.private().check_proceed_with_send(fee).await?;

        tracing::debug!("tx send initiated.");

        // Hold read lock across entire transaction construction to avoid race
        // conditions from e.g. a new block being set as tip.
        // generate outputs
        let read_lock = self.global_state_lock.lock_guard().await;
        let read_lock = StateLock::ReadGuard(read_lock);

        Self::construct_transaction_inner(
            read_lock,
            outputs,
            change_policy,
            fee,
            timestamp,
            transparent,
            input_selection_policy,
        )
        .await
    }

    /// Build a transaction without broadcasting it or inserting it into the
    /// mempool.
    ///
    /// This function grabs a write lock on the global state and may thus mutate
    /// the global state.
    pub(crate) async fn construct_transaction_mutable_state(
        &mut self,
        outputs: impl IntoIterator<Item = impl Into<OutputFormat>>,
        change_policy: ChangePolicy,
        fee: Option<NativeCurrencyAmount>,
        timestamp: Timestamp,
        transparent: bool,
        input_selection_policy: InputSelectionPolicy,
    ) -> Result<TxCreationArtifacts, error::SendError> {
        self.private().check_proceed_with_send(fee).await?;

        tracing::debug!("tx send initiated.");

        // Hold read lock across entire transaction construction to avoid race
        // conditions from e.g. a new block being set as tip.
        // generate outputs
        let write_lock = self.global_state_lock.lock_guard_mut().await;
        let write_lock = StateLock::WriteGuard(write_lock);

        Self::construct_transaction_inner(
            write_lock,
            outputs,
            change_policy,
            fee,
            timestamp,
            transparent,
            input_selection_policy,
        )
        .await
    }

    fn private(&self) -> super::private::TransactionInitiatorPrivate {
        super::private::TransactionInitiatorPrivate::new(self.global_state_lock.clone())
    }
}

/// Baryon: the most rounds of input selection that the default fee makes
/// (public test network, default fee).
const DEFAULT_FEE_SELECTION_ROUNDS: usize = 3;

/// Baryon: the default fee of a payment with these numbers of inputs and of
/// outputs, its change output not counted, whose inputs' lustration
/// announcements add `lustration_words` to the encoded announcements
/// (public test network, default fee).
///
/// It is the least fee, as [`emission::tx_min_burn_fee`] gives it, of such a
/// transaction with one more output for change, an on-chain notification of
/// [`emission::NOTIFICATION_WORDS_BOUND`] words for each output, and the
/// length word of the list of announcements. A transaction with no change
/// output or with off-chain notifications weighs less, so this fee pays its
/// burn too. `None` if the weight or the fee overflows.
fn default_fee(
    inputs: usize,
    outputs: usize,
    lustration_words: usize,
) -> Option<NativeCurrencyAmount> {
    let outputs = outputs.checked_add(1)?;
    let notification_words = usize::try_from(emission::NOTIFICATION_WORDS_BOUND)
        .ok()?
        .checked_mul(outputs)?;
    let announcement_words = notification_words
        .checked_add(lustration_words)?
        .checked_add(1)?;
    emission::min_burn_fee_of_counts(inputs, outputs, announcement_words)
}

/// Baryon: the words that the lustration announcements of these inputs add
/// to a kernel's encoded announcements, their length words included. The
/// transaction details builder makes the same announcements from the unlocked
/// inputs, under the same lustration status.
fn lustration_words(
    lustration_status: Option<LustrationStatus>,
    inputs: &[InputCandidate],
) -> usize {
    let Some(lustration_status) = lustration_status else {
        return 0;
    };
    let inputs = inputs
        .iter()
        .map(|input| {
            let synced_utxo = &input.synced_utxo;
            TransparentInput {
                utxo: synced_utxo.utxo.clone(),
                aocl_leaf_index: synced_utxo.aocl_leaf_index,
                sender_randomness: synced_utxo.sender_randomness,
                receiver_preimage: synced_utxo.receiver_preimage,
            }
        })
        .collect_vec();
    let lustrations = Announcement::lustration_announcements(lustration_status, &inputs);
    lustrations.encode().len() - Vec::<Announcement>::new().encode().len()
}

/// Baryon: the inputs and the default fee of a payment that gives no fee
/// (public test network, default fee).
///
/// The estimate starts from one input. Each round selects inputs for the
/// outputs and the fee, then computes with [`default_fee`] the fee that the
/// selected inputs need, their lustration announcements included. The rounds
/// end when that fee is at most the fee the round selected for, or when the
/// selected inputs cover the outputs and that fee as well, which is then the
/// fee of the payment. It pays the burn of the transaction as it will be
/// built, so one attempt to build it suffices and a change key is derived
/// once. A selection that cannot cover the outputs and the fee it needs is
/// returned too, and the transaction details builder reports the shortfall.
fn select_inputs_with_default_fee(
    outputs_amount: NativeCurrencyAmount,
    num_outputs: usize,
    lustration_status: Option<LustrationStatus>,
    mut select_inputs: impl FnMut(
        NativeCurrencyAmount,
    ) -> Result<Vec<InputCandidate>, error::CreateTxError>,
) -> Result<(Vec<InputCandidate>, NativeCurrencyAmount), error::CreateTxError> {
    let spend_amount = |fee: NativeCurrencyAmount| {
        outputs_amount
            .checked_add(&fee)
            .ok_or(error::CreateTxError::TotalSpendTooLarge)
    };

    let mut fee = default_fee(1, num_outputs, 0).ok_or(error::CreateTxError::TotalSpendTooLarge)?;
    for _ in 0..DEFAULT_FEE_SELECTION_ROUNDS {
        let selected = select_inputs(spend_amount(fee)?)?;
        let words = lustration_words(lustration_status, &selected);
        let needed = default_fee(selected.len(), num_outputs, words)
            .ok_or(error::CreateTxError::TotalSpendTooLarge)?;
        let available: NativeCurrencyAmount = selected
            .iter()
            .map(InputCandidate::native_currency_amount)
            .sum();
        if needed <= fee || available >= spend_amount(needed)? {
            return Ok((selected, needed));
        }
        fee = needed;
    }

    Err(error::CreateTxError::DefaultFeeUnsettled {
        rounds: DEFAULT_FEE_SELECTION_ROUNDS,
        fee,
    })
}

#[cfg(test)]
#[cfg_attr(coverage_nightly, coverage(off))]
mod tests {
    use macro_rules_attr::apply;
    use neptune_consensus::block::emission::BURN_NAU_PER_WORD;
    use neptune_consensus::block::emission::BURN_WORDS_PER_INPUT;
    use neptune_consensus::block::emission::BURN_WORDS_PER_OUTPUT;
    use neptune_consensus::block::emission::NOTIFICATION_WORDS_BOUND;
    use neptune_consensus::proof_abstractions::tx_proving_capability::TxProvingCapability;
    use neptune_primitives::block_height::BlockHeight;
    use neptune_primitives::network::Network;
    use neptune_wallet::address::generation_address::GenerationReceivingAddress;
    use neptune_wallet::address::KeyType;
    use neptune_wallet::address::ReceivingAddress;
    use neptune_wallet::wallet_entropy::WalletEntropy;
    use rand::rngs::StdRng;
    use rand::RngExt;
    use rand::SeedableRng;

    use super::*;
    use crate::application::config::cli_args;
    use crate::state::wallet::wallet_status::SyncedUtxo;
    use crate::tests::shared::globalstate::mock_genesis_global_state;
    use crate::tests::shared::globalstate::state_with_premine_and_self_mined_blocks;
    use crate::tests::shared_tokio_runtime;

    /// The default fee for these counts, from the constants of the burn: the
    /// inputs; the outputs and one change output, each with a notification
    /// bound; the length word of the announcements; and the lustration words.
    fn fee_from_constants(
        inputs: usize,
        outputs: usize,
        lustration_words: usize,
    ) -> NativeCurrencyAmount {
        let [inputs, outputs, lustration_words] =
            [inputs, outputs, lustration_words].map(|count| u64::try_from(count).unwrap());
        let words = BURN_WORDS_PER_INPUT * inputs
            + (BURN_WORDS_PER_OUTPUT + NOTIFICATION_WORDS_BOUND) * (outputs + 1)
            + 1
            + lustration_words;
        NativeCurrencyAmount::from_nau(i128::from(words) * BURN_NAU_PER_WORD)
    }

    fn candidate(amount: NativeCurrencyAmount) -> InputCandidate {
        let utxo = Utxo::new_native_currency(Digest::default(), amount);
        InputCandidate {
            synced_utxo: SyncedUtxo::new_unspent(
                utxo,
                0,
                Digest::default(),
                Digest::default(),
                BlockHeight::genesis(),
            ),
            number_of_confirmations: 1,
        }
    }

    /// Baryon (public test network, default fee): the default fee counts the
    /// inputs, the outputs and one change output, a notification bound for
    /// each output, the length word of the announcements and the lustration
    /// words.
    #[test]
    fn default_fee_follows_the_counts() {
        for inputs in [1, 2, 3, 10, 200] {
            for outputs in [0, 1, 2, 5, 50] {
                assert_eq!(
                    Some(fee_from_constants(inputs, outputs, 0)),
                    default_fee(inputs, outputs, 0),
                    "{inputs} inputs, {outputs} outputs"
                );
            }
        }

        // One input, one output and the change: 50 + 2 * (5 + 400) + 1 words.
        assert_eq!(
            Some(NativeCurrencyAmount::from_nau(861 * BURN_NAU_PER_WORD)),
            default_fee(1, 1, 0)
        );
        assert_eq!(Some(fee_from_constants(2, 1, 61)), default_fee(2, 1, 61));

        assert_eq!(None, default_fee(usize::MAX, 1, 0));
        assert_eq!(None, default_fee(1, usize::MAX, 0));
    }

    /// Baryon (public test network, default fee): the rounds of input
    /// selection of the default fee, with a selector that the test scripts.
    #[test]
    fn default_fee_selects_again_until_its_inputs_are_paid_for() {
        let fee_for = |inputs| fee_from_constants(inputs, 1, 0);
        let outputs_amount = NativeCurrencyAmount::coins(10);
        let one_nau = NativeCurrencyAmount::from_nau(1);

        // A selection that covers the fee its own inputs need ends the rounds.
        for (selection, fee) in [
            (vec![candidate(NativeCurrencyAmount::coins(20))], fee_for(1)),
            (
                vec![
                    candidate(NativeCurrencyAmount::coins(5)),
                    candidate(NativeCurrencyAmount::coins(6)),
                ],
                fee_for(2),
            ),
        ] {
            let mut requests = vec![];
            let (selected, chosen) =
                select_inputs_with_default_fee(outputs_amount, 1, None, |spend_amount| {
                    requests.push(spend_amount);
                    Ok(selection.clone())
                })
                .unwrap();
            assert_eq!(selection.len(), selected.len());
            assert_eq!(fee, chosen);
            assert_eq!(vec![outputs_amount + fee_for(1)], requests);
        }

        // Inputs that cover the fee for one input but not the fee they need are
        // selected again for that fee.
        let short = vec![candidate(outputs_amount), candidate(fee_for(1))];
        let enough = vec![candidate(outputs_amount), candidate(fee_for(2))];
        let mut requests = vec![];
        let (selected, fee) =
            select_inputs_with_default_fee(outputs_amount, 1, None, |spend_amount| {
                requests.push(spend_amount);
                Ok(if requests.len() == 1 {
                    short.clone()
                } else {
                    enough.clone()
                })
            })
            .unwrap();
        assert_eq!(2, selected.len());
        assert_eq!(fee_for(2), fee);
        assert_eq!(
            vec![outputs_amount + fee_for(1), outputs_amount + fee_for(2)],
            requests
        );

        // Inputs too small to pay their own burn never settle the fee.
        let mut dust = vec![candidate(outputs_amount)];
        let unsettled = select_inputs_with_default_fee(outputs_amount, 1, None, |_| {
            dust.push(candidate(one_nau));
            Ok(dust.clone())
        });
        assert_eq!(
            Err(error::CreateTxError::DefaultFeeUnsettled {
                rounds: DEFAULT_FEE_SELECTION_ROUNDS,
                fee: fee_for(DEFAULT_FEE_SELECTION_ROUNDS + 1),
            }),
            unsettled.map(|(_, fee)| fee)
        );

        // A wallet that cannot cover the outputs gets its inputs and the fee
        // they need back, and the transaction details builder reports the
        // shortfall.
        let (selected, fee) = select_inputs_with_default_fee(outputs_amount, 1, None, |_| {
            Ok(vec![candidate(NativeCurrencyAmount::coins(5))])
        })
        .unwrap();
        assert_eq!(1, selected.len());
        assert_eq!(fee_for(1), fee);

        // The selector's errors pass through.
        assert_eq!(
            Err(error::CreateTxError::RequiresLustration),
            select_inputs_with_default_fee(outputs_amount, 1, None, |_| {
                Err(error::CreateTxError::RequiresLustration)
            })
            .map(|(_, fee)| fee)
        );
    }

    /// Baryon (public test network, default fee): on the test network, a
    /// wallet funded by mock blocks pays without a fee, from one input and
    /// from several. Each transaction pays exactly the default fee of the
    /// inputs it spends, which pays the burn of its weight; and each payment
    /// derives one change key. The Baryon networks have no lustration
    /// (docs/design/emission.md, 5.3): the payments do not accept
    /// lustrations, spend coins of the chain's earliest blocks, and carry no
    /// lustration announcement.
    #[apply(shared_tokio_runtime)]
    async fn a_payment_without_a_fee_pays_its_burn_on_the_baryon_test_network() {
        let network = Network::BaryonTestnetMock;
        let mut rng = StdRng::seed_from_u64(45);
        let mut alice = state_with_premine_and_self_mined_blocks(
            cli_args::Args::default_with_network(network),
            rng.random::<[Digest; 3]>(),
        )
        .await;
        let timestamp =
            alice.lock_guard().await.chain.tip().header().timestamp + Timestamp::hours(1);

        // A small amount takes one input. The largest spendable coin cannot
        // pay for itself and a fee, so the second payment takes several.
        for least_inputs in [1, 2] {
            let largest_coin = TransactionInitiator::from(alice.clone())
                .input_candidates(timestamp)
                .await
                .iter()
                .map(InputCandidate::native_currency_amount)
                .max()
                .unwrap();
            let amount = if least_inputs == 1 {
                NativeCurrencyAmount::coins(1)
            } else {
                largest_coin
            };
            let recipient: ReceivingAddress =
                GenerationReceivingAddress::derive_from_seed(rng.random()).into();
            let change_keys = alice
                .lock_guard()
                .await
                .wallet_state
                .key_counter(KeyType::ViewingAddress);

            let accept_lustrations = false;
            let artifacts = alice
                .api_mut()
                .tx_sender_mut()
                .send(
                    vec![(recipient, amount)],
                    ChangePolicy::default(),
                    None,
                    timestamp,
                    accept_lustrations,
                )
                .await
                .unwrap();

            let kernel = &artifacts.transaction.kernel;
            assert!(kernel.inputs.len() >= least_inputs);
            assert!(!kernel
                .announcements
                .iter()
                .any(|announcement| announcement.looks_like_lustration()));
            assert_eq!(fee_from_constants(kernel.inputs.len(), 1, 0), kernel.fee);
            assert!(emission::tx_pays_its_burn(network, kernel));
            assert_eq!(
                change_keys + 1,
                alice
                    .lock_guard()
                    .await
                    .wallet_state
                    .key_counter(KeyType::ViewingAddress)
            );
        }
    }

    /// Baryon (public test network, default fee): without a fee, a payment
    /// on an upstream network and a transparent transaction get an error that
    /// asks for a fee, before any change key is derived.
    #[apply(shared_tokio_runtime)]
    async fn a_payment_without_a_fee_is_refused_where_there_is_no_default_fee() {
        for (network, transparent) in [(Network::Main, false), (Network::BaryonTestnetMock, true)] {
            let mut cli = cli_args::Args::default_with_network(network);
            if !network.use_mock_proof() {
                cli.tx_proving_capability = Some(TxProvingCapability::ProofCollection);
            }
            let alice = mock_genesis_global_state(2, WalletEntropy::new_random(), cli).await;
            let change_keys = alice
                .lock_guard()
                .await
                .wallet_state
                .key_counter(KeyType::ViewingAddress);

            let recipient: ReceivingAddress =
                GenerationReceivingAddress::derive_from_seed(Digest::default()).into();
            let result = TransactionInitiator::from(alice.clone())
                .construct_transaction_mutable_state(
                    vec![(recipient, NativeCurrencyAmount::coins(1))],
                    ChangePolicy::default(),
                    None,
                    network.launch_date() + Timestamp::days(1),
                    transparent,
                    InputSelectionPolicy::default(),
                )
                .await;
            assert!(
                matches!(
                    result,
                    Err(error::SendError::Tx(error::CreateTxError::FeeRequired))
                ),
                "{network}"
            );
            assert_eq!(
                change_keys,
                alice
                    .lock_guard()
                    .await
                    .wallet_state
                    .key_counter(KeyType::ViewingAddress)
            );
        }
    }
}
