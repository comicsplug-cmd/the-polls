use maud::{Html, html};
use polls_core::domain::RosterStatus;

pub mod logic;
pub mod types;

use crate::routes::data::RaceKind;
use crate::shared::format::{naira, roster_label};
use types::DashboardData;

fn csrf_field(csrf: &str) -> Html {
    html! { input type="hidden" name="_csrf" value=(csrf); }
}

pub fn login_page(error: Option<&str>, notice: Option<&str>, google_enabled: bool) -> Html {
    html! {
        section class="admin-login-page wrap-narrow" {
            p class="eyebrow" { "RESTRICTED AREA · OPERATOR ACCESS" }
            h1 { "Operations console" }
            p class="admin-intro" {
                "Sign in with an admin account to run the poll: manage keys and Google sign-in, toggle payments and launch sign-offs, verify rosters, manage refunds, and read the audit trail."
            }
            @if let Some(message) = notice {
                p class="success-note" role="status" { (message) }
            }
            @if let Some(message) = error {
                p class="form-error" role="alert" { (message) }
            }
            @if google_enabled {
                div class="admin-google-signin" {
                    a class="button button-dark button-full" href="/admin/auth/google" { "Continue with Google" }
                    p class="muted" { "Only Google accounts on the admin allowlist can sign in. The first sign-in creates the admin account." }
                }
                p class="admin-or" { span { "or sign in with a password" } }
            }
            form class="admin-login" method="post" action="/admin/login" data-busy-label="Signing in…" {
                label class="field-label" for="admin-user" { "Username" }
                input class="input" id="admin-user" name="username" autocomplete="username" required;
                label class="field-label" for="admin-password" { "Password" }
                input class="input" id="admin-password" name="password" type="password" autocomplete="current-password" required;
                button type="submit" class="button button-dark button-full" { "Sign in" }
                p class="muted" {
                    "Sign in with an admin account, or the bootstrap account configured on the server. Passwords are stored as Argon2 hashes; sign-in is rate limited."
                }
            }
        }
    }
}

fn status_chips(overview: &polls_service::admin::OverviewView) -> Html {
    html! {
        div class="admin-chips" {
            span class={"admin-chip" @if overview.mode == "live" { " is-live" }} { @if overview.mode == "live" { "LIVE MODE" } @else { "TEST MODE" } }
            span class={"admin-chip" @if overview.paystack_key_mode == "live" { " is-good" } @else if overview.paystack_key_mode == "missing" { " is-bad" }} {
                "PAYSTACK " (overview.paystack_key_mode.to_uppercase())
            }
            span class={"admin-chip" @if overview.payments_ready { " is-good" } @else { " is-bad" }} {
                @if overview.payments_ready { "CHECKOUT READY" } @else { "CHECKOUT LOCKED" }
            }
            span class={"admin-chip" @if overview.open_polls_now { " is-warn" }} {
                @if overview.open_polls_now { "EARLY OPEN" } @else { "SCHEDULED" }
            }
            span class={"admin-chip" @if overview.launch_gates_complete { " is-good" } @else { " is-warn" }} {
                @if overview.launch_gates_complete { "ALL GATES SIGNED OFF" } @else { "GATES INCOMPLETE" }
            }
            span class="admin-chip" { "TERMS " (overview.terms_version) }
        }
    }
}

fn revenue_section(data: &DashboardData<'_>) -> Html {
    let revenue = &data.overview.revenue;
    let resolved = revenue.counted + revenue.abandoned;
    html! {
        section class="admin-section" id="revenue" aria-labelledby="revenue-heading" {
            div class="section-heading" {
                div {
                    p class="eyebrow" { "REVENUE & CONVERSION" }
                    h2 id="revenue-heading" { "Money and ballot funnel" }
                }
                p class="heading-note" {
                    "Snapshot from the database at page load. Refresh to update; pair with GA4 traffic for visit-to-vote conversion."
                }
            }
            div class="admin-control-grid" {
                section class="admin-card" {
                    h3 { "Gross collected" }
                    p class="admin-card-blurb" { "Total paid by payers (base + fee), including amounts later refunded." }
                    strong { (naira(revenue.gross_paid_kobo)) }
                }
                section class="admin-card" {
                    h3 { "Refunded / fees" }
                    p class="admin-card-blurb" { "Processed refunds vs. Paystack fees recorded on paid payments." }
                    strong { (naira(revenue.refunded_kobo)) }
                    " · "
                    span { (naira(revenue.fee_kobo)) }
                }
                section class="admin-card" {
                    h3 { "Ballot funnel" }
                    p class="admin-card-blurb" {
                        "Counted " (revenue.counted) " · awaiting " (revenue.awaiting_payment)
                        " · abandoned " (revenue.abandoned) " · refund queue/done " (revenue.refunded_ballots) "."
                    }
                    @if resolved > 0 {
                        strong { "Counted in " (revenue.counted * 100 / resolved) "% of resolved ballots" }
                    } @else {
                        span class="muted" { "No resolved ballots yet." }
                    }
                }
            }
        }
    }
}

