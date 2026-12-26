//! Customer replication: the write-side decorator and the read-side projection.

use std::sync::Arc;

use arcana_core::{AppError, AppResult, ErrorCode, PageRequest, PagedResult};
use arcana_data::CustomerRepository;
use arcana_domain::Customer;
use arcana_domain::services::CustomerService;
use arcana_sync::{DELETED_FIELD, EntityProjection, SyncOperationType};
use async_trait::async_trait;
use serde_json::{Map, Value, json};

use super::fields::{set_bool, set_decimal, set_optional, set_text};
use super::recorder::ChangeRecorder;

/// `SyncChange::entity_type` of customers.
pub const CUSTOMER_ENTITY: &str = "Customer";

/// The replicated fields of a customer (everything the user edits, plus the delete flag).
#[must_use]
pub fn customer_values(c: &Customer) -> Map<String, Value> {
    let v = json!({
        "code": c.code,
        "name": c.name,
        "contact_name": c.contact_name,
        "phone": c.phone,
        "email": c.email,
        "address": c.address,
        "city": c.city,
        "state": c.state,
        "postal_code": c.postal_code,
        "country": c.country,
        "tax_id": c.tax_id,
        "credit_limit": c.credit_limit.to_string(),
        "balance": c.balance.to_string(),
        "is_active": c.is_active,
        "notes": c.notes,
        DELETED_FIELD: c.base.soft_delete.is_deleted,
    });
    match v {
        Value::Object(m) => m,
        _ => Map::new(),
    }
}

fn apply_values(c: &mut Customer, values: &Map<String, Value>) {
    set_text(values, "code", &mut c.code);
    set_text(values, "name", &mut c.name);
    set_optional(values, "contact_name", &mut c.contact_name);
    set_optional(values, "phone", &mut c.phone);
    set_optional(values, "email", &mut c.email);
    set_optional(values, "address", &mut c.address);
    set_optional(values, "city", &mut c.city);
    set_optional(values, "state", &mut c.state);
    set_optional(values, "postal_code", &mut c.postal_code);
    set_optional(values, "country", &mut c.country);
    set_optional(values, "tax_id", &mut c.tax_id);
    set_optional(values, "notes", &mut c.notes);
    set_decimal(values, "credit_limit", &mut c.credit_limit);
    set_decimal(values, "balance", &mut c.balance);
    set_bool(values, "is_active", &mut c.is_active);
}

/// Writes merged customer state into the `Customers` table (bypassing the service, so a
/// remote change is not queued again).
pub struct CustomerProjection<R> {
    repo: R,
}

impl<R> CustomerProjection<R> {
    #[must_use]
    pub fn new(repo: R) -> Self {
        Self { repo }
    }
}

#[async_trait]
impl<R: CustomerRepository + Send + Sync> EntityProjection for CustomerProjection<R> {
    fn entity_type(&self) -> &'static str {
        CUSTOMER_ENTITY
    }

    async fn materialize(&self, sync_id: &str, values: &Map<String, Value>) -> AppResult<()> {
        let deleted = values
            .get(DELETED_FIELD)
            .and_then(Value::as_bool)
            .unwrap_or(false);
        match self.repo.get_by_sync_id_any(sync_id).await? {
            Some(mut c) => {
                if c.base.soft_delete.is_deleted {
                    // Deleting wins locally once applied; nothing left to update.
                    return Ok(());
                }
                apply_values(&mut c, values);
                self.repo.update(&mut c).await?;
                if deleted {
                    self.repo.delete(&mut c).await?;
                }
                Ok(())
            }
            None if deleted => Ok(()),
            None => {
                let mut c = Customer::default();
                c.base.sync.sync_id = uuid::Uuid::parse_str(sync_id)
                    .map_err(|e| AppError::data(ErrorCode::DataCorruption, e.to_string()))?;
                apply_values(&mut c, values);
                self.repo.add(c).await.map(|_| ())
            }
        }
    }
}

/// [`CustomerService`] decorator: after each successful write, records the customer's new
/// field values as a CRDT change and queues it for sync.
pub struct SyncingCustomerService {
    inner: Arc<dyn CustomerService>,
    changes: ChangeRecorder,
}

impl SyncingCustomerService {
    #[must_use]
    pub fn new(inner: Arc<dyn CustomerService>, changes: ChangeRecorder) -> Self {
        Self { inner, changes }
    }

    async fn record(&self, c: &Customer, op: SyncOperationType) -> AppResult<()> {
        self.changes
            .record(
                CUSTOMER_ENTITY,
                c.base.sync.sync_id,
                &customer_values(c),
                op,
            )
            .await
    }
}

#[async_trait]
impl CustomerService for SyncingCustomerService {
    async fn get_customers(&self, request: &PageRequest) -> AppResult<PagedResult<Customer>> {
        self.inner.get_customers(request).await
    }
    async fn get_customer_by_id(&self, id: i32) -> AppResult<Customer> {
        self.inner.get_customer_by_id(id).await
    }
    async fn get_customer_by_code(&self, code: &str) -> AppResult<Customer> {
        self.inner.get_customer_by_code(code).await
    }
    async fn search_customers(
        &self,
        search_term: &str,
        max_results: u32,
    ) -> AppResult<Vec<Customer>> {
        self.inner.search_customers(search_term, max_results).await
    }
    async fn create_customer(&self, customer: Customer) -> AppResult<Customer> {
        let created = self.inner.create_customer(customer).await?;
        self.record(&created, SyncOperationType::Create).await?;
        Ok(created)
    }
    async fn update_customer(&self, customer: Customer) -> AppResult<Customer> {
        let updated = self.inner.update_customer(customer).await?;
        self.record(&updated, SyncOperationType::Update).await?;
        Ok(updated)
    }
    async fn delete_customer(&self, id: i32) -> AppResult<()> {
        let mut customer = self.inner.get_customer_by_id(id).await?;
        self.inner.delete_customer(id).await?;
        customer.base.soft_delete.is_deleted = true;
        self.record(&customer, SyncOperationType::Delete).await
    }
    async fn customer_code_exists(&self, code: &str, exclude_id: Option<i32>) -> AppResult<bool> {
        self.inner.customer_code_exists(code, exclude_id).await
    }
}
