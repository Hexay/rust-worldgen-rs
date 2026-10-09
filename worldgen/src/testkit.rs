//! The trace corpus for tests.
//!
//! A test that reads the corpus carries `#[cfg_attr(not(traces), ignore = "needs MAPX_TRACES")]`.
//! `build.rs` sets `cfg(traces)` when `MAPX_TRACES` is set at build time, so without the corpus the
//! test reports *ignored*, and with it a missing trace fails rather than returning early as a pass.
//!
//! The same holds for the other inputs in `build.rs`' `TEST_INPUTS`: `cfg(bakes)` for the baked
//! libraries (`scripts/bake/bake-env.sh` names them), `cfg(procobj_replay)` and `cfg(procobj_water)`
//! for the two procedural-object captures, which the corpus does not hold. Read them with [`input`].

use std::path::PathBuf;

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
