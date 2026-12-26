//! Reading replicated field values back into entity fields. A field missing from the document
//! leaves the entity unchanged; `null` clears an optional field.

use rust_decimal::Decimal;
use serde_json::{Map, Value};

pub(super) fn set_text(values: &Map<String, Value>, key: &str, dst: &mut String) {
    if let Some(v) = values.get(key).and_then(Value::as_str) {
        v.clone_into(dst);
    }
}

pub(super) fn set_optional(values: &Map<String, Value>, key: &str, dst: &mut Option<String>) {
    if let Some(v) = values.get(key) {
        *dst = v.as_str().map(str::to_owned);
    }
}

pub(super) fn set_decimal(values: &Map<String, Value>, key: &str, dst: &mut Decimal) {
    if let Some(d) = values.get(key).and_then(decimal) {
        *dst = d;
    }
}

pub(super) fn set_bool(values: &Map<String, Value>, key: &str, dst: &mut bool) {
    if let Some(b) = values.get(key).and_then(Value::as_bool) {
        *dst = b;
    }
}

/// Decimals travel as text so no precision is lost in JSON numbers.
pub(super) fn decimal(v: &Value) -> Option<Decimal> {
    v.as_str().and_then(|s| s.parse().ok())
}
