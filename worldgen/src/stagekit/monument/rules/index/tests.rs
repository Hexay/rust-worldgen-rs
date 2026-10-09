use super::*;

/// The failure this module has to be safe against: the serialised attribute library carries `name`
/// and `folder` keys of its own, and a `contains`-style reader picks whichever comes first.
#[test]
fn nested_keys_do_not_shadow_the_records_own() {
    let slice = r#"{"name":"harbor_1","folder":"assets\\bundled\\prefabs\\autospawn\\monument\\harbor","prefabAttribute":{"name":"decoy","folder":"assets/other"}}"#;
    let head = head(slice);
    assert_eq!(head.name.as_deref(), Some("harbor_1"));
    assert_eq!(head.folder.as_deref(), Some("assets/bundled/prefabs/autospawn/monument/harbor"));
    assert!(head.may_be_in("monument/harbor"));
    assert!(!head.may_be_in("monument/fishing_village"));
}

/// A head this cannot read must be a candidate, never a rejection — the whole safety argument.
#[test]
fn an_unreadable_head_matches_everything() {
    let head = head(r#"{"prefabAttribute":{"name":"decoy"}}"#);
    assert!(head.folder.is_none());
    assert!(head.may_be_in("monument/harbor"));
    assert!(head.may_be_named(&["anything".to_string()]));
}

#[test]
fn an_unterminated_string_reads_as_unknown_rather_than_as_a_match() {
    let head = head(r#"{"folder":"monument/harb"#);
    assert!(head.folder.is_none());
    assert!(head.may_be_in("monument/fishing_village"));
}

/// The early stop is the optimisation; this pins that it does not stop before both keys are seen.
#[test]
fn both_keys_are_found_when_the_folder_precedes_the_name() {
    let head = head(r#"{"folder":"monument\\small","x":1,"name":"gas_station"}"#);
    assert_eq!(head.folder.as_deref(), Some("monument/small"));
    assert_eq!(head.name.as_deref(), Some("gas_station"));
}

#[test]
fn a_name_inside_an_array_of_children_is_not_the_records_name() {
    let head = head(r#"{"children":[{"name":"child"}],"name":"real"}"#);
    assert_eq!(head.name.as_deref(), Some("real"));
}

/// An unknown field that came back known would let a scan skip a file that holds the answer.
#[test]
fn a_layout_round_trips_through_the_sidecar_format() {
    let layout = Layout {
        ranges: vec![(1, 40), (41, 90), (91, 92)],
        heads: vec![
            Head { folder: Some("monument/large".into()), name: Some("assets/a.prefab".into()) },
            Head { folder: None, name: Some(String::new()) },
            Head { folder: Some("x".into()), name: None },
        ],
    };
    let back = decode(&encode(&layout).expect("encodable")).expect("decodes");
    assert_eq!(back.ranges, layout.ranges);
    assert_eq!(back.heads.len(), 3);
    for (a, b) in layout.heads.iter().zip(&back.heads) {
        assert_eq!((&a.folder, &a.name), (&b.folder, &b.name));
    }
    let tab = Layout { ranges: vec![(0, 1)], heads: vec![Head { folder: Some("a\tb".into()), name: None }] };
    assert!(encode(&tab).is_none());
    assert!(decode("heads1\n-\t-\n").is_none());
}
