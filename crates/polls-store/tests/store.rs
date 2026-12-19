use polls_core::domain::{BallotStatus, Channel, RosterStatus};
use polls_core::time::now_unix;
use polls_store::admin;
use polls_store::ballots::{self, NewCheckout, SettlementInput, TransferDetailsInput};
use polls_store::elections;
use polls_store::refunds::{self, RefundClaim, RefundKind};
use polls_store::retention::run_retention;
use polls_store::seed;
use polls_store::tallies;
use sqlx::SqlitePool;

async fn setup() -> SqlitePool {
    let pool = polls_store::connect("sqlite::memory:").await.unwrap();
    polls_store::migrate(&pool).await.unwrap();
    seed::seed_elections(&pool).await.unwrap();
    pool
}

async fn president(pool: &SqlitePool) -> (i64, i64) {
    let election = elections::get_election_by_slug(pool, "president-2027")
        .await
        .unwrap()
        .unwrap();
    let candidate_id = elections::find_candidate_id(pool, election.id, "APC")
        .await
        .unwrap()
        .unwrap();
    (election.id, candidate_id)
}

fn checkout<'a>(
    election_id: i64,
    candidate_id: i64,
    receipt_id: &'a str,
    reference: &'a str,
    now: i64,
) -> NewCheckout<'a> {
    NewCheckout {
        receipt_id,
        reference,
        election_id,
        candidate_id,
        location: Some("NG:LA"),
        accepted_terms_version: "2026-12-18",
        accepted_terms_at: now,
        device_fingerprint: Some("device-hash"),
        channel: Channel::Card,
        base_amount_kobo: 10_000,
        requested_amount_kobo: 10_000,
        transfer_expires_at: None,
        support_purge_at: now + 365 * 86_400,
        created_at: now,
    }
}

#[tokio::test]
async fn seeds_elections_with_pending_rosters_and_preserves_operator_signoff() {
    let pool = setup().await;
    seed::seed_admin(&pool, "admin", "hash").await.unwrap();
    let actor = admin::find_admin_by_username(&pool, "admin")
        .await
        .unwrap()
        .unwrap()
        .id;
    let all = elections::list_elections(&pool).await.unwrap();
    assert_eq!(all.len(), 1479);
    assert!(
        all.iter()
            .all(|e| e.roster_status == RosterStatus::PendingQa)
    );

    assert!(
        admin::set_roster_status(
            &pool,
            "lagos-governor-2027",
            RosterStatus::Ready,
            actor,
            100
        )
        .await
        .is_ok()
    );
    seed::seed_elections(&pool).await.unwrap();
    let lagos = elections::get_election_by_slug(&pool, "lagos-governor-2027")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        lagos.roster_status,
        RosterStatus::Ready,
        "re-seeding must not reset roster QA"
    );
    let candidates = elections::list_candidates(&pool, lagos.id).await.unwrap();
    assert!(!candidates.is_empty());
}

#[tokio::test]
async fn bootstrap_admin_hash_refreshes_but_disabled_state_persists() {
    let pool = setup().await;
    seed::seed_admin(&pool, "admin", "hash-one").await.unwrap();
    let admin = admin::find_admin_by_username(&pool, "admin")
        .await
        .unwrap()
        .unwrap();
    assert!(admin.active);
    assert_eq!(admin.password_hash, "hash-one");

    let outcome = admin::set_admin_active(&pool, admin.id, false, 999, 10)
        .await
        .unwrap();
    assert_eq!(outcome, admin::AdminActiveOutcome::LastActive);

    // Add a second admin, then disable the bootstrap account.
    admin::create_admin(&pool, "ops", "hash-ops", admin.id, 10)
        .await
        .unwrap();
    let ops = admin::find_admin_by_username(&pool, "ops")
        .await
        .unwrap()
        .unwrap()
        .id;
    let outcome = admin::set_admin_active(&pool, admin.id, false, ops, 11)
        .await
        .unwrap();
    assert_eq!(outcome, admin::AdminActiveOutcome::Updated);

    seed::seed_admin(&pool, "admin", "hash-two").await.unwrap();
    let refreshed = admin::find_admin_by_username(&pool, "admin")
        .await
        .unwrap()
        .unwrap();
    assert!(
        !refreshed.active,
        "restart must not re-enable a disabled account"
    );
    assert_eq!(refreshed.password_hash, "hash-two");
}

