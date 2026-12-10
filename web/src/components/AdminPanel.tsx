"use client";

import { FormEvent, useState } from "react";
import { formatDate } from "@/lib/format";

type Refund = { receipt_id: string; election: string; status: string; actual_amount_kobo?: number | null; refund_status?: string | null; refund_reference?: string | null };
type Lookup = { receipt_id: string; poll: string; status: string; base_amount_kobo?: number; actual_amount_kobo?: number | null; surplus_kobo?: number | null; refund_status?: string | null };
type RiskSignal = { poll: string; repeated_device_groups: number; ballots_with_repeats: number };
type OverviewElection = { slug: string; title: string; open_at: string; close_at: string; included: number; roster_status: string; force_closed_at?: string | null; counted: number; awaiting_payment: number; refunds: number };
type Overview = { mode: string; demo_mode: boolean; open_polls_now: boolean; paystack_key_mode: "test" | "live" | "unknown" | "missing"; payments_ready: boolean; launch_gates_complete: boolean; terms_version: string; elections: OverviewElection[] };
type SettingItem = { key: string; enabled: boolean; source: string };
type AdminAccount = { id: number; username: string; active: number; created_at?: string | null; last_login_at?: string | null };

const SETTING_GROUPS: { title: string; blurb: string; items: { key: string; label: string; help: string }[] }[] = [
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

export function AdminPanel() {
  const [csrf, setCsrf] = useState("");
  const [signedIn, setSignedIn] = useState(false);
  const [username, setUsername] = useState("admin");
  const [password, setPassword] = useState("");
  const [reference, setReference] = useState("");
  const [lookup, setLookup] = useState<Lookup | null>(null);
  const [refunds, setRefunds] = useState<Refund[]>([]);
  const [signals, setSignals] = useState<RiskSignal[]>([]);
  const [overview, setOverview] = useState<Overview | null>(null);
  const [settings, setSettings] = useState<SettingItem[]>([]);
  const [accounts, setAccounts] = useState<AdminAccount[]>([]);
  const [currentAdminId, setCurrentAdminId] = useState<number | null>(null);
  const [newUsername, setNewUsername] = useState("");
  const [newPassword, setNewPassword] = useState("");
  const [newPasswordConfirm, setNewPasswordConfirm] = useState("");
  const [notice, setNotice] = useState("");
  const [error, setError] = useState("");

  async function call(path: string, body?: unknown) {
    const response = await fetch(`/api/admin/${path}`, {
      method: body ? "POST" : "GET",
      credentials: "include",
      headers: { ...(body ? { "content-type": "application/json" } : {}), ...(csrf ? { "x-csrf-token": csrf } : {}) },
      ...(body ? { body: JSON.stringify(body) } : {}),
    });
    const data = await response.json();
    if (!response.ok) throw new Error(data.error || "Admin request failed");
    return data;
  }

  async function load() {
    try {
      const [refundData, signalData, overviewData] = await Promise.all([call("refunds"), call("risk-signals"), call("overview")]);
      setRefunds(refundData.refunds || []); setSignals(signalData.signals || []); setOverview(overviewData); setSignedIn(true);
      if (overviewData.csrf_token) setCsrf(overviewData.csrf_token);
      if (overviewData.settings) setSettings(overviewData.settings);
      if (overviewData.current_admin_id) setCurrentAdminId(overviewData.current_admin_id);
      const [settingsData, accountsData] = await Promise.all([
        call("settings").catch(() => null),
        call("accounts").catch(() => null),
      ]);
      if (settingsData?.settings) setSettings(settingsData.settings);
      if (accountsData?.accounts) {
        setAccounts(accountsData.accounts);
        if (accountsData.current_admin_id) setCurrentAdminId(accountsData.current_admin_id);
      }
    }
    catch { setSignedIn(false); }
  }

  async function login(event: FormEvent) {
    event.preventDefault(); setError(""); setNotice("");
    try {
      const response = await fetch("/api/admin/login", { method: "POST", credentials: "include", headers: { "content-type": "application/json" }, body: JSON.stringify({ username, password }) });
      const data = await response.json();
      if (!response.ok) throw new Error(data.error || "Login failed");
      setCsrf(data.csrf_token); setPassword(""); setSignedIn(true); setNotice("Signed in to the restricted admin console.");
      const [refundsResponse, signalsResponse, overviewResponse] = await Promise.all([
        fetch("/api/admin/refunds", { credentials: "include" }),
        fetch("/api/admin/risk-signals", { credentials: "include" }),
        fetch("/api/admin/overview", { credentials: "include" }),
      ]);
      if (refundsResponse.ok) setRefunds((await refundsResponse.json()).refunds || []);
      if (signalsResponse.ok) setSignals((await signalsResponse.json()).signals || []);
      if (overviewResponse.ok) {
        const overviewData = await overviewResponse.json();
        setOverview(overviewData);
        // The overview read rotates the CSRF token; writes must use the new one.
        if (overviewData.csrf_token) setCsrf(overviewData.csrf_token);
        if (overviewData.settings) setSettings(overviewData.settings);
        if (overviewData.current_admin_id) setCurrentAdminId(overviewData.current_admin_id);
      }
      const [settingsResponse, accountsResponse] = await Promise.all([
        fetch("/api/admin/settings", { credentials: "include" }),
        fetch("/api/admin/accounts", { credentials: "include" }),
      ]);
      if (settingsResponse.ok) setSettings((await settingsResponse.json()).settings || []);
      if (accountsResponse.ok) {
        const accountsData = await accountsResponse.json();
        setAccounts(accountsData.accounts || []);
        if (accountsData.current_admin_id) setCurrentAdminId(accountsData.current_admin_id);
      }
    } catch (cause) { setError(cause instanceof Error ? cause.message : "Login failed"); }
  }

  async function findPayment(event: FormEvent) {
    event.preventDefault(); setError(""); setNotice(""); setLookup(null);
    try { const data = await call("lookup", { reference }); setLookup(data); }
    catch (cause) { setError(cause instanceof Error ? cause.message : "Lookup failed"); }
  }

  async function refund(receipt_id: string) {
    setError(""); setNotice("");
    try { const data = await call("refund", { receipt_id }); setNotice(data.message); await load(); }
    catch (cause) { setError(cause instanceof Error ? cause.message : "Refund request failed"); }
  }

  async function checkRefund(receipt_id: string) {
    setError(""); setNotice("");
    try { const data = await call("refund-check", { receipt_id }); setNotice(data.message); await load(); }
    catch (cause) { setError(cause instanceof Error ? cause.message : "Could not check refund"); }
  }

  async function forceClose(slug: string) {
    setError(""); setNotice("");
    try { await call("force-close", { election: slug }); setNotice(`${slug} was closed. This action is recorded in the audit trail.`); await load(); }
    catch (cause) { setError(cause instanceof Error ? cause.message : "Could not close poll"); }
  }

  async function reopen(slug: string) {
    setError(""); setNotice("");
    try { await call("reopen-election", { election: slug }); setNotice(`${slug} was reopened. This action is recorded in the audit trail.`); await load(); }
    catch (cause) { setError(cause instanceof Error ? cause.message : "Could not reopen poll"); }
  }

  async function toggleSetting(item: { key: string; label: string }, setting: SettingItem) {
    setError(""); setNotice("");
    try {
      const data = await call("settings", { key: item.key, enabled: !setting.enabled });
      if (data.settings) setSettings(data.settings);
      setNotice(`${item.label} turned ${!setting.enabled ? "on" : "off"}. Recorded against your admin account in the audit trail.`);
      await load();
    } catch (cause) {
      setError(cause instanceof Error ? cause.message : "Could not save the setting");
      await load();
    }
  }

  async function createAccount(event: FormEvent) {
    event.preventDefault(); setError(""); setNotice("");
    if (newPassword !== newPasswordConfirm) { setError("Passwords do not match."); return; }
    if (newPassword.length < 16) { setError("Password must be at least 16 characters."); return; }
    try {
      const data = await call("accounts", { username: newUsername.trim(), password: newPassword });
      setNotice(`Admin account “${data.username}” created. They can sign in now.`);
      setNewUsername(""); setNewPassword(""); setNewPasswordConfirm("");
      await load();
    } catch (cause) { setError(cause instanceof Error ? cause.message : "Could not create the admin account"); }
  }

  async function setAccountActive(account: AdminAccount) {
    setError(""); setNotice("");
    const activate = account.active !== 1;
    try {
      await call(`accounts/${account.id}/active`, { active: activate });
      setNotice(activate ? `${account.username} is active again.` : `${account.username} disabled. Their live sessions end immediately.`);
      await load();
    } catch (cause) { setError(cause instanceof Error ? cause.message : "Could not update the admin account"); }
  }

  async function logout() {
    try { await call("logout", {}); } catch { /* Clear local admin view even if the network drops. */ }
    setSignedIn(false); setCsrf(""); setRefunds([]); setSignals([]); setLookup(null); setSettings([]); setAccounts([]); setCurrentAdminId(null); setNewPassword(""); setNewPasswordConfirm("");
  }

  return <section className="admin-page wrap">
    <p className="eyebrow">RESTRICTED AREA · OPERATOR ACCESS</p><h1>Operations console</h1>
    <p className="admin-intro">Run the poll from here: toggle payments, schedule and launch sign-offs, manage who can sign in, look up a private payment reference, and close or reopen any poll. Candidate records cannot be edited here, and secrets are never entered or shown.</p>
    {error ? <p className="form-error" role="alert">{error}</p> : null}
    {notice ? <p className="success-note" role="status">{notice}</p> : null}
    {!signedIn ? <form className="admin-login" onSubmit={login}>
      <label className="field-label" htmlFor="admin-user">Username</label><input id="admin-user" autoComplete="username" value={username} onChange={(e) => setUsername(e.target.value)} required />
      <label className="field-label" htmlFor="admin-password">Password</label><input id="admin-password" type="password" autoComplete="current-password" value={password} onChange={(e) => setPassword(e.target.value)} required />
      <button className="button button-dark">Sign in</button>
      <p className="muted">Sign in with an admin account, or the bootstrap account configured on the server. Passwords are stored as Argon2 hashes.</p>
    </form> : <>
      <div className="admin-toolbar"><span><span className="status-dot" /> Authenticated session · expires after 8 hours</span><button className="button button-outline" onClick={logout}>Sign out</button></div>
      <div className="admin-control-grid">
        {SETTING_GROUPS.map((group) => (
          <section className="admin-card" key={group.title} aria-label={group.title}>
            <p className="eyebrow">CONSOLE CONTROL</p><h2>{group.title}</h2><p>{group.blurb}</p>
            {group.items.map((item) => {
              const setting = settings.find((entry) => entry.key === item.key);
              if (!setting) return null;
              const id = `setting-${item.key}`;
              return (
                <div className="setting-row" key={item.key}>
                  <div>
                    <label htmlFor={id}>{item.label} <span className="setting-source">{setting.source === "console" ? "Console" : "Environment"}</span></label>
                    <p>{item.help}</p>
                  </div>
                  <input id={id} type="checkbox" role="switch" checked={setting.enabled} onChange={() => void toggleSetting(item, setting)} />
                </div>
              );
            })}
          </section>
        ))}
      </div>
      <p className="muted admin-control-note">Secrets stay out of this console: the Paystack key, HMAC keys and the bootstrap admin hash live in the deployment environment (AWS Secrets Manager). A toggle cannot create a live secret or an HTTPS address, so live checkout still needs those in place. Environment values are the defaults every console switch starts from.</p>

      <section className="admin-overview">
        <div className="section-heading"><div><p className="eyebrow">SYSTEM STATE</p><h2>Poll readiness</h2></div>
          <div className="admin-chips">
            <span className={overview?.demo_mode ? "admin-chip admin-chip-test" : "admin-chip"}>{overview?.mode === "live" ? "LIVE MODE" : "TEST MODE"}</span>
            <span className={overview?.paystack_key_mode === "live" ? "admin-chip admin-chip-good" : "admin-chip"}>{overview?.paystack_key_mode === "live" ? "PAYSTACK LIVE" : overview?.paystack_key_mode === "test" ? "PAYSTACK TEST" : overview?.paystack_key_mode === "missing" ? "PAYSTACK MISSING" : "PAYSTACK UNKNOWN"}</span>
            <span className={overview?.payments_ready ? "admin-chip admin-chip-good" : "admin-chip"}>{overview?.payments_ready ? "CHECKOUT READY" : "CHECKOUT LOCKED"}</span>
            <span className={overview?.open_polls_now ? "admin-chip admin-chip-good" : "admin-chip"}>{overview?.open_polls_now ? "EARLY OPEN" : "SCHEDULED"}</span>
            <span className={overview?.launch_gates_complete ? "admin-chip admin-chip-good" : "admin-chip"}>{overview?.launch_gates_complete ? "ALL GATES SIGNED OFF" : "GATES INCOMPLETE"}</span>
          </div>
        </div>
        <p>Terms version <code>{overview?.terms_version || "loading"}</code>. {overview?.open_polls_now ? "Early-open is active: the scheduled opening time is bypassed, but the close deadline and force-close still apply." : "Polls follow their published opening and closing times."} Test mode accepts Paystack test keys only and bypasses roster and schedule gates for rehearsal.</p>
        <p>Paystack secret is managed by the deployment environment (AWS Secrets Manager), not by this console. It is never entered or displayed here; the chip reports test, live, or missing.</p>
        {overview?.elections.length ? <div className="admin-election-list">{overview.elections.map((election) => <article key={election.slug}>
          <div><strong>{election.title}</strong><span>{election.slug} · roster {election.roster_status.replaceAll("_", " ")}</span></div>
          <div><span>Counted</span><strong>{election.counted.toLocaleString("en-NG")}</strong></div>
          <div><span>Awaiting payment</span><strong>{election.awaiting_payment.toLocaleString("en-NG")}</strong></div>
          <div><span>Refunds</span><strong>{election.refunds.toLocaleString("en-NG")}</strong></div>
          <span className="admin-chip">{election.force_closed_at ? "FORCE-CLOSED" : election.included ? "INCLUDED" : "NOT INCLUDED"}</span>
          {election.force_closed_at
            ? <button className="button button-outline admin-row-action" onClick={() => void reopen(election.slug)}>Reopen</button>
            : <button className="button button-outline admin-row-action" onClick={() => void forceClose(election.slug)}>Close poll</button>}
        </article>)}</div> : <p className="empty-tally">No elections are seeded.</p>}
      </section>
      <section className="admin-card admin-accounts">
        <p className="eyebrow">ADMIN ACCOUNTS</p><h2>Who can sign in</h2>
        <p>Accounts are stored with Argon2 hashes. Disabling an account ends its live sessions immediately, and nobody can disable their own account while signed in.</p>
        {accounts.length ? <div className="admin-account-list">{accounts.map((account) => (
          <article className="admin-account-row" key={account.id}>
            <div><strong>{account.username}{account.id === currentAdminId ? " · You" : ""}</strong><span>{account.active === 1 ? "Active" : "Disabled"}</span></div>
            <div className="account-meta"><span>Created</span><strong>{account.created_at ? formatDate(account.created_at) : "—"}</strong></div>
            <div className="account-meta"><span>Last sign-in</span><strong>{account.last_login_at ? formatDate(account.last_login_at) : "Never"}</strong></div>
            {account.id === currentAdminId
              ? <span className="muted">This session</span>
              : <button className="button button-outline admin-row-action" onClick={() => void setAccountActive(account)}>{account.active === 1 ? "Disable" : "Enable"}</button>}
          </article>
        ))}</div> : <p className="empty-tally">No admin accounts are loaded yet.</p>}
        <form className="admin-create-account" onSubmit={createAccount}>
          <h3>Create an admin account</h3>
          <label className="field-label" htmlFor="new-admin-user">Username</label>
          <input id="new-admin-user" autoComplete="off" value={newUsername} onChange={(e) => setNewUsername(e.target.value)} required />
          <label className="field-label" htmlFor="new-admin-password">Password</label>
          <input id="new-admin-password" type="password" autoComplete="new-password" value={newPassword} onChange={(e) => setNewPassword(e.target.value)} aria-describedby="new-admin-password-hint" required />
          <p className="muted" id="new-admin-password-hint">At least 16 characters. It is hashed on the server and never shown again.</p>
          <label className="field-label" htmlFor="new-admin-password-confirm">Confirm password</label>
          <input id="new-admin-password-confirm" type="password" autoComplete="new-password" value={newPasswordConfirm} onChange={(e) => setNewPasswordConfirm(e.target.value)} required />
          <button className="button button-dark">Create account</button>
        </form>
      </section>

      <div className="admin-grid admin-grid-single">
        <section className="admin-card"><p className="eyebrow">PAYMENT SUPPORT</p><h2>Reference lookup</h2><form className="lookup-form" onSubmit={findPayment}><label className="sr-only" htmlFor="payment-reference">Private Paystack reference</label><input id="payment-reference" value={reference} onChange={(e) => setReference(e.target.value)} placeholder="Private Paystack reference" required /><button className="button button-dark">Look up</button></form>
          {lookup ? <dl className="admin-result"><div><dt>Receipt</dt><dd>{lookup.receipt_id}</dd></div><div><dt>Poll</dt><dd>{lookup.poll}</dd></div><div><dt>Ballot status</dt><dd>{lookup.status}</dd></div><div><dt>Base / paid</dt><dd>₦{((lookup.base_amount_kobo || 0) / 100).toFixed(2)} / {lookup.actual_amount_kobo ? `₦${(lookup.actual_amount_kobo / 100).toFixed(2)}` : "pending"}</dd></div><div><dt>Refund</dt><dd>{lookup.refund_status || "—"}</dd></div>{lookup.surplus_kobo ? <div><dt>Overpaid</dt><dd>₦{(lookup.surplus_kobo / 100).toFixed(2)} — retained, refund on request</dd></div> : null}</dl> : null}
        </section>
      </div>
      <section className="admin-refunds"><div className="section-heading"><div><p className="eyebrow">FOLLOW-UP REQUIRED</p><h2>Refunds</h2></div><button className="button button-outline" onClick={() => void load()}>Refresh list</button></div>
        {refunds.length === 0 ? <p className="empty-tally">No refund requests need attention.</p> : <div className="refund-list">{refunds.map((item) => <article className="refund-row" key={item.receipt_id}><div><strong>{item.election}</strong><span>{item.receipt_id}</span></div><div><span>{item.status.replaceAll("_", " ")}</span><small>{item.refund_status === "needs_attention" ? "Resolve in Paystack, then check status" : item.refund_status || "Never sent — retry to issue it"}</small></div><strong>{item.actual_amount_kobo ? `₦${(item.actual_amount_kobo / 100).toFixed(2)}` : "Amount unavailable"}</strong><div className="refund-actions"><button className="button button-outline" onClick={() => void checkRefund(item.receipt_id)}>Check status</button><button className="button button-dark" disabled={!["failed", "rejected", ""].includes(item.refund_status || "")} onClick={() => void refund(item.receipt_id)}>Retry refund</button></div></article>)}</div>}
      </section>
      <section className="admin-signals"><div className="section-heading"><div><p className="eyebrow">SOFT ABUSE SIGNALS</p><h2>Repeated device tokens</h2></div><button className="button button-outline" onClick={() => void load()}>Refresh</button></div>
        <p>Election-scoped HMAC token repeats only. These counts do not identify a person and never block a ballot.</p>
        {signals.length === 0 ? <p className="empty-tally">No repeated device tokens recorded.</p> : <ul>{signals.map((signal) => <li key={signal.poll}><strong>{signal.poll}</strong><span>{signal.repeated_device_groups} repeated groups · {signal.ballots_with_repeats} ballots</span></li>)}</ul>}
      </section>
    </>}
  </section>;
}
