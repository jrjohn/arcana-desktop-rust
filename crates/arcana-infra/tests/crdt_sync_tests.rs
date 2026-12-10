//! Two replicas of the real app services, replicating customers through the shared-folder
//! transport. These fail on a build without the sync wiring: there, a write on one replica
//! never reaches the other (no `with_sync`, nothing records or applies changes).

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use arcana_domain::Customer;
use arcana_infra::security::TokenServiceOptions;
use arcana_infra::sync::SyncSetup;
use arcana_infra::wiring::{ArcanaConfig, ArcanaServices};
use arcana_sync::{FileSyncTransport, LoopbackHub, SyncState, SyncTransport};

fn config(dir: &Path, node: &str) -> ArcanaConfig {
    ArcanaConfig {
        token_key: b"crdt-sync-test-key-0123456789abcd".to_vec(),
        token_options: TokenServiceOptions::default(),
        settings_path: dir.join(format!("{node}-prefs.json")),
        app_settings_path: dir.join(format!("{node}-settings.json")),
    }
}

async fn replica(dir: &Path, node: &str, transport: Arc<dyn SyncTransport>) -> ArcanaServices {
    ArcanaServices::in_memory(config(dir, node))
        .await
        .unwrap()
        .with_sync(SyncSetup {
            node_id: node.to_owned(),
            transport,
            interval: Duration::from_secs(3600),
        })
}

struct Pair {
    a: ArcanaServices,
    b: ArcanaServices,
    shared: PathBuf,
    _dir: tempfile::TempDir,
}

async fn file_pair() -> Pair {
    let dir = tempfile::tempdir().unwrap();
    let shared = dir.path().join("shared");
    std::fs::create_dir(&shared).unwrap();
    let t = |node: &str| -> Arc<dyn SyncTransport> {
        Arc::new(FileSyncTransport::new(
            &shared,
            dir.path().join(format!("{node}-cursors.json")),
        ))
    };
    let a = replica(dir.path(), "node-a", t("node-a")).await;
    let b = replica(dir.path(), "node-b", t("node-b")).await;
    Pair {
        a,
        b,
        shared,
        _dir: dir,
    }
}

fn sync(s: &ArcanaServices) -> &arcana_infra::sync::SyncHandle {
    s.sync.as_ref().expect("sync wired")
}

async fn round(s: &ArcanaServices) {
    sync(s).service.sync_now().await.unwrap();
}

/// Push/pull until both replicas have seen everything.
async fn settle(p: &Pair) {
    for _ in 0..2 {
        round(&p.a).await;
        round(&p.b).await;
    }
}

async fn by_code(s: &ArcanaServices, code: &str) -> Customer {
    s.customers.get_customer_by_code(code).await.unwrap()
}

fn acme() -> Customer {
    Customer {
        code: "ACME".into(),
        name: "Acme Ltd".into(),
        phone: Some("000".into()),
        is_active: true,
        ..Customer::default()
    }
}

/// Fields the two replicas must agree on (ids are local and may differ).
fn replicated(c: &Customer) -> serde_json::Map<String, serde_json::Value> {
    arcana_infra::sync::customer_values(c)
}

