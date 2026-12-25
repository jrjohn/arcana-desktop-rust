//! What every syncing service decorator does after a successful write.

use std::sync::Arc;

use arcana_core::AppResult;
use arcana_sync::{CrdtReplica, SyncOperationType, SyncService};
use serde_json::{Map, Value};
use uuid::Uuid;

/// Records an entity's new field values as a CRDT change and queues it for sync.
#[derive(Clone)]
pub struct ChangeRecorder {
    replica: Arc<CrdtReplica>,
    sync: Arc<dyn SyncService>,
}

impl ChangeRecorder {
    #[must_use]
    pub fn new(replica: Arc<CrdtReplica>, sync: Arc<dyn SyncService>) -> Self {
        Self { replica, sync }
    }

    pub(super) async fn record(
        &self,
        entity_type: &str,
        sync_id: Uuid,
        values: &Map<String, Value>,
        op: SyncOperationType,
    ) -> AppResult<()> {
        let id = sync_id.to_string();
        if let Some(payload) = self.replica.record_local(entity_type, &id, values).await? {
            self.sync
                .queue_for_sync(entity_type, &id, Some(payload), op)
                .await?;
        }
        Ok(())
    }
}
