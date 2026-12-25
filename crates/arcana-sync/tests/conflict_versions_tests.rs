//! The multi-value register and the five conflict strategies on the documents the app
//! replicates: every replica stores the same document whatever the delivery order, and each
//! strategy picks the same version everywhere.

use arcana_core::{Timestamp, utc_now};
use arcana_sync::{
    CausalRelation, ConflictResolutionStrategy as S, ConflictResolver, CrdtDocument, DELETED_FIELD,
    EntityVersion, LwwMap, VectorClock,
};
use proptest::prelude::*;
use serde_json::{Map, Value, json};

const STRATEGIES: [S; 4] = [
    S::FieldLevelMerge,
    S::LastWriterWins,
    S::FirstWriterWins,
    S::KeepBoth,
];

fn vals(v: &Value) -> Map<String, Value> {
    v.as_object().unwrap().clone()
}

fn resolver(strategy: S) -> ConflictResolver {
    let mut r = ConflictResolver::new("viewer");
    r.configure::<EntityVersion>(strategy);
    r
}

/// `node`'s version, all fields written `secs` after the epoch.
fn version(node: &str, secs: i64, values: &Value) -> CrdtDocument {
    let ts = Timestamp::default() + chrono::Duration::seconds(secs);
    let mut fields = LwwMap::new();
    for (k, v) in vals(values) {
        fields.set(&k, &v, ts, node);
    }
    CrdtDocument::from_parts(VectorClock::new().increment(node), fields)
}

#[test]
fn each_strategy_resolves_concurrent_versions_its_own_way() {
    let early = version("a", 1, &json!({"name": "early", "phone": "1"}));
    let late = version("b", 2, &json!({"name": "late", "city": "Taipei"}));
    let doc = early.merge(&late);
    assert!(doc.has_conflict());
    assert_eq!(doc.conflicting_versions().count(), 2);
    let shown = |s| Value::Object(doc.resolved_values(&resolver(s)));
    let (e, l) = (
        json!({"name": "early", "phone": "1"}),
        json!({"name": "late", "city": "Taipei"}),
    );
    assert_eq!(
        shown(S::FieldLevelMerge),
        json!({"name": "late", "phone": "1", "city": "Taipei"})
    );
    assert_eq!(shown(S::LastWriterWins), l);
    assert_eq!(shown(S::FirstWriterWins), e);
    assert_eq!(shown(S::KeepBoth), l, "shows the newest until settled");

    let mut custom = resolver(S::KeepBoth);
    custom.configure_custom::<EntityVersion>(|c| {
        let mut merged = c.local_version.clone();
        merged.fields.set("name", &"custom", utc_now(), "rule");
        merged
    });
    assert_eq!(doc.resolved_values(&custom)["name"], "custom");
}

#[test]
fn equal_timestamps_resolve_the_same_way_in_either_order() {
    let a = version("a", 1, &json!({"name": "A"}));
    let b = version("b", 1, &json!({"name": "B"}));
    for (strategy, winner) in [(S::LastWriterWins, "B"), (S::FirstWriterWins, "A")] {
        for doc in [a.merge(&b), b.merge(&a)] {
            assert_eq!(doc.resolved_values(&resolver(strategy))["name"], winner);
        }
    }
}

#[test]
fn a_write_after_the_conflict_replaces_every_version() {
    let a = version("a", 1, &json!({"name": "A"}));
    let b = version("b", 2, &json!({"name": "B"}));
    let conflicted = a.merge(&b);
    let mut settled = conflicted.clone();
    // Saving exactly what the field-level merge holds still settles the conflict...
    assert!(settled.settle("c", &vals(&json!({"name": "B"}))));
    assert!(!settled.has_conflict());
    // ...once, and not when there is none.
    assert!(!settled.settle("c", &vals(&json!({"name": "B"}))));
    assert_eq!(settled.relation(&conflicted), CausalRelation::HappenedAfter);
    let received = conflicted.merge(&settled);
    assert_eq!(received, settled);
    assert_eq!(
        received.resolved_values(&resolver(S::FirstWriterWins))["name"],
        "B"
    );
}

#[test]
fn a_delete_wins_over_a_concurrent_edit_under_every_strategy() {
    let deleted = version("a", 1, &json!({"name": "A", DELETED_FIELD: true}));
    let edited = version("b", 2, &json!({"name": "B"}));
    let doc = deleted.merge(&edited);
    for s in STRATEGIES {
        assert_eq!(doc.resolved_values(&resolver(s))[DELETED_FIELD], true);
    }
}

#[test]
fn versions_survive_json_and_documents_without_them_still_parse() {
    let a = version("a", 1, &json!({"name": "A"}));
    assert!(!a.to_json().unwrap().contains("versions"));
    let doc = a.merge(&version("b", 2, &json!({"name": "B"})));
    assert_eq!(
        CrdtDocument::from_json(&doc.to_json().unwrap()).unwrap(),
        doc
    );
    let old = r#"{"clock":{"a":1},"fields":{}}"#;
    assert!(!CrdtDocument::from_json(old).unwrap().has_conflict());
}

#[derive(Debug, Clone)]
enum Step {
    Edit(usize, &'static str, u8),
    Send(usize, usize),
}

fn step() -> impl Strategy<Value = Step> {
    prop_oneof![
        (
            0usize..3,
            prop::sample::select(&["name", "phone"][..]),
            0u8..4
        )
            .prop_map(|(n, f, v)| Step::Edit(n, f, v)),
        (0usize..3, 0usize..3).prop_map(|(from, to)| Step::Send(from, to)),
    ]
}

proptest! {
    /// Any interleaving of edits and deliveries on three replicas, then a full exchange in
    /// opposite orders: one document, one resolved value per strategy.
    #[test]
    fn three_replicas_converge_under_every_strategy(steps in prop::collection::vec(step(), 0..24)) {
        const NODES: [&str; 3] = ["a", "b", "c"];
        let mut docs = [CrdtDocument::new(), CrdtDocument::new(), CrdtDocument::new()];
        for s in steps {
            match s {
                Step::Edit(n, field, v) => {
                    docs[n].settle(NODES[n], &vals(&json!({ field: v })));
                }
                Step::Send(from, to) => docs[to] = docs[to].merge(&docs[from]),
            }
        }
        let [a, b, c] = &docs;
        let left = a.merge(b).merge(c);
        let right = c.merge(&b.merge(a));
        prop_assert_eq!(&left, &right);
        prop_assert_eq!(&left.merge(&left), &left);
        prop_assert_eq!(left.resolved_values(&resolver(S::FieldLevelMerge)), left.values());
        for s in STRATEGIES {
            prop_assert_eq!(left.resolved_values(&resolver(s)), right.resolved_values(&resolver(s)));
        }
    }
}
