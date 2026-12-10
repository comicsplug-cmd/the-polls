use crate::prelude::*;

#[derive(FromRow, Clone)]
pub(crate) struct ElectionRow {
    pub(crate) id: i64,
    pub(crate) slug: String,
    pub(crate) title: String,
    pub(crate) region: String,
    pub(crate) election_date: String,
    pub(crate) open_at: String,
    pub(crate) close_at: String,
    pub(crate) included: i64,
    pub(crate) roster_status: String,
    pub(crate) source_url: String,
    pub(crate) source_label: String,
    pub(crate) force_closed_at: Option<String>,
}

#[derive(FromRow, Serialize)]
pub(crate) struct CandidateRow {
    pub(crate) id: i64,
    pub(crate) party: String,
    pub(crate) name: String,
    pub(crate) running_mate: Option<String>,
}

#[derive(Serialize)]
pub(crate) struct ElectionPublic {
    pub(crate) slug: String,
    pub(crate) title: String,
    pub(crate) region: String,
    pub(crate) election_date: String,
    pub(crate) open_at: String,
    pub(crate) close_at: String,
    pub(crate) server_now: String,
    pub(crate) included: bool,
    pub(crate) roster_status: String,
    pub(crate) source_url: String,
    pub(crate) source_label: String,
    pub(crate) is_open: bool,
    pub(crate) demo_mode: bool,
    pub(crate) candidates: Vec<CandidateRow>,
}

#[derive(Serialize)]
pub(crate) struct TallyCandidate {
    pub(crate) party: String,
    pub(crate) name: String,
    pub(crate) running_mate: Option<String>,
    pub(crate) total: i64,
}

#[derive(Serialize)]
pub(crate) struct TallyResponse {
    pub(crate) election: String,
    pub(crate) total_counted: i64,
    /// When the tally data last changed, not when this response was built.
    /// `None` means nothing has been counted yet.
    pub(crate) updated_at: Option<String>,
    pub(crate) results: Vec<TallyCandidate>,
}

#[derive(Serialize)]
pub(crate) struct ReceiptPublic {
    pub(crate) receipt_id: String,
    pub(crate) ballot_code: Option<String>,
    pub(crate) poll: String,
    pub(crate) status: String,
    pub(crate) created_at: String,
    pub(crate) counted_at: Option<String>,
}

#[derive(Deserialize)]
pub(crate) struct VoteInitRequest {
    pub(crate) election: String,
    pub(crate) candidate_party: String,
    #[serde(default)]
    pub(crate) country_code: Option<String>,
    #[serde(default)]
    pub(crate) state_code: Option<String>,
    pub(crate) accepted_terms: bool,
    pub(crate) terms_version: String,
    pub(crate) channel: String,
}

#[derive(Serialize)]
pub(crate) struct VoteInitResponse {
    pub(crate) receipt_id: String,
    pub(crate) channel: String,
    pub(crate) base_amount_kobo: i64,
    pub(crate) requested_amount_kobo: i64,
    pub(crate) estimated_fee_kobo: i64,
    pub(crate) checkout_url: Option<String>,
    pub(crate) transfer: Option<TransferInstructions>,
}

#[derive(Serialize)]
pub(crate) struct TransferInstructions {
    pub(crate) bank: Option<String>,
    pub(crate) account_name: Option<String>,
    pub(crate) account_number: Option<String>,
    pub(crate) expires_at: Option<String>,
    pub(crate) message: String,
}

#[derive(Deserialize)]
pub(crate) struct PaystackEnvelope<T> {
    pub(crate) status: bool,
    #[serde(default)]
    pub(crate) _message: Option<String>,
    pub(crate) data: Option<T>,
}

