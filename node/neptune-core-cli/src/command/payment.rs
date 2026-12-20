// Modified by the Baryon project, 2026: `send` and `send-to-many` take an
// optional `--fee`, and `send` takes its receiver tag and notification media
// as options with defaults, so that `send <address> <amount>` pays the node's
// default fee; the help of `send-transparent` says that its fee stays required
// (public test network, default fee); the help of `--accept-lustrations` says
// that it has no effect on the Baryon networks, which have no lustration
// (docs/design/emission.md, 5.3).

use std::path::PathBuf;

use clap::Parser;
use neptune_consensus::type_scripts::native_currency_amount::NativeCurrencyAmount;
use neptune_mempool::transaction_kernel_id::TransactionKernelId;
use neptune_wallet::utxo_notification::UtxoNotificationMedium;

use crate::parser::beneficiary::Beneficiary;

/// Meta Command -- a command related to initiating payments.
#[derive(Debug, Clone, Parser)]
pub(crate) enum PaymentCommand {
    /// send a payment to a single recipient
    Send {
        /// recipient's address
        address: String,

        /// amount to send
        #[clap(value_parser = NativeCurrencyAmount::coins_from_str)]
        amount: NativeCurrencyAmount,

        /// transaction fee. If omitted, on the Baryon networks the node pays
        /// the least fee that covers the burn of the payment's weight; other
        /// networks require a fee
        #[clap(long, value_parser = NativeCurrencyAmount::coins_from_str)]
        fee: Option<NativeCurrencyAmount>,

        /// accept lustrations, which reveal the UTXOs of the inputs publicly.
        /// No effect on the Baryon networks, which have no lustration
        #[clap(long, default_value = "false")]
        accept_lustrations: bool,

        /// local tag for identifying a receiver: the folder for the files of
        /// off-chain notifications to the recipient (default: anonymous)
        #[clap(long)]
        receiver_tag: Option<String>,

        /// how this wallet is notified of its change
        #[clap(long, value_enum, default_value_t = UtxoNotificationMedium::OnChain)]
        notify_self: UtxoNotificationMedium,

        /// how the recipient is notified of the payment
        #[clap(long, value_enum, default_value_t = UtxoNotificationMedium::OnChain)]
        notify_other: UtxoNotificationMedium,
    },

    /// send a payment to one or more recipients
    SendToMany {
        #[clap(long, value_parser, required = false)]
        file: Option<PathBuf>,
        /// format: address:amount address:amount ...
        #[clap(value_parser, num_args = 0.., value_delimiter = ' ')]
        outputs: Vec<Beneficiary>,
        /// transaction fee. If omitted, on the Baryon networks the node pays
        /// the least fee that covers the burn of the payment's weight; other
        /// networks require a fee
        #[clap(long, value_parser = NativeCurrencyAmount::coins_from_str)]
        fee: Option<NativeCurrencyAmount>,
        /// accept lustrations, which reveal the UTXOs of the inputs publicly.
        /// No effect on the Baryon networks, which have no lustration
        #[clap(long, default_value = "false")]
        accept_lustrations: bool,
    },

    /// Like `SendToMany` but the resulting transaction will be *transparent*.
    /// No privacy.
    ///
    /// Specifically, the transaction will include announcements that expose the
    /// raw UTXOs and all commitment randomness. This information suffices to
    /// track amounts as well as origins and destinations. Because of the added
    /// announcements, these transactions require a higher fee than
    /// non-transparent transactions.
    SendTransparent {
        #[clap(long, value_parser, required = false)]
        file: Option<PathBuf>,
        /// format: address:amount address:amount ...
        #[clap(value_parser, num_args = 0.., value_delimiter = ' ')]
        outputs: Vec<Beneficiary>,
        /// transaction fee, required: the node has no default fee for
        /// transparent transactions
        #[clap(long, value_parser = NativeCurrencyAmount::coins_from_str)]
        fee: NativeCurrencyAmount,
    },

    /// Initiate and broadcast a transaction for consolidating UTXOs.
    ///
    /// Specifically, spend `batch`-many UTXOs to the node's own wallet,
    /// resulting in n - 1 fewer UTXOs to manage in total. This operation has no
    /// effect if the number of liquid UTXOs under management is less than
    /// `batch`, of if the node is configured to not initiate transactions.
    /// If omitted, `batch = 4`.
    Consolidate {
        #[clap(long, required = false, default_value_t = 4)]
        batch: usize,

        #[clap(long, required = false)]
        address: Option<String>,

        /// accept lustrations, which reveal the UTXOs of the inputs publicly.
        /// No effect on the Baryon networks, which have no lustration
        #[clap(long, required = false)]
        accept_lustrations: bool,
    },

    /// Increase the fee of a single proof-backed transaction in the mempool.
    /// The added fee is paid by this node's wallet.
    BumpFee {
        /// ID of the transaction whose fee is to be increased
        txid: TransactionKernelId,

        /// Amount to add to the transaction's existing fee
        #[clap(value_parser = NativeCurrencyAmount::coins_from_str)]
        amount: NativeCurrencyAmount,
    },
}