#[tokio::test]
async fn checkout_and_receipt_are_candidate_blind() {
    let pool = setup().await;
    let (election_id, candidate_id) = president(&pool).await;
    let now = now_unix();
    let ballot_id = ballots::create_checkout(
        &pool,
        &checkout(
            election_id,
            candidate_id,
            "pr_0123456789abcdef0123456789abcdef",
            "poll_ref_1",
            now,
        ),
    )
    .await
    .unwrap();
    ballots::update_transfer_details(
        &pool,
        "poll_ref_1",
        &TransferDetailsInput {
            bank: Some("Test Bank"),
            account_name: Some("Polls"),
            account_number: Some("1234567890"),
            expires_at: Some(now + 3600),
        },
    )
    .await
    .unwrap();

    let receipt = ballots::find_receipt(&pool, "pr_0123456789abcdef0123456789abcdef")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(receipt.receipt_id, "pr_0123456789abcdef0123456789abcdef");
    assert_eq!(receipt.status, BallotStatus::Pending);
    assert_eq!(
        receipt.transfer_account_number.as_deref(),
        Some("1234567890")
    );

    // Abandon on provider failure.
    ballots::mark_checkout_abandoned(&pool, ballot_id)
        .await
        .unwrap();
    let receipt = ballots::find_receipt(&pool, "pr_0123456789abcdef0123456789abcdef")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(receipt.status, BallotStatus::Abandoned);
    assert_eq!(receipt.vote_code, None);
}

#[tokio::test]
async fn settlement_claims_once_and_counts_once() {
    let pool = setup().await;
    let (election_id, candidate_id) = president(&pool).await;
    let now = now_unix();
    let ballot_id = ballots::create_checkout(
        &pool,
        &checkout(
            election_id,
            candidate_id,
            "pr_00000000000000000000000000000001",
            "poll_ref_2",
            now,
        ),
    )
    .await
    .unwrap();

    assert!(
        ballots::claim_for_verify(&pool, ballot_id, "claim-a", now, now - 120)
            .await
            .unwrap()
    );
    assert!(
        !ballots::claim_for_verify(&pool, ballot_id, "claim-b", now, now - 120)
            .await
            .unwrap(),
        "second worker must not claim while claim is fresh"
    );

    let input = SettlementInput {
        ballot_id,
        claim_id: "claim-a".into(),
        now,
        provider_transaction_id: 42,
        paid_at: Some(now),
        actual_amount_kobo: 10_000,
        fee_kobo: Some(150),
        authorization_hash: Some("card-hash".into()),
        vote_code: Some("TP27-AAAAAAAA-BBBBBBBB".into()),
        base_ok: true,
        card_lock: Some((election_id, "card-hash".into())),
        event: Some(("event-key-1".into(), "charge.success".into())),
    };
    assert_eq!(
        ballots::apply_settlement(&pool, &input).await.unwrap(),
        ballots::ApplySettlement::Counted
    );
    let receipt = ballots::find_receipt(&pool, "pr_00000000000000000000000000000001")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(receipt.status, BallotStatus::Counted);
    assert_eq!(receipt.vote_code.as_deref(), Some("TP27-AAAAAAAA-BBBBBBBB"));

    // Duplicate event on a fresh ballot returns DuplicateEvent and does not count.
    let ballot_two = ballots::create_checkout(
        &pool,
        &checkout(
            election_id,
            candidate_id,
            "pr_00000000000000000000000000000002",
            "poll_ref_3",
            now,
        ),
    )
    .await
    .unwrap();
    assert!(
        ballots::claim_for_verify(&pool, ballot_two, "claim-c", now, now - 120)
            .await
            .unwrap()
    );
    let dup = SettlementInput {
        ballot_id: ballot_two,
        claim_id: "claim-c".into(),
        provider_transaction_id: 43,
        vote_code: Some("TP27-CCCCCCCC-DDDDDDDD".into()),
        card_lock: Some((election_id, "card-2".into())),
        ..input
    };
    assert_eq!(
        ballots::apply_settlement(&pool, &dup).await.unwrap(),
        ballots::ApplySettlement::DuplicateEvent
    );
    assert!(
        ballots::release_verify_claim(&pool, ballot_two, "claim-c", BallotStatus::Pending)
            .await
            .unwrap()
    );
    let receipt_two = ballots::find_receipt(&pool, "pr_00000000000000000000000000000002")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        receipt_two.status,
        BallotStatus::Pending,
        "released claim returns ballot to pending"
    );
}

