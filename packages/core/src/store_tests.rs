//! Purpose: Store behaviour under restarts, retries, destination changes, search and deletion.
//! Caller: cargo test.
//! Dependencies: isolated PostgreSQL schemas.
//! Main functions: Tests only.
//! Side effects: Creates isolated PostgreSQL schemas.

use super::*;
use serde_json::json;

const KEY: [u8; 32] = [0x21; 32];

fn destination(name: &str, token: Option<&str>, active: bool) -> DestinationInput {
    serde_json::from_value(json!({
        "name": name,
        "url": format!("https://{name}.example.com/webhook"),
        "active": active,
        "bearerToken": token,
    }))
    .unwrap()
}

fn notification() -> Incoming {
    incoming("fixture-event", "invoice-1", None)
}

fn incoming(identity: &str, reference: &str, customer: Option<&str>) -> Incoming {
    Incoming {
        profile: "debit".into(),
        external_id: "100".into(),
        identity: identity.into(),
        reference: reference.into(),
        status: Some("00".into()),
        amount: Some("10000.00".into()),
        customer: customer.map(Into::into),
    }
}

async fn create(store: &Store, name: &str) -> Destination {
    store
        .save_destination(None, destination(name, Some("original-token"), true), &KEY)
        .await
        .ok()
        .unwrap()
}

#[tokio::test]
async fn concurrent_workers_claim_distinct_deliveries() {
    let folder = tempfile::tempdir().unwrap();
    let schema = test_schema(&folder);
    let first = Store::open(&test_db(), &schema).await.unwrap();
    let second = Store::open(&test_db(), &schema).await.unwrap();
    create(&first, "one").await;
    create(&first, "two").await;
    first.accept(&notification(), b"{}").await.unwrap();
    let (left, right) = tokio::join!(first.claim(60, 4), second.claim(60, 4));
    assert_ne!(left.unwrap().unwrap().id, right.unwrap().unwrap().id);
    assert!(first.claim(60, 4).await.unwrap().is_none());
}

#[tokio::test]
async fn restart_recovers_expired_lease_without_allowing_stale_completion() {
    let folder = tempfile::tempdir().unwrap();
    let path = test_schema(&folder);
    let first = Store::open(&test_db(), &path).await.unwrap();
    create(&first, "billing").await;
    first.accept(&notification(), b"{}").await.unwrap();
    let expired = first.claim(0, 4).await.unwrap().unwrap();
    first.pool.close().await;

    let restarted = Store::open(&test_db(), &path).await.unwrap();
    let recovered = restarted.claim(60, 4).await.unwrap().unwrap();
    assert_eq!(expired.id, recovered.id);
    assert_ne!(expired.lease_id, recovered.lease_id);
    assert_eq!(recovered.cycle_attempts, 2);
    restarted
        .finish(&expired, Some(401), "http_error", "failed", 0)
        .await
        .unwrap();
    assert_eq!(
        restarted.events(&EventQuery::default()).await.unwrap()[0].deliveries[0].state,
        "sending"
    );
    restarted
        .finish(&recovered, Some(204), "delivered", "succeeded", 0)
        .await
        .unwrap();
    assert_eq!(
        restarted.events(&EventQuery::default()).await.unwrap()[0].deliveries[0].state,
        "succeeded"
    );
}

#[tokio::test]
async fn retry_targets_the_failed_job_and_preserves_its_destination_revision() {
    let folder = tempfile::tempdir().unwrap();
    let store = Store::open(&test_db(), &test_schema(&folder))
        .await
        .unwrap();
    let left = create(&store, "one").await;
    create(&store, "two").await;
    store.accept(&notification(), b"{}").await.unwrap();
    assert!(
        store
            .save_destination(
                Some(left.id.clone()),
                destination("new-one", Some("new-token"), true),
                &KEY,
            )
            .await
            .is_ok()
    );
    let mut failed = None;
    for _ in 0..2 {
        let job = store.claim(60, 4).await.unwrap().unwrap();
        if job.destination_id == left.id {
            assert_eq!(job.url, "https://one.example.com/webhook");
            assert_eq!(
                Credentials::open(&job.credentials, &KEY, &left.id)
                    .unwrap()
                    .bearer_token
                    .as_deref(),
                Some("original-token")
            );
            failed = Some(job.id.clone());
            store
                .finish(&job, Some(401), "http_error", "failed", 0)
                .await
                .unwrap();
        } else {
            store
                .finish(&job, Some(200), "delivered", "succeeded", 0)
                .await
                .unwrap();
        }
    }
    let failed = failed.unwrap();
    assert!(store.retry(&failed).await.unwrap());
    let retried = store.claim(60, 4).await.unwrap().unwrap();
    assert_eq!(retried.id, failed);
    assert_eq!(retried.cycle_attempts, 1);
    assert!(store.claim(60, 4).await.unwrap().is_none());
}

