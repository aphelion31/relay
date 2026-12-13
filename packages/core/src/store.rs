//! Purpose: SQLite persistence of one channel: destinations, events and the delivery queue.
//! Caller: Channel (lib.rs), worker.rs, apps/server JSON API, apps/web pages.
//! Dependencies: sqlx SQLite, schema.sql, target.rs (sealed credentials).
//! Main functions: accept, events, event, claim, finish, retry, delete_event, maintain, save_destination.
//! Side effects: Reads and writes the channel database file.

use crate::{
    Incoming,
    target::{Credentials, DestinationInput},
};
use anyhow::Result;
use serde::{Deserialize, Serialize};
use sqlx::{
    FromRow, Sqlite, SqlitePool, Transaction,
    sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions, SqliteSynchronous},
};
use std::{path::Path, time::Duration};
use uuid::Uuid;

#[derive(Clone)]
pub struct Store {
    pool: SqlitePool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Destination {
    pub id: String,
    pub name: String,
    pub url: String,
    pub active: bool,
    pub has_bearer: bool,
    pub header_names: Vec<String>,
}

#[derive(FromRow)]
struct DestinationRow {
    id: String,
    name: String,
    url: String,
    active: bool,
    has_bearer: bool,
    header_names: String,
}

impl DestinationRow {
    fn view(self) -> Result<Destination> {
        Ok(Destination {
            id: self.id,
            name: self.name,
            url: self.url,
            active: self.active,
            has_bearer: self.has_bearer,
            header_names: serde_json::from_str(&self.header_names)?,
        })
    }
}

#[derive(FromRow, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Event {
    pub id: String,
    pub profile: String,
    pub external_id: String,
    pub reference: String,
    pub payment_status: Option<String>,
    pub amount: Option<String>,
    pub customer: Option<String>,
    /// Unix seconds.
    pub received_at: i64,
    #[sqlx(skip)]
    pub deliveries: Vec<Delivery>,
}

/// One event with its stored payload. `body` is None once retention removed it.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EventDetail {
    #[serde(flatten)]
    pub event: Event,
    pub body: Option<String>,
}

/// Filters of the event list. Every field is optional.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct EventQuery {
    pub offset: u32,
    /// Keep events that have a delivery in this state (see DELIVERY_STATES).
    pub status: Option<String>,
    /// Exact profile, e.g. `virtual-account`, `qris`, `payment`.
    pub profile: Option<String>,
    /// Substring of reference, external ID or customer.
    pub search: Option<String>,
}

/// Rows per page. `Store::events` returns one extra row when another page exists.
pub const PAGE_SIZE: u32 = 25;
pub const DELIVERY_STATES: [&str; 5] = ["queued", "sending", "succeeded", "failed", "canceled"];

#[derive(FromRow, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Delivery {
    pub id: String,
    pub destination_name: String,
    pub state: String,
    pub attempts: i64,
    pub last_status: Option<i64>,
    pub outcome: Option<String>,
    pub next_attempt_at: Option<i64>,
    pub can_retry: bool,
}

#[derive(FromRow)]
pub struct Job {
    pub id: String,
    pub lease_id: String,
    pub event_id: String,
    pub destination_id: String,
    pub cycle_attempts: i64,
    pub url: String,
    pub credentials: Vec<u8>,
    pub profile: String,
    pub external_id: String,
    pub reference: String,
    pub body: Vec<u8>,
}

pub enum SaveError {
    Invalid(&'static str),
    Missing,
    Storage(anyhow::Error),
}

impl From<sqlx::Error> for SaveError {
    fn from(error: sqlx::Error) -> Self {
        Self::Storage(error.into())
    }
}

impl From<anyhow::Error> for SaveError {
    fn from(error: anyhow::Error) -> Self {
        Self::Storage(error)
    }
}

const DESTINATION_QUERY: &str = "SELECT d.id, v.name, v.url, d.active, v.has_bearer, v.header_names
    FROM destinations d JOIN destination_versions v ON v.destination_id = d.id AND v.revision = d.revision";

impl Store {
    pub(crate) async fn open(path: &Path) -> Result<Self> {
        let options = SqliteConnectOptions::new()
            .filename(path)
            .create_if_missing(true)
            .foreign_keys(true)
            .journal_mode(SqliteJournalMode::Wal)
            .synchronous(SqliteSynchronous::Full)
            .busy_timeout(Duration::from_secs(5));
        let pool = SqlitePoolOptions::new()
            .max_connections(6)
            .connect_with(options)
            .await?;
        let mut tx = pool.begin_with("BEGIN IMMEDIATE").await?;
        sqlx::raw_sql(include_str!("schema.sql"))
            .execute(&mut *tx)
            .await?;
        let columns: Vec<String> =
            sqlx::query_scalar("SELECT name FROM pragma_table_info('events')")
                .fetch_all(&mut *tx)
                .await?;
        for (column, statement) in [
            ("amount", "ALTER TABLE events ADD COLUMN amount TEXT"),
            ("customer", "ALTER TABLE events ADD COLUMN customer TEXT"),
        ] {
            if !columns.iter().any(|name| name == column) {
                sqlx::query(statement).execute(&mut *tx).await?;
            }
        }
        tx.commit().await?;
        Ok(Self { pool })
    }

