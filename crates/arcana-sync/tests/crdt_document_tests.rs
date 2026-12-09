//! `CrdtDocument`: the per-entity state the app replicates.

use arcana_core::utc_now;
use arcana_sync::{CausalRelation, CrdtDocument, LwwMap, VectorClock};
use serde_json::{Map, Value, json};

fn vals(v: &Value) -> Map<String, Value> {
    v.as_object().unwrap().clone()
}

#[test]
fn local_write_sets_only_changed_fields_and_ticks_clock() {
    let mut d = CrdtDocument::new();
    assert!(d.record_local("a", &vals(&json!({"name": "x", "phone": "1"}))));
    assert_eq!(d.clock.get_value("a"), 1);
    let phone_ts = d.fields.fields()["phone"].timestamp();
    assert!(
        !d.record_local("a", &vals(&json!({"name": "x", "phone": "1"}))),
        "no change"
    );
    assert!(d.record_local("a", &vals(&json!({"name": "y", "phone": "1"}))));
    assert_eq!(d.clock.get_value("a"), 2);
    assert_eq!(
        d.fields.fields()["phone"].timestamp(),
        phone_ts,
        "untouched field keeps its stamp"
    );
    assert!(d.fields.fields()["name"].timestamp() > phone_ts);
}

#[test]
fn concurrent_edits_merge_field_by_field_and_commute() {
    let mut base = CrdtDocument::new();
    base.record_local("a", &vals(&json!({"name": "n", "phone": "0", "city": "c"})));
    let (mut a, mut b) = (base.clone(), base.clone());
    a.record_local("a", &vals(&json!({"phone": "A", "city": "Taipei"})));
    b.record_local("b", &vals(&json!({"phone": "B", "email": "e"})));
    assert_eq!(a.relation(&b), CausalRelation::Concurrent);
    let ab = a.merge(&b);
    let ba = b.merge(&a);
    assert_eq!(ab, ba, "merge commutes");
    assert_eq!(ab.merge(&ab), ab, "merge is idempotent");
    let v = ab.values();
    assert_eq!(v["city"], "Taipei");
    assert_eq!(v["email"], "e");
    // phone: the later stamp wins (b wrote after a in this test).
    assert_eq!(v["phone"], "B");
    assert_eq!(ab.clock.get_value("a"), 2);
    assert_eq!(ab.clock.get_value("b"), 1);
}

#[test]
fn equal_timestamps_tie_break_by_node_id() {
    let ts = utc_now();
    let mut fa = LwwMap::new();
    fa.set("phone", &"from-a", ts, "node-a");
    let mut fb = LwwMap::new();
    fb.set("phone", &"from-b", ts, "node-b");
    let a = CrdtDocument {
        clock: VectorClock::new().increment("node-a"),
        fields: fa,
    };
    let b = CrdtDocument {
        clock: VectorClock::new().increment("node-b"),
        fields: fb,
    };
    assert_eq!(a.merge(&b).values()["phone"], "from-b");
    assert_eq!(b.merge(&a).values()["phone"], "from-b");
}

#[test]
fn a_write_after_seeing_a_remote_one_wins_even_with_a_slow_clock() {
    let future = utc_now() + chrono::Duration::hours(1);
    let mut fields = LwwMap::new();
    fields.set("phone", &"remote", future, "z-node");
    let mut d = CrdtDocument {
        clock: VectorClock::new().increment("z-node"),
        fields,
    };
    d.record_local("a-node", &vals(&json!({"phone": "local"})));
    assert_eq!(d.values()["phone"], "local");
}

#[test]
fn json_round_trip() {
    let mut d = CrdtDocument::new();
    d.record_local("a", &vals(&json!({"n": 1, "s": null})));
    assert_eq!(CrdtDocument::from_json(&d.to_json().unwrap()).unwrap(), d);
    assert!(CrdtDocument::from_json("nope").is_err());
}
