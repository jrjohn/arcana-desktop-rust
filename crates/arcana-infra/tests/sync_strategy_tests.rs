//! Conflict strategies, product replication and "nothing is lost" on two replicas of the real
//! app services over the shared-folder transport.

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use arcana_core::Repository;
use arcana_data::SqliteRepository;
use arcana_domain::{Customer, Product, ProductCategory};
use arcana_infra::security::TokenServiceOptions;
use arcana_infra::sync::{ConflictStrategy, SyncHandle, SyncSetup, SyncState};
use arcana_infra::wiring::{ArcanaConfig, ArcanaServices, sqlite_url};
use arcana_sync::{ConflictResolver, EntityVersion, FileSyncTransport};
use rust_decimal_macros::dec;

struct Pair {
    a: ArcanaServices,
    b: ArcanaServices,
    dir: tempfile::TempDir,
}

fn config(dir: &Path) -> ArcanaConfig {
    ArcanaConfig {
        token_key: b"sync-strategy-key-0123456789abcd".to_vec(),
        token_options: TokenServiceOptions::default(),
        settings_path: dir.join("prefs.json"),
        app_settings_path: dir.join("settings.json"),
    }
}

fn setup(dir: &Path, node: &str) -> SyncSetup {
    SyncSetup::new(
        node,
        Arc::new(FileSyncTransport::new(
            dir.join("shared"),
            dir.join(format!("{node}-cursors.json")),
        )),
        Duration::from_secs(3600),
    )
}

async fn open(dir: &Path, setup: SyncSetup) -> ArcanaServices {
    let url = sqlite_url(&dir.join(format!("{}.db", setup.node_id)));
    ArcanaServices::open(&url, config(dir))
        .await
        .unwrap()
        .with_sync(setup)
}

async fn pair_with(change: impl Fn(SyncSetup) -> SyncSetup) -> Pair {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("shared")).unwrap();
    let a = open(dir.path(), change(setup(dir.path(), "node-a"))).await;
    let b = open(dir.path(), change(setup(dir.path(), "node-b"))).await;
    Pair { a, b, dir }
}

async fn pair(strategy: ConflictStrategy) -> Pair {
    pair_with(|s| s.with_strategy(strategy)).await
}

fn sync(s: &ArcanaServices) -> &SyncHandle {
    s.sync.as_ref().unwrap()
}

async fn settle(p: &Pair) {
    for _ in 0..2 {
        sync(&p.a).service.sync_now().await.unwrap();
        sync(&p.b).service.sync_now().await.unwrap();
    }
}

async fn acme(s: &ArcanaServices) -> Customer {
    s.customers.get_customer_by_code("ACME").await.unwrap()
}

async fn edit(s: &ArcanaServices, phone: &str, city: Option<&str>) {
    let mut c = acme(s).await;
    c.phone = Some(phone.into());
    if let Some(city) = city {
        c.city = Some(city.into());
    }
    s.customers.update_customer(c).await.unwrap();
}

fn customer(code: &str, name: &str) -> Customer {
    Customer {
        code: code.into(),
        name: name.into(),
        is_active: true,
        ..Customer::default()
    }
}

/// ACME on both replicas, then concurrent edits: A phone + city, later B phone only.
async fn conflicted(p: &Pair) {
    p.a.customers
        .create_customer(customer("ACME", "Acme"))
        .await
        .unwrap();
    settle(p).await;
    edit(&p.a, "111-A", Some("Taipei")).await;
    tokio::time::sleep(Duration::from_millis(5)).await;
    edit(&p.b, "222-B", None).await;
    settle(p).await;
}

async fn both(p: &Pair) -> (Option<String>, Option<String>) {
    let (a, b) = (acme(&p.a).await, acme(&p.b).await);
    assert_eq!((&a.phone, &a.city), (&b.phone, &b.city), "same on both");
    (a.phone, a.city)
}

