use arcana_core::{AppResult, PagedResult};
use arcana_domain::Order;

use super::{Input, OrderQuery, Task};
use crate::services::UiServices;

/// One SQL query for filter + sort + page (no in-memory candidate scan).
async fn query(svc: &UiServices, q: &OrderQuery) -> AppResult<PagedResult<Order>> {
    svc.orders
        .search_orders(&q.page_request(), &q.filter())
        .await
}

/// Execute an order-list task.
pub async fn run(task: Task, svc: UiServices) -> Input {
    let msg = |e: arcana_core::AppError| e.to_user_message();
    match task {
        Task::Query(q) => Input::Loaded(query(&svc, &q).await.map_err(msg)),
        Task::Delete { id, order_number } => Input::Deleted(
            svc.orders
                .delete_order(id)
                .await
                .map(|()| order_number)
                .map_err(msg),
        ),
        Task::ChangeStatus { id, status } => Input::StatusChanged(
            svc.orders
                .change_status(id, status)
                .await
                .map(|_| ())
                .map_err(msg),
        ),
    }
}
