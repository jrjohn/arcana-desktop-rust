//! Product replication: the write-side decorator and the read-side projection.
//!
//! A product's category is an integer id that differs per replica, so the document carries
//! the category's code and name instead; the receiving replica looks the code up and creates
//! the category when it does not have it yet.

use std::sync::Arc;

use arcana_core::{AppError, AppResult, ErrorCode, PageRequest, PagedResult};
use arcana_data::ProductRepository;
use arcana_domain::services::ProductService;
use arcana_domain::{Product, ProductCategory};
use arcana_sync::{DELETED_FIELD, EntityProjection, SyncOperationType};
use async_trait::async_trait;
use serde_json::{Map, Value, json};

use super::fields::{decimal, set_bool, set_decimal, set_optional, set_text};
use super::recorder::ChangeRecorder;

/// `SyncChange::entity_type` of products.
pub const PRODUCT_ENTITY: &str = "Product";

const CATEGORY: &str = "category";
const WEIGHT: &str = "weight";

/// The replicated fields of a product, `category` being the category `category_id` points to.
#[must_use]
pub fn product_values(p: &Product, category: Option<&ProductCategory>) -> Map<String, Value> {
    let v = json!({
        "code": p.code,
        "name": p.name,
        "description": p.description,
        CATEGORY: category.map(|c| json!({ "code": c.code, "name": c.name })),
        "unit": p.unit,
        "price": p.price.to_string(),
        "cost": p.cost.to_string(),
        "stock_quantity": p.stock_quantity.to_string(),
        "min_stock_level": p.min_stock_level.to_string(),
        "max_stock_level": p.max_stock_level.to_string(),
        "is_active": p.is_active,
        "barcode": p.barcode,
        WEIGHT: p.weight.map(|w| w.to_string()),
        DELETED_FIELD: p.base.soft_delete.is_deleted,
    });
    match v {
        Value::Object(m) => m,
        _ => Map::new(),
    }
}

fn apply_values(p: &mut Product, values: &Map<String, Value>) {
    set_text(values, "code", &mut p.code);
    set_text(values, "name", &mut p.name);
    set_optional(values, "description", &mut p.description);
    set_text(values, "unit", &mut p.unit);
    set_decimal(values, "price", &mut p.price);
    set_decimal(values, "cost", &mut p.cost);
    set_decimal(values, "stock_quantity", &mut p.stock_quantity);
    set_decimal(values, "min_stock_level", &mut p.min_stock_level);
    set_decimal(values, "max_stock_level", &mut p.max_stock_level);
    set_bool(values, "is_active", &mut p.is_active);
    set_optional(values, "barcode", &mut p.barcode);
    if let Some(w) = values.get(WEIGHT) {
        p.weight = decimal(w);
    }
}

/// Writes merged product state into the `Products` table (bypassing the service, so a remote
/// change is not queued again).
pub struct ProductProjection<R> {
    repo: R,
}

impl<R: ProductRepository> ProductProjection<R> {
    #[must_use]
    pub fn new(repo: R) -> Self {
        Self { repo }
    }

    async fn category_id(&self, category: &Value) -> AppResult<Option<i32>> {
        let text = |key: &str| category.get(key).and_then(Value::as_str);
        let Some(code) = text("code") else {
            return Ok(None);
        };
        let known = self.repo.get_categories().await?;
        if let Some(c) = known.iter().find(|c| c.code == code) {
            return Ok(Some(c.base.id));
        }
        let created = self
            .repo
            .add_category(ProductCategory {
                code: code.to_owned(),
                name: text("name").unwrap_or(code).to_owned(),
                ..ProductCategory::default()
            })
            .await?;
        Ok(Some(created.base.id))
    }
}

#[async_trait]
impl<R: ProductRepository + Send + Sync> EntityProjection for ProductProjection<R> {
    fn entity_type(&self) -> &'static str {
        PRODUCT_ENTITY
    }

    async fn materialize(&self, sync_id: &str, values: &Map<String, Value>) -> AppResult<()> {
        let mut deleted = false;
        set_bool(values, DELETED_FIELD, &mut deleted);
        let existing = self.repo.get_by_sync_id_any(sync_id).await?;
        let is_new = existing.is_none();
        let mut p = existing.unwrap_or_default();
        // A deleted row stays deleted; one that was never here is not created just to delete it.
        if p.base.soft_delete.is_deleted || (is_new && deleted) {
            return Ok(());
        }
        apply_values(&mut p, values);
        if let Some(category) = values.get(CATEGORY) {
            p.category_id = self.category_id(category).await?;
        }
        if is_new {
            p.base.sync.sync_id = uuid::Uuid::parse_str(sync_id)
                .map_err(|e| AppError::data(ErrorCode::DataCorruption, e.to_string()))?;
            return self.repo.add(p).await.map(|_| ());
        }
        self.repo.update(&mut p).await?;
        if deleted {
            self.repo.delete(&mut p).await?;
        }
        Ok(())
    }
}

/// [`ProductService`] decorator: after each successful write, records the product's new field
/// values as a CRDT change and queues it for sync.
pub struct SyncingProductService {
    inner: Arc<dyn ProductService>,
    changes: ChangeRecorder,
}

impl SyncingProductService {
    #[must_use]
    pub fn new(inner: Arc<dyn ProductService>, changes: ChangeRecorder) -> Self {
        Self { inner, changes }
    }

    async fn record(&self, p: &Product, op: SyncOperationType) -> AppResult<()> {
        let categories = match p.category_id {
            Some(_) => self.inner.get_categories().await?,
            None => Vec::new(),
        };
        let category = categories.iter().find(|c| Some(c.base.id) == p.category_id);
        let values = product_values(p, category);
        self.changes
            .record(PRODUCT_ENTITY, p.base.sync.sync_id, &values, op)
            .await
    }
}

#[async_trait]
impl ProductService for SyncingProductService {
    async fn get_products(&self, request: &PageRequest) -> AppResult<PagedResult<Product>> {
        self.inner.get_products(request).await
    }
    async fn get_product_by_id(&self, id: i32) -> AppResult<Product> {
        self.inner.get_product_by_id(id).await
    }
    async fn get_product_by_code(&self, code: &str) -> AppResult<Product> {
        self.inner.get_product_by_code(code).await
    }
    async fn search_products(
        &self,
        search_term: &str,
        max_results: u32,
    ) -> AppResult<Vec<Product>> {
        self.inner.search_products(search_term, max_results).await
    }
    async fn get_products_by_category(&self, category_id: i32) -> AppResult<Vec<Product>> {
        self.inner.get_products_by_category(category_id).await
    }
    async fn create_product(&self, product: Product) -> AppResult<Product> {
        let created = self.inner.create_product(product).await?;
        self.record(&created, SyncOperationType::Create).await?;
        Ok(created)
    }
    async fn update_product(&self, product: Product) -> AppResult<Product> {
        let updated = self.inner.update_product(product).await?;
        self.record(&updated, SyncOperationType::Update).await?;
        Ok(updated)
    }
    async fn delete_product(&self, id: i32) -> AppResult<()> {
        let mut product = self.inner.get_product_by_id(id).await?;
        self.inner.delete_product(id).await?;
        product.base.soft_delete.is_deleted = true;
        self.record(&product, SyncOperationType::Delete).await
    }
    async fn get_categories(&self) -> AppResult<Vec<ProductCategory>> {
        self.inner.get_categories().await
    }
}
