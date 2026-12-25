//! A CRDT replica: records local writes as [`CrdtDocument`] changes and merges remote ones.
//!
//! Local write → [`CrdtReplica::record_local`] updates and persists the entity's document and
//! returns it as the payload to queue for sync. Remote change → [`ChangeApplier::apply`]
//! merges the received document into the stored one, persists the result and hands the values
//! chosen by the [`ConflictResolver`] to the entity's [`EntityProjection`], which writes them
//! to the entity table.
//!
//! A change the projection cannot store (say its unique code is taken by another local row) is
//! kept and retried every round by [`ChangeApplier::settle`]: the transport delivers each
//! change once, so dropping it would lose it.

use std::collections::{BTreeMap, HashMap};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use arcana_core::{AppError, AppResult, ErrorCode, Timestamp};
use arcana_data::CrdtStateDao;
use async_trait::async_trait;
use serde_json::{Map, Value};

use crate::{
    CausalRelation, ChangeApplier, ConflictResolutionStrategy, ConflictResolver, CrdtDocument,
    EntityVersion, SyncChange,
};

/// Writes merged CRDT state of one entity type to its table.
#[async_trait]
pub trait EntityProjection: Send + Sync {
    /// The `SyncChange::entity_type` this projection owns.
    fn entity_type(&self) -> &'static str;
    /// Make the stored entity `sync_id` hold `values` (create it when missing).
    async fn materialize(&self, sync_id: &str, values: &Map<String, Value>) -> AppResult<()>;
}

/// One side of an [`OpenConflict`].
#[derive(Debug, Clone, PartialEq)]
pub struct ConflictingVersion {
    /// The replica that wrote it.
    pub node_id: String,
    pub written_at: Timestamp,
    pub values: Map<String, Value>,
}

/// An entity edited concurrently under [`ConflictResolutionStrategy::KeepBoth`], waiting for
/// the user to save the version they want.
#[derive(Debug, Clone, PartialEq)]
pub struct OpenConflict {
    pub entity_type: String,
    pub sync_id: String,
    pub versions: Vec<ConflictingVersion>,
}

impl OpenConflict {
    fn new(entity_type: &str, sync_id: &str, doc: &CrdtDocument) -> Self {
        let version = |v: &EntityVersion| {
            let (written_at, node) = v.last_write().unwrap_or_default();
            ConflictingVersion {
                node_id: node.to_owned(),
                written_at,
                values: v.values(),
            }
        };
        Self {
            entity_type: entity_type.to_owned(),
            sync_id: sync_id.to_owned(),
            versions: doc.conflicting_versions().map(version).collect(),
        }
    }

    /// The fields the versions disagree on, with each version's value in version order.
    #[must_use]
    pub fn differences(&self) -> BTreeMap<&str, Vec<&Value>> {
        let mut out = BTreeMap::new();
        for key in self.versions.iter().flat_map(|v| v.values.keys()) {
            let sides: Vec<&Value> = self
                .versions
                .iter()
                .map(|v| v.values.get(key).unwrap_or(&Value::Null))
                .collect();
            if sides.windows(2).any(|w| w[0] != w[1]) {
                out.insert(key.as_str(), sides);
            }
        }
        out
    }
}

type OpenConflicts = BTreeMap<(String, String), OpenConflict>;

/// One replica of the synced entities.
pub struct CrdtReplica {
    node_id: String,
    store: Arc<dyn CrdtStateDao>,
    projections: HashMap<&'static str, Arc<dyn EntityProjection>>,
    resolver: Arc<ConflictResolver>,
    conflicts: AtomicU64,
    applied: AtomicU64,
    open: Mutex<OpenConflicts>,
    /// Serialises read-modify-write of the stored documents (UI writes vs. sync rounds).
    state: tokio::sync::Mutex<()>,
}

