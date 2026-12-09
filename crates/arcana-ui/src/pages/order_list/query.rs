//! The order list query and its translation into one database call.
//!
//! Filtering, sorting and paging all run in SQL (`OrderService::search_orders`, backed by
//! `OrderRepository::get_paged_with_filters`): the result is exact however many orders exist.
//! (An earlier version loaded up to 10 000 candidates and filtered them in memory, which
//! silently dropped matches beyond that cap.)

use arcana_core::PageRequest;
use arcana_domain::OrderStatus;
use arcana_domain::services::OrderFilter;
use chrono::{NaiveDate, NaiveTime};

/// Sortable columns (header click).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SortColumn {
    OrderNumber,
    OrderDate,
    Customer,
    Amount,
    PaymentStatus,
    Status,
}

impl SortColumn {
    /// Database column for server-side sorting.
    #[must_use]
    pub fn column(self) -> &'static str {
        match self {
            Self::OrderNumber => "OrderNumber",
            Self::OrderDate => "OrderDate",
            Self::Customer => "CustomerName",
            Self::Amount => "TotalAmount",
            Self::PaymentStatus => "PaymentStatus",
            Self::Status => "Status",
        }
    }
}

/// Everything the list asks for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OrderQuery {
    pub page: u32,
    pub page_size: u32,
    pub search: String,
    pub status: Option<OrderStatus>,
    pub from: Option<NaiveDate>,
    pub to: Option<NaiveDate>,
    pub sort: SortColumn,
    pub descending: bool,
}

impl OrderQuery {
    /// No filter at all → the database can page.
    #[must_use]
    pub fn is_unfiltered(&self) -> bool {
        self.search.is_empty() && self.status.is_none() && self.from.is_none() && self.to.is_none()
    }

    /// Server-side page request.
    #[must_use]
    pub fn page_request(&self) -> PageRequest {
        let mut r = PageRequest::new(self.page, self.page_size);
        r.sort_by = Some(self.sort.column().to_owned());
        r.descending = self.descending;
        r
    }

    /// The database filter: dates are whole days (`from` 00:00 .. `to` 23:59:59.999999999).
    #[must_use]
    pub fn filter(&self) -> OrderFilter {
        let search = self.search.trim();
        OrderFilter {
            status: self.status,
            customer_id: None,
            from_date: self.from.map(|d| d.and_time(NaiveTime::MIN)),
            to_date: self
                .to
                .and_then(|d| d.and_hms_nano_opt(23, 59, 59, 999_999_999)),
            search: (!search.is_empty()).then(|| search.to_owned()),
        }
    }
}
