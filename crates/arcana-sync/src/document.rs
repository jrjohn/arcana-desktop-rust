//! The replicated state of one entity: a vector clock, a field-level LWW map and, while
//! concurrent edits are unsettled, the competing versions themselves.
//!
//! Each local write sets only the fields that changed, stamped with a timestamp that is
//! never behind anything this replica has already seen (so an edit made after receiving a
//! remote change always wins over it, even with skewed wall clocks). Merging is the union
//! of fields, each resolved by [`crate::LwwRegister::merge`] (later timestamp wins, ties go to the
//! greater node id), with the clocks merged pointwise and the versions kept in an
//! [`MvRegister`]. That merge is commutative, associative and idempotent, so replicas that
//! have seen the same changes hold the same document regardless of delivery order.
//!
//! Which version the user *sees* is a pure function of the document
//! ([`CrdtDocument::resolved_values`]), so the configured [`ConflictResolver`] strategy never
//! influences what is stored or sent and cannot break convergence.

use arcana_core::{AppError, AppResult, ErrorCode, Timestamp, utc_now};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::{CausalRelation, ConflictResolver, LwwMap, Mergeable, MvRegister, VectorClock};

/// Smallest step a local timestamp advances past the newest one already in the document.
const TICK: chrono::Duration = chrono::Duration::microseconds(1);

/// The replicated delete flag. A delete always wins over a concurrent edit, whatever the
/// strategy: replicas that already applied it cannot bring the row back.
pub const DELETED_FIELD: &str = "is_deleted";

/// One whole version of an entity: every field with the stamp of the write that set it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct EntityVersion {
    pub fields: LwwMap,
}

impl EntityVersion {
    /// Stamp and author of the newest write in this version.
    #[must_use]
    pub fn last_write(&self) -> Option<(Timestamp, &str)> {
        self.fields
            .fields()
            .values()
            .map(|r| (r.timestamp(), r.node_id()))
            .max()
    }

    /// Current value of every field.
    #[must_use]
    pub fn values(&self) -> Map<String, Value> {
        self.fields
            .fields()
            .iter()
            .map(|(k, r)| (k.clone(), r.value().clone()))
            .collect()
    }

    fn written_at(&self) -> Timestamp {
        self.last_write().map_or_default(|(ts, _)| ts)
    }

    fn is_deleted(&self) -> bool {
        self.fields.get::<bool>(DELETED_FIELD).unwrap_or(false)
    }
}

impl Mergeable for EntityVersion {
    /// The node that wrote this version, so equal timestamps resolve the same way everywhere.
    fn entity_id(&self) -> String {
        self.last_write()
            .map_or_else(String::new, |(_, node)| node.to_owned())
    }

    /// Every field carries its own stamp, so a field-level merge needs no field list.
    fn merge_fields(local: &Self, remote: &Self, _: Timestamp, _: Timestamp) -> Self {
        Self {
            fields: local.fields.merge(&remote.fields),
        }
    }
}

/// CRDT state of one entity.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct CrdtDocument {
    pub clock: VectorClock,
    /// Per-field last-writer-wins join of every version seen.
    pub fields: LwwMap,
    /// The concurrent versions, in a canonical order; empty when there is only one (which
    /// then is `fields`). Absent in documents written before this field existed.
    #[serde(default, skip_serializing_if = "MvRegister::is_empty")]
    versions: MvRegister<EntityVersion>,
}

impl CrdtDocument {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// A document holding a single version.
    #[must_use]
    pub fn from_parts(clock: VectorClock, fields: LwwMap) -> Self {
        Self {
            clock,
            fields,
            versions: MvRegister::new(),
        }
    }

    /// Parse a document stored / sent as JSON.
    ///
    /// # Errors
    /// `DataCorruption` when the JSON is not a document.
    pub fn from_json(json: &str) -> AppResult<Self> {
        serde_json::from_str(json)
            .map_err(|e| AppError::data(ErrorCode::DataCorruption, e.to_string()))
    }

    /// The document as JSON.
    ///
    /// # Errors
    /// `DataCorruption` when serialization fails (it cannot for JSON values).
    pub fn to_json(&self) -> AppResult<String> {
        serde_json::to_string(self)
            .map_err(|e| AppError::data(ErrorCode::DataCorruption, e.to_string()))
    }