#[tokio::test]
async fn duplicate_card_is_refunded_and_does_not_take_a_lock() {
    let pool = setup().await;
    let (election_id, candidate_id) = president(&pool).await;
    let now = now_unix();
    let first = ballots::create_checkout(
        &pool,
        &checkout(
            election_id,
            candidate_id,
            "pr_10000000000000000000000000000001",
            "poll_ref_10",
            now,
        ),
    )
    .await
    .unwrap();
    let second = ballots::create_checkout(
        &pool,
        &checkout(
            election_id,
            candidate_id,
            "pr_10000000000000000000000000000002",
            "poll_ref_11",
            now,
        ),
    )
    .await
    .unwrap();
    assert!(
        ballots::claim_for_verify(&pool, first, "c1", now, now - 120)
            .await
            .unwrap()
    );
    let base = SettlementInput {
        ballot_id: first,
        claim_id: "c1".into(),
        now,
        provider_transaction_id: 100,
        paid_at: Some(now),
        actual_amount_kobo: 10_000,
        fee_kobo: Some(150),
        authorization_hash: Some("same-card".into()),
        vote_code: Some("TP27-11111111-22222222".into()),
        base_ok: true,
        card_lock: Some((election_id, "same-card".into())),
        event: None,
    };
    assert_eq!(
        ballots::apply_settlement(&pool, &base).await.unwrap(),
        ballots::ApplySettlement::Counted
    );
    assert!(
        ballots::claim_for_verify(&pool, second, "c2", now, now - 120)
            .await
            .unwrap()
    );
    let dup = SettlementInput {
        ballot_id: second,
        claim_id: "c2".into(),
        provider_transaction_id: 101,
        vote_code: Some("TP27-33333333-44444444".into()),
        ..base
    };
    assert_eq!(
        ballots::apply_settlement(&pool, &dup).await.unwrap(),
        ballots::ApplySettlement::RefundPending
    );
    let receipt = ballots::find_receipt(&pool, "pr_10000000000000000000000000000002")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(receipt.status, BallotStatus::RefundPending);
    assert_eq!(
        receipt.vote_code, None,
        "a refunded ballot gets no public ballot code"
    );
}