    pub async fn destinations(&self) -> Result<Vec<Destination>> {
        let query =
            format!("{DESTINATION_QUERY} ORDER BY d.active DESC, v.name COLLATE NOCASE, d.id");
        sqlx::query_as::<_, DestinationRow>(&query)
            .fetch_all(&self.pool)
            .await?
            .into_iter()
            .map(DestinationRow::view)
            .collect()
    }

    pub(crate) async fn save_destination(
        &self,
        id: Option<String>,
        input: DestinationInput,
        key: &[u8; 32],
    ) -> Result<Destination, SaveError> {
        let mut tx = self.pool.begin().await?;
        let (id, revision, previous) = match id {
            Some(id) => {
                let revision: i64 = sqlx::query_scalar(
                    "UPDATE destinations SET revision = revision + 1 WHERE id = ? RETURNING revision"
                ).bind(&id).fetch_optional(&mut *tx).await?.ok_or(SaveError::Missing)?;
                let sealed: Vec<u8> = sqlx::query_scalar(
                    "SELECT credentials FROM destination_versions WHERE destination_id = ? AND revision = ?"
                ).bind(&id).bind(revision - 1).fetch_one(&mut *tx).await?;
                let credentials = Credentials::open(&sealed, key, &id)?;
                (id, revision, credentials)
            }
            None => {
                let id = Uuid::new_v4().to_string();
                sqlx::query("INSERT INTO destinations (id, active, revision) VALUES (?, 0, 1)")
                    .bind(&id)
                    .execute(&mut *tx)
                    .await?;
                (id, 1, Credentials::default())
            }
        };
        let (name, url, active, credentials) =
            input.prepare(previous).map_err(SaveError::Invalid)?;
        let has_bearer = credentials.bearer_token.is_some();
        let header_names: Vec<_> = credentials
            .headers
            .iter()
            .map(|header| header.name.clone())
            .collect();
        let names_json = serde_json::to_string(&header_names).map_err(anyhow::Error::from)?;
        let ciphertext = credentials.seal(key, &id)?;
        sqlx::query("INSERT INTO destination_versions VALUES (?, ?, ?, ?, ?, ?, ?)")
            .bind(&id)
            .bind(revision)
            .bind(&name)
            .bind(&url)
            .bind(ciphertext)
            .bind(has_bearer)
            .bind(names_json)
            .execute(&mut *tx)
            .await?;
        sqlx::query("UPDATE destinations SET active = ? WHERE id = ?")
            .bind(active)
            .bind(&id)
            .execute(&mut *tx)
            .await?;
        if !active {
            sqlx::query("UPDATE deliveries
                SET cancel_after_attempt = 1,
                    outcome = CASE WHEN state = 'queued' OR lease_until <= ?1 THEN 'destination_disabled' ELSE outcome END,
                    state = CASE WHEN state = 'queued' OR lease_until <= ?1 THEN 'canceled' ELSE state END
                WHERE destination_id = ?2 AND state IN ('queued', 'sending')")
                .bind(now()).bind(&id).execute(&mut *tx).await?;
        }
        tx.commit().await?;
        Ok(Destination {
            id,
            name,
            url,
            active,
            has_bearer,
            header_names,
        })
    }

    pub(crate) async fn accept(&self, incoming: &Incoming, body: &[u8]) -> Result<bool> {
        let mut tx = self.pool.begin().await?;
        let event_id = Uuid::new_v4().to_string();
        let timestamp = now();
        let inserted = sqlx::query(
            "INSERT INTO events (id, profile, event_identity, external_id, reference, payment_status, amount, customer, received_at, body)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?) ON CONFLICT (profile, event_identity) DO NOTHING"
        ).bind(&event_id).bind(&incoming.profile).bind(&incoming.identity)
            .bind(&incoming.external_id).bind(&incoming.reference).bind(&incoming.status)
            .bind(&incoming.amount).bind(&incoming.customer)
            .bind(timestamp).bind(body).execute(&mut *tx).await?.rows_affected() > 0;
        if inserted {
            Self::enqueue_targets(&mut tx, &event_id, timestamp).await?;
        }
        tx.commit().await?;
        Ok(inserted)
    }

    async fn enqueue_targets(
        tx: &mut Transaction<'_, Sqlite>,
        event: &str,
        timestamp: i64,
    ) -> Result<()> {
        sqlx::query(
            "INSERT INTO deliveries (id, event_id, destination_id, revision, state, due_at)
             SELECT lower(hex(randomblob(16))), ?, id, revision, 'queued', ? FROM destinations WHERE active = 1"
        ).bind(event).bind(timestamp).execute(&mut **tx).await?;
        Ok(())
    }

    /// Newest first. Returns at most PAGE_SIZE + 1 rows; the extra row means another page exists.
    pub async fn events(&self, query: &EventQuery) -> Result<Vec<Event>> {
        let search = query
            .search
            .as_deref()
            .map(str::trim)
            .filter(|term| !term.is_empty())
            .map(|term| {
                let escaped = term
                    .replace('\\', "\\\\")
                    .replace('%', "\\%")
                    .replace('_', "\\_");
                format!("%{escaped}%")
            });
        let mut tx = self.pool.begin().await?;
        let mut events = sqlx::query_as::<_, Event>(
            "SELECT id, profile, external_id, reference, payment_status, amount, customer, received_at FROM events e
             WHERE (?1 IS NULL OR EXISTS (SELECT 1 FROM deliveries d WHERE d.event_id = e.id AND d.state = ?1))
               AND (?2 IS NULL OR profile = ?2)
               AND (?3 IS NULL OR reference LIKE ?3 ESCAPE '\\' OR external_id LIKE ?3 ESCAPE '\\' OR customer LIKE ?3 ESCAPE '\\')
             ORDER BY received_at DESC, id DESC LIMIT ?4 OFFSET ?5"
        ).bind(&query.status).bind(&query.profile).bind(search)
            .bind(PAGE_SIZE + 1).bind(query.offset).fetch_all(&mut *tx).await?;
        for event in &mut events {
            event.deliveries = Self::deliveries(&mut tx, &event.id).await?;
        }
        tx.commit().await?;
        Ok(events)
    }

    /// One event with deliveries and, while retained, its payload.
    pub async fn event(&self, id: &str) -> Result<Option<EventDetail>> {
        let mut tx = self.pool.begin().await?;
        let Some(mut event) = sqlx::query_as::<_, Event>(
            "SELECT id, profile, external_id, reference, payment_status, amount, customer, received_at FROM events WHERE id = ?"
        ).bind(id).fetch_optional(&mut *tx).await? else {
            return Ok(None);
        };
        event.deliveries = Self::deliveries(&mut tx, id).await?;
        let body: Option<Vec<u8>> = sqlx::query_scalar("SELECT body FROM events WHERE id = ?")
            .bind(id)
            .fetch_one(&mut *tx)
            .await?;
        tx.commit().await?;
        Ok(Some(EventDetail {
            event,
            body: body.map(|bytes| String::from_utf8_lossy(&bytes).into_owned()),
        }))
    }

    async fn deliveries(tx: &mut Transaction<'_, Sqlite>, event: &str) -> Result<Vec<Delivery>> {
        Ok(sqlx::query_as(
            "SELECT d.id, v.name AS destination_name, d.state, d.attempts, d.last_status, d.outcome,
                CASE WHEN d.state = 'queued' THEN d.due_at END AS next_attempt_at,
                d.state = 'failed' AND t.active = 1 AND e.body IS NOT NULL AS can_retry
             FROM deliveries d JOIN destinations t ON t.id = d.destination_id
             JOIN destination_versions v ON v.destination_id = d.destination_id AND v.revision = d.revision
             JOIN events e ON e.id = d.event_id WHERE d.event_id = ? ORDER BY v.name COLLATE NOCASE, d.id"
        ).bind(event).fetch_all(&mut **tx).await?)
    }

    /// Distinct profiles seen in this channel, for the filter list.
    pub async fn profiles(&self) -> Result<Vec<String>> {
        Ok(
            sqlx::query_scalar("SELECT DISTINCT profile FROM events ORDER BY profile")
                .fetch_all(&self.pool)
                .await?,
        )
    }

    /// Deletes one event and its delivery history. Refused (false) while a delivery is queued or sending.
    pub async fn delete_event(&self, id: &str) -> Result<bool> {
        Ok(self.delete(Some(id)).await? == 1)
    }

    /// Deletes every event that has no queued or sending delivery. Returns the number removed.
    pub async fn delete_events(&self) -> Result<u64> {
        self.delete(None).await
    }

    async fn delete(&self, id: Option<&str>) -> Result<u64> {
        const IDLE: &str = "(?1 IS NULL OR id = ?1) AND NOT EXISTS (
            SELECT 1 FROM deliveries a WHERE a.event_id = events.id AND a.state IN ('queued', 'sending'))";
        let mut tx = self.pool.begin().await?;
        sqlx::query(&format!(
            "DELETE FROM deliveries WHERE event_id IN (SELECT id FROM events WHERE {IDLE})"
        ))
        .bind(id)
        .execute(&mut *tx)
        .await?;
        let removed = sqlx::query(&format!("DELETE FROM events WHERE {IDLE}"))
            .bind(id)
            .execute(&mut *tx)
            .await?
            .rows_affected();
        tx.commit().await?;
        Ok(removed)
    }

