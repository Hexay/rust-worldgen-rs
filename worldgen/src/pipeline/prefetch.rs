//! A load a `generate` run pays for whatever the seed, started before the walk so it overlaps the
//! early stages instead of stalling the first stage that asks.
//!
//! Only `assetrules::locate` qualifies: it parses every sibling `assetrules.json` (two files of
//! ~40 MB in the corpus), is memoised on its key, and is first *read* long after `GenerateHeight`,
//! which spends over a second inside the native library. Every other load is under ~50 ms.
//!
//! Results cannot differ: the thread only fills the memo the stages read through, and `locate`
//! merges once per key, so a stage that asks early waits for this merge rather than repeating it.
//! A failed merge is dropped here and re-reported by the stage that needed it.

use std::path::{Path, PathBuf};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use crate::prefab::assetrules;
use crate::runtime::inputs::Rules;
use crate::runtime::profile;

pub(crate) struct AssetRulesPrefetch(Option<JoinHandle<Duration>>);

/// Starts merging the asset rules the stages of a walk over `work` will ask for.
///
/// Not started when neither a pin nor a rules trace is given: the work directory is then in the
/// temp directory, there is nothing to merge, and each stage reports that itself.
pub(crate) fn start_asset_rules(work: &Path, rules: &Rules) -> AssetRulesPrefetch {
    if rules.asset_rules.is_none() && rules.trace.is_none() {
        return AssetRulesPrefetch(None);
    }
    // The key `StageCtx::asset_rules` asks with under `Source::Generated`.
    let (trace, pinned): (PathBuf, Option<PathBuf>) = (work.to_path_buf(), rules.asset_rules.clone());
    AssetRulesPrefetch(Some(std::thread::spawn(move || {
        let started = Instant::now();
        let _ = assetrules::locate(&trace, pinned.as_deref());
        started.elapsed()
    })))
}

impl AssetRulesPrefetch {
    /// Waits for the merge and records its own wall time as a `--profile` row.
    pub(crate) fn join_and_record(self, profile: &profile::Shared) {
        if let Some(Ok(spent)) = self.0.map(JoinHandle::join) {
            profile.add("prefetch: asset rules (off-thread)", spent.as_secs_f64(), 0);
        }
    }
}
