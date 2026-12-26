//! Storage of replicated CRDT state (`CrdtState` table) and of received documents that could
//! not be stored in their entity table yet (`CrdtDeferred`). The documents are opaque JSON
//! here: this crate does not know the CRDT types, `arcana-sync` (de)serializes them.

use std::sync::Arc;

use arcana_core::{AppResult, utc_now};
use async_trait::async_trait;
use sqlx::Row;

use crate::db::{Db, db_error};
use crate::row::{SqlValue, ToSql, bind_all, execute_on};

/// One stored document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CrdtRow {
    pub entity_type: String,
    pub sync_id: String,
    pub state_json: String,
}

/// Read / write the CRDT state of the synced entities.
#[async_trait]
pub trait CrdtStateDao: Send + Sync {
    /// The stored state JSON, `None` when this replica has never seen the entity.
    async fn get(&self, entity_type: &str, sync_id: &str) -> AppResult<Option<String>>;
    /// Insert or replace the state JSON; `has_conflict` marks unsettled concurrent versions.
    async fn put(
        &self,
        entity_type: &str,
        sync_id: &str,
        state_json: &str,
        has_conflict: bool,
    ) -> AppResult<()>;
    /// Every state stored with `has_conflict`.
    async fn list_conflicts(&self) -> AppResult<Vec<CrdtRow>>;
    /// The received document waiting to be applied to this entity.
    async fn get_deferred(&self, entity_type: &str, sync_id: &str) -> AppResult<Option<String>>;
    /// Insert or replace the waiting document.
    async fn put_deferred(
        &self,
        entity_type: &str,
        sync_id: &str,
        state_json: &str,
    ) -> AppResult<()>;
    /// Forget the waiting document (it was applied).
    async fn delete_deferred(&self, entity_type: &str, sync_id: &str) -> AppResult<()>;
    /// Every waiting document, oldest first.
    async fn list_deferred(&self) -> AppResult<Vec<CrdtRow>>;
}

/// [`CrdtStateDao`] on the app database.
#[derive(Clone)]
pub struct CrdtStateDaoImpl {
    db: Db,
}

fn key(entity_type: &str, sync_id: &str) -> Vec<SqlValue> {
    vec![
        SqlValue::Text(entity_type.to_owned()),
        SqlValue::Text(sync_id.to_owned()),
    ]
}

impl CrdtStateDaoImpl {
    #[must_use]
    pub fn new(db: Db) -> Self {
        Self { db }
    }

    async fn one(&self, sql: &'static str, params: Vec<SqlValue>) -> AppResult<Option<String>> {
        let mut conn = self.db.lock().await?;
        let row = bind_all(sqlx::query(sql), params)
            .fetch_optional(&mut *conn)
            .await
            .map_err(db_error)?;
        row.map(|r| r.try_get::<String, _>(0).map_err(db_error))
            .transpose()
    }

    async fn rows(&self, sql: &'static str) -> AppResult<Vec<CrdtRow>> {
        let mut conn = self.db.lock().await?;
        let rows = sqlx::query(sql)
            .fetch_all(&mut *conn)
            .await
            .map_err(db_error)?;
        rows.iter()
            .map(|r| {
                Ok(CrdtRow {
                    entity_type: r.try_get(0).map_err(db_error)?,
                    sync_id: r.try_get(1).map_err(db_error)?,
                    state_json: r.try_get(2).map_err(db_error)?,
                })
            })
            .collect()
    }

    async fn execute(&self, sql: &str, params: Vec<SqlValue>) -> AppResult<()> {
        let mut conn = self.db.lock().await?;
        execute_on(&mut conn, sql, params).await.map(|_| ())
    }
}

#[async_trait]
impl CrdtStateDao for CrdtStateDaoImpl {
    async fn get(&self, entity_type: &str, sync_id: &str) -> AppResult<Option<String>> {
        self.one(
            "SELECT \"StateJson\" FROM \"CrdtState\" WHERE \"EntityType\" = ? AND \"SyncId\" = ?",
            key(entity_type, sync_id),
        )
        .await
    }

    async fn put(
        &self,
        entity_type: &str,
        sync_id: &str,
        state_json: &str,
        has_conflict: bool,
    ) -> AppResult<()> {
        let mut params = key(entity_type, sync_id);
        params.push(SqlValue::Text(state_json.to_owned()));
        params.push(has_conflict.to_sql());
        params.push(utc_now().to_sql());
        self.execute(
            "INSERT INTO \"CrdtState\" \
             (\"EntityType\", \"SyncId\", \"StateJson\", \"HasConflict\", \"UpdatedAt\") \
             VALUES (?, ?, ?, ?, ?) ON CONFLICT (\"EntityType\", \"SyncId\") \
             DO UPDATE SET \"StateJson\" = excluded.\"StateJson\", \
             \"HasConflict\" = excluded.\"HasConflict\", \"UpdatedAt\" = excluded.\"UpdatedAt\"",
            params,
        )
        .await
    }

    async fn list_conflicts(&self) -> AppResult<Vec<CrdtRow>> {
        self.rows(
            "SELECT \"EntityType\", \"SyncId\", \"StateJson\" FROM \"CrdtState\" \
             WHERE \"HasConflict\" = 1 ORDER BY \"UpdatedAt\"",
        )
        .await
    }

    async fn get_deferred(&self, entity_type: &str, sync_id: &str) -> AppResult<Option<String>> {
        self.one(
            "SELECT \"StateJson\" FROM \"CrdtDeferred\" \
             WHERE \"EntityType\" = ? AND \"SyncId\" = ?",
            key(entity_type, sync_id),
        )
        .await
    }

    async fn put_deferred(
        &self,
        entity_type: &str,
        sync_id: &str,
        state_json: &str,
    ) -> AppResult<()> {
        let mut params = key(entity_type, sync_id);
        params.push(SqlValue::Text(state_json.to_owned()));
        params.push(utc_now().to_sql());
        self.execute(
            "INSERT INTO \"CrdtDeferred\" \
             (\"EntityType\", \"SyncId\", \"StateJson\", \"ReceivedAt\") \
             VALUES (?, ?, ?, ?) ON CONFLICT (\"EntityType\", \"SyncId\") \
             DO UPDATE SET \"StateJson\" = excluded.\"StateJson\"",
            params,
        )
        .await
    }

    async fn delete_deferred(&self, entity_type: &str, sync_id: &str) -> AppResult<()> {
        self.execute(
            "DELETE FROM \"CrdtDeferred\" WHERE \"EntityType\" = ? AND \"SyncId\" = ?",
            key(entity_type, sync_id),
        )
        .await
    }

    async fn list_deferred(&self) -> AppResult<Vec<CrdtRow>> {
        self.rows(
            "SELECT \"EntityType\", \"SyncId\", \"StateJson\" FROM \"CrdtDeferred\" \
             ORDER BY \"ReceivedAt\"",
        )
        .await
    }
}

/// Default [`CrdtStateDao`] on `db` (callers depend on the trait, not the impl).
#[must_use]
pub fn crdt_state_dao(db: Db) -> Arc<dyn CrdtStateDao> {
    Arc::new(CrdtStateDaoImpl::new(db))
}
