-- Indexes for the predicates the reconciliation worker evaluates every five
-- minutes. Neither existed: both passes scanned the whole table. That is fine at
-- a few thousand rows and not fine during a poll window with real traffic.
CREATE INDEX IF NOT EXISTS ballots_status_created ON ballots(status, created_at);

CREATE INDEX IF NOT EXISTS payments_refund_reconcile ON payments(refund_status, updated_at);