#[derive(Deserialize)]
pub(crate) struct InitData {
    pub(crate) authorization_url: Option<String>,
    pub(crate) reference: Option<String>,
    pub(crate) display_text: Option<String>,
    #[serde(default)]
    pub(crate) bank: Option<Value>,
    #[serde(default)]
    pub(crate) account_number: Option<String>,
    #[serde(default)]
    pub(crate) account_name: Option<String>,
    #[serde(default)]
    pub(crate) expires_at: Option<String>,
    #[serde(default)]
    pub(crate) account_expires_at: Option<String>,
}

#[derive(Deserialize, Clone)]
pub(crate) struct VerifiedTransaction {
    pub(crate) id: i64,
    pub(crate) reference: String,
    pub(crate) status: String,
    pub(crate) amount: i64,
    pub(crate) currency: Option<String>,
    pub(crate) paid_at: Option<String>,
    pub(crate) channel: Option<String>,
    pub(crate) fees: Option<i64>,
    pub(crate) authorization: Option<AuthData>,
}

#[derive(Deserialize, Clone)]
pub(crate) struct AuthData {
    pub(crate) signature: Option<String>,
}

#[derive(FromRow)]
pub(crate) struct SettlementRow {
    pub(crate) ballot_id: i64,
    pub(crate) election_id: i64,
    pub(crate) status: String,
    pub(crate) base_amount_kobo: i64,
    pub(crate) requested_amount_kobo: i64,
    pub(crate) channel: String,
}

#[derive(FromRow)]
pub(crate) struct ReceiptRow {
    pub(crate) receipt_id: String,
    pub(crate) vote_code: Option<String>,
    pub(crate) title: String,
    pub(crate) status: String,
    pub(crate) created_at: String,
    pub(crate) counted_at: Option<String>,
}

#[derive(Deserialize)]
pub(crate) struct CallbackQuery {
    pub(crate) reference: Option<String>,
}

#[derive(Deserialize)]
pub(crate) struct LoginRequest {
    pub(crate) username: String,
    pub(crate) password: String,
}

#[derive(Deserialize)]
pub(crate) struct LookupRequest {
    pub(crate) reference: String,
}

#[derive(Deserialize)]
pub(crate) struct RefundRequest {
    pub(crate) receipt_id: String,
}

#[derive(Deserialize)]
pub(crate) struct CloseRequest {
    pub(crate) election: String,
}

#[derive(Deserialize)]
pub(crate) struct CreateAdminRequest {
    pub(crate) username: String,
    pub(crate) password: String,
}

#[derive(Deserialize)]
pub(crate) struct SetAdminActiveRequest {
    pub(crate) active: bool,
}

#[derive(Deserialize)]
pub(crate) struct SettingRequest {
    pub(crate) key: String,
    pub(crate) enabled: bool,
}

#[derive(FromRow, Serialize)]
pub(crate) struct AdminAccountRow {
    pub(crate) id: i64,
    pub(crate) username: String,
    pub(crate) active: i64,
    pub(crate) created_at: Option<String>,
    pub(crate) last_login_at: Option<String>,
}

#[derive(FromRow, Serialize)]
pub(crate) struct RefundQueueRow {
    pub(crate) receipt_id: String,
    pub(crate) election: String,
    pub(crate) status: String,
    pub(crate) actual_amount_kobo: Option<i64>,
    pub(crate) refund_status: Option<String>,
    pub(crate) refund_reference: Option<String>,
}

#[derive(FromRow, Serialize)]
pub(crate) struct AdminElectionRow {
    pub(crate) slug: String,
    pub(crate) title: String,
    pub(crate) open_at: String,
    pub(crate) close_at: String,
    pub(crate) included: i64,
    pub(crate) roster_status: String,
    pub(crate) force_closed_at: Option<String>,
    pub(crate) counted: i64,
    pub(crate) awaiting_payment: i64,
    pub(crate) refunds: i64,
}

#[derive(Debug)]
pub(crate) enum SettlementResult {
    Counted,
    RefundRequired,
    NoChange,
    DuplicateEvent,
}

pub(crate) const BASE_AMOUNT_KOBO: i64 = 10_000;
pub(crate) const TERMS_VERSION: &str = "2026-11-25-draft";