#[tokio::test]
async fn offline_concurrent_edits_converge() {
    let p = file_pair().await;
    let created = p.a.customers.create_customer(acme()).await.unwrap();
    settle(&p).await;
    let on_b = by_code(&p.b, "ACME").await;
    assert_eq!(on_b.base.sync.sync_id, created.base.sync.sync_id);
    assert_eq!(on_b.phone.as_deref(), Some("000"));

    // Both edit the same customer without syncing: A changes phone + city, then B (later)
    // changes phone + email.
    let mut a_edit = by_code(&p.a, "ACME").await;
    a_edit.phone = Some("111-A".into());
    a_edit.city = Some("Taipei".into());
    p.a.customers.update_customer(a_edit).await.unwrap();
    tokio::time::sleep(Duration::from_millis(5)).await;
    let mut b_edit = by_code(&p.b, "ACME").await;
    b_edit.phone = Some("222-B".into());
    b_edit.email = Some("b@example.com".into());
    p.b.customers.update_customer(b_edit).await.unwrap();

    settle(&p).await;
    let (ca, cb) = (by_code(&p.a, "ACME").await, by_code(&p.b, "ACME").await);
    assert_eq!(replicated(&ca), replicated(&cb), "replicas converged");
    // Same field: the later write (B) wins on both sides. Different fields: both kept.
    assert_eq!(ca.phone.as_deref(), Some("222-B"));
    assert_eq!(ca.city.as_deref(), Some("Taipei"));
    assert_eq!(ca.email.as_deref(), Some("b@example.com"));
    // The concurrent edit was detected and resolved on both replicas.
    assert!(sync(&p.a).replica.conflicts_resolved() >= 1);
    assert!(sync(&p.b).replica.conflicts_resolved() >= 1);
    // The CRDT documents themselves are identical.
    let id = created.base.sync.sync_id.to_string();
    assert_eq!(
        sync(&p.a).replica.document("Customer", &id).await.unwrap(),
        sync(&p.b).replica.document("Customer", &id).await.unwrap()
    );
}

#[tokio::test]
async fn writes_queue_while_offline_and_flush_on_reconnect() {
    let p = file_pair().await;
    p.a.customers.create_customer(acme()).await.unwrap();
    settle(&p).await;

    // The shared folder disappears (share unmounted).
    let parked = p.shared.with_file_name("parked");
    std::fs::rename(&p.shared, &parked).unwrap();
    let mut c = by_code(&p.a, "ACME").await;
    c.name = "Acme Offline Edit".into();
    p.a.customers.update_customer(c).await.unwrap();

    let a = sync(&p.a);
    assert!(a.service.sync_now().await.is_err());
    assert_eq!(a.service.state(), SyncState::Offline);
    assert_eq!(
        a.service.pending_count().await.unwrap(),
        1,
        "write is queued"
    );
    assert_eq!(a.service.pending_cached(), 1);
    assert_eq!(by_code(&p.b, "ACME").await.name, "Acme Ltd");

    // Back online: the queued write goes out and B receives it.
    std::fs::rename(&parked, &p.shared).unwrap();
    round(&p.a).await;
    assert_eq!(a.service.state(), SyncState::Idle);
    assert_eq!(a.service.pending_count().await.unwrap(), 0);
    round(&p.b).await;
    assert_eq!(by_code(&p.b, "ACME").await.name, "Acme Offline Edit");
}

#[tokio::test]
async fn delete_replicates_to_the_other_replica() {
    let p = file_pair().await;
    let created = p.a.customers.create_customer(acme()).await.unwrap();
    settle(&p).await;
    let on_b = by_code(&p.b, "ACME").await;
    p.b.customers.delete_customer(on_b.base.id).await.unwrap();
    settle(&p).await;
    assert!(
        p.a.customers
            .get_customer_by_id(created.base.id)
            .await
            .is_err()
    );
}

#[tokio::test]
async fn any_transport_works_loopback_hub() {
    let dir = tempfile::tempdir().unwrap();
    let hub = LoopbackHub::new();
    let a = replica(dir.path(), "n1", Arc::new(hub.transport())).await;
    let b = replica(dir.path(), "n2", Arc::new(hub.transport())).await;
    a.customers.create_customer(acme()).await.unwrap();
    hub.set_online(false).unwrap();
    assert!(sync(&a).service.sync_now().await.is_err());
    assert_eq!(sync(&a).service.state(), SyncState::Offline);
    hub.set_online(true).unwrap();
    round(&a).await;
    round(&b).await;
    assert_eq!(by_code(&b, "ACME").await.name, "Acme Ltd");
}

#[tokio::test]
async fn without_sync_the_app_is_local_only() {
    let dir = tempfile::tempdir().unwrap();
    let s = ArcanaServices::in_memory(config(dir.path(), "solo"))
        .await
        .unwrap();
    assert!(s.sync.is_none());
}
