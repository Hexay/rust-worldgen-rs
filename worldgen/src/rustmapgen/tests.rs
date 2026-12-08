use super::{translate, Refusal};
use crate::pipeline::schedule;
use crate::runtime::overrides;

const MAIN: &str = "monument/xlarge,monument/large,monument/medium,monument/small";

fn schedule(extra: &[&str]) -> Vec<crate::pipeline::Record> {
    let stage = |order: u32, kind: &str, fields: &str| {
        format!(r#"{{"kind":"stage","order":{order},"type":"{kind}","seedIn":{order},"fields":{fields}}}"#)
    };
    let mut lines = vec![
        stage(1, "GenerateRailRing", r#"{"MinWorldSize":4250}"#),
        stage(2, "GenerateRoadRing", r#"{"MinWorldSize":4000}"#),
        stage(3, "PlaceMonuments", &format!(r#"{{"ResourceFolder":"{MAIN}","TargetCount":0,"MinWorldSize":0,"MinDistanceSameType":250,"MinDistanceDifferentType":50}}"#)),
        stage(4, "PlaceMonuments", r#"{"ResourceFolder":"monument/underwater_lab","TargetCount":1,"MinWorldSize":0,"MinDistanceSameType":1500,"MinDistanceDifferentType":250}"#),
        stage(5, "PlaceMonumentsOffshore", r#"{"ResourceFolder":"monument/offshore","TargetCount":0,"MinWorldSize":0}"#),
    ];
    lines.extend(extra.iter().enumerate().map(|(i, kind)| stage(10 + i as u32, kind, r#"{"MinWorldSize":0}"#)));
    schedule::parse(&lines.join("\n"))
}

fn json(overrides: &overrides::Overrides) -> String {
    overrides.to_value().to_json()
}

fn unsupported(job: &str, extra: &[&str]) -> Vec<String> {
    match translate(job, &schedule(extra)) {
        Err(Refusal::Unsupported(keys)) => keys,
        Err(other) => panic!("{other}"),
        Ok(o) => panic!("accepted: {}", json(&o)),
    }
}

/// What `recipe.py compile` writes for the game-default preset.
const DEFAULT_JOB: &str = r#"{"Out":"x","RingMinWorldSize":-1,"RailsideMinWorldSize":-1,"RoadRingMinWorldSize":-1,
    "MonumentMinWorldSize":{},"MonumentPriority":{},"Steps":{},"RelaxDistances":1.0,"CentreMonument":"",
    "CentreStart":4.0,"CentreGrow":0.35,"CentreAnyTier":false,"LandShare":0.0,"CoastLift":0.0,"CoastFade":25.0,
    "HeightScale":1.0,"HeightProfile":[],"ReliefRadius":0.0,"ReliefKeep":1.0,"MiddlePlateau":0.0,
    "BiomeJungle":-1.0,"SeaDepths":[],"SeaShares":[]}"#;

#[test]
fn default_job_overrides_nothing() {
    let overrides = translate(DEFAULT_JOB, &schedule(&[])).unwrap_or_else(|r| panic!("{r}"));
    assert!(overrides.is_empty(), "{}", json(&overrides));
}

#[test]
fn step_key_resolves_through_a_comma_part_and_relax_rounds_ties_to_even() {
    let job = r#"{"Steps":{"monument/medium":{"Count":2,"DistanceSame":-1}},"RelaxDistances":1.25}"#;
    let text = json(&translate(job, &schedule(&[])).unwrap_or_else(|r| panic!("{r}")));
    // 250 * 1.25 = 312.5 -> 312; 50 * 1.25 = 62.5 -> 62; the lab step: 1875, 312.5 -> 312.
    assert!(text.contains(&format!(r#""set":{{"MinDistanceDifferentType":62,"MinDistanceSameType":312,"TargetCount":2}},"type":"PlaceMonuments","where":{{"ResourceFolder":"{MAIN}"}}"#)), "{text}");
    assert!(text.contains(r#""set":{"MinDistanceDifferentType":312,"MinDistanceSameType":1875}"#), "{text}");
}

#[test]
fn first_priority_survives_the_overrides_parser() {
    let job = r#"{"MonumentPriority":{"monument/medium/compound.":"First","monument/large/x.":"Highest"},
        "MonumentMinWorldSize":{"monument/offshore/oilrig_1.":0},"RingMinWorldSize":0,"BiomeJungle":1.5}"#;
    let text = json(&translate(job, &schedule(&[])).unwrap_or_else(|r| panic!("{r}")));
    let parsed = overrides::parse(&text).unwrap_or_else(|e| panic!("{e}: {text}"));
    let priorities: Vec<String> = parsed.prefabs.iter().filter(|r| r.component == "PrefabParameters").map(|r| r.set[0].1.to_json()).collect();
    assert_eq!(priorities, ["4", "5"]);
    assert!(text.contains(r#"{"set":{"MinWorldSize":0},"type":"GenerateRailRing"}"#), "{text}");
    assert!(text.contains(r#""type":"PlaceMonumentsOffshore","where":{"ResourceFolder":"monument/offshore"}"#), "{text}");
    assert!(text.contains(r#""Config.PercentageBiomeJungle":1"#), "{text}");
}

#[test]
fn land_shaping_and_centring_are_refused_by_key() {
    let job = r#"{"LandShare":0.4,"CentreMonument":"monument/medium/compound.","SeaDepths":[1],"Bogus":1,
        "CoastLift":0.0005,"HeightScale":1.0,"MiddlePlateau":1.0,"LoadTest":false}"#;
    assert_eq!(unsupported(job, &[]), ["/Bogus", "/CentreMonument", "/LandShare", "/SeaDepths"]);
}

#[test]
fn railside_is_refused_only_where_the_build_schedules_it() {
    let job = r#"{"RailsideMinWorldSize":0}"#;
    assert!(translate(job, &schedule(&[])).is_ok_and(|o| o.is_empty()));
    assert_eq!(unsupported(job, &["PlaceMonumentsRailside"]), ["/RailsideMinWorldSize"]);
}

#[test]
fn unknown_priority_names_a_pointer_with_the_slash_escaped() {
    assert_eq!(unsupported(r#"{"MonumentPriority":{"monument/a.":"Top"}}"#, &[]), ["/MonumentPriority/monument~1a."]);
}

#[test]
fn a_mistyped_value_is_invalid_not_ignored() {
    assert!(matches!(translate(r#"{"RingMinWorldSize":"0"}"#, &schedule(&[])), Err(Refusal::Invalid(_))));
}