impl std::fmt::Debug for CrdtReplica {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CrdtReplica")
            .field("node_id", &self.node_id)
            .field("entity_types", &self.projections.keys().collect::<Vec<_>>())
            .field("strategy", &self.strategy())
            .finish_non_exhaustive()
    }
}

impl CrdtReplica {
    /// A replica that merges concurrent edits field by field
    /// ([`ConflictResolutionStrategy::FieldLevelMerge`]).
    #[must_use]
    pub fn new(
        node_id: impl Into<String>,
        store: Arc<dyn CrdtStateDao>,
        projections: Vec<Arc<dyn EntityProjection>>,
    ) -> Self {
        let node_id = node_id.into();
        let mut resolver = ConflictResolver::new(node_id.clone());
        resolver.configure::<EntityVersion>(ConflictResolutionStrategy::FieldLevelMerge);
        Self {
            node_id,
            store,
            projections: projections
                .into_iter()
                .map(|p| (p.entity_type(), p))
                .collect(),
            resolver: Arc::new(resolver),
            conflicts: AtomicU64::new(0),
            applied: AtomicU64::new(0),
            open: Mutex::new(BTreeMap::new()),
            state: tokio::sync::Mutex::new(()),
        }
    }

    /// Resolve concurrent edits with `resolver`'s strategy for [`EntityVersion`]. Use the same
    /// strategy on every replica: the stored documents converge either way, but each replica
    /// shows what its own strategy picks.
    #[must_use]
    pub fn with_resolver(mut self, resolver: Arc<ConflictResolver>) -> Self {
        self.resolver = resolver;
        self
    }

    #[must_use]
    pub fn node_id(&self) -> &str {
        &self.node_id
    }

    /// How concurrent edits are resolved.
    #[must_use]
    pub fn strategy(&self) -> ConflictResolutionStrategy {
        self.resolver.strategy_for::<EntityVersion>()
    }

    /// Concurrent remote edits merged so far.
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

    async fn save(&self, entity_type: &str, sync_id: &str, doc: &CrdtDocument) -> AppResult<()> {
        self.store
            .put(entity_type, sync_id, &doc.to_json()?, doc.has_conflict())
            .await?;
        self.track(entity_type, sync_id, doc);
        Ok(())
    }

    /// Keep the in-memory list of open conflicts in step with a saved document.
    fn track(&self, entity_type: &str, sync_id: &str, doc: &CrdtDocument) {
        let Ok(mut open) = self.open.lock() else {
            return;
        };
        let key = (entity_type.to_owned(), sync_id.to_owned());
        let deleted = doc
            .conflicting_versions()
            .any(|v| v.fields.get::<bool>(crate::DELETED_FIELD) == Some(true));
        if self.strategy() == ConflictResolutionStrategy::KeepBoth && doc.has_conflict() && !deleted
        {
            open.insert(key, OpenConflict::new(entity_type, sync_id, doc));
        } else {
            open.remove(&key);
        }
    }

    /// The stored document of an entity (empty when never seen).
    ///
    /// # Errors
    /// Storage failure or a corrupt stored document.
    pub async fn document(&self, entity_type: &str, sync_id: &str) -> AppResult<CrdtDocument> {
        self.load(entity_type, sync_id).await
    }

    /// Record a local write. Returns the document JSON to queue for sync, or `None` when
    /// nothing changed (nothing to send). When whole versions compete (every strategy but
    /// field-level merge), saving settles the conflict on the saved values.
    ///
    /// # Errors
    /// Storage failure or a corrupt stored document.
    pub async fn record_local(
        &self,
        entity_type: &str,
        sync_id: &str,
        values: &Map<String, Value>,
    ) -> AppResult<Option<String>> {
        let _state = self.state.lock().await;
        let mut doc = self.load(entity_type, sync_id).await?;
        let changed = if self.strategy() == ConflictResolutionStrategy::FieldLevelMerge {
            doc.record_local(&self.node_id, values)
        } else {
            doc.settle(&self.node_id, values)
        };
        if !changed {
            return Ok(None);
        }
        self.save(entity_type, sync_id, &doc).await?;
        Ok(Some(doc.to_json()?))
    }

