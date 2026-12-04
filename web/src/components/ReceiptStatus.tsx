"use client";

import Link from "next/link";
import { useEffect, useState } from "react";
import { humanStatus, isTerminalReceiptStatus, receiptStatusLabel } from "@/lib/receipt-status";

type Receipt = { receipt_id: string; ballot_code?: string | null; poll: string; status: string; created_at: string; counted_at?: string | null };

export function ReceiptStatus({ receiptId }: { receiptId: string }) {
  const [receipt, setReceipt] = useState<Receipt | null>(null);
  const [problem, setProblem] = useState<"missing" | "invalid" | null>(null);
  const [loaded, setLoaded] = useState(false);

  useEffect(() => {
    let live = true;
    const refresh = async () => {
      if (!live) return;
      try {
        const response = await fetch(`/api/receipt/${encodeURIComponent(receiptId)}`, { cache: "no-store" });
        if (!live) return;
        if (response.ok) {
          const next = await response.json() as Receipt;
          setReceipt(next);
          setProblem(null);
          setLoaded(true);
          // Terminal states never change; stop fetching and let the page settle.
          if (isTerminalReceiptStatus(next.status)) {
            live = false;
          }
        } else if (response.status === 404) {
          setProblem("missing");
          setLoaded(true);
          live = false;
        } else if (response.status === 400) {
          // A malformed identifier can never resolve; stop retrying.
          setProblem("invalid");
          setLoaded(true);
          live = false;
        }
      } catch { /* Retry on the next refresh. */ }
    };
    void refresh();
    const timer = window.setInterval(refresh, 8_000);
    return () => { live = false; window.clearInterval(timer); };
  }, [receiptId]);

  if (problem) return <section className="receipt-page wrap">
    <p className="eyebrow">{problem === "invalid" ? "RECEIPT ID NOT RECOGNISED" : "RECEIPT NOT FOUND"}</p>
    <h1>{problem === "invalid" ? "That code does not look right." : "We could not find this receipt."}</h1>
    <p className="receipt-copy">{problem === "invalid"
      ? "A receipt ID starts with pr_ followed by 32 hexadecimal characters. A ballot code looks like TP26-1A2B3C4D-5E6F7A8B, and is created only after Paystack confirms a payment."
      : "No ballot matches that identifier. If you paid by transfer, the receipt is ready as soon as checkout creates it — check the link you were shown before paying."}</p>
    <div className="receipt-actions"><Link href="/find" className="button button-dark">Try another code</Link><Link href="/" className="text-link">Back to The Polls</Link></div>
  </section>;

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
    <p className="receipt-privacy">This receipt does not store or display your candidate choice or payment reference. Sharing this page will not reveal either. The ballot code is derived from your verified Paystack transaction and can be used to find this page again.</p>
    <div className="receipt-actions"><Link href="/" className="button button-outline">Back to The Polls</Link><Link href="/find" className="text-link">Find another receipt →</Link></div>
  </section>;
}
