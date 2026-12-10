//! Local-first replication wired into the app's services.
//!
//! Synced entity: **customers**. Every create / update / delete through the
//! [`CustomerService`](arcana_domain::services::CustomerService) becomes a field-level CRDT
//! change ([`arcana_sync::CrdtReplica::record_local`]), persisted in `CrdtState` and queued in
//! `SyncQueue`; [`arcana_sync::QueueSyncService`] pushes the queue through the configured
//! [`SyncTransport`] and merges what other replicas pushed. Writes made while the transport
//! is unreachable stay queued and go out on the next successful round.
//!
//! Orders and products are not replicated yet (orders reference customers by local integer
//! id, which differs per replica).

mod customer;

use std::sync::Arc;
use std::time::Duration;

use arcana_data::crdt_state_dao;
use arcana_sync::{CrdtReplica, EntityProjection, QueueSyncService, SyncOptions, SyncTransport};

/// Re-exported so the composition root can build a customer without seeing the domain crate.
pub use arcana_domain::Customer;
pub use arcana_sync::{FileSyncTransport, LoopbackHub, SyncService, SyncState};
pub use customer::{CUSTOMER_ENTITY, CustomerProjection, SyncingCustomerService, customer_values};

use crate::wiring::ArcanaServices;

/// How a replica syncs.
#[derive(Clone)]
pub struct SyncSetup {
    /// Stable id of this replica (persist it: a new id per start would look like a new node).
    pub node_id: String,
    pub transport: Arc<dyn SyncTransport>,
    /// Background round interval for [`SyncService::start`].
    pub interval: Duration,
}

impl std::fmt::Debug for SyncSetup {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SyncSetup")
            .field("node_id", &self.node_id)
            .field("interval", &self.interval)
            .finish_non_exhaustive()
    }
}

/// The running sync pieces of one replica.
#[derive(Clone)]
pub struct SyncHandle {
    pub service: Arc<dyn SyncService>,
    pub replica: Arc<CrdtReplica>,
}

impl std::fmt::Debug for SyncHandle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SyncHandle")
            .field("node_id", &self.replica.node_id())
            .field("state", &self.service.state())
            .finish_non_exhaustive()
    }
}

/// Build the replica and sync service for `services` and route customer writes through them.
pub(crate) fn install(services: &mut ArcanaServices, setup: SyncSetup) {
    let db = services.db.clone();
    let projection: Arc<dyn EntityProjection> = Arc::new(CustomerProjection::new(
        arcana_data::customer_repository(db.clone()),
    ));
    let replica = Arc::new(CrdtReplica::new(
        setup.node_id.clone(),
        crdt_state_dao(db.clone()),
        vec![projection],
    ));
    let mut options = SyncOptions::new(setup.node_id);
    options.interval = setup.interval;
    let service: Arc<dyn SyncService> = Arc::new(QueueSyncService::new(
        db,
        setup.transport,
        replica.clone(),
        options,
    ));
    services.customers = Arc::new(SyncingCustomerService::new(
        services.customers.clone(),
        replica.clone(),
        service.clone(),
    ));
    services.sync = Some(SyncHandle { service, replica });
}
