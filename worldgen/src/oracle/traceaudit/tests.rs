use super::*;

fn trace(name: &str) -> std::path::PathBuf {
    std::env::temp_dir().join(format!("mapx-traceaudit-{name}"))
}

fn write(path: &std::path::Path, body: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, body).unwrap();
}

/// The whole point: a trace missing something must say what that something blocks, not merely that
/// it is absent. "no procgenNodes" is a fact; "the walk reads clean because the stage was patched"
/// is the warning.
#[test]
fn the_report_names_the_consequence_not_just_the_gap() {
    let dir = trace("bare");
    let _ = std::fs::remove_dir_all(&dir);
    write(&dir.join("stages.jsonl"), "{}\n");
    let text = report(&dir);
    assert!(text.contains("CANNOT be read as complete"), "{text}");
    assert!(text.contains("patched"), "the procgenNodes consequence is missing: {text}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// `procgenNodes` is detected by reading a snapshot, never by the trace's name — `4500-1337-all`
/// and `4500-1337-all2` are the same seed and size and disagree about it.
#[test]
fn procgen_nodes_is_detected_by_content() {
    let dir = trace("procgen");
    let _ = std::fs::remove_dir_all(&dir);
    write(&dir.join("snapshots/067-GenerateRoadRing/paths.json"), r#"{"paths":[]}"#);
    assert!(!has_procgen_nodes(&dir));
    write(
        &dir.join("snapshots/067-GenerateRoadRing/paths.json"),
        r#"{"paths":[{"procgenNodes":[1,2]}]}"#,
    );
    assert!(has_procgen_nodes(&dir));
    let _ = std::fs::remove_dir_all(&dir);
}

/// A trace with every capability must say so plainly — a header that always warns is a header
/// nobody reads.
#[test]
fn a_complete_trace_reports_clean() {
    let dir = trace("full");
    let _ = std::fs::remove_dir_all(&dir);
    for file in ["stages.jsonl", "monuments.json", "dungeon.json", "env_volumes.json", "world.json", "paths.json"] {
        write(&dir.join(file), "{}");
    }
    write(&dir.join("snapshots/001-X/paths.json"), r#"{"procgenNodes":[]}"#);
    write(&dir.join("snapshots/001-X/landmarks.json"), r#"{"pathConnects":[]}"#);
    let text = report(&dir);
    assert!(text.contains("carries everything"), "{text}");
    let _ = std::fs::remove_dir_all(&dir);
}
