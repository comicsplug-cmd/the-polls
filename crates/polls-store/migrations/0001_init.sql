-- The Polls schema. All timestamps are Unix seconds (i64 UTC) so range
-- predicates can use indexes directly (no datetime() wrappers).

PRAGMA foreign_keys = ON;

CREATE TABLE elections (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  slug TEXT NOT NULL UNIQUE,
  title TEXT NOT NULL,
  region TEXT NOT NULL,
  election_date TEXT NOT NULL,
  open_at INTEGER NOT NULL,
  close_at INTEGER NOT NULL,
  included INTEGER NOT NULL DEFAULT 0 CHECK (included IN (0, 1)),
  roster_status TEXT NOT NULL CHECK (roster_status IN ('pending_qa', 'ready')),
  source_url TEXT NOT NULL,
  source_label TEXT NOT NULL,
  force_closed_at INTEGER,
  created_at INTEGER NOT NULL
);

CREATE TABLE candidates (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  election_id INTEGER NOT NULL REFERENCES elections(id) ON DELETE CASCADE,
  party TEXT NOT NULL,
  name TEXT NOT NULL,
  running_mate TEXT,
  UNIQUE(election_id, party)
);

CREATE TABLE ballots (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  receipt_id TEXT NOT NULL UNIQUE,
  election_id INTEGER NOT NULL REFERENCES elections(id),
  candidate_id INTEGER REFERENCES candidates(id),
  location TEXT,
  status TEXT NOT NULL CHECK (status IN ('pending','verifying','counted','refund_pending','refunding','refunded','refund_failed','abandoned')),
  accepted_terms_version TEXT,
  accepted_terms_at INTEGER,
  card_fingerprint TEXT,
  device_fingerprint TEXT,
  created_at INTEGER NOT NULL,
  counted_at INTEGER,
  detached_at INTEGER,
  vote_code TEXT UNIQUE,
  verify_claim_id TEXT,
  verify_claim_at INTEGER,
  verify_attempts INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX ballots_election_status ON ballots(election_id, status);
CREATE INDEX ballots_candidate_status ON ballots(candidate_id, status);
CREATE INDEX ballots_status_created ON ballots(status, created_at);
CREATE INDEX ballots_status_verify_claim ON ballots(status, verify_claim_at);

CREATE TABLE payments (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  ballot_id INTEGER NOT NULL UNIQUE REFERENCES ballots(id),
  reference TEXT NOT NULL UNIQUE,
  base_amount_kobo INTEGER NOT NULL CHECK (base_amount_kobo > 0),
  requested_amount_kobo INTEGER NOT NULL CHECK (requested_amount_kobo > 0),
  actual_amount_kobo INTEGER,
  fee_kobo INTEGER,
  currency TEXT NOT NULL DEFAULT 'NGN',
  channel TEXT NOT NULL CHECK (channel IN ('card', 'transfer')),
  provider_transaction_id TEXT UNIQUE,
  paid_at INTEGER,
  transfer_expires_at INTEGER,
  transfer_bank TEXT,
  transfer_account_name TEXT,
  transfer_account_number TEXT,
  authorization_hash TEXT,
  refund_reference TEXT UNIQUE,
  refund_status TEXT CHECK (refund_status IS NULL OR refund_status IN ('pending','processing','processed','failed','rejected','needs_attention')),
  refund_amount_kobo INTEGER,
  refund_last_checked_at INTEGER,
  support_purge_at INTEGER NOT NULL,
  created_at INTEGER NOT NULL,
  updated_at INTEGER NOT NULL
);
CREATE INDEX payments_refund_reconcile ON payments(refund_status, updated_at);
CREATE INDEX payments_created ON payments(created_at);

CREATE TABLE card_locks (
  election_id INTEGER NOT NULL REFERENCES elections(id),
  card_fingerprint TEXT NOT NULL,
  ballot_id INTEGER NOT NULL UNIQUE REFERENCES ballots(id),
  created_at INTEGER NOT NULL,
  PRIMARY KEY (election_id, card_fingerprint)
);

CREATE TABLE webhook_events (
  event_key TEXT PRIMARY KEY,
  event_type TEXT NOT NULL,
  received_at INTEGER NOT NULL
);
CREATE INDEX webhook_events_received ON webhook_events(received_at);

CREATE TABLE admins (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  username TEXT NOT NULL UNIQUE,
  password_hash TEXT NOT NULL,
  active INTEGER NOT NULL DEFAULT 1 CHECK (active IN (0, 1)),
  created_at INTEGER NOT NULL,
  last_login_at INTEGER
);

CREATE TABLE admin_sessions (
  token_hash TEXT PRIMARY KEY,
  admin_id INTEGER NOT NULL REFERENCES admins(id) ON DELETE CASCADE,
  csrf_hash TEXT NOT NULL,
  expires_at INTEGER NOT NULL,
  created_at INTEGER NOT NULL
);
CREATE INDEX admin_sessions_expires ON admin_sessions(expires_at);

CREATE TABLE admin_audit (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  admin_id INTEGER NOT NULL REFERENCES admins(id),
  action TEXT NOT NULL,
  target TEXT NOT NULL,
  created_at INTEGER NOT NULL,
  detail TEXT NOT NULL DEFAULT '{}'
);
CREATE INDEX admin_audit_created ON admin_audit(created_at);

CREATE TABLE tally_archives (
  election_id INTEGER NOT NULL REFERENCES elections(id),
  party TEXT NOT NULL,
  candidate_label TEXT NOT NULL,
  total INTEGER NOT NULL,
  archived_at INTEGER NOT NULL,
  PRIMARY KEY (election_id, party)
);

CREATE TABLE privacy_purge_log (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  detached_ballots INTEGER NOT NULL,
  purged_payments INTEGER NOT NULL,
  ran_at INTEGER NOT NULL
);

CREATE TABLE admin_settings (
  key TEXT PRIMARY KEY,
  value TEXT NOT NULL,
  updated_by INTEGER REFERENCES admins(id),
  updated_at INTEGER NOT NULL
);