    pub(crate) async fn claim(&self, lease_seconds: i64, max_attempts: i64) -> Result<Option<Job>> {
        let mut tx = self.pool.begin().await?;
        let timestamp = now();
        let lease_id = Uuid::new_v4().to_string();
        // A worker only claims rows for active destinations. The UPDATE
        // serializes claimers and the lease ID guards completion after reclaim.
        let id: Option<String> = sqlx::query_scalar(
            "UPDATE deliveries SET state = 'sending', attempts = attempts + 1,
                cycle_attempts = cycle_attempts + 1, lease_id = ?, lease_until = ?
             WHERE id = (
                SELECT d.id FROM deliveries d JOIN destinations t ON t.id = d.destination_id
                JOIN events e ON e.id = d.event_id
                WHERE t.active = 1 AND e.body IS NOT NULL AND d.cancel_after_attempt = 0 AND d.cycle_attempts < ?
                  AND ((d.state = 'queued' AND d.due_at <= ?) OR (d.state = 'sending' AND d.lease_until <= ?))
                ORDER BY d.due_at, d.id LIMIT 1
             ) RETURNING id"
        ).bind(&lease_id).bind(timestamp + lease_seconds)
            .bind(max_attempts).bind(timestamp).bind(timestamp).fetch_optional(&mut *tx).await?;
        let job = match id {
            Some(id) => sqlx::query_as::<_, Job>(
                "SELECT d.id, d.lease_id, d.event_id, d.destination_id, d.cycle_attempts, v.url, v.credentials,
                    e.profile, e.external_id, e.reference, e.body
                 FROM deliveries d JOIN destination_versions v ON v.destination_id = d.destination_id AND v.revision = d.revision
                 JOIN events e ON e.id = d.event_id WHERE d.id = ?"
            ).bind(id).fetch_optional(&mut *tx).await?,
            None => None,
        };
        tx.commit().await?;
        Ok(job)
    }

