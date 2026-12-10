//! A CRDT replica: records local writes as [`CrdtDocument`] changes and merges remote ones.
//!
//! Local write → [`CrdtReplica::record_local`] updates and persists the entity's document and
//! returns it as the payload to queue for sync. Remote change → [`ChangeApplier::apply`]
//! merges the received document into the stored one, persists the result and hands the
//! merged field values to the entity's [`EntityProjection`], which writes them to the entity
//! table. Concurrent edits (neither clock dominates) are counted as resolved conflicts.

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use arcana_core::{AppError, AppResult, ErrorCode};
use arcana_data::CrdtStateDao;
use async_trait::async_trait;
use serde_json::{Map, Value};

use crate::{CausalRelation, ChangeApplier, CrdtDocument, SyncChange};

/// Writes merged CRDT state of one entity type to its table.
#[async_trait]
pub trait EntityProjection: Send + Sync {
    /// The `SyncChange::entity_type` this projection owns.
    fn entity_type(&self) -> &'static str;
    /// Make the stored entity `sync_id` hold `values` (create it when missing).
    async fn materialize(&self, sync_id: &str, values: &Map<String, Value>) -> AppResult<()>;
}

/// One replica of the synced entities.
pub struct CrdtReplica {
    node_id: String,
    store: Arc<dyn CrdtStateDao>,
    projections: HashMap<&'static str, Arc<dyn EntityProjection>>,
    conflicts: AtomicU64,
    applied: AtomicU64,
}

impl std::fmt::Debug for CrdtReplica {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CrdtReplica")
            .field("node_id", &self.node_id)
            .field("entity_types", &self.projections.keys().collect::<Vec<_>>())
            .finish_non_exhaustive()
    }
}

impl CrdtReplica {
    #[must_use]
    pub fn new(
        node_id: impl Into<String>,
        store: Arc<dyn CrdtStateDao>,
        projections: Vec<Arc<dyn EntityProjection>>,
    ) -> Self {
        Self {
            node_id: node_id.into(),
            store,
            projections: projections
                .into_iter()
                .map(|p| (p.entity_type(), p))
                .collect(),
            conflicts: AtomicU64::new(0),
            applied: AtomicU64::new(0),
        }
    }

    #[must_use]
    pub fn node_id(&self) -> &str {
        &self.node_id
    }

    /// Concurrent remote edits merged so far (each one resolved field by field, LWW).
    #[must_use]
    pub fn conflicts_resolved(&self) -> u64 {
        self.conflicts.load(Ordering::Relaxed)
    }

    /// Remote changes that altered local state.
    #[must_use]
    pub fn changes_applied(&self) -> u64 {
        self.applied.load(Ordering::Relaxed)
    }

    async fn load(&self, entity_type: &str, sync_id: &str) -> AppResult<CrdtDocument> {
        match self.store.get(entity_type, sync_id).await? {
            Some(json) => CrdtDocument::from_json(&json),
            None => Ok(CrdtDocument::new()),
        }
    }

    /// The stored document of an entity (empty when never seen).
    ///
    /// # Errors
    /// Storage failure or a corrupt stored document.
    pub async fn document(&self, entity_type: &str, sync_id: &str) -> AppResult<CrdtDocument> {
        self.load(entity_type, sync_id).await
    }

    /// Record a local write. Returns the document JSON to queue for sync, or `None` when no
    /// field changed (nothing to send).
    ///
    /// # Errors
    /// Storage failure or a corrupt stored document.
    pub async fn record_local(
        &self,
        entity_type: &str,
        sync_id: &str,
        values: &Map<String, Value>,
    ) -> AppResult<Option<String>> {
        let mut doc = self.load(entity_type, sync_id).await?;
        if !doc.record_local(&self.node_id, values) {
            return Ok(None);
        }
        let json = doc.to_json()?;
        self.store.put(entity_type, sync_id, &json).await?;
        Ok(Some(json))
    }
}

#[async_trait]
impl ChangeApplier for CrdtReplica {
    async fn apply(&self, change: &SyncChange) -> AppResult<()> {
        let projection = self
            .projections
            .get(change.entity_type.as_str())
            .ok_or_else(|| {
                AppError::data(
                    ErrorCode::QueryFailed,
                    format!(
                        "no projection for synced entity type '{}'",
                        change.entity_type
                    ),
                )
            })?;
        let Some(payload) = change.payload.as_deref() else {
            return Ok(());
        };
        let remote = CrdtDocument::from_json(payload)?;
        let local = self.load(&change.entity_type, &change.entity_id).await?;
        let merged = local.merge(&remote);
        if merged == local {
            return Ok(());
        }
        if local.relation(&remote) == CausalRelation::Concurrent {
            self.conflicts.fetch_add(1, Ordering::Relaxed);
        }
        // Table first, CRDT state second: if the projection fails the stored state is not
        // advanced, so the next delivery of this (full-state) document retries the merge.
        projection
            .materialize(&change.entity_id, &merged.values())
            .await?;
        self.store
            .put(&change.entity_type, &change.entity_id, &merged.to_json()?)
            .await?;
        self.applied.fetch_add(1, Ordering::Relaxed);
        Ok(())
    }
}
