-- Purpose: Schema of one channel database (one PostgreSQL schema per provider and mode).
-- Caller: Store::open, on every start.
-- Dependencies: PostgreSQL.
-- Main functions: destinations and their revisions, events, deliveries.
-- Side effects: Creates missing tables and indexes. Never drops or rewrites data.
CREATE TABLE IF NOT EXISTS destinations (
    id TEXT PRIMARY KEY,
    active BOOLEAN NOT NULL,
    revision BIGINT NOT NULL
);

CREATE TABLE IF NOT EXISTS destination_versions (
    destination_id TEXT NOT NULL REFERENCES destinations(id),
    revision BIGINT NOT NULL,
    name TEXT NOT NULL,
    url TEXT NOT NULL,
    credentials BYTEA NOT NULL,
    has_bearer BOOLEAN NOT NULL,
    header_names TEXT NOT NULL,
    PRIMARY KEY (destination_id, revision)
);

CREATE TABLE IF NOT EXISTS events (
    id TEXT PRIMARY KEY,
    profile TEXT NOT NULL,
    event_identity TEXT NOT NULL,
    external_id TEXT NOT NULL,
    reference TEXT NOT NULL,
    payment_status TEXT,
    amount TEXT,
    customer TEXT,
    received_at BIGINT NOT NULL,
    body BYTEA,
    UNIQUE (profile, event_identity)
);

CREATE INDEX IF NOT EXISTS events_received ON events(received_at DESC, id DESC);

CREATE TABLE IF NOT EXISTS deliveries (
    id TEXT PRIMARY KEY,
    event_id TEXT NOT NULL REFERENCES events(id),
    destination_id TEXT NOT NULL,
    revision BIGINT NOT NULL,
    state TEXT NOT NULL CHECK (state IN ('queued', 'sending', 'succeeded', 'failed', 'canceled')),
    attempts BIGINT NOT NULL DEFAULT 0,
    cycle_attempts BIGINT NOT NULL DEFAULT 0,
    due_at BIGINT NOT NULL,
    cancel_after_attempt BOOLEAN NOT NULL DEFAULT FALSE,
    last_status BIGINT,
    outcome TEXT,
    lease_id TEXT,
    lease_until BIGINT,
    UNIQUE (event_id, destination_id),
    FOREIGN KEY (destination_id, revision) REFERENCES destination_versions(destination_id, revision)
);

CREATE INDEX IF NOT EXISTS deliveries_due ON deliveries(state, due_at, lease_until);
CREATE INDEX IF NOT EXISTS deliveries_destination ON deliveries(destination_id, state);
