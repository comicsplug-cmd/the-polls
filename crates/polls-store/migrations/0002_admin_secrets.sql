-- Admin-console managed secrets and short-lived OAuth states.
-- Secrets are stored encrypted (AEAD, nonce-prefixed) and are never returned
-- to the browser; the console only shows a non-sensitive hint and the source.

CREATE TABLE admin_secrets (
  key TEXT PRIMARY KEY,
  ciphertext TEXT NOT NULL,
  hint TEXT NOT NULL DEFAULT '',
  updated_by INTEGER REFERENCES admins(id),
  updated_at INTEGER NOT NULL
);

CREATE TABLE oauth_states (
  state_hash TEXT PRIMARY KEY,
  expires_at INTEGER NOT NULL,
  created_at INTEGER NOT NULL
);
CREATE INDEX oauth_states_expires ON oauth_states(expires_at);