fn settings_section(data: &DashboardData<'_>) -> Html {
    html! {
        section class="admin-section" id="settings" aria-labelledby="settings-heading" {
            div class="section-heading" {
                div {
                    p class="eyebrow" { "CONSOLE CONTROL" }
                    h2 id="settings-heading" { "Switches and sign-offs" }
                }
                p class="heading-note" {
                    "Each switch is a server-side setting. The badge shows whether the value comes from the environment default or a console override."
                }
            }
            div class="admin-control-grid" {
                @for group in logic::SETTING_GROUPS {
                    section class="admin-card" aria-label=(group.title) {
                        h3 { (group.title) }
                        p class="admin-card-blurb" { (group.blurb) }
                        @for item in group.items {
                            @let setting = data.overview.settings.iter().find(|s| s.key == item.key);
                            @if let Some(setting) = setting {
                                div class="setting-row" {
                                    div {
                                        span class="setting-label" { (item.label) }
                                        span class={"setting-state" @if setting.enabled { " is-on" } @else { " is-off" }} {
                                            @if setting.enabled { "On" } @else { "Off" }
                                        }
                                        span class="setting-source" {
                                            @if setting.source == "console" { "Console" } @else { "Environment" }
                                        }
                                        p { (item.help) }
                                    }
                                    @let confirm_text = if setting.enabled {
                                        format!("Turn off {}?", item.label)
                                    } else {
                                        format!("Turn on {}?", item.label)
                                    };
                                    form method="post" action="/admin/settings" data-busy-label="Saving…" data-confirm=(confirm_text) {
                                        (csrf_field(data.csrf))
                                        input type="hidden" name="key" value=(item.key);
                                        @if setting.enabled {
                                            input type="hidden" name="enabled" value="false";
                                            button type="submit" class="button button-outline button-small" { "Turn off" }
                                        } @else {
                                            input type="hidden" name="enabled" value="true";
                                            button type="submit" class="button button-dark button-small" { "Turn on" }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
            p class="muted admin-note" {
                "These switches are operational attestations stored in the console and applied immediately. API keys and Google sign-in credentials live in the Integration keys section below, encrypted at rest. Test mode requires a Paystack test key."
            }
        }
    }
}

fn secret_source_label(source: &str) -> &'static str {
    match source {
        "console" => "Saved in console",
        "environment" => "Deployment environment",
        _ => "Not configured",
    }
}

fn secrets_section(data: &DashboardData<'_>) -> Html {
    let secrets = data.secrets;
    let paystack_console =
        secrets.paystack_secret.source == "console" || secrets.paystack_public.source == "console";
    let google_console = secrets.google_client_id.source == "console"
        || secrets.google_client_secret.source == "console";
    let client_id_value = if secrets.google_client_id.source == "console" {
        secrets.google_client_id.hint.as_str()
    } else {
        ""
    };
    html! {
        section class="admin-section" id="secrets" aria-labelledby="secrets-heading" {
            div class="section-heading" {
                div {
                    p class="eyebrow" { "CONTROL CENTRE" }
                    h2 id="secrets-heading" { "Integration keys" }
                }
                p class="heading-note" {
                    "Put your Paystack keys and Google sign-in credentials here. Values are encrypted at rest, verified where possible, and never shown again in full."
                }
            }
            div class="admin-control-grid" {
                section class="admin-card admin-secret-card" aria-label="Paystack keys" {
                    h3 { "Paystack keys" }
                    p class="admin-card-blurb" {
                        "The secret key authenticates checkout, verification, refunds and webhook signatures. A key saved here overrides the deployment environment value immediately."
                    }
                    dl class="secret-status" {
                        div {
                            dt { "Secret key" }
                            dd {
                                span class={"admin-chip" @if secrets.paystack_secret.configured { " is-good" } @else { " is-bad" }} {
                                    @if secrets.paystack_secret.configured { (secrets.paystack_secret.hint) } @else { "MISSING" }
                                }
                                small { (secret_source_label(secrets.paystack_secret.source)) }
                            }
                        }
                        div {
                            dt { "Public key" }
                            dd {
                                span class={"admin-chip" @if secrets.paystack_public.configured { " is-good" } @else { " is-warn" }} {
                                    @if secrets.paystack_public.configured { (secrets.paystack_public.hint) } @else { "NOT SET" }
                                }
                                small { (secret_source_label(secrets.paystack_public.source)) }
                            }
                        }
                    }
                    form class="admin-secret-form" method="post" action="/admin/secrets/paystack" data-busy-label="Checking key with Paystack…" data-confirm="Save this Paystack secret key? It will be used for checkout, verification, refunds and webhooks immediately." {
                        (csrf_field(data.csrf))
                        label class="field-label" for="paystack-secret-key" { "Paystack secret key" }
                        input class="input" id="paystack-secret-key" name="secret_key" type="password" autocomplete="off" spellcheck="false" placeholder="sk_live_… or sk_test_…" required;
                        label class="field-label" for="paystack-public-key" { "Paystack public key " span { "Optional" } }
                        input class="input" id="paystack-public-key" name="public_key" autocomplete="off" spellcheck="false" placeholder="pk_live_… or pk_test_…";
                        p class="muted" { "The secret key is checked with Paystack before it is saved. It is encrypted at rest and never displayed in full again." }
                        button type="submit" class="button button-dark" { "Verify and save Paystack keys" }
                    }
                    @if paystack_console {
                        form method="post" action="/admin/secrets/paystack/clear" data-busy-label="Removing…" data-confirm="Remove the console Paystack keys? The deployment environment values will apply again." {
                            (csrf_field(data.csrf))
                            input type="hidden" name="target" value="paystack";
                            button type="submit" class="button button-outline button-small" { "Remove console keys" }
                        }
                    }
                    p class="muted admin-secret-note" {
                        "Paystack manages API keys in its dashboard, not through an API, so keys are created or rotated at dashboard.paystack.com and pasted here. Webhook URL: "
                        code { "/api/paystack/webhook" }
                    }
                }
                section class="admin-card admin-secret-card" aria-label="Google sign-in" {
                    h3 { "Google sign-in" }
                    p class="admin-card-blurb" {
                        "Lets allowlisted Google accounts sign in to this console without a password. The first sign-in from an allowlisted email creates the admin account."
                    }
                    dl class="secret-status" {
                        div {
                            dt { "Status" }
                            dd {
                                span class={"admin-chip" @if secrets.google_configured { " is-good" } @else { " is-warn" }} {
                                    @if secrets.google_configured { "GOOGLE SIGN-IN ON" } @else { "OFF" }
                                }
                            }
                        }
                        div {
                            dt { "Client ID" }
                            dd {
                                span class={"admin-chip" @if secrets.google_client_id.configured { " is-good" } @else { " is-bad" }} {
                                    @if secrets.google_client_id.configured {
                                        @if secrets.google_client_id.source == "console" { "SAVED" } @else { "FROM ENVIRONMENT" }
                                    } @else { "MISSING" }
                                }
                            }
                        }
                        div {
                            dt { "Client secret" }
                            dd {
                                span class={"admin-chip" @if secrets.google_client_secret.configured { " is-good" } @else { " is-bad" }} {
                                    @if secrets.google_client_secret.configured {
                                        @if secrets.google_client_secret.source == "console" { (secrets.google_client_secret.hint) } @else { "FROM ENVIRONMENT" }
                                    } @else { "MISSING" }
                                }
                            }
                        }
                        div {
                            dt { "Allowed emails" }
                            dd { small { @if secrets.google_allowed_emails.is_empty() { "None yet" } @else { (secrets.google_allowed_emails) } } }
                        }
                    }
                    p class="admin-secret-note" {
                        "Authorized redirect URI to add in Google Cloud Console (OAuth 2.0 Web application client): " code { (secrets.google_redirect_uri) }
                    }
                    form class="admin-secret-form" method="post" action="/admin/secrets/google" data-busy-label="Saving…" data-confirm="Save these Google sign-in settings?" {
                        (csrf_field(data.csrf))
                        label class="field-label" for="google-client-id" { "Google client ID" }
                        input class="input" id="google-client-id" name="client_id" autocomplete="off" spellcheck="false" value=(client_id_value) placeholder="…apps.googleusercontent.com" required;
                        label class="field-label" for="google-client-secret" { "Google client secret" }
                        input class="input" id="google-client-secret" name="client_secret" type="password" autocomplete="off" spellcheck="false" placeholder=(if secrets.google_client_secret.configured { "Leave blank to keep the saved secret" } else { "GOCSPX-…" });
                        label class="field-label" for="google-allowed-emails" { "Allowed Google emails " span { "One per line or comma separated" } }
                        textarea class="input" id="google-allowed-emails" name="allowed_emails" rows="3" placeholder="you@gmail.com" required { (secrets.google_allowed_emails) }
                        button type="submit" class="button button-dark" { "Save Google sign-in" }
                    }
                    @if google_console {
                        form method="post" action="/admin/secrets/google/clear" data-busy-label="Removing…" data-confirm="Remove Google sign-in settings from the console?" {
                            (csrf_field(data.csrf))
                            input type="hidden" name="target" value="google";
                            button type="submit" class="button button-outline button-small" { "Remove Google sign-in" }
                        }
                    }
                }
            }
        }
    }
}

fn elections_section(data: &DashboardData<'_>) -> Html {
    let kind = data.elections_kind;
    let kind_label = if kind == "all" {
        "all race families".to_owned()
    } else {
        RaceKind::from_key(kind)
            .map(|k| k.label().to_owned())
            .unwrap_or_else(|| "all race families".into())
    };
    let filters = [
        ("all", "All"),
        ("president", "President"),
        ("governor", "Governorship"),
        ("senate", "Senate"),
        ("house", "House of Reps"),
        ("assembly", "State Assembly"),
    ];
    let total = data.elections_total as i64;
    let start = if data.elections_total == 0 {
        0
    } else {
        (data.elections_page - 1) * data.elections_per_page + 1
    };
    let end = ((data.elections_page - 1) * data.elections_per_page
        + data.overview.elections.len() as i64)
        .min(total);
    html! {
        section class="admin-section" id="elections" aria-labelledby="elections-heading" {
            div class="section-heading" {
                div {
                    p class="eyebrow" { "POLL READINESS" }
                    h2 id="elections-heading" { "Polls and rosters" }
                }
                p class="heading-note" {
                    "Roster sign-off is per poll. A poll cannot open in live mode until its roster is marked verified here."
                }
            }
            nav class="admin-filter-tabs" aria-label="Filter races by family" {
                @for (key, label) in filters {
                    a class={"admin-filter-tab" @if kind == key { " is-active" }}
                        href=(format!("/admin?etype={key}#elections")) { (label) }
                }
            }
            p class="muted admin-range" {
                "Showing " (start) "–" (end) " of " (total) " races · " (kind_label) "."
            }
            @if kind != "all" && kind != "other" {
                form class="admin-bulk-form" method="post" action="/admin/rosters/verify" data-busy-label="Verifying…"
                    data-confirm=(format!("Mark every pending {} roster as verified? This signs off that whole race family and lets those polls open when the window and gates allow.", kind_label)) {
                    (csrf_field(data.csrf))
                    input type="hidden" name="kind" value=(kind);
                    button type="submit" class="button button-outline button-small" { "Verify all pending " (kind_label) " rosters" }
                }
            }
            @if data.overview.elections.is_empty() {
                p class="empty-note" { "No elections are seeded for this filter." }
            } @else {
                div class="admin-election-list" {
                    @for election in &data.overview.elections {
                        @let roster = RosterStatus::parse(&election.roster_status).unwrap_or(RosterStatus::PendingQa);
                        article class="admin-election-row" {
                            div class="admin-election-title" {
                                strong { (election.title) }
                                span { (election.slug) " · closes " (logic::format_time(election.close_at)) }
                                span class="roster-chip" { (roster_label(roster)) }
                            }
                            div class="admin-stat" { span { "Counted" } strong { (election.counted) } }
                            div class="admin-stat" { span { "Awaiting payment" } strong { (election.awaiting_payment) } }
                            div class="admin-stat" { span { "Refunds" } strong { (election.refunds) } }
                            div class="admin-row-forms" {
                                form method="post" action=(format!("/admin/elections/{}/roster", election.slug)) data-busy-label="Saving…" {
                                    (csrf_field(data.csrf))
                                    label class="sr-only" for=(format!("roster-{}", election.slug)) { "Roster status for " (election.title) }
                                    select class="input input-small" id=(format!("roster-{}", election.slug)) name="status" {
                                        @for (value, label) in logic::roster_options() {
                                            @if roster.as_str() == value {
                                                option value=(value) selected { (label) }
                                            } @else {
                                                option value=(value) { (label) }
                                            }
                                        }
                                    }
                                    button type="submit" class="button button-outline button-small" { "Save roster" }
                                }
                                @if election.force_closed_at.is_some() {
                                    form method="post" action=(format!("/admin/elections/{}/reopen", election.slug)) data-busy-label="Reopening…" data-confirm=(format!("Reopen {}? New ballots will be accepted again while the poll window and gates allow.", election.title)) {
                                        (csrf_field(data.csrf))
                                        button type="submit" class="button button-outline button-small" { "Reopen poll" }
                                    }
                                } @else {
                                    form method="post" action=(format!("/admin/elections/{}/close", election.slug)) data-busy-label="Closing…" data-confirm=(format!("Close {}? New ballots stop immediately. Existing pending payments still settle against the cutoff.", election.title)) {
                                        (csrf_field(data.csrf))
                                        button type="submit" class="button button-danger button-small" { "Close poll" }
                                    }
                                }
                            }
                        }
                    }
                }
                @if data.elections_pages > 1 {
                    nav class="pagination" aria-label="Poll pages" {
                        @if data.elections_page > 1 {
                            a class="text-link" href=(format!("/admin?epage={}&etype={}#elections", data.elections_page - 1, kind)) { "← Newer" }
                        }
                        span { "Page " (data.elections_page) " of " (data.elections_pages) }
                        @if data.elections_page < data.elections_pages {
                            a class="text-link" href=(format!("/admin?epage={}&etype={}#elections", data.elections_page + 1, kind)) { "Older →" }
                        }
                    }
                }
            }
        }
    }
}

fn refunds_section(data: &DashboardData<'_>) -> Html {
    html! {
        section class="admin-section" id="refunds" aria-labelledby="refunds-heading" {
            div class="section-heading" {
                div {
                    p class="eyebrow" { "FOLLOW-UP REQUIRED" }
                    h2 id="refunds-heading" { "Refunds" }
                }
                p class="heading-note" {
                    "Full refunds are automatic. Use these controls when a provider call failed or a counted payment was overpaid."
                }
            }
            @if data.refunds.is_empty() {
                p class="empty-note" { "No refund requests need attention." }
            } @else {
                div class="admin-refund-list" {
                    @for item in data.refunds {
                        @let actual = item.actual_amount_kobo;
                        @let refund_status = item.refund_status.as_deref();
                        article class="admin-refund-row" {
                            div {
                                strong { (item.election) }
                                span class="mono" { (item.receipt_id) }
                            }
                            div {
                                span { "Ballot: " (logic::ballot_status_label(&item.status)) }
                                small {
                                    @if let Some(status) = refund_status {
                                        "Refund: " (status.replace('_', " "))
                                        @if let Some(amount) = item.refund_amount_kobo {
                                            " · " (naira(amount))
                                        }
                                    } @else {
                                        "Refund: never sent — retry to issue it"
                                    }
                                }
                            }
                            div class="admin-refund-amount" {
                                strong { (logic::money(actual)) }
                                small { "Paid (requested " (naira(item.requested_amount_kobo)) ")" }
                            }
                            div class="admin-row-forms" {
                                form method="post" action="/admin/refunds/check" data-busy-label="Checking…" {
                                    (csrf_field(data.csrf))
                                    input type="hidden" name="receipt_id" value=(item.receipt_id);
                                    button type="submit" class="button button-outline button-small" { "Check status" }
                                }
                                @if logic::can_retry_full_refund(&item.status, refund_status) {
                                    form method="post" action="/admin/refunds/retry" data-busy-label="Sending…" data-confirm=(format!("Retry the full refund for {}?", item.receipt_id)) {
                                        (csrf_field(data.csrf))
                                        input type="hidden" name="receipt_id" value=(item.receipt_id);
                                        button type="submit" class="button button-dark button-small" { "Retry refund" }
                                    }
                                }
                                @if logic::can_refund_surplus(&item.status, actual, item.requested_amount_kobo, refund_status) {
                                    form method="post" action="/admin/refunds/surplus" data-busy-label="Sending…" data-confirm=(format!("Refund the surplus on {}?", item.receipt_id)) {
                                        (csrf_field(data.csrf))
                                        input type="hidden" name="receipt_id" value=(item.receipt_id);
                                        button type="submit" class="button button-outline button-small" { "Refund surplus" }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

fn lookup_section(data: &DashboardData<'_>) -> Html {
    html! {
        section class="admin-section" id="lookup" aria-labelledby="lookup-heading" {
            div class="section-heading" {
                div {
                    p class="eyebrow" { "PAYMENT SUPPORT" }
                    h2 id="lookup-heading" { "Reference lookup" }
                }
                p class="heading-note" {
                    "Look up a private Paystack reference to see the receipt, amount paid and surplus. Every lookup is audit-logged."
                }
            }
            form class="admin-lookup-form" method="post" action="/admin/lookup" data-busy-label="Looking up…" {
                (csrf_field(data.csrf))
                label class="sr-only" for="payment-reference" { "Private Paystack reference" }
                input class="input" id="payment-reference" name="reference" placeholder="poll-…" autocomplete="off" required;
                button type="submit" class="button button-dark" { "Look up" }
            }
            @if let Some(lookup) = data.lookup {
                dl class="admin-result" {
                    div { dt { "Receipt" } dd class="mono" { (lookup.receipt_id) } }
                    div { dt { "Poll" } dd { (lookup.poll) } }
                    div { dt { "Ballot status" } dd { (logic::ballot_status_label(&lookup.status)) } }
                    div { dt { "Channel" } dd { (lookup.channel) } }
                    div { dt { "Base / requested / paid" } dd { (naira(lookup.base_amount_kobo)) " / " (naira(lookup.requested_amount_kobo)) " / " (logic::money(lookup.actual_amount_kobo)) } }
                    div { dt { "Refund" } dd { (lookup.refund_status.as_deref().map(|s| s.replace('_', " ")).unwrap_or_else(|| "—".into())) } }
                    @if let Some(surplus) = lookup.surplus_kobo {
                        div { dt { "Overpaid surplus" } dd { (naira(surplus)) " — refundable on request" } }
                    }
                }
                @if let Some(surplus) = lookup.surplus_kobo {
                    @if logic::can_refund_surplus(&lookup.status, lookup.actual_amount_kobo, lookup.requested_amount_kobo, lookup.refund_status.as_deref()) {
                        form method="post" action="/admin/refunds/surplus" data-busy-label="Sending…" data-confirm=(format!("Refund the surplus of {} for {}?", naira(surplus), lookup.receipt_id)) {
                            (csrf_field(data.csrf))
                            input type="hidden" name="receipt_id" value=(lookup.receipt_id);
                            button type="submit" class="button button-dark button-small" { "Refund surplus " (naira(surplus)) }
                        }
                    }
                }
            }
        }
    }
}

fn accounts_section(data: &DashboardData<'_>) -> Html {
    html! {
        section class="admin-section" id="accounts" aria-labelledby="accounts-heading" {
            div class="section-heading" {
                div {
                    p class="eyebrow" { "ADMIN ACCOUNTS" }
                    h2 id="accounts-heading" { "Who can sign in" }
                }
                p class="heading-note" {
                    "Password accounts are stored with Argon2 hashes; Google accounts are created on first allowlisted sign-in. Disabling an account ends its live sessions immediately; nobody can disable their own account or the last active admin."
                }
            }
            @if data.accounts.is_empty() {
                p class="empty-note" { "No admin accounts are loaded." }
            } @else {
                div class="admin-account-list" {
                    @for account in data.accounts {
                        article class="admin-account-row" {
                            div {
                                strong {
                                    (account.username)
                                    @if account.id == data.overview.current_admin_id { " · You" }
                                }
                                span { @if account.active == 1 { "Active" } @else { "Disabled" } }
                            }
                            div class="account-meta" { span { "Created" } strong { (logic::format_time(account.created_at)) } }
                            div class="account-meta" {
                                span { "Last sign-in" }
                                strong {
                                    @if let Some(last) = account.last_login_at { (logic::format_time(last)) } @else { "Never" }
                                }
                            }
                            @if account.id == data.overview.current_admin_id {
                                span class="muted" { "This session" }
                            } @else if account.active == 1 {
                                form method="post" action=(format!("/admin/accounts/{}/active", account.id)) data-busy-label="Updating…" data-confirm=(format!("Disable {}? Their live sessions end immediately.", account.username)) {
                                    (csrf_field(data.csrf))
                                    input type="hidden" name="active" value="false";
                                    button type="submit" class="button button-danger button-small" { "Disable" }
                                }
                            } @else {
                                form method="post" action=(format!("/admin/accounts/{}/active", account.id)) data-busy-label="Updating…" {
                                    (csrf_field(data.csrf))
                                    input type="hidden" name="active" value="true";
                                    button type="submit" class="button button-outline button-small" { "Enable" }
                                }
                            }
                        }
                    }
                }
            }
            form class="admin-create-account" method="post" action="/admin/password" data-busy-label="Changing…" {
                (csrf_field(data.csrf))
                h3 { "Change your password" }
                p class="muted" { "Signed in as " strong { (data.username) } ". Enter the current password, then choose a new one of at least 16 characters. Other sessions for this account are signed out." }
                label class="field-label" for="current-admin-password" { "Current password" }
                input class="input" id="current-admin-password" name="current_password" type="password" autocomplete="current-password" required;
                label class="field-label" for="change-admin-password" { "New password" }
                input class="input" id="change-admin-password" name="new_password" type="password" autocomplete="new-password" aria-describedby="new-admin-password-change-hint" required;
                p class="muted" id="new-admin-password-change-hint" { "At least 16 characters. It is hashed on the server and never shown again." }
                label class="field-label" for="change-admin-password-confirm" { "Confirm new password" }
                input class="input" id="change-admin-password-confirm" name="new_password_confirm" type="password" autocomplete="new-password" required;
                button type="submit" class="button button-outline" { "Change password" }
            }
            form class="admin-create-account" method="post" action="/admin/accounts" data-busy-label="Creating…" {
                (csrf_field(data.csrf))
                h3 { "Create an admin account" }
                label class="field-label" for="new-admin-user" { "Username" }
                input class="input" id="new-admin-user" name="username" autocomplete="off" required;
                label class="field-label" for="new-admin-password" { "Password" }
                input class="input" id="new-admin-password" name="password" type="password" autocomplete="new-password" aria-describedby="new-admin-password-hint" required;
                p class="muted" id="new-admin-password-hint" { "At least 16 characters. It is hashed on the server and never shown again." }
                label class="field-label" for="new-admin-password-confirm" { "Confirm password" }
                input class="input" id="new-admin-password-confirm" name="password_confirm" type="password" autocomplete="new-password" required;
                button type="submit" class="button button-dark" { "Create account" }
            }
        }
    }
}

fn audit_section(data: &DashboardData<'_>) -> Html {
    let audit_pages = if data.audit_per_page > 0 {
        ((data.audit_total + data.audit_per_page - 1) / data.audit_per_page).max(1)
    } else {
        1
    };
    html! {
        section class="admin-section" id="audit" aria-labelledby="audit-heading" {
            div class="section-heading" {
                div {
                    p class="eyebrow" { "AUDIT TRAIL" }
                    h2 id="audit-heading" { "Operator actions" }
                }
                p class="heading-note" { "Every console action is written here with the admin account that made it." }
            }
            @if data.audit.is_empty() {
                p class="empty-note" { "No audit entries yet." }
            } @else {
                div class="table-wrap" role="region" aria-label="Operator actions audit trail" tabindex="0" {
                    table class="data-table admin-audit-table" {
                        thead {
                            tr {
                                th scope="col" { "When" }
                                th scope="col" { "Admin" }
                                th scope="col" { "Action" }
                                th scope="col" { "Target" }
                                th scope="col" { "Detail" }
                            }
                        }
                        tbody {
                            @for row in data.audit {
                                tr {
                                    td { (logic::format_time(row.created_at)) }
                                    td { (row.username) }
                                    td class="mono" { (row.action) }
                                    td class="mono" { (row.target) }
                                    td class="mono admin-detail" { (row.detail) }
                                }
                            }
                        }
                    }
                }
                @if audit_pages > 1 {
                    nav class="pagination" aria-label="Audit pages" {
                        @if data.audit_page > 1 {
                            a class="text-link" href=(format!("?page={}#audit", data.audit_page - 1)) { "← Newer" }
                        }
                        span { "Page " (data.audit_page) " of " (audit_pages) }
                        @if data.audit_page < audit_pages {
                            a class="text-link" href=(format!("?page={}#audit", data.audit_page + 1)) { "Older →" }
                        }
                    }
                }
            }
        }
    }
}

fn signals_section(data: &DashboardData<'_>) -> Html {
    html! {
        section class="admin-section" id="signals" aria-labelledby="signals-heading" {
            div class="section-heading" {
                div {
                    p class="eyebrow" { "SOFT ABUSE SIGNALS" }
                    h2 id="signals-heading" { "Repeated device tokens" }
                }
                p class="heading-note" {
                    "Election-scoped HMAC token repeats only. These counts do not identify a person and never block a ballot."
                }
            }
            @if data.risk_signals.is_empty() {
                p class="empty-note" { "No repeated device tokens recorded." }
            } @else {
                ul class="admin-signals-list" {
                    @for signal in data.risk_signals {
                        li {
                            strong { (signal.poll) }
                            span { (signal.repeated_device_groups) " repeated groups · " (signal.ballots_with_repeats) " ballots" }
                        }
                    }
                }
            }
        }
    }
}

pub fn dashboard(data: &DashboardData<'_>) -> Html {
    let notice_text = data.notice.and_then(logic::notice_message);
    html! {
        section class="admin-page wrap" {
            p class="eyebrow" { "RESTRICTED AREA · OPERATOR ACCESS" }
            h1 { "Operations console" }
            p class="admin-intro" {
                "Run the poll from here: store your Paystack keys and Google sign-in credentials, toggle payments, schedule and launch sign-offs, verify rosters, manage who can sign in, look up a private payment reference, handle refunds, and read the audit trail. Candidate records cannot be edited here, and saved keys are never shown in full."
            }
            @if let Some(message) = notice_text {
                p class="success-note" role="status" { (message) }
            }
            @if let Some(message) = data.error {
                p class="form-error" role="alert" { (message) }
            }
            div class="admin-toolbar" {
                span {
                    span class="status-dot" {}
                    "Signed in as " strong { (data.username) } " · session expires after 8 hours"
                }
                form method="post" action="/admin/logout" data-busy-label="Signing out…" {
                    (csrf_field(data.csrf))
                    button type="submit" class="button button-outline button-small" { "Sign out" }
                }
            }
            (status_chips(data.overview))
            nav class="admin-nav" aria-label="Console sections" {
                a href="#revenue" { "Revenue" }
                a href="#secrets" { "Keys" }
                a href="#settings" { "Controls" }
                a href="#elections" { "Polls" }
                a href="#refunds" { "Refunds" }
                a href="#lookup" { "Lookup" }
                a href="#accounts" { "Accounts" }
                a href="#audit" { "Audit" }
            }
            (revenue_section(data))
            (secrets_section(data))
            (settings_section(data))
            (elections_section(data))
            (refunds_section(data))
            (lookup_section(data))
            (accounts_section(data))
            (audit_section(data))
            (signals_section(data))
        }
    }
}