    /// Current value of every field, concurrent edits merged field by field.
    #[must_use]
    pub fn values(&self) -> Map<String, Value> {
        self.fields
            .fields()
            .iter()
            .map(|(k, r)| (k.clone(), r.value().clone()))
            .collect()
    }

    /// Whether concurrent versions are waiting for a write that settles them.
    #[must_use]
    pub fn has_conflict(&self) -> bool {
        self.versions.has_conflict()
    }

    /// The concurrent versions (empty without a conflict).
    pub fn conflicting_versions(&self) -> impl Iterator<Item = &EntityVersion> {
        self.versions.values().iter().map(|(v, _)| v)
    }

    /// The values to show, concurrent versions resolved by `resolver`'s strategy for
    /// [`EntityVersion`]. Deterministic: replicas holding the same document and using the same
    /// strategy show the same values.
    #[must_use]
    pub fn resolved_values(&self, resolver: &ConflictResolver) -> Map<String, Value> {
        let mut versions = self.versions.values().iter();
        let Some((first, clock)) = versions.next() else {
            return self.values();
        };
        let mut shown = first.clone();
        let mut shown_clock = clock.clone();
        for (next, next_clock) in versions {
            let stamps = (shown.written_at(), next.written_at());
            let outcome = resolver.resolve(shown, next.clone(), (&shown_clock, next_clock), stamps);
            shown = outcome.result;
            shown_clock = outcome.merged_clock;
        }
        let mut values = shown.values();
        if self.conflicting_versions().any(EntityVersion::is_deleted) {
            values.insert(DELETED_FIELD.to_owned(), Value::Bool(true));
        }
        values
    }

    fn newest_timestamp(&self) -> Option<Timestamp> {
        self.fields
            .fields()
            .values()
            .map(crate::LwwRegister::timestamp)
            .max()
    }

    /// Record a local write of `values` by `node_id`: only fields whose value differs from the
    /// current one are written; the clock advances once if anything changed. Returns whether
    /// the document changed.
    pub fn record_local(&mut self, node_id: &str, values: &Map<String, Value>) -> bool {
        let changed: Vec<(&String, &Value)> = values
            .iter()
            .filter(|(k, v)| self.fields.fields().get(*k).is_none_or(|r| r.value() != *v))
            .collect();
        if changed.is_empty() {
            return false;
        }
        let now = utc_now();
        let ts = match self.newest_timestamp() {
            Some(newest) if newest >= now => newest + TICK,
            _ => now,
        };
        for (k, v) in changed {
            self.fields.set(k, v, ts, node_id);
        }
        self.supersede(node_id);
        true
    }

    /// Record that the user settled a conflict on `values`: the result replaces every
    /// concurrent version, on this replica and on the ones that receive it, even when no field
    /// differs from the field-level merge. Without a conflict this is [`Self::record_local`].
    pub fn settle(&mut self, node_id: &str, values: &Map<String, Value>) -> bool {
        if self.record_local(node_id, values) {
            return true;
        }
        let conflict = self.has_conflict();
        if conflict {
            self.supersede(node_id);
        }
        conflict
    }

    /// The document is now one version that has seen everything before it.
    fn supersede(&mut self, node_id: &str) {
        self.clock = self.clock.increment(node_id);
        self.versions = MvRegister::new();
    }

    /// Causal relation of this document's clock to `other`'s.
    #[must_use]
    pub fn relation(&self, other: &Self) -> CausalRelation {
        self.clock.compare_to(&other.clock)
    }

    /// The versions this document stands for (at least one).
    fn siblings(&self) -> MvRegister<EntityVersion> {
        if self.has_conflict() {
            return self.versions.clone();
        }
        let only = EntityVersion {
            fields: self.fields.clone(),
        };
        MvRegister::with_value(only, self.clock.clone())
    }

    /// Join of the two documents (see the module docs).
    #[must_use]
    pub fn merge(&self, other: &Self) -> Self {
        let mut versions = self.siblings().merge(&other.siblings());
        if versions.has_conflict() {
            versions.sort_by_cached_key(|v, clock| {
                (
                    v.last_write().map(|(ts, node)| (ts, node.to_owned())),
                    clock.serialize(),
                )
            });
        } else {
            versions = MvRegister::new();
        }
        Self {
            clock: self.clock.merge(&other.clock),
            fields: self.fields.merge(&other.fields),
            versions,
        }
    }
}
