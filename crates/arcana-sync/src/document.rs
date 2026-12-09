//! The replicated state of one entity: a vector clock plus a field-level LWW map.
//!
//! Each local write sets only the fields that changed, stamped with a timestamp that is
//! never behind anything this replica has already seen (so an edit made after receiving a
//! remote change always wins over it, even with skewed wall clocks). Merging is the union
//! of fields, each resolved by [`crate::LwwRegister::merge`] (later timestamp wins, ties go to the
//! greater node id), with the clocks merged pointwise. That merge is commutative,
//! associative and idempotent, so replicas that have seen the same changes hold the same
//! document regardless of delivery order.

use arcana_core::{AppError, AppResult, ErrorCode, Timestamp, utc_now};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::{CausalRelation, LwwMap, VectorClock};

/// Smallest step a local timestamp advances past the newest one already in the document.
const TICK: chrono::Duration = chrono::Duration::microseconds(1);

/// CRDT state of one entity.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct CrdtDocument {
    pub clock: VectorClock,
    pub fields: LwwMap,
}

impl CrdtDocument {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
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

    /// Current value of every field.
    #[must_use]
    pub fn values(&self) -> Map<String, Value> {
        self.fields
            .fields()
            .iter()
            .map(|(k, r)| (k.clone(), r.value().clone()))
            .collect()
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
        self.clock = self.clock.increment(node_id);
        true
    }

    /// Causal relation of this document's clock to `other`'s.
    #[must_use]
    pub fn relation(&self, other: &Self) -> CausalRelation {
        self.clock.compare_to(&other.clock)
    }

    /// Join of the two documents (see the module docs).
    #[must_use]
    pub fn merge(&self, other: &Self) -> Self {
        Self {
            clock: self.clock.merge(&other.clock),
            fields: self.fields.merge(&other.fields),
        }
    }
}
