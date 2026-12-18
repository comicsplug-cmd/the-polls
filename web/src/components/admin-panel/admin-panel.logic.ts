import type { SettingGroup } from "./admin-panel.types";

export const SETTING_GROUPS: SettingGroup[] = [
  {
    title: "Payments & schedule",
    blurb: "Operates the poll day to day. Every switch applies immediately and is recorded against your admin account.",
    items: [
      { key: "paid_polling_enabled", label: "Paid polling", help: "Master switch for checkout. In live mode it still needs every launch sign-off below." },
      { key: "demo_mode", label: "Test mode", help: "Paystack test keys only. Bypasses roster and schedule gates for rehearsal; no real money moves." },
      { key: "open_polls_now", label: "Open polls early", help: "Ignores the scheduled opening time. Closing time and force-close still apply." },
      { key: "fee_pass_through_confirmed", label: "Paystack fee pass-through", help: "The Paystack fee is added to the payer total and shown in full before payment." },
    ],
  },
  {
    title: "Launch sign-offs",
    blurb: "The attestations live mode legally depends on. Turning these on is signing them off — each one is audit-logged.",
    items: [
      { key: "terms_approved", label: "Terms published", help: "Final terms are published, not draft." },
      { key: "legal_review_approved", label: "Legal review", help: "Legal review of the paid mock poll is complete." },
      { key: "paystack_live_approved", label: "Paystack live approval", help: "The live Paystack account is approved for this use." },
      { key: "roster_verification_approved", label: "Candidate roster verified", help: "Rosters checked against the current official INEC lists." },
      { key: "payment_refund_rehearsals_complete", label: "Payment & refund rehearsals", help: "Card, transfer and refund paths have been rehearsed end to end." },
      { key: "production_domain_configured", label: "Permanent domain", help: "The permanent production domain is configured over HTTPS." },
      { key: "backups_and_restore_verified", label: "Backup & restore verified", help: "Database backup and restore have been verified." },
      { key: "refund_reserve_ready", label: "Refund reserve ready", help: "Funds are reserved to cover refunds and provider fees." },
      { key: "admin_controls_verified", label: "Admin controls verified", help: "Accounts, sessions and the audit trail have been checked." },
    ],
  },
];

export function formatKobo(kobo: number): string {
  return `₦${(kobo / 100).toFixed(2)}`;
}
