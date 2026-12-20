//! Direct growth and mutation tests with shuffled immutable references.
use serde_json::{Value, json};
use specimen_kernel::{
    engine::{self, rows, text},
    host::FixedHost,
    language,
    mutate::{self, NodeInput},
};
use std::sync::atomic::AtomicBool;

fn empty() -> Value {
    let mut state: Value =
        serde_json::from_str(include_str!("../../../conformance/starter.json")).unwrap();
    for key in ["nodes", "resources", "attachments", "mutations"] {
        state[key] = json!([]);
    }
    state
}

fn alt(id: &str, action: &str) -> Value {
    json!({"id": id,"action":action,"weight":1,"inhibition":"","remixed":false})
}

fn pair() -> Value {
    let mut s = empty();
    let base = "one two three four five six seven eight nine ten eleven twelve thirteen fourteen fifteen sixteen seventeen eighteen nineteen twenty";
    for (key, strength, pattern, order, action) in [
        (
            "w",
            3,
            base.to_owned(),
            vec![4, 2, 0, 3, 1],
            "one two alpha beta one two gamma delta together in this place",
        ),
        (
            "d",
            8,
            format!("{base} extra"),
            vec![3, 1, 2, 0],
            "one two alpha epsilon one two gamma zeta together in this place",
        ),
    ] {
        let pool = order
            .into_iter()
            .map(|i| {
                let literal = format!("stable reply number {i}");
                alt(&format!("{key}{i}"), if i == 0 { action } else { &literal })
            })
            .collect::<Vec<_>>();
        s["nodes"].as_array_mut().unwrap().push(json!({
            "ref":key,"type":"pattern","strength":strength,"name":key,
            "patternId":language::identify(&pattern).id,
            "entries":[{"id":format!("{key}entry"),"pattern":pattern,"alternatives":pool}],
        }));
    }
    s
}

fn maintain(s: &Value) -> Value {
    engine::maintain(
        &FixedHost::default().host(),
        s,
        "mutation",
        &AtomicBool::new(false),
    )
    .unwrap()
}

#[test]
fn s32_only_a_valid_remix_retires_the_last_ref_and_persists_its_mapping() {
    for reverse in [false, true] {
        let mut before = pair();
        if reverse {
            for i in 0..2 {
                before["nodes"][i]["entries"][0]["alternatives"]
                    .as_array_mut()
                    .unwrap()
                    .reverse();
            }
        }
        let next = maintain(&before);
        let lineage = &next["mutations"][0];
        let expected = (0..4)
            .map(|i| json!({"recipient":format!("w{i}"),"donor":format!("d{i}")}))
            .collect::<Vec<_>>();
        assert_eq!(lineage["slot"], "w0");
        assert_eq!(lineage["mapping"], json!(expected));
        assert_eq!(lineage["retiredSlots"], json!(["w4"]));
        let pool = rows(&next["nodes"][0]["entries"][0], "alternatives");
        assert_eq!(pool.len(), 4);
        assert_eq!(next["nodes"][1], before["nodes"][1]);
        for original in rows(&before["nodes"][0]["entries"][0], "alternatives") {
            let current = pool.iter().find(|slot| slot["id"] == original["id"]);
            match text(original, "id") {
                "w4" => assert!(current.is_none()),
                "w0" => {
                    assert_eq!(current.unwrap()["remixed"], true);
                    assert_ne!(current.unwrap()["action"], original["action"]);
                }
                _ => assert_eq!(current, Some(original)),
            }
        }
        let restored: Value = serde_json::from_slice(&serde_json::to_vec(&next).unwrap()).unwrap();
        engine::validate(&restored).unwrap();
        let swept = engine::maintain(
            &FixedHost::default().host(),
            &restored,
            "phagy",
            &AtomicBool::new(false),
        )
        .unwrap();
        assert_eq!(swept["mutations"], next["mutations"]);
        for corrupt in ["revive", "reset", "duplicate", "lost"] {
            let mut bad = swept.clone();
            match corrupt {
                "revive" => bad["nodes"][0]["entries"][0]["alternatives"]
                    .as_array_mut()
                    .unwrap()
                    .push(alt("w4", "new words here")),
                "reset" => {
                    for a in bad["nodes"][0]["entries"][0]["alternatives"]
                        .as_array_mut()
                        .unwrap()
                    {
                        a["remixed"] = json!(false);
                    }
                }
                "duplicate" => bad["mutations"][0]["mapping"][0]["donor"] = json!("d1"),
                _ => bad["mutations"][0]["retiredSlots"] = Value::Null,
            }
            assert!(engine::validate(&bad).is_err(), "{corrupt}");
        }
    }
}

