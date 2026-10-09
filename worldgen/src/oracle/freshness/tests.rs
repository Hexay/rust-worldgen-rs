use super::*;

/// The walk must reach nested modules — most stages live in `stages/<name>/`, and a check that
/// only saw the top level would miss exactly the files being edited.
#[test]
fn rust_files_recurses_and_filters() {
    let root = std::path::Path::new(env!("MAPX_SRC_DIR"));
    let files = rust_files(root);
    assert!(files.iter().all(|f| f.extension().unwrap() == "rs"));
    assert!(
        files.iter().any(|f| f.ends_with("stages/registry.rs")),
        "the walk did not reach a nested module"
    );
    assert!(files.len() > 50, "only found {} files", files.len());
}

/// The message has to name the fix. A bare "stale" reads as advisory and gets scrolled past.
#[test]
fn the_message_names_the_command_that_fixes_it() {
    let stale = Stale { count: 3, newest: std::path::PathBuf::from("stages/rail/layout.rs") };
    let text = stale.to_string();
    assert!(text.contains("cargo build --release"), "{text}");
    assert!(text.contains("rail/layout.rs"), "{text}");
    assert!(text.contains("PREVIOUS build"), "{text}");
}
