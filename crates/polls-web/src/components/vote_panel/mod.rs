use maud::{Html, html};
use polls_core::config::COUNTRIES;
use polls_core::domain::{Candidate, Election, NIGERIAN_STATES, PollState};

pub mod logic;

pub struct VotePanelData<'a> {
    pub election: &'a Election,
    pub candidates: &'a [Candidate],
    pub state: PollState,
    pub demo: bool,
    pub terms_version: &'a str,
    pub error: Option<&'a str>,
}

fn option(value: &str, label: &str) -> Html {
    html! { option value=(value) { (label) } }
}

pub fn render(data: &VotePanelData<'_>) -> Html {
    let election = data.election;
    if data.state != PollState::Open {
        return html! {
            section class="vote-panel" aria-label="Ballot access" {
                div class="vote-notice" role="status" {
                    span class="vote-notice-icon" aria-hidden="true" { "◷" }
                    div {
                        strong { (logic::state_heading(data.state)) }
                        span { (logic::state_body(data.state, election.open_at, election.roster_status)) }
                    }
                }
                @if !data.candidates.is_empty() {
                    div class="roster-static" {
                        p class="eyebrow" { "ON THE BALLOT" }
                        ol class="roster-static-list" aria-label="Candidate tickets" {
                            @for candidate in data.candidates {
                                li {
                                    span class="party-tag" { (candidate.party) }
                                    span class="candidate-option-name" {
                                        (candidate.name)
                                        small { (candidate.running_mate.as_deref().unwrap_or("Running mate not listed")) }
                                    }
                                }
                            }
                        }
                    }
                } @else {
                    p class="empty-candidate-list" { "Candidate names will appear here after the roster has been published and checked." }
                }
                div class="locked-checkout" {
                    p class="eyebrow" { "PAYMENT" }
                    strong { "Secure payment is locked until voting opens." }
                    span { "When open, choose card or Pay with Transfer. The ₦100 base price and Paystack fee will be shown before payment." }
                }
            }
        };
    }

    html! {
        form class="vote-form" action="/vote" method="post" data-busy-label="Opening secure payment…" {
            input type="hidden" name="election" value=(election.slug);
            input type="hidden" name="terms_version" value=(data.terms_version);
            @if let Some(error) = data.error {
                p class="form-error" role="alert" { (error) }
            }
            p class="form-lede" {
                "Select one candidate from the official source list. A ballot costs " strong { "₦100" }
                " plus Paystack’s fee, shown before you confirm."
            }
            @if data.candidates.is_empty() {
                p class="empty-candidate-list" { "Candidate names will appear here after the roster has been published and checked." }
            } @else {
                @if data.candidates.len() > 8 {
                    label class="candidate-search-label" for="candidate-search" {
                        "Find a candidate or party"
                        input class="input" id="candidate-search" type="search" data-candidate-filter="candidate-list" placeholder="Search names or party codes" autocomplete="off";
                    }
                }
                fieldset class="candidate-options" id="candidate-list" {
                    legend class="candidate-legend" {
                        "Candidate tickets "
                        span data-candidate-count { (data.candidates.len()) " of " (data.candidates.len()) }
                    }
                    @for candidate in data.candidates {
                        @let search_text = format!(
                            "{} {} {}",
                            candidate.name,
                            candidate.party,
                            candidate.running_mate.as_deref().unwrap_or("")
                        );
                        label class="candidate-option" data-candidate=(search_text) {
                            input type="radio" name="candidate_party" value=(candidate.party) required;
                            span class="party-tag" { (candidate.party) }
                            span class="candidate-option-name" {
                                (candidate.name)
                                small { (candidate.running_mate.as_deref().unwrap_or("Running mate not listed")) }
                            }
                            span class="candidate-choice-mark" aria-hidden="true" {}
                        }
                    }
                }
                p class="empty-candidate-list" id="candidate-list-empty" hidden { "No candidate matches that search. Try a name or party code." }
            }
            div class="vote-extras" {
                h3 { "Payment and location" }
                p class="form-help" { "Location is optional. Paystack hosts the secure payment page; candidate choice is never sent to Paystack." }
                label class="field-label" for="country" { "Country " span { "Optional" } }
                select class="input" id="country" name="country_code" {
                    (option("", "Not specified"))
                    @for (code, name) in COUNTRIES {
                        (option(code, name))
                    }
                }
                label class="field-label" for="state" { "State or territory (Nigeria) " span { "Optional" } }
                select class="input" id="state" name="state_code" {
                    (option("", "Not specified"))
                    @for (code, name) in NIGERIAN_STATES {
                        (option(code, name))
                    }
                }
                fieldset class="channel-select" {
                    legend class="field-label" { "Choose a payment method" }
                    label class="channel-option" {
                        input type="radio" name="channel" value="card" checked;
                        span {
                            strong { "Paystack checkout" }
                            small { "Card, bank transfer or USSD, whichever Paystack enables; the fee is shown before you pay." }
                        }
                    }
                    label class="channel-option" {
                        input type="radio" name="channel" value="transfer";
                        span {
                            strong { "Pay with Transfer" }
                            small { "One-time account, valid for one hour. " (logic::transfer_total_note()) }
                        }
                    }
                }
            }
            div class="checkout-step" {
                h3 { "Review and continue" }
                p class="price-note" {
                    strong { "₦100 base ballot price." } " Paystack’s fee is added to your total and shown before you confirm payment."
                }
                label class="terms-check" {
                    input type="checkbox" name="accepted_terms" value="1" required;
                    span { "I agree to the " a href="/terms" target="_blank" rel="noopener noreferrer" { "terms" } " and understand this is a mock poll, not an official election." }
                }
            }
            button type="submit" class="button button-dark button-full ballot-submit" { "Continue to payment" }
            p class="submit-hint" { (logic::submit_hint(data.state)) }
            @if data.demo {
                p class="demo-inline" { "Test mode · Paystack test keys · no real money is charged." }
            }
            p class="privacy-inline" { "We do not ask for your name, phone number, NIN, or bank account details." }
        }
    }
}