#[tokio::test]
async fn disabling_while_in_flight_prevents_retry_after_reactivation() {
    let folder = tempfile::tempdir().unwrap();
    let store = Store::open(&test_db(), &test_schema(&folder))
        .await
        .unwrap();
    let site = create(&store, "billing").await;
    store.accept(&notification(), b"{}").await.unwrap();
    let job = store.claim(60, 4).await.unwrap().unwrap();
    assert!(
        store
            .save_destination(
                Some(site.id.clone()),
                destination("billing", None, false),
                &KEY
            )
            .await
            .is_ok()
    );
    assert!(
        store
            .save_destination(Some(site.id), destination("billing", None, true), &KEY)
            .await
            .is_ok()
    );
    store
        .finish(&job, Some(500), "http_error", "queued", 0)
        .await
        .unwrap();
    assert!(store.claim(60, 4).await.unwrap().is_none());
    assert_eq!(
        store.events(&EventQuery::default()).await.unwrap()[0].deliveries[0].state,
        "canceled"
    );
}

#[tokio::test]
async fn search_matches_literally_and_repeats_are_recorded_once() {
    let folder = tempfile::tempdir().unwrap();
    let store = Store::open(&test_db(), &test_schema(&folder))
        .await
        .unwrap();
    assert!(
        store
            .accept(&incoming("a", "INV_100%", Some("Budi")), b"{}")
            .await
            .unwrap()
    );
    assert!(
        !store
            .accept(&incoming("a", "INV_100%", Some("Budi")), b"{}")
            .await
            .unwrap()
    );
    assert!(
        store
            .accept(&incoming("b", "INVX1000", Some("Sari")), b"{}")
            .await
            .unwrap()
    );
    let find = async |search: &str| {
        let query = EventQuery {
            search: Some(search.into()),
            ..Default::default()
        };
        store.events(&query).await.unwrap()
    };
    assert_eq!(find("inv").await.len(), 2);
    assert_eq!(find("V_1").await[0].reference, "INV_100%");
    assert_eq!(find("0%").await.len(), 1);
    assert_eq!(find("sari").await[0].customer.as_deref(), Some("Sari"));
    assert_eq!(store.profiles().await.unwrap(), ["debit"]);
}

#[tokio::test]
async fn deletion_spares_events_with_active_deliveries() {
    let folder = tempfile::tempdir().unwrap();
    let store = Store::open(&test_db(), &test_schema(&folder))
        .await
        .unwrap();
    store
        .accept(&incoming("idle", "idle", None), b"{}")
        .await
        .unwrap();
    create(&store, "billing").await;
    store
        .accept(&incoming("busy", "busy", None), b"{\"a\":1}")
        .await
        .unwrap();
    let events = store.events(&EventQuery::default()).await.unwrap();
    let busy = events
        .iter()
        .find(|event| event.reference == "busy")
        .unwrap();
    assert!(!store.delete_event(&busy.id).await.unwrap());
    assert_eq!(store.delete_events().await.unwrap(), 1);
    let detail = store.event(&busy.id).await.unwrap().unwrap();
    assert_eq!(detail.body.as_deref(), Some("{\"a\":1}"));
    let job = store.claim(60, 4).await.unwrap().unwrap();
    store
        .finish(&job, Some(200), "delivered", "succeeded", 0)
        .await
        .unwrap();
    assert!(store.delete_event(&busy.id).await.unwrap());
    assert!(store.event(&busy.id).await.unwrap().is_none());
}

fn test_db() -> String {
    std::env::var("RELAY_TEST_DATABASE_URL")
        .expect("Set RELAY_TEST_DATABASE_URL for PostgreSQL tests")
}
fn test_schema(dir: &tempfile::TempDir) -> String {
    format!(
        "t_{}_core",
        dir.path()
            .file_name()
            .unwrap()
            .to_string_lossy()
            .as_bytes()
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>()
    )
}
