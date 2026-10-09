use super::*;

fn sample() -> Profile {
    let mut profile = Profile::new(true);
    profile.time_over("angles", 100, || {});
    profile.time_over("angles", 100, || {});
    profile.time("copy back", || {});
    profile
}

#[test]
fn disabled_profile_records_nothing_and_still_runs_the_body() {
    let mut profile = Profile::new(false);
    let mut ran = false;
    profile.time("angles", || ran = true);
    assert!(ran);
    assert!(profile.passes().is_empty());
}

#[test]
fn repeated_names_accumulate_time_calls_and_elements() {
    let profile = sample();
    let angles = profile.get("angles").expect("angles pass");
    assert_eq!(angles.calls, 2);
    assert_eq!(angles.elements, 200);
}

#[test]
fn per_element_is_none_without_a_count() {
    let profile = sample();
    assert!(profile.get("copy back").unwrap().per_element().is_none());
    assert!(profile.get("angles").unwrap().per_element().is_some());
}

#[test]
fn save_and_load_round_trip() {
    let mut profile = Profile::new(true);
    profile.time_over("flux", 1024, || {});
    let path = std::env::temp_dir().join("worldgen-profile-roundtrip.tsv");
    profile.save(&path).expect("save");
    let loaded = Profile::load(&path).expect("load");

    let (before, after) = (profile.get("flux").unwrap(), loaded.get("flux").unwrap());
    assert_eq!(after.elements, before.elements);
    assert_eq!(after.calls, before.calls);
    // Nine decimal places, so the round trip is exact to well under a microsecond.
    assert!((after.seconds - before.seconds).abs() < 1e-9);
    let _ = std::fs::remove_file(&path);
}

#[test]
fn the_baseline_column_reports_a_speedup_multiple() {
    let mut base = Profile::new(true);
    base.passes.push(Pass { name: "flux".into(), seconds: 4.0, calls: 1, elements: 0, bytes: 0 });
    let mut now = Profile::new(true);
    now.passes.push(Pass { name: "flux".into(), seconds: 1.0, calls: 1, elements: 0, bytes: 0 });

    let table = now.table(Some(&base));
    assert!(table.contains("4.00x"), "expected a 4x speedup column, got:\n{table}");
}

#[test]
fn a_pass_missing_from_the_baseline_is_not_an_error() {
    let base = Profile::new(true);
    let table = sample().table(Some(&base));
    assert!(table.contains("angles"));
}

/// The traffic columns must not appear for a stage that declared no bytes — every existing caller
/// of `time_over` is one, and their tables should be untouched by this feature.
#[test]
fn a_profile_without_declared_bytes_prints_the_old_table() {
    let table = sample().table(None);
    assert!(!table.contains("GB/s"), "traffic columns leaked into an untouched table:\n{table}");
    assert!(!table.contains("of ceil"));
}

#[test]
fn declared_bytes_accumulate_over_calls() {
    let mut profile = Profile::new(true);
    profile.time_moving("flux", 10, 4_000, || {});
    profile.time_moving("flux", 10, 4_000, || {});

    assert_eq!(profile.get("flux").expect("flux pass").bytes, 8_000);
    assert!(profile.table(None).contains("GB/s"));
}

/// Constructed rather than timed: an empty closure can measure exactly 0 ns, and a rate test that
/// depends on the clock having ticked fails at random.
#[test]
fn the_rate_is_bytes_over_seconds() {
    let pass = Pass { name: "flux".into(), seconds: 2.0, calls: 1, elements: 0, bytes: 9_000 };
    assert_eq!(pass.bytes_per_second(), Some(4_500.0));
}

#[test]
fn a_pass_that_took_no_measurable_time_reports_no_rate() {
    let pass = Pass { name: "copy back".into(), seconds: 0.0, calls: 1, elements: 0, bytes: 8 };
    assert!(pass.bytes_per_second().is_none());
}

/// The column exists to be divided by something, so a profile that never measured a ceiling must
/// not invent one.
#[test]
fn the_ceiling_column_appears_only_once_a_ceiling_is_measured() {
    let mut profile = Profile::new(true);
    profile.time_moving("flux", 10, 4_000, || {});
    assert!(!profile.table(None).contains("of ceil"));

    profile.set_ceiling(50e9, 16);
    let table = profile.table(None);
    assert!(table.contains("of ceil"));
    assert!(table.contains("50.0 GB/s"), "ceiling not reported:\n{table}");
}

#[test]
fn a_pass_that_moves_nothing_reports_no_rate() {
    let mut profile = Profile::new(true);
    profile.time_moving("copy back", 10, 0, || {});
    assert!(profile.get("copy back").unwrap().bytes_per_second().is_none());
}

#[test]
fn bytes_survive_the_save_and_load_round_trip() {
    let mut profile = Profile::new(true);
    profile.time_moving("flux", 1024, 65_536, || {});
    let path = std::env::temp_dir().join("worldgen-profile-bytes-roundtrip.tsv");
    profile.save(&path).expect("save");
    let loaded = Profile::load(&path).expect("load");
    assert_eq!(loaded.get("flux").unwrap().bytes, 65_536);
    let _ = std::fs::remove_file(&path);
}

/// Baselines written before the bytes column existed have four fields, not five. They must load as
/// zero-traffic rows rather than failing the parse and silently dropping the whole comparison.
#[test]
fn a_baseline_saved_before_the_bytes_column_still_loads() {
    let path = std::env::temp_dir().join("worldgen-profile-legacy.tsv");
    std::fs::write(&path, "# pass\tseconds\tcalls\telements\nflux\t1.500000000\t2\t2048\n")
        .expect("write legacy profile");
    let loaded = Profile::load(&path).expect("load");
    let flux = loaded.get("flux").expect("flux pass");
    assert_eq!(flux.elements, 2048);
    assert_eq!(flux.bytes, 0);
    let _ = std::fs::remove_file(&path);
}