    pub(crate) async fn finish(
        &self,
        job: &Job,
        status: Option<u16>,
        outcome: &'static str,
        state: &str,
        delay: i64,
    ) -> Result<()> {
        sqlx::query(
            "UPDATE deliveries SET
                state = CASE WHEN ?1 != 'succeeded' AND cancel_after_attempt = 1 THEN 'canceled' ELSE ?1 END,
                due_at = ?2, last_status = ?3,
                outcome = CASE WHEN ?1 != 'succeeded' AND cancel_after_attempt = 1 THEN 'destination_disabled' ELSE ?4 END,
                lease_id = NULL, lease_until = NULL
             WHERE id = ?5 AND state = 'sending' AND lease_id = ?6"
        ).bind(state).bind(now() + delay).bind(status.map(i64::from)).bind(outcome)
            .bind(&job.id).bind(&job.lease_id).execute(&self.pool).await?;
        Ok(())
    }

    /// Requeues a failed delivery. False when it is not failed, its destination is off or the payload is gone.
    pub async fn retry(&self, id: &str) -> Result<bool> {
        let changed = sqlx::query(
            "UPDATE deliveries SET state = 'queued', cycle_attempts = 0, due_at = ?, outcome = NULL
             WHERE id = ? AND state = 'failed'
               AND EXISTS (SELECT 1 FROM destinations t WHERE t.id = destination_id AND t.active = 1)
               AND EXISTS (SELECT 1 FROM events e WHERE e.id = event_id AND e.body IS NOT NULL)"
        ).bind(now()).bind(id).execute(&self.pool).await?.rows_affected();
        Ok(changed == 1)
    }

