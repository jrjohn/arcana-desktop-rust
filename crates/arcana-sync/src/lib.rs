//! CRDTs, conflict resolution and the sync service (C# `Arcana.Sync`).
//!
//! C# ships only the CRDT data structures and an unimplemented `SyncService` interface.
//! This crate adds [`QueueSyncService`] (queue table + pluggable [`SyncTransport`]), the
//! [`CrdtReplica`] that turns local writes into [`CrdtDocument`] changes and merges remote
//! ones, and two transports: [`FileSyncTransport`] (shared directory) and the in-memory
//! [`LoopbackHub`]. There is no sync server; another transport (HTTP, TCP, …) only has to
//! implement [`SyncTransport`].

mod conflict;
mod document;
mod file_transport;
mod lww;
mod mv_register;
mod queue_service;
mod replica;
mod service;
mod syncable;
mod transport;
mod vector_clock;

pub use conflict::{
    ConflictResolutionResult, ConflictResolutionStrategy, ConflictResolver, FieldDescriptor,
    FieldPolicy, Mergeable, SyncConflict,
};
pub use document::{CrdtDocument, DELETED_FIELD, EntityVersion};
pub use file_transport::FileSyncTransport;
pub use lww::{LwwMap, LwwRegister};
pub use mv_register::MvRegister;
pub use queue_service::{QueueSyncService, SyncOptions};
pub use replica::{ConflictingVersion, CrdtReplica, EntityProjection, OpenConflict};
pub use service::{
    SyncCompleted, SyncCompletedHandler, SyncOperationType, SyncService, SyncServiceExt, SyncState,
    SyncStateChanged, SyncStateHandler,
};
pub use syncable::{SyncConflictRecord, SyncMeta, SyncMetadata, SyncableEntity};
pub use transport::{ChangeApplier, LoopbackHub, LoopbackTransport, SyncChange, SyncTransport};
pub use vector_clock::{CausalRelation, VectorClock};
