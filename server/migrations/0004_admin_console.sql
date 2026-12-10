-- Admin console accounts and runtime control.
-- Accounts created in the console live here with Argon2 hashes; the
-- environment bootstrap admin is seeded into the same table at startup.
ALTER TABLE admins ADD COLUMN created_at TEXT;
ALTER TABLE admins ADD COLUMN last_login_at TEXT;

-- Runtime toggles set from the console. A row here overrides the environment
-- default for that key only; secrets, keys and URLs are never stored here.
CREATE TABLE IF NOT EXISTS admin_settings (
  key TEXT PRIMARY KEY,
  value TEXT NOT NULL,
  updated_by INTEGER REFERENCES admins(id),
  updated_at TEXT NOT NULL
);
