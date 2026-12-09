//! Storage of replicated CRDT state (`CrdtState` table). The rows are opaque JSON here: this
//! crate does not know the CRDT types, `arcana-sync` (de)serializes them.

use std::sync::Arc;

use arcana_core::{AppResult, utc_now};
use async_trait::async_trait;
use sqlx::Row;

use crate::db::{Db, db_error};
use crate::row::{SqlValue, ToSql, bind_all, execute_on};

/// Read / write the CRDT state of one entity.
#[async_trait]
pub trait CrdtStateDao: Send + Sync {
    /// The stored state JSON, `None` when this replica has never seen the entity.
    async fn get(&self, entity_type: &str, sync_id: &str) -> AppResult<Option<String>>;
    /// Insert or replace the state JSON.
    async fn put(&self, entity_type: &str, sync_id: &str, state_json: &str) -> AppResult<()>;
}

/// [`CrdtStateDao`] on the app database.
#[derive(Clone)]
pub struct CrdtStateDaoImpl {
    db: Db,
}

impl CrdtStateDaoImpl {
    #[must_use]
    pub fn new(db: Db) -> Self {
        Self { db }
    }
}

#[async_trait]
impl CrdtStateDao for CrdtStateDaoImpl {
    async fn get(&self, entity_type: &str, sync_id: &str) -> AppResult<Option<String>> {
        let mut conn = self.db.lock().await?;
        let row = bind_all(
            sqlx::query(
                "SELECT \"StateJson\" FROM \"CrdtState\" WHERE \"EntityType\" = ? AND \"SyncId\" = ?",
            ),
            vec![
                SqlValue::Text(entity_type.to_owned()),
                SqlValue::Text(sync_id.to_owned()),
            ],
        )
        .fetch_optional(&mut *conn)
        .await
        .map_err(db_error)?;
        row.map(|r| r.try_get::<String, _>(0).map_err(db_error))
            .transpose()
    }

    async fn put(&self, entity_type: &str, sync_id: &str, state_json: &str) -> AppResult<()> {
        let mut conn = self.db.lock().await?;
        execute_on(
            &mut conn,
            "INSERT INTO \"CrdtState\" (\"EntityType\", \"SyncId\", \"StateJson\", \"UpdatedAt\") \
             VALUES (?, ?, ?, ?) ON CONFLICT (\"EntityType\", \"SyncId\") \
             DO UPDATE SET \"StateJson\" = excluded.\"StateJson\", \"UpdatedAt\" = excluded.\"UpdatedAt\"",
            vec![
                SqlValue::Text(entity_type.to_owned()),
                SqlValue::Text(sync_id.to_owned()),
                SqlValue::Text(state_json.to_owned()),
                utc_now().to_sql(),
            ],
        )
        .await
        .map(|_| ())
    }
}

/// Default [`CrdtStateDao`] on `db` (callers depend on the trait, not the impl).
#[must_use]
pub fn crdt_state_dao(db: Db) -> Arc<dyn CrdtStateDao> {
    Arc::new(CrdtStateDaoImpl::new(db))
}
