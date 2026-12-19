use maud::{Html, html};
use polls_core::domain::Channel;
use polls_core::money::{BASE_AMOUNT_KOBO, format_naira, transfer_gross_up};
use polls_core::time::format_datetime_wat;
use polls_store::ballots::ReceiptRecord;

use crate::shared::format::{
    human_status, public_status_label, receipt_status_text, receipt_status_title,
};

pub fn render(receipt: &ReceiptRecord) -> Html {
    let status = polls_core::public_status(receipt.status);
    let terminal = status.is_terminal();
    let icon_class = match status {
        polls_core::PublicStatus::Counted => "receipt-icon is-good",
        polls_core::PublicStatus::RefundNeedsAttention => "receipt-icon is-alert",
        _ => "receipt-icon",
    };
    let icon_glyph = match status {
        polls_core::PublicStatus::Counted => "✓",
        polls_core::PublicStatus::RefundNeedsAttention => "!",
        _ => "…",
    };
    let fragment_url = format!("/receipt/{}/fragment", receipt.receipt_id);
    let transfer = if status == polls_core::PublicStatus::PaymentPending
        && receipt.channel == Some(Channel::Transfer)
        && receipt.transfer_account_number.is_some()
    {
        Some(())
    } else {
        None
    };
    let amount_kobo = if receipt.requested_amount_kobo > 0 {
        receipt.requested_amount_kobo
    } else {
        transfer_gross_up(BASE_AMOUNT_KOBO)
    };
    let transfer_amount = format_naira(amount_kobo);
    html! {
        section class="receipt" id="receipt" data-receipt-poll data-url=(fragment_url) data-terminal=(if terminal { "true" } else { "false" }) {
            p class="eyebrow" { "PRIVATE RECEIPT · CANDIDATE BLIND" }
            span class=(icon_class) aria-hidden="true" { (icon_glyph) }
            h1 { (receipt_status_title(status)) }
            p class="receipt-copy" { (receipt_status_text(status)) }

            @if transfer.is_some() {
                div class="transfer-card" {
                    p class="eyebrow" { "TEMPORARY PAYSTACK ACCOUNT" }
                    h2 { "Complete your transfer" }
                    p class="transfer-amount" {
                        "Transfer exactly "
                        strong { (transfer_amount) }
                        " to the account below."
                    }
                    dl class="transfer-details" {
                        div { dt { "Amount to transfer" } dd class="amount" { (transfer_amount) } }
                        div { dt { "Bank" } dd { (receipt.transfer_bank.as_deref().unwrap_or("Paystack Transfer")) } }
                        div { dt { "Account name" } dd { (receipt.transfer_account_name.as_deref().unwrap_or("Temporary Paystack account")) } }
                        div { dt { "Account number" } dd class="account-number" { (receipt.transfer_account_number.as_deref().unwrap_or("—")) } }
                        div { dt { "Expires" } dd { (receipt.transfer_expires_at.map(format_datetime_wat).unwrap_or_else(|| "Within one hour".into())) } }
                    }
                    p { "Send only " (transfer_amount) " from an account in your name before the account expires. A transfer arriving after expiry is refunded." }
                }
            }

            dl class="receipt-details" {
                div { dt { "Poll" } dd { (receipt.poll) } }
                div { dt { "Receipt ID" } dd class="receipt-id" { (receipt.receipt_id) } }
                @if let Some(code) = &receipt.vote_code {
                    div { dt { "Ballot code" } dd class="receipt-id" { (code) } }
                }
                div { dt { "Status" } dd { (public_status_label(status)) } }
                @if let Some(counted_at) = receipt.counted_at {
                    div { dt { "Counted at" } dd { (format_datetime_wat(counted_at)) } }
                }
                @if let Some(channel) = receipt.channel {
                    div { dt { "Payment method" } dd { (human_status(channel.as_str())) } }
                }
            }
            p class="receipt-note" data-stalled-note hidden {
                "Still waiting on the payment provider. This page has stopped checking automatically — reload to check again."
            }
            p class="receipt-note" data-unavailable-note hidden {
                "The count service did not respond. Your payment and ballot are unaffected. Reload in a moment."
            }
            p class="receipt-privacy" {
                "This receipt does not store or display your candidate choice or payment reference. Sharing this page will not reveal either. The ballot code is derived from your verified Paystack transaction and can be used to find this page again."
            }
            div class="receipt-actions" {
                a class="button button-outline" href="/" { "Back to The Polls" }
                a class="text-link" href="/find" { "Find another receipt →" }
            }
        }
    }
}
