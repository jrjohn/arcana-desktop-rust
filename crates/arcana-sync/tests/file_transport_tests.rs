//! `FileSyncTransport`: shared-directory exchange between nodes.

use std::io::Write as _;

use arcana_sync::{FileSyncTransport, SyncChange, SyncOperationType, SyncTransport};

fn change(node: &str, id: &str) -> SyncChange {
    SyncChange {
        entity_type: "Customer".into(),
        entity_id: id.into(),
        operation: SyncOperationType::Update,
        payload: Some("{}".into()),
        origin_node: node.into(),
    }
}

#[tokio::test]
async fn nodes_see_each_others_changes_once() {
    let dir = tempfile::tempdir().unwrap();
    let shared = dir.path().join("shared");
    std::fs::create_dir(&shared).unwrap();
    let a = FileSyncTransport::new(&shared, dir.path().join("a.json"));
    let b = FileSyncTransport::new(&shared, dir.path().join("b.json"));
    a.push(&[change("a", "1"), change("a", "2")]).await.unwrap();
    assert_eq!(
        a.pull("a").await.unwrap(),
        Vec::<SyncChange>::new(),
        "own changes are not pulled"
    );
    assert_eq!(b.pull("b").await.unwrap().len(), 2);
    assert_eq!(
        b.pull("b").await.unwrap(),
        Vec::<SyncChange>::new(),
        "cursor advanced"
    );
    // The cursor survives a restart (new transport, same cursor file).
    let b2 = FileSyncTransport::new(&shared, dir.path().join("b.json"));
    a.push(&[change("a", "3")]).await.unwrap();
    let got = b2.pull("b").await.unwrap();
    assert_eq!(got, vec![change("a", "3")]);
}

#[tokio::test]
async fn half_written_line_waits_for_completion() {
    let dir = tempfile::tempdir().unwrap();
    let shared = dir.path().join("shared");
    std::fs::create_dir(&shared).unwrap();
    let b = FileSyncTransport::new(&shared, dir.path().join("b.json"));
    let line = serde_json::to_string(&change("a", "1")).unwrap();
    let mut f = std::fs::File::create(shared.join("a.jsonl")).unwrap();
    f.write_all(line.as_bytes()).unwrap();
    assert_eq!(b.pull("b").await.unwrap(), Vec::<SyncChange>::new());
    f.write_all(b"\n").unwrap();
    assert_eq!(b.pull("b").await.unwrap().len(), 1);
}

#[tokio::test]
async fn missing_shared_folder_is_a_network_error() {
    let dir = tempfile::tempdir().unwrap();
    let t = FileSyncTransport::new(dir.path().join("absent"), dir.path().join("c.json"));
    let e = t.push(&[change("a", "1")]).await.unwrap_err();
    assert!(matches!(e, arcana_core::AppError::Network { .. }), "{e:?}");
    assert!(matches!(
        t.pull("a").await.unwrap_err(),
        arcana_core::AppError::Network { .. }
    ));
}