#[tokio::test]
async fn refund_claim_is_atomic_and_retries_with_new_reference() {
    let pool = setup().await;
    let (election_id, candidate_id) = president(&pool).await;
    let now = now_unix();
    let ballot_id = ballots::create_checkout(
        &pool,
        &checkout(
            election_id,
            candidate_id,
            "pr_20000000000000000000000000000001",
            "poll_ref_20",
            now,
        ),
    )
    .await
    .unwrap();
    assert!(
        ballots::claim_for_verify(&pool, ballot_id, "c", now, now - 120)
            .await
            .unwrap()
    );
    let input = SettlementInput {
        ballot_id,
        claim_id: "c".into(),
        now,
        provider_transaction_id: 200,
        paid_at: Some(now),
        actual_amount_kobo: 10_000,
        fee_kobo: None,
        authorization_hash: None,
        vote_code: Some("TP27-55555555-66666666".into()),
        base_ok: false,
        card_lock: None,
        event: None,
    };
    assert_eq!(
        ballots::apply_settlement(&pool, &input).await.unwrap(),
        ballots::ApplySettlement::RefundPending
    );

    let first = refunds::claim_refund(&pool, ballot_id, RefundKind::Full, "rf_first", now)
        .await
        .unwrap();
    let RefundClaim::Claimed(claim) = first else {
        panic!("expected claim, got {first:?}")
    };
    assert_eq!(claim.amount_kobo, 10_000);
    assert_eq!(claim.refund_reference, "rf_first");

    // A concurrent caller sees InProgress and cannot issue a second refund.
    assert!(matches!(
        refunds::claim_refund(&pool, ballot_id, RefundKind::Full, "rf_second", now)
            .await
            .unwrap(),
        RefundClaim::InProgress
    ));

    // Provider reports failure; a retry gets a fresh idempotency reference.
    refunds::update_refund_status(&pool, ballot_id, "failed", RefundKind::Full, now)
        .await
        .unwrap();
    let retry = refunds::claim_refund(&pool, ballot_id, RefundKind::Full, "rf_retry", now + 1)
        .await
        .unwrap();
    let RefundClaim::Claimed(retry_claim) = retry else {
        panic!("expected retry claim")
    };
    assert_eq!(retry_claim.refund_reference, "rf_retry");

    refunds::update_refund_status(&pool, ballot_id, "processed", RefundKind::Full, now + 2)
        .await
        .unwrap();
    let receipt = ballots::find_receipt(&pool, "pr_20000000000000000000000000000001")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(receipt.status, BallotStatus::Refunded);
    assert!(matches!(
        refunds::claim_refund(&pool, ballot_id, RefundKind::Full, "rf_again", now + 3)
            .await
            .unwrap(),
        RefundClaim::AlreadyDone
    ));
}

#[tokio::test]
async fn surplus_refund_is_available_for_counted_overpayment() {
    let pool = setup().await;
    let (election_id, candidate_id) = president(&pool).await;
    let now = now_unix();
    let ballot_id = ballots::create_checkout(
        &pool,
        &checkout(
            election_id,
            candidate_id,
            "pr_30000000000000000000000000000001",
            "poll_ref_30",
            now,
        ),
    )
    .await
    .unwrap();
    assert!(
        ballots::claim_for_verify(&pool, ballot_id, "c", now, now - 120)
            .await
            .unwrap()
    );
    let input = SettlementInput {
        ballot_id,
        claim_id: "c".into(),
        now,
        provider_transaction_id: 300,
        paid_at: Some(now),
        actual_amount_kobo: 11_000,
        fee_kobo: None,
        authorization_hash: None,
        vote_code: Some("TP27-77777777-88888888".into()),
        base_ok: true,
        card_lock: None,
        event: None,
    };
    assert_eq!(
        ballots::apply_settlement(&pool, &input).await.unwrap(),
        ballots::ApplySettlement::Counted
    );
    let lookup = refunds::lookup_payment(&pool, "poll_ref_30")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(lookup.surplus_kobo, Some(1_000));

    let claim = refunds::claim_refund(&pool, ballot_id, RefundKind::Surplus, "rf_surplus", now)
        .await
        .unwrap();
    let RefundClaim::Claimed(data) = claim else {
        panic!("expected surplus claim")
    };
    assert_eq!(data.amount_kobo, 1_000);
    refunds::update_refund_status(&pool, ballot_id, "processed", RefundKind::Surplus, now + 1)
        .await
        .unwrap();
    let receipt = ballots::find_receipt(&pool, "pr_30000000000000000000000000000001")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        receipt.status,
        BallotStatus::Counted,
        "surplus refund leaves a counted ballot counted"
    );
    // A second surplus refund is refused because the refund is already processed.
    assert!(matches!(
        refunds::claim_refund(&pool, ballot_id, RefundKind::Surplus, "rf_again", now + 2)
            .await
            .unwrap(),
        RefundClaim::AlreadyDone
    ));
}

