-- Purpose: Schema of one channel database (one SQLite file per provider and mode).
-- Caller: Store::open, on every start.
-- Dependencies: SQLite with foreign keys on.
-- Main functions: destinations and their revisions, events, deliveries.
-- Side effects: Creates missing tables and indexes. Never drops or rewrites data.
CREATE TABLE IF NOT EXISTS destinations (
    id TEXT PRIMARY KEY,
    active INTEGER NOT NULL CHECK (active IN (0, 1)),
    revision INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS destination_versions (
    destination_id TEXT NOT NULL REFERENCES destinations(id),
    revision INTEGER NOT NULL,
    name TEXT NOT NULL,
    url TEXT NOT NULL,
    credentials BLOB NOT NULL,
    has_bearer INTEGER NOT NULL CHECK (has_bearer IN (0, 1)),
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
    received_at INTEGER NOT NULL,
    body BLOB,
    UNIQUE (profile, event_identity)
);

CREATE INDEX IF NOT EXISTS events_received ON events(received_at DESC, id DESC);

CREATE TABLE IF NOT EXISTS deliveries (
    id TEXT PRIMARY KEY,
    event_id TEXT NOT NULL REFERENCES events(id),
    destination_id TEXT NOT NULL,
    revision INTEGER NOT NULL,
    state TEXT NOT NULL CHECK (state IN ('queued', 'sending', 'succeeded', 'failed', 'canceled')),
    attempts INTEGER NOT NULL DEFAULT 0,
    cycle_attempts INTEGER NOT NULL DEFAULT 0,
    due_at INTEGER NOT NULL,
    cancel_after_attempt INTEGER NOT NULL DEFAULT 0 CHECK (cancel_after_attempt IN (0, 1)),
    last_status INTEGER,
    outcome TEXT,
    lease_id TEXT,
    lease_until INTEGER,
    UNIQUE (event_id, destination_id),
    FOREIGN KEY (destination_id, revision) REFERENCES destination_versions(destination_id, revision)
);

CREATE INDEX IF NOT EXISTS deliveries_due ON deliveries(state, due_at, lease_until);
CREATE INDEX IF NOT EXISTS deliveries_destination ON deliveries(destination_id, state);
