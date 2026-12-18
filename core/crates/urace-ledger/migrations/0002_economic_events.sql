CREATE TABLE IF NOT EXISTS economic_entitlements (
    entitlement_id TEXT PRIMARY KEY,
    account_id     TEXT NOT NULL,
    amount_units   INTEGER NOT NULL,
    reason         TEXT NOT NULL,
    work_ref       TEXT NOT NULL,
    authority_ref  TEXT NOT NULL,
    created_at_ms  INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS contribution_claims (
    claim_id          TEXT PRIMARY KEY,
    contributor_id    TEXT NOT NULL,
    work_ref          TEXT NOT NULL,
    artifact_digest   TEXT NOT NULL,
    status            TEXT NOT NULL,
    submitted_at_ms   INTEGER NOT NULL,
    verifier_id       TEXT,
    attributed_amount INTEGER
);

CREATE TABLE IF NOT EXISTS settlement_instructions (
    instruction_id    TEXT PRIMARY KEY,
    entitlement_id    TEXT NOT NULL,
    recipient_address TEXT NOT NULL,
    amount_units      INTEGER NOT NULL,
    rail              TEXT NOT NULL,
    idempotency_key   TEXT NOT NULL UNIQUE,
    status            TEXT NOT NULL DEFAULT 'Pending',
    created_at_ms     INTEGER NOT NULL
);
