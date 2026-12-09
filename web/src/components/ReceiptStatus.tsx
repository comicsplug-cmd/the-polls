"use client";

import Link from "next/link";
import { useEffect, useState } from "react";
import { humanStatus, isTerminalReceiptStatus, receiptStatusLabel } from "@/lib/receipt-status";

type Receipt = { receipt_id: string; ballot_code?: string | null; poll: string; status: string; created_at: string; counted_at?: string | null };
type Problem = "missing" | "invalid" | "unavailable";

/** Poll quickly while the payer is watching, then back off, then stop. */
const FAST_POLL_MS = 8_000;
const SLOW_POLL_MS = 60_000;
const SLOW_AFTER_MS = 2 * 60_000;
const STALL_AFTER_MS = 15 * 60_000;
/** Consecutive transport/5xx failures before the page says so out loud. */
const FAILURES_BEFORE_UNAVAILABLE = 4;

const PROBLEM_COPY: Record<Problem, { eyebrow: string; title: string; icon: string; text: string }> = {
  missing: {
    eyebrow: "RECEIPT NOT FOUND",
    title: "We could not find this receipt.",
    icon: "?",
    text: "No ballot matches that identifier. If you paid by transfer, the receipt is ready as soon as checkout creates it — check the link you were shown before paying.",
  },
  invalid: {
    eyebrow: "RECEIPT ID NOT RECOGNISED",
    title: "That code does not look right.",
    icon: "?",
    text: "A receipt ID starts with pr_ followed by 32 hexadecimal characters. A ballot code looks like TP26-1A2B3C4D-5E6F7A8B, and is created only after Paystack confirms a payment.",
  },
  unavailable: {
    eyebrow: "COUNT SERVICE UNAVAILABLE",
    title: "We cannot check this receipt right now.",
    icon: "!",
    text: "The count service did not respond. Your payment and your ballot are unaffected — nothing is lost while this page cannot reach the server. Try again in a moment.",
  },
};

export function ReceiptStatus({ receiptId }: { receiptId: string }) {
  const [receipt, setReceipt] = useState<Receipt | null>(null);
  const [problem, setProblem] = useState<Problem | null>(null);
  const [loaded, setLoaded] = useState(false);
  const [stalled, setStalled] = useState(false);

  useEffect(() => {
    let live = true;
    let timer: number | undefined;
    let failures = 0;
    const startedAt = Date.now();
    const refresh = async () => {
      if (!live) return;
      let keepGoing = true;
      try {
        const response = await fetch(`/api/receipt/${encodeURIComponent(receiptId)}`, { cache: "no-store" });
        if (!live) return;
        if (response.ok) {
          const next = await response.json() as Receipt;
          setReceipt(next);
          setProblem(null);
          setLoaded(true);
          failures = 0;
          // Terminal states never change; stop fetching and let the page settle.
          if (isTerminalReceiptStatus(next.status)) {
            live = false;
            keepGoing = false;
          }
        } else if (response.status === 404) {
          setProblem("missing");
          setLoaded(true);
          live = false;
          keepGoing = false;
        } else if (response.status === 400) {
          // A malformed identifier can never resolve; stop retrying.
          setProblem("invalid");
          setLoaded(true);
          live = false;
          keepGoing = false;
        } else {
          // A proxy or upstream fault. Retrying is right, but a page that spins
          // forever cannot be distinguished from one that is still waiting on
          // Paystack, so after a few attempts it says which it is.
          failures += 1;
        }
      } catch {
        failures += 1;
      }

      if (!keepGoing || !live) return;
      if (failures >= FAILURES_BEFORE_UNAVAILABLE) {
        setProblem("unavailable");
        setLoaded(true);
        live = false;
        return;
      }
      // A tab left open on a pending receipt used to poll every eight seconds
      // forever — 450 requests an hour, per tab. Slow down after two minutes and
      // stop entirely after fifteen, with a manual refresh offered instead.
      const elapsed = Date.now() - startedAt;
      if (elapsed >= STALL_AFTER_MS) {
        setStalled(true);
        return;
      }
      timer = window.setTimeout(refresh, elapsed >= SLOW_AFTER_MS ? SLOW_POLL_MS : FAST_POLL_MS);
    };
    void refresh();
    return () => { live = false; if (timer) window.clearTimeout(timer); };
  }, [receiptId]);

  if (problem) {
    const copy = PROBLEM_COPY[problem];
    return <section className="receipt-page wrap">
      <p className="eyebrow">{copy.eyebrow}</p>
      <span className={`receipt-icon ${problem === "unavailable" ? "receipt-icon-alert" : ""}`} aria-hidden="true">{copy.icon}</span>
      <h1>{copy.title}</h1>
      <p className="receipt-copy">{copy.text}</p>
      <div className="receipt-actions">
        {problem === "unavailable"
          ? <button type="button" className="button button-dark" onClick={() => window.location.reload()}>Try again</button>
          : <Link href="/find" className="button button-dark">Try another code</Link>}
        <Link href="/" className="text-link">Back to The Polls</Link>
      </div>
    </section>;
  }

  if (!loaded) return <section className="receipt-page wrap">
    <p className="eyebrow">PRIVATE RECEIPT · CANDIDATE BLIND</p>
    <span className="receipt-icon" aria-hidden="true">…</span>
    <h1>Looking up your receipt.</h1>
    <p className="receipt-copy">Checking the candidate-blind status of this ballot with the poll server. This page updates automatically.</p>
  </section>;

  const status = receiptStatusLabel(receipt?.status);
  return <section className="receipt-page wrap">
    <p className="eyebrow">PRIVATE RECEIPT · CANDIDATE BLIND</p>
    <span className={`receipt-icon ${receipt?.status === "counted" ? "receipt-icon-good" : ""}`} aria-hidden="true">{receipt?.status === "counted" ? "✓" : "…"}</span>
    <h1>{status.title}</h1>
    <p className="receipt-copy">{status.text}</p>
    <dl className="receipt-details">
      <div><dt>Poll</dt><dd>{receipt?.poll || "Loading poll"}</dd></div>
      <div><dt>Receipt ID</dt><dd className="receipt-id">{receipt?.receipt_id || receiptId}</dd></div>
      {receipt?.ballot_code ? <div><dt>Ballot code</dt><dd className="receipt-id">{receipt.ballot_code}</dd></div> : null}
      <div><dt>Status</dt><dd>{humanStatus(receipt?.status)}</dd></div>
      {receipt?.counted_at ? <div><dt>Counted at</dt><dd>{new Date(receipt.counted_at).toLocaleString("en-NG", { timeZone: "Africa/Lagos" })}</dd></div> : null}
    </dl>
    {stalled ? <p className="muted" role="status">Still waiting on the payment provider. This page has stopped checking automatically — <button type="button" className="text-link" onClick={() => window.location.reload()}>refresh to check again</button>.</p> : null}
    <p className="receipt-privacy">This receipt does not store or display your candidate choice or payment reference. Sharing this page will not reveal either. The ballot code is derived from your verified Paystack transaction and can be used to find this page again.</p>
    <div className="receipt-actions"><Link href="/" className="button button-outline">Back to The Polls</Link><Link href="/find" className="text-link">Find another receipt →</Link></div>
  </section>;
}
