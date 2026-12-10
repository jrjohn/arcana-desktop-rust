//! The order list filters in SQL: with more orders than the old in-memory scan cap
//! (`MAX_SCAN = 10_000`) a filter still finds every match, sorts across all of them and
//! counts them exactly. The old task loaded the first 10 000 orders and filtered those, so
//! these assertions failed on it (matches past the cap were silently dropped).

use std::sync::Arc;

use arcana_domain::{Customer, OrderStatus};
use arcana_infra::network::{ProbeNetworkMonitor, StaticProbe};
use arcana_infra::security::TokenServiceOptions;
use arcana_infra::wiring::{ArcanaConfig, ArcanaServices};
use arcana_ui::UiServices;
use arcana_ui::pages::order_list::{self, Input, OrderQuery, SortColumn, Task};

const TOTAL: u32 = 10_050;

async fn services(dir: &std::path::Path) -> (ArcanaServices, UiServices) {
    let config = ArcanaConfig {
        token_key: b"large-list-key-0123456789abcdefgh".to_vec(),
        token_options: TokenServiceOptions::default(),
        settings_path: dir.join("prefs.json"),
        app_settings_path: dir.join("settings.json"),
    };
    let svc = ArcanaServices::in_memory(config).await.unwrap();
    let customer = svc
        .customers
        .create_customer(Customer {
            code: "BULK".into(),
            name: "Bulk Buyer".into(),
            is_active: true,
            ..Customer::default()
        })
        .await
        .unwrap();
    // Every 1000th order is Confirmed (10 of them).
    arcana_infra::seed::seed_bulk_orders(&svc, &customer, TOTAL, 1_000)
        .await
        .unwrap();
    let ui = UiServices::from_arcana(
        &svc,
        Arc::new(ProbeNetworkMonitor::new(StaticProbe(true))),
        dir,
        arcana_ui::plugin_document::BuiltinPlugins::default(),
    );
    (svc, ui)
}

fn query() -> OrderQuery {
    OrderQuery {
        page: 1,
        page_size: 20,
        search: String::new(),
        status: None,
        from: None,
        to: None,
        sort: SortColumn::OrderNumber,
        descending: false,
    }
}

async fn run(ui: &UiServices, q: OrderQuery) -> arcana_core::PagedResult<arcana_domain::Order> {
    match order_list::run(Task::Query(q), ui.clone()).await {
        Input::Loaded(r) => r.unwrap(),
        other => panic!("unexpected {other:?}"),
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn filters_beyond_ten_thousand_orders_are_exact() {
    let dir = tempfile::tempdir().unwrap();
    let (_svc, ui) = services(dir.path()).await;

    // Search that only matches orders past the old cap (#10 001..=#10 050).
    let r = run(
        &ui,
        OrderQuery {
            search: "bulk0100".into(),
            ..query()
        },
    )
    .await;
    // BULK010000..BULK010050 → 51 orders (10 000 itself plus the 50 past the cap).
    assert_eq!(r.total_count, 51);
    assert_eq!(r.items.len(), 20);
    assert_eq!(r.items[0].order_number, "BULK010000");

    // Status filter: every 1000th → 10 confirmed orders across the whole table.
    let r = run(
        &ui,
        OrderQuery {
            status: Some(OrderStatus::Confirmed),
            sort: SortColumn::Amount,
            descending: true,
            ..query()
        },
    )
    .await;
    assert_eq!(r.total_count, 10);
    // Numeric sort on the amount (n): the largest is #10 000, not the string-max "9000".
    assert_eq!(r.items[0].order_number, "BULK010000");
    assert_eq!(r.items[1].order_number, "BULK009000");

    // Last page of an all-rows date filter: paging reaches the end of the table.
    let r = run(
        &ui,
        OrderQuery {
            from: chrono::NaiveDate::from_ymd_opt(2026, 1, 1),
            page: 503,
            ..query()
        },
    )
    .await;
    assert_eq!(r.total_count, u64::from(TOTAL));
    assert_eq!(r.items.len(), 10);
    assert_eq!(r.items.last().unwrap().order_number, "BULK010050");
}