    pub(crate) async fn maintain(&self, retention_seconds: i64, max_attempts: i64) -> Result<()> {
        let timestamp = now();
        sqlx::query(
            "UPDATE deliveries SET
                state = CASE WHEN cancel_after_attempt = 1 THEN 'canceled' ELSE 'failed' END,
                outcome = CASE WHEN cancel_after_attempt = 1 THEN 'destination_disabled' ELSE 'lease_expired' END,
                lease_id = NULL, lease_until = NULL
             WHERE state = 'sending' AND lease_until <= ? AND (cycle_attempts >= ? OR cancel_after_attempt = 1)",
        )
        .bind(timestamp)
        .bind(max_attempts)
        .execute(&self.pool)
        .await?;
        sqlx::query(
            "UPDATE events SET body = NULL, amount = NULL, customer = NULL WHERE body IS NOT NULL AND received_at < ?
               AND NOT EXISTS (SELECT 1 FROM deliveries d WHERE d.event_id = events.id AND d.state IN ('queued', 'sending'))"
        ).bind(timestamp - retention_seconds).execute(&self.pool).await?;
        Ok(())
    }
}

pub(crate) fn now() -> i64 {
    chrono::Utc::now().timestamp()
}

#[cfg(test)]
#[path = "store_tests.rs"]
mod tests;

#[cfg(test)]
mod legacy_upgrade_tests {
    use super::*;

    const LEGACY_SCHEMA: &str = r#"CREATE TABLE IF NOT EXISTS destinations (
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
"#;

    #[tokio::test]
    async fn legacy_database_upgrades_without_losing_data() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("legacy.sqlite3");
        let pool = SqlitePoolOptions::new()
            .max_connections(1)
            .connect_with(
                SqliteConnectOptions::new()
                    .filename(&path)
                    .create_if_missing(true)
                    .foreign_keys(true),
            )
            .await
            .unwrap();
        sqlx::raw_sql(LEGACY_SCHEMA).execute(&pool).await.unwrap();
        let key = [42; 32];
        let credentials = Credentials {
            bearer_token: Some("legacy-token".into()),
            headers: vec![],
        };
        let sealed = credentials.seal(&key, "destination").unwrap();
        sqlx::query("INSERT INTO destinations VALUES ('destination', 1, 1)")
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("INSERT INTO destination_versions VALUES ('destination', 1, 'Billing', 'https://example.com/hook', ?, 1, '[]')").bind(&sealed).execute(&pool).await.unwrap();
        sqlx::query("INSERT INTO events VALUES ('event', 'debit', 'identity', '123', 'invoice', '00', 1, ?)").bind(b"legacy body".as_slice()).execute(&pool).await.unwrap();
        sqlx::query("INSERT INTO deliveries (id, event_id, destination_id, revision, state, due_at) VALUES ('delivery', 'event', 'destination', 1, 'queued', 1)").execute(&pool).await.unwrap();
        pool.close().await;
        let store = Store::open(&path).await.unwrap();
        let events = store.events(&EventQuery::default()).await.unwrap();
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].id, "event");
        assert_eq!(events[0].amount, None);
        assert_eq!(events[0].customer, None);
        assert_eq!(store.destinations().await.unwrap()[0].name, "Billing");
        let job = store.claim(30, 4).await.unwrap().unwrap();
        assert_eq!(job.id, "delivery");
        assert_eq!(job.body, b"legacy body");
        assert_eq!(
            Credentials::open(&job.credentials, &key, &job.destination_id)
                .unwrap()
                .bearer_token
                .as_deref(),
            Some("legacy-token")
        );
        let schema_before: Vec<String> =
            sqlx::query_scalar("SELECT sql FROM sqlite_master WHERE sql IS NOT NULL ORDER BY name")
                .fetch_all(&store.pool)
                .await
                .unwrap();
        let reopened = Store::open(&path).await.unwrap();
        let schema_after: Vec<String> =
            sqlx::query_scalar("SELECT sql FROM sqlite_master WHERE sql IS NOT NULL ORDER BY name")
                .fetch_all(&reopened.pool)
                .await
                .unwrap();
        assert_eq!(schema_before, schema_after);
        assert_eq!(
            reopened.events(&EventQuery::default()).await.unwrap().len(),
            1
        );
    }
}