#[test]
fn s32_rejected_retirement_alignment_or_remix_leaves_the_pool_untouched() {
    for problem in ["history", "unmatched", "program", "unchanged"] {
        let mut before = pair();
        let weak = &mut before["nodes"][0]["entries"][0]["alternatives"];
        match problem {
            "history" => weak[0]["remixed"] = json!(true),
            "unmatched" => weak[1]["action"] = json!("completely different candidate"),
            "program" => weak[2]["action"] = json!("&calc(1+1)"),
            _ => {
                weak[2]["action"] = json!("three words here");
                before["nodes"][1]["entries"][0]["alternatives"][3]["action"] =
                    json!("three words here");
            }
        }
        let next = maintain(&before);
        assert_eq!(next["nodes"], before["nodes"], "{problem}");
        assert_eq!(next["mutations"], before["mutations"]);
    }
}

fn proposed(pattern: &str, action: &str) -> NodeInput {
    NodeInput {
        name: "math".into(),
        pattern: pattern.into(),
        action: action.into(),
        ..NodeInput::default()
    }
}

#[test]
fn s36_equivalent_arithmetic_is_inhibited_across_all_insertion_paths() {
    let host = FixedHost::default();
    let mut s = empty();
    s["mutations"] = json!([{"originalPattern":"two plus two","originalAction":"four"}]);
    for (p, a) in [
        ("two plus two", "four"),
        ("2 + 2", "4"),
        ("two + 2", "four"),
        ("2+2", "four"),
    ] {
        assert!(
            mutate::add_node(&host.host(), &s, &proposed(p, a), None).is_err(),
            "{p} -> {a}"
        );
    }
    for (p, a) in [
        ("2 + 3", "4"),
        ("2 + 2", "5"),
        ("not 2 + 2", "4"),
        ("2 * 2", "4"),
        ("2 + 2", "not four"),
        ("four", "two plus two"),
    ] {
        mutate::add_node(&host.host(), &s, &proposed(p, a), None).unwrap();
    }
    let existing = mutate::add_node(&host.host(), &s, &proposed("2 + 3", "5"), None).unwrap();
    let reference = text(&existing["nodes"][0], "ref");
    let mut edit = proposed("2 + 3", "5");
    edit.entries = Some(json!([{"id":"entry","pattern":"2 + 2","alternatives":[alt("slot","4")]}]));
    assert!(mutate::add_node(&host.host(), &existing, &edit, Some(reference)).is_err());
    assert!(mutate::add_entry(&host.host(), &existing, reference, "2 + 2", "4").is_err());
    mutate::add_entry(&host.host(), &existing, reference, "2 + 2", "different").unwrap();
}

#[test]
fn s36_versioned_pairs_survive_removal_and_cleanup_and_reject_unknown_rules() {
    let h = FixedHost::default();
    let mut s = mutate::add_node(
        &h.host(),
        &empty(),
        &proposed("two plus three", "alternative"),
        None,
    )
    .unwrap();
    s["mutations"] =
        json!([{"originalPattern":"2 + 3","originalAction":"5","equivalenceVersion":"v1"}]);
    let removed = mutate::remove_node(&h.host(), &s, text(&s["nodes"][0], "ref"));
    let swept = engine::maintain(&h.host(), &removed, "phagy", &AtomicBool::new(false)).unwrap();
    let mut restored: Value = serde_json::from_slice(&serde_json::to_vec(&swept).unwrap()).unwrap();
    let mut input = proposed("two plus three", "five");
    let mut slot = alt("new", "five");
    slot["inhibition"] = json!("changed policy");
    input.entries = Some(
        json!([{"id":"new-entry","pattern":"two plus three","alternatives":[alt("a","alternate"),slot]}]),
    );
    input.action = "alternate".into();
    assert!(mutate::add_node(&h.host(), &restored, &input, None).is_err());
    mutate::add_node(
        &h.host(),
        &restored,
        &proposed("three plus two", "five"),
        None,
    )
    .unwrap();
    let mut unknown = restored["mutations"][0].clone();
    unknown["equivalenceVersion"] = json!("unknown");
    restored["mutations"].as_array_mut().unwrap().push(unknown);
    assert_eq!(
        mutate::add_node(
            &h.host(),
            &restored,
            &proposed("two plus three", "five"),
            None
        )
        .unwrap_err()
        .code,
        "UnresolvedInhibition"
    );
}

#[test]
fn s32_growth_cannot_reuse_a_retired_id_after_node_removal() {
    let h = FixedHost::default();
    let next = maintain(&pair());
    let removed = mutate::remove_node(&h.host(), &next, "w");
    for id in ["w4", "w0", "fresh"] {
        let mut input = proposed("different", "new answer");
        input.entries = Some(
            json!([{"id":"fresh-entry","pattern":"different","alternatives":[alt(id,"new answer")]}]),
        );
        assert_eq!(
            mutate::add_node(&h.host(), &removed, &input, None).is_ok(),
            id == "fresh"
        );
    }
}
