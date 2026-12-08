use super::{parse, Kind, Range};

const DTO: &str = r#"{
  "size": {"min": 1000, "max": 4500},
  "landPercentageOfMap": {"min": 30, "max": 70},
  "biomes": [{"type": "Snow", "settings": {"max": 20}}, {"type": "Forest", "settings": null}],
  "lakes": {"min": 1},
  "largeMonuments": [
    {"type": "Launch Site", "selectionStatus": "Wanted", "requiredBiomes": ["Desert"]},
    {"type": "Airfield", "selectionStatus": "NotWanted"},
    {"type": "Outpost", "selectionStatus": "NoPreference"},
    {"type": "monument/large/trainyard", "minCount": 1}
  ],
  "monumentSpacing": [{"types": ["Launch Site", "Airfield"], "minDistance": 900}]
}"#;

#[test]
fn the_dto_shape_parses_into_one_term_per_answerable_field() {
    let filter = parse(DTO, 1000).unwrap();
    let labels: Vec<&str> = filter.terms.iter().map(|t| t.label.as_str()).collect();
    assert_eq!(labels, [
        "landPercentageOfMap", "biomes.Snow", "lakes", "largeMonuments.Launch Site",
        "largeMonuments.Airfield", "largeMonuments.monument/large/trainyard",
        "monumentSpacing[Launch Site,Airfield]>=900",
    ]);
    assert_eq!(filter.terms[1].kind, Kind::Biome(3, Range { min: None, max: Some(20.0) }));
    match &filter.terms[3].kind {
        Kind::Monument { fragment, wanted, min, required, .. } => {
            assert_eq!((fragment.as_str(), *wanted, *min), ("monument/xlarge/launch_site", true, 1));
            assert_eq!(required, &[0]);
        }
        other => panic!("{other:?}"),
    }
    assert!(matches!(&filter.terms[4].kind, Kind::Monument { wanted: false, min: 0, .. }));
}

#[test]
fn unanswerable_and_unknown_fields_are_refused_not_ignored() {
    assert!(parse(r#"{"rivers": {"min": 1}}"#, 1000).unwrap_err().contains("not answerable"));
    assert!(parse(r#"{"landPercent": {"min": 1}}"#, 1000).unwrap_err().contains("unknown filter field"));
    assert!(parse(r#"{"lakes": {"minimum": 1}}"#, 1000).is_err());
    assert!(parse(r#"{"largeMonuments": [{"type": "Disneyland"}]}"#, 1000).is_err());
    assert!(parse(DTO, 6000).unwrap_err().contains("size"));
}

#[test]
fn provisional_misses_respect_slack() {
    let range = Range { min: Some(40.0), max: Some(60.0) };
    assert!(!range.misses_by_more_than(39.0, 2.0));
    assert!(range.misses_by_more_than(37.9, 2.0));
    assert!(range.misses_by_more_than(62.1, 2.0));
    assert!(range.holds(40.0) && !range.holds(39.99));
}
