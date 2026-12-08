//! The trace corpus for tests.
//!
//! A test that reads the corpus carries `#[cfg_attr(not(traces), ignore = "needs MAPX_TRACES")]`.
//! `build.rs` sets `cfg(traces)` when `MAPX_TRACES` names an existing directory at build time, so
//! without the corpus the test reports *ignored*, and with it a missing trace fails rather than
//! returning early as a pass.
//!
//! The same holds for the other inputs in `build.rs`' `TEST_INPUTS`: `cfg(bakes)` for the baked
//! libraries (`scripts/bake/bake-env.sh` names them). Read them with [`input`].
//!
//! Corpus traces are named `<PORT_BUILD>-<rest>` (`port-build.env`); name them with [`port_trace`]
//! and find a stage's snapshot with [`stage`], so a retarget touches no test.

use std::path::{Path, PathBuf};

/// The steam build the port targets: `PORT_BUILD` in `port-build.env`, via `build.rs`.
pub(crate) const PORT_BUILD: &str = env!("MAPX_PORT_BUILD");

/// The two full-depth worlds every build's corpus captures, as `(name suffix, size)`.
pub(crate) const WORLDS: [(&str, u32); 2] = [("1000-12345", 1000), ("4500-1337", 4500)];

/// The file or directory `var` names, which must be set and exist.
pub(crate) fn input(var: &str) -> PathBuf {
    let path = PathBuf::from(std::env::var(var).unwrap_or_else(|_| panic!("{var} is unset; this test should be ignored")));
    assert!(path.exists(), "{var}: {} does not exist", path.display());
    path
}

pub(crate) fn traces() -> PathBuf {
    PathBuf::from(std::env::var("MAPX_TRACES").expect("MAPX_TRACES is unset; this test should be ignored"))
}

/// `<MAPX_TRACES>/<name>`, which must exist.
pub(crate) fn trace(name: &str) -> PathBuf {
    let path = traces().join(name);
    assert!(path.exists(), "{} is missing from the corpus", path.display());
    path
}

/// `<MAPX_TRACES>/<PORT_BUILD>-<rest>`, which must exist: `port_trace("4500-1337/prefabs.json")`.
pub(crate) fn port_trace(rest: &str) -> PathBuf {
    trace(&format!("{PORT_BUILD}-{rest}"))
}

/// `<trace>/snapshots/<order>-<boundary>`, found by stage class and boundary suffix
/// (`"GenerateErosion-in"`), never by order: orders are per-(build, size) counters. Exactly one
/// must exist; a deduplicated boundary resolves to the directory it names.
pub(crate) fn stage(trace: &Path, boundary: &str) -> PathBuf {
    let snapshots = trace.join("snapshots");
    match stages(trace, boundary).as_slice() {
        [one] => one.clone(),
        [] => panic!("{}: no snapshot for {boundary}", snapshots.display()),
        many => panic!("{}: {} snapshots for {boundary}: {many:?}", snapshots.display(), many.len()),
    }
}

/// Every snapshot of a boundary the trace holds, in stage order, for a class the build runs twice.
pub(crate) fn stages(trace: &Path, boundary: &str) -> Vec<PathBuf> {
    let snapshots = trace.join("snapshots");
    let entries = std::fs::read_dir(&snapshots).unwrap_or_else(|e| panic!("{}: {e}", snapshots.display()));
    let mut found: Vec<(u32, PathBuf)> = entries
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
        .filter_map(|path| {
            let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
            let (order, rest) = name.split_once('-')?;
            let order = order.parse::<u32>().ok()?;
            (rest == boundary).then_some((order, path))
        })
        .collect();
    found.sort_by_key(|(order, _)| *order);
    found.into_iter().map(|(_, path)| crate::formats::snapshots::follow_alias(&snapshots, path)).collect()
}