#[tokio::test]
async fn the_configured_strategy_decides_what_both_replicas_show() {
    let some = |s: &str| Some(s.to_owned());
    for (strategy, expected) in [
        (
            ConflictStrategy::FieldLevelMerge,
            (some("222-B"), some("Taipei")),
        ),
        (ConflictStrategy::LastWriterWins, (some("222-B"), None)),
        (
            ConflictStrategy::FirstWriterWins,
            (some("111-A"), some("Taipei")),
        ),
        (ConflictStrategy::KeepBoth, (some("222-B"), None)),
    ] {
        let p = pair(strategy).await;
        conflicted(&p).await;
        assert_eq!(both(&p).await, expected, "{strategy}");
        assert_eq!(sync(&p.a).replica.strategy(), strategy);
        let open = usize::from(strategy == ConflictStrategy::KeepBoth);
        assert_eq!(sync(&p.a).service.open_conflicts().len(), open);
    }
}

#[tokio::test]
async fn a_custom_resolver_is_used_by_the_app() {
    let p = pair_with(|s| {
        let mut r = ConflictResolver::new(s.node_id.clone());
        r.configure_custom::<EntityVersion>(|c| {
            // This rule: node-a is the head office and always wins.
            if c.local_version.last_write().map(|w| w.1) == Some("node-a") {
                c.local_version.clone()
            } else {
                c.remote_version.clone()
            }
        });
        s.with_resolver(Arc::new(r))
    })
    .await;
    conflicted(&p).await;
    assert_eq!(
        both(&p).await,
        (Some("111-A".into()), Some("Taipei".into()))
    );
}

#[tokio::test]
async fn kept_conflicts_survive_a_restart_and_close_when_the_user_saves() {
    let p = pair(ConflictStrategy::KeepBoth).await;
    conflicted(&p).await;
    let open_a = sync(&p.a).service.open_conflicts();
    assert_eq!(open_a, sync(&p.b).service.open_conflicts());
    let differences = open_a[0].differences();
    assert_eq!(differences.keys().collect::<Vec<_>>(), [&"city", &"phone"]);
    assert_eq!(differences["phone"], [&"111-A", &"222-B"]);
    assert_eq!(open_a[0].versions[0].node_id, "node-a");

    // Restart B while the shared folder is away: the conflict is still listed.
    let Pair { a, b, dir } = p;
    drop(b);
    let shared = dir.path().join("shared");
    let parked = dir.path().join("parked");
    std::fs::rename(&shared, &parked).unwrap();
    let again = setup(dir.path(), "node-b").with_strategy(ConflictStrategy::KeepBoth);
    let b = open(dir.path(), again).await;
    assert!(sync(&b).service.sync_now().await.is_err());
    assert_eq!(sync(&b).service.open_conflicts(), open_a);
    std::fs::rename(&parked, &shared).unwrap();

    // Saving on B, even without changing anything, settles it on both.
    let shown = acme(&b).await;
    b.customers.update_customer(shown).await.unwrap();
    assert_eq!(sync(&b).service.open_conflicts().len(), 0);
    let p = Pair { a, b, dir };
    settle(&p).await;
    assert_eq!(sync(&p.a).service.open_conflicts().len(), 0);
    assert_eq!(both(&p).await, (Some("222-B".into()), None));
}

#[tokio::test]
async fn a_delete_wins_over_a_concurrent_edit_on_both_replicas() {
    for strategy in [
        ConflictStrategy::FieldLevelMerge,
        ConflictStrategy::LastWriterWins,
        ConflictStrategy::KeepBoth,
    ] {
        let p = pair(strategy).await;
        p.a.customers
            .create_customer(customer("ACME", "Acme"))
            .await
            .unwrap();
        settle(&p).await;
        let id = acme(&p.a).await.base.id;
        p.a.customers.delete_customer(id).await.unwrap();
        tokio::time::sleep(Duration::from_millis(5)).await;
        edit(&p.b, "still here", None).await;
        settle(&p).await;
        for s in [&p.a, &p.b] {
            assert!(s.customers.get_customer_by_code("ACME").await.is_err());
            assert_eq!(sync(s).service.open_conflicts().len(), 0);
        }
    }
}

