use super::{plan, Check, Mode};
use crate::pipeline::schedule;
use crate::search::filter;

const SCHEDULE: &str = concat!(
    r#"{"kind":"stage","order":3,"type":"GenerateHeight","seedIn":1,"fields":{}}"#, "\n",
    r#"{"kind":"stage","order":5,"type":"GenerateBiome","seedIn":2,"fields":{}}"#, "\n",
    r#"{"kind":"stage","order":13,"type":"PlaceMonuments","seedIn":3,"fields":{"ResourceFolder":"unique_environment/lake"}}"#, "\n",
    r#"{"kind":"stage","order":43,"type":"PlaceMonuments","seedIn":4,"fields":{"ResourceFolder":"monument/xlarge,monument/large,monument/medium,monument/small"}}"#, "\n",
    r#"{"kind":"stage","order":99,"type":"PlaceRoadObjects","seedIn":5,"fields":{}}"#,
);

#[test]
fn each_term_is_checked_after_the_stage_that_settles_it() {
    let records = schedule::parse(SCHEDULE);
    let filter = filter::parse(r#"{
        "landPercentageOfMap": {"min": 30},
        "lakes": {"min": 1},
        "largeMonuments": [{"type": "Launch Site"}, {"type": "Airfield", "requiredBiomes": ["Desert"]},
                           {"type": "Power Substation Big 1"}],
        "monumentSpacing": [{"types": ["Launch Site", "Lake A"], "minDistance": 500}]
    }"#, 1000).unwrap();
    let early: Vec<Check> = plan(&filter, &records).into_iter().filter(|c| c.at < 5).collect();
    assert_eq!(early, [
        Check { term: 0, at: 1, mode: Mode::Bound(filter::DEFAULT_SLACK.land) },
        Check { term: 1, at: 3, mode: Mode::Final },
        Check { term: 2, at: 4, mode: Mode::Final },
        Check { term: 3, at: 4, mode: Mode::Necessary },
        Check { term: 5, at: 4, mode: Mode::Final },
    ]);
    // Substations are placed outside any ResourceFolder stage, so only the end decides them.
    assert!(plan(&filter, &records).iter().any(|c| c.term == 4 && c.at == 5));
}
