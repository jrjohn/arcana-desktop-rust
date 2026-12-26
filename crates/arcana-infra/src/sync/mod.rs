//! Local-first replication wired into the app's services.
//!
//! Synced entities: **customers** and **products**. Every create / update / delete through
//! [`CustomerService`](arcana_domain::services::CustomerService) or
//! [`ProductService`](arcana_domain::services::ProductService) becomes a field-level CRDT
//! change ([`arcana_sync::CrdtReplica::record_local`]), persisted in `CrdtState` and queued in
//! `SyncQueue`; [`arcana_sync::QueueSyncService`] pushes the queue through the configured
//! [`SyncTransport`] and merges what other replicas pushed. Writes made while the transport
//! is unreachable stay queued and go out on the next successful round.
//!
//! Concurrent edits of one record are resolved by the setup's [`ConflictStrategy`].
//!
//! Orders are not replicated: each replica numbers its own (`ORD{date}{sequence}`), so two
//! replicas working offline issue the same order number for different orders.

mod customer;
mod fields;
mod product;
mod recorder;

use std::sync::Arc;
use std::time::Duration;

use arcana_data::crdt_state_dao;
use arcana_sync::{
    ConflictResolver, CrdtReplica, EntityProjection, QueueSyncService, SyncOptions, SyncTransport,
};

/// Re-exported so the composition root can build a customer without seeing the domain crate.
pub use arcana_domain::Customer;
pub use arcana_sync::{
    ConflictResolutionStrategy as ConflictStrategy, EntityVersion, FileSyncTransport, LoopbackHub,
    OpenConflict, SyncService, SyncState,
};
pub use customer::{CUSTOMER_ENTITY, CustomerProjection, SyncingCustomerService, customer_values};
pub use product::{PRODUCT_ENTITY, ProductProjection, SyncingProductService, product_values};
pub use recorder::ChangeRecorder;

use crate::wiring::ArcanaServices;

/// How a replica syncs.
#[derive(Clone)]
pub struct SyncSetup {
    /// Stable id of this replica (persist it: a new id per start would look like a new node).
    pub node_id: String,
    pub transport: Arc<dyn SyncTransport>,
    /// Background round interval for [`SyncService::start`].
    pub interval: Duration,
    /// How concurrent edits are resolved; use the same on every replica.
    pub resolver: Arc<ConflictResolver>,
}

impl SyncSetup {
    /// Concurrent edits are merged field by field unless changed with [`Self::with_strategy`]
    /// or [`Self::with_resolver`].
    #[must_use]
    pub fn new(
        node_id: impl Into<String>,
        transport: Arc<dyn SyncTransport>,
        interval: Duration,
    ) -> Self {
        let node_id = node_id.into();
        Self {
            resolver: Arc::new(ConflictResolver::new(node_id.clone())),
            node_id,
            transport,
            interval,
        }
        .with_strategy(ConflictStrategy::FieldLevelMerge)
    }

    /// Resolve concurrent edits with one of the built-in strategies.
    #[must_use]
    pub fn with_strategy(self, strategy: ConflictStrategy) -> Self {
        let mut resolver = ConflictResolver::new(self.node_id.clone());
        resolver.configure::<EntityVersion>(strategy);
        self.with_resolver(Arc::new(resolver))
    }

    /// Resolve concurrent edits with `resolver`, e.g. one holding a custom rule
    /// ([`ConflictResolver::configure_custom`] for [`EntityVersion`]).
    #[must_use]
    pub fn with_resolver(mut self, resolver: Arc<ConflictResolver>) -> Self {
        self.resolver = resolver;
        self
    }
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

/// Build the replica and sync service for `services` and route customer and product writes
/// through them.
pub(crate) fn install(services: &mut ArcanaServices, setup: SyncSetup) {
    let db = services.db.clone();
    let projections: Vec<Arc<dyn EntityProjection>> = vec![
        Arc::new(CustomerProjection::new(arcana_data::customer_repository(
            db.clone(),
        ))),
        Arc::new(ProductProjection::new(arcana_data::product_repository(
            db.clone(),
        ))),
    ];
    let replica = Arc::new(
        CrdtReplica::new(
            setup.node_id.clone(),
            crdt_state_dao(db.clone()),
            projections,
        )
        .with_resolver(setup.resolver),
    );
    let mut options = SyncOptions::new(setup.node_id);
    options.interval = setup.interval;
    let service: Arc<dyn SyncService> = Arc::new(QueueSyncService::new(
        db,
        setup.transport,
        replica.clone(),
        options,
    ));
    let changes = ChangeRecorder::new(replica.clone(), service.clone());
    services.customers = Arc::new(SyncingCustomerService::new(
        services.customers.clone(),
        changes.clone(),
    ));
    services.products = Arc::new(SyncingProductService::new(
        services.products.clone(),
        changes,
    ));
    services.sync = Some(SyncHandle { service, replica });
}