#[tokio::test]
async fn products_replicate_with_their_category() {
    let p = pair(ConflictStrategy::FieldLevelMerge).await;
    // Different local ids for the same category code: A has two categories, B none.
    let categories = SqliteRepository::<ProductCategory>::new(p.a.db.clone());
    let mut last = 0;
    for code in ["RAW", "FIN"] {
        let c = ProductCategory {
            code: code.into(),
            name: format!("{code} goods"),
            ..ProductCategory::default()
        };
        last = categories.add(c).await.unwrap().base.id;
    }
    let mut product = Product {
        code: "P1".into(),
        name: "Pump".into(),
        category_id: Some(last),
        price: dec!(12.50),
        stock_quantity: dec!(7),
        weight: Some(dec!(1.25)),
        barcode: Some("471".into()),
        ..Product::default()
    };
    product = p.a.products.create_product(product).await.unwrap();
    settle(&p).await;

    let on_b = p.b.products.get_product_by_code("P1").await.unwrap();
    assert_eq!(on_b.base.sync.sync_id, product.base.sync.sync_id);
    assert_eq!((on_b.price, on_b.stock_quantity), (dec!(12.50), dec!(7)));
    assert_eq!(
        (on_b.weight, on_b.barcode.as_deref()),
        (Some(dec!(1.25)), Some("471"))
    );
    let cats = p.b.products.get_categories().await.unwrap();
    assert_eq!(cats.len(), 1);
    assert_eq!(
        (cats[0].code.as_str(), cats[0].name.as_str()),
        ("FIN", "FIN goods")
    );
    assert_eq!(on_b.category_id, Some(cats[0].base.id));
    assert_ne!(on_b.category_id, product.category_id, "ids are per replica");

    // Edits both ways, clearing fields included, then a delete.
    let mut edited = on_b.clone();
    edited.category_id = None;
    edited.weight = None;
    p.b.products.update_product(edited).await.unwrap();
    product.name = "Pump v2".into();
    p.a.products.update_product(product.clone()).await.unwrap();
    settle(&p).await;
    for s in [&p.a, &p.b] {
        let got = s.products.get_product_by_code("P1").await.unwrap();
        assert_eq!(got.name, "Pump v2");
        assert_eq!((got.category_id, got.weight), (None, None));
    }
    p.b.products.delete_product(on_b.base.id).await.unwrap();
    settle(&p).await;
    assert!(p.a.products.get_product_by_code("P1").await.is_err());
    assert_eq!(
        p.b.products.search_products("Pump", 5).await.unwrap().len(),
        0
    );
}

#[tokio::test]
async fn the_same_code_on_two_replicas_is_reported_and_kept_until_renamed() {
    let p = pair(ConflictStrategy::FieldLevelMerge).await;
    let on_a = customer("ACME", "From A");
    p.a.customers.create_customer(on_a).await.unwrap();
    let on_b = customer("ACME", "From B");
    let mut on_b = p.b.customers.create_customer(on_b).await.unwrap();
    let (a, b) = (&sync(&p.a).service, &sync(&p.b).service);
    a.sync_now().await.unwrap();
    // B cannot store A's customer: reported now and on every later round, not dropped.
    for _ in 0..3 {
        let e = b.sync_now().await.unwrap_err();
        assert!(e.message().contains("Customer 'ACME'"), "{e}");
        assert_eq!(b.state(), SyncState::Error);
        assert_eq!(b.last_error().as_deref(), Some(e.message()));
    }
    // Renaming B's own customer frees the code.
    on_b.code = "ACME-2".into();
    p.b.customers.update_customer(on_b).await.unwrap();
    b.sync_now().await.unwrap();
    assert_eq!((b.state(), b.last_error()), (SyncState::Idle, None));
    a.sync_now().await.unwrap();
    for s in [&p.a, &p.b] {
        assert_eq!(acme(s).await.name, "From A");
        let renamed = s.customers.get_customer_by_code("ACME-2").await.unwrap();
        assert_eq!(renamed.name, "From B");
    }
}

#[tokio::test]
async fn writes_survive_any_number_of_offline_rounds() {
    let p = pair(ConflictStrategy::FieldLevelMerge).await;
    let shared = p.dir.path().join("shared");
    std::fs::remove_dir(&shared).unwrap();
    p.a.customers
        .create_customer(customer("ACME", "Acme"))
        .await
        .unwrap();
    for _ in 0..12 {
        assert!(sync(&p.a).service.sync_now().await.is_err());
    }
    assert_eq!(sync(&p.a).service.pending_cached(), 1);
    std::fs::create_dir(&shared).unwrap();
    settle(&p).await;
    assert_eq!(acme(&p.b).await.name, "Acme");
}