    /// Merge `remote` into the stored document and the entity table.
    async fn integrate(
        &self,
        projection: &dyn EntityProjection,
        sync_id: &str,
        remote: &CrdtDocument,
    ) -> AppResult<()> {
        let entity_type = projection.entity_type();
        let local = self.load(entity_type, sync_id).await?;
        let merged = local.merge(remote);
        if merged == local {
            return Ok(());
        }
        // Table first, CRDT state second: if the projection fails the stored state is not
        // advanced, so the retry of this (full-state) document merges it again.
        projection
            .materialize(sync_id, &merged.resolved_values(&self.resolver))
            .await?;
        self.save(entity_type, sync_id, &merged).await?;
        if local.relation(remote) == CausalRelation::Concurrent {
            self.conflicts.fetch_add(1, Ordering::Relaxed);
        }
        self.applied.fetch_add(1, Ordering::Relaxed);
        Ok(())
    }
}

#[async_trait]
impl ChangeApplier for CrdtReplica {
    /// `Ok` means the change is durable here: merged, or kept for [`Self::settle`] to retry.
    async fn apply(&self, change: &SyncChange) -> AppResult<()> {
        let Some(payload) = change.payload.as_deref() else {
            return Ok(());
        };
        let _state = self.state.lock().await;
        let (entity_type, id) = (change.entity_type.as_str(), change.entity_id.as_str());
        let mut remote = CrdtDocument::from_json(payload)?;
        let deferred = self.store.get_deferred(entity_type, id).await?;
        if let Some(earlier) = &deferred {
            remote = remote.merge(&CrdtDocument::from_json(earlier)?);
        }
        let outcome = match self.projections.get(entity_type) {
            Some(p) => self.integrate(p.as_ref(), id, &remote).await,
            // Sent by a newer version of the app: kept until this one is upgraded.
            None => Err(AppError::data(
                ErrorCode::QueryFailed,
                format!("no projection for synced entity type '{entity_type}'"),
            )),
        };
        match outcome {
            Ok(()) if deferred.is_some() => self.store.delete_deferred(entity_type, id).await,
            Ok(()) => Ok(()),
            Err(e) => {
                tracing::warn!("synced {entity_type} {id} deferred: {e}");
                self.store
                    .put_deferred(entity_type, id, &remote.to_json()?)
                    .await
            }
        }
    }

    async fn settle(&self) -> AppResult<()> {
        let _state = self.state.lock().await;
        for row in self.store.list_conflicts().await? {
            let doc = CrdtDocument::from_json(&row.state_json)?;
            self.track(&row.entity_type, &row.sync_id, &doc);
        }
        let mut first_error = None;
        for row in self.store.list_deferred().await? {
            let Some(projection) = self.projections.get(row.entity_type.as_str()) else {
                continue;
            };
            let remote = CrdtDocument::from_json(&row.state_json)?;
            match self
                .integrate(projection.as_ref(), &row.sync_id, &remote)
                .await
            {
                Ok(()) => {
                    self.store
                        .delete_deferred(&row.entity_type, &row.sync_id)
                        .await?;
                }
                Err(e) => {
                    let label = remote.fields.get::<String>("code").unwrap_or(row.sync_id);
                    first_error.get_or_insert(AppError::data(
                        e.code(),
                        format!(
                            "{} '{label}' received from another replica cannot be stored yet: {}",
                            row.entity_type,
                            e.message()
                        ),
                    ));
                }
            }
        }
        first_error.map_or(Ok(()), Err)
    }

    fn open_conflicts(&self) -> Vec<OpenConflict> {
        self.open
            .lock()
            .map_or_default(|open| open.values().cloned().collect())
    }
}
