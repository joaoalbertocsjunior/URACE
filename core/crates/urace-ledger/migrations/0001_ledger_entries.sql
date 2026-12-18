CREATE TABLE IF NOT EXISTS ledger_entries (
    entry_id    TEXT PRIMARY KEY,
    debit_account  TEXT NOT NULL,
    credit_account TEXT NOT NULL,
    amount_units   INTEGER NOT NULL CHECK(amount_units > 0),
    description    TEXT NOT NULL,
    work_ref       TEXT,
    timestamp_ms   INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS accounts (
    account_id    TEXT PRIMARY KEY,
    account_type  TEXT NOT NULL,
    balance       INTEGER NOT NULL DEFAULT 0 CHECK(balance >= 0),
    created_at_ms INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS signed_ledger_entries (
    entry_id        TEXT PRIMARY KEY,
    prev_entry_hash TEXT NOT NULL,
    timestamp_ms    INTEGER NOT NULL,
    payload_digest  TEXT NOT NULL,
    author_pubkey   TEXT NOT NULL,
    sequence        INTEGER NOT NULL,
    signature       TEXT NOT NULL
);