#[tokio::test]
async fn retention_archives_once_and_never_wipes_totals() {
    let pool = setup().await;
    let (election_id, candidate_id) = president(&pool).await;
    let now = now_unix();
    let ballot_id = ballots::create_checkout(
        &pool,
        &checkout(
            election_id,
            candidate_id,
            "pr_40000000000000000000000000000001",
            "poll_ref_40",
            now - 400 * 86_400,
        ),
    )
    .await
    .unwrap();
    sqlx::query("UPDATE ballots SET status='counted', counted_at=?, candidate_id=? WHERE id=?")
        .bind(now - 400 * 86_400)
        .bind(candidate_id)
        .bind(ballot_id)
        .execute(&pool)
        .await
        .unwrap();
    // Move the election close date past 60 days.
    sqlx::query("UPDATE elections SET close_at=? WHERE id=?")
        .bind(now - 61 * 86_400)
        .bind(election_id)
        .execute(&pool)
        .await
        .unwrap();

    let first = run_retention(&pool, now).await.unwrap();
    assert_eq!(first.archived_elections, 1);
    assert_eq!(first.detached_ballots, 1);
    let total: i64 =
        sqlx::query_scalar("SELECT COALESCE(SUM(total),0) FROM tally_archives WHERE election_id=?")
            .bind(election_id)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(total, 1);
    let archived_at: i64 =
        sqlx::query_scalar("SELECT MAX(archived_at) FROM tally_archives WHERE election_id=?")
            .bind(election_id)
            .fetch_one(&pool)
            .await
            .unwrap();

    // Second pass five minutes later must not re-archive or overwrite totals.
    let second = run_retention(&pool, now + 300).await.unwrap();
    assert_eq!(second.archived_elections, 0);
    let total_after: i64 =
        sqlx::query_scalar("SELECT COALESCE(SUM(total),0) FROM tally_archives WHERE election_id=?")
            .bind(election_id)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(
        total_after, 1,
        "archive totals must survive a second retention tick"
    );
    let archived_at_after: i64 =
        sqlx::query_scalar("SELECT MAX(archived_at) FROM tally_archives WHERE election_id=?")
            .bind(election_id)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(archived_at_after, archived_at);

    // The archive wins over live tallies.
    let tally = tallies::load_tally(&pool, election_id, "President of Nigeria")
        .await
        .unwrap();
    assert_eq!(tally.total_counted, 1);

    // After a year the payment support data is purged.
    let purged = run_retention(&pool, now + 400 * 86_400).await.unwrap();
    assert_eq!(purged.purged_payments, 1);
    let payments: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM payments WHERE ballot_id=?")
        .bind(ballot_id)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(payments, 0);
}

#[tokio::test]
async fn list_tallies_returns_every_election_keyed_by_slug() {
    let pool = setup().await;
    let (election_id, candidate_id) = president(&pool).await;
    let now = now_unix();
    let ballot_id = ballots::create_checkout(
        &pool,
        &checkout(
            election_id,
            candidate_id,
            "pr_50000000000000000000000000000001",
            "poll_ref_50",
            now,
        ),
    )
    .await
    .unwrap();
    sqlx::query("UPDATE ballots SET status='counted', counted_at=? WHERE id=?")
        .bind(now)
        .bind(ballot_id)
        .execute(&pool)
        .await
        .unwrap();
    let all = tallies::list_tallies(&pool).await.unwrap();
    assert_eq!(all.len(), 1479);
    let (_, president_tally) = all
        .iter()
        .find(|(slug, _)| slug == "president-2027")
        .unwrap();
    assert_eq!(president_tally.total_counted, 1);
    assert!(
        president_tally
            .results
            .iter()
            .any(|r| r.party == "APC" && r.total == 1)
    );
}

#[tokio::test]
async fn stale_checkouts_expire_but_active_transfers_survive() {
    let pool = setup().await;
    let (election_id, candidate_id) = president(&pool).await;
    let now = now_unix();
    let old = now - 7_200;
    let card = ballots::create_checkout(
        &pool,
        &checkout(
            election_id,
            candidate_id,
            "pr_60000000000000000000000000000001",
            "poll_ref_60",
            old,
        ),
    )
    .await
    .unwrap();
    let mut transfer = checkout(
        election_id,
        candidate_id,
        "pr_60000000000000000000000000000002",
        "poll_ref_61",
        old,
    );
    transfer.channel = Channel::Transfer;
    transfer.transfer_expires_at = Some(now + 600);
    let active_transfer = ballots::create_checkout(&pool, &transfer).await.unwrap();
    let expired = ballots::expire_stale_ballots(&pool, now, 3600)
        .await
        .unwrap();
    assert_eq!(expired, 1);
    let card_receipt = ballots::find_receipt(&pool, "pr_60000000000000000000000000000001")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(card_receipt.status, BallotStatus::Abandoned);
    let transfer_receipt = ballots::find_receipt(&pool, "pr_60000000000000000000000000000002")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(transfer_receipt.status, BallotStatus::Pending);
    let _ = (card, active_transfer);
}

#[tokio::test]
async fn settings_and_election_actions_are_audited() {
    let pool = setup().await;
    seed::seed_admin(&pool, "admin", "hash").await.unwrap();
    let actor = admin::find_admin_by_username(&pool, "admin")
        .await
        .unwrap()
        .unwrap()
        .id;
    admin::save_setting(&pool, "paid_polling_enabled", true, actor, 100)
        .await
        .unwrap();
    let settings = admin::load_settings(&pool).await.unwrap();
    assert_eq!(
        settings,
        vec![("paid_polling_enabled".to_string(), "true".to_string())]
    );

    assert!(
        admin::force_close(&pool, "president-2027", actor, 101)
            .await
            .unwrap()
    );
    assert!(
        !admin::force_close(&pool, "president-2027", actor, 102)
            .await
            .unwrap()
    );
    assert!(
        admin::reopen_election(&pool, "president-2027", actor, 103)
            .await
            .unwrap()
    );

    let audit = admin::list_audit(&pool, 10, 0).await.unwrap();
    let actions: Vec<&str> = audit.iter().map(|a| a.action.as_str()).collect();
    assert!(actions.contains(&"setting_changed"));
    assert!(actions.contains(&"force_close"));
    assert!(actions.contains(&"reopen_election"));
}

#[tokio::test]
async fn sessions_require_active_admin_and_expire() {
    let pool = setup().await;
    seed::seed_admin(&pool, "admin", "hash").await.unwrap();
    let admin = admin::find_admin_by_username(&pool, "admin")
        .await
        .unwrap()
        .unwrap();
    admin::create_session(&pool, "token-hash", admin.id, "csrf-hash", 1000, 100)
        .await
        .unwrap();
    let session = admin::find_session(&pool, "token-hash", 500)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(session.username, "admin");
    assert!(
        admin::find_session(&pool, "token-hash", 1001)
            .await
            .unwrap()
            .is_none(),
        "expired session is rejected"
    );
    admin::create_admin(&pool, "ops", "hash-ops", admin.id, 100)
        .await
        .unwrap();
    let ops = admin::find_admin_by_username(&pool, "ops")
        .await
        .unwrap()
        .unwrap()
        .id;
    admin::set_admin_active(&pool, admin.id, false, ops, 600)
        .await
        .unwrap();
    assert!(
        admin::find_session(&pool, "token-hash", 700)
            .await
            .unwrap()
            .is_none(),
        "disabled admin loses live session"
    );
}

#[tokio::test]
async fn backup_writes_a_consistent_restorable_copy() {
    // Use a file-backed database: VACUUM INTO writes a standalone copy of the
    // live database, which is how production runs.
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("polls.sqlite");
    let source_url = format!("sqlite://{}", source.to_str().unwrap());
    let pool = polls_store::connect(&source_url).await.unwrap();
    polls_store::migrate(&pool).await.unwrap();
    seed::seed_elections(&pool).await.unwrap();
    let dest = dir.path().join("polls-backup.sqlite");
    let dest_str = dest.to_str().unwrap();

    polls_store::backup_database(&pool, dest_str).await.unwrap();
    assert!(dest.exists());

    // The backup opens on its own and holds the same seeded data.
    let restored = polls_store::connect(&format!("sqlite://{dest_str}"))
        .await
        .unwrap();
    let elections = elections::list_elections(&restored).await.unwrap();
    assert!(!elections.is_empty());
    let integrity: String = sqlx::query_scalar("PRAGMA integrity_check")
        .fetch_one(&restored)
        .await
        .unwrap();
    assert_eq!(integrity, "ok");

    // The destination must not already exist: a second backup to the same
    // path fails instead of silently overwriting an earlier copy.
    assert!(polls_store::backup_database(&pool, dest_str).await.is_err());
}
