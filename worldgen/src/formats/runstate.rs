//! Borrowing *run state* from another capture of the same world.
//!
//! Some of what a stage needs is neither in its snapshot pair nor in the asset library: the
//! environment-volume scene, the dungeon entrance lists. Only a probe dump holds them, and no trace
//! runs every dump.
//!
//! It does not need its own. Worldgen is deterministic in `(seed, salt, size, build, settings)`, which is the
//! premise the whole port rests on, so two captures of the same world hold the same run state —
//! up to the sign of a zero, which is [`NegativeZeroConverter`](../../../probe/Numbers.cs)
//! arriving, not the world moving.
//!
//! # Why this is not `placer::sibling_dump`
//!
//! That one takes the first sibling that has the file, which is correct for asset state — the
//! prefab library does not vary with the world — and would be a quiet disaster here. A
//! `dungeon.json` from another seed names real prefabs at plausible coordinates; nothing downstream
//! would look wrong. So the key is checked first and every rejected candidate is named in the
//! error, because "no sibling matched" is only actionable if it says what it found.
//!
//! Borrowing is a fallback, not a substitute for capturing: what it cannot do is answer for a world
//! nobody has captured, which is the standing reason `MAPX_*` recapture recipes stay in the blocked
//! messages.

use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use crate::formats::json::{self, Value};

mod scan;

pub(crate) use scan::{answers_with, records_negative_zero};

#[cfg(test)]
mod tests;

/// The world a trace was captured from. Equality here is what makes another capture's run state
/// usable.
///
/// `seedIdentifier` is `<world-config hash>_<build>_<run name>`. The run name is the one part that
/// differs between two captures of the same world, so it is dropped and the rest is kept.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Vintage {
    pub(crate) seed: i64,
    pub(crate) salt: i64,
    pub(crate) size: i64,
    pub(crate) build: String,
    /// `world.json`'s `config` and `overrides` for a `custom: true` capture, `None` for vanilla.
    /// The `seedIdentifier` hash does not move with `+world.configfile` (one hash across the 26139947
    /// cfg/ovr captures), so without this a custom capture would pass for the vanilla world.
    pub(crate) custom: Option<String>,
}

impl Vintage {
    /// The procgen version out of `seedIdentifier`, which reads `<hash>_<procgen>_<run name>`.
    ///
    /// **Not the steam buildid**: buildid 25675327 emits `289`. It names the generator code the
    /// capture was produced by. `None` when the identifier does not carry one, so a caller can tell
    /// "old capture, no version recorded" from a version it can compare.
    pub(crate) fn procgen(&self) -> Option<u32> {
        self.build.rsplit_once('_').and_then(|(_, tail)| tail.parse().ok())
    }
}

impl std::fmt::Display for Vintage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "seed {} salt {} size {} ({})", self.seed, self.salt, self.size, self.build)
    }
}

/// Memoised on the trace directory: a resolution walks every sibling asking this, and `chain` runs
/// many resolutions in one process over the same siblings. Nothing in this repo writes to
/// `traces/`, which is what makes a process-lifetime memo sound here.
pub(crate) fn vintage(trace: &Path) -> Result<Vintage, String> {
    static MEMO: OnceLock<Mutex<Vec<(PathBuf, Result<Vintage, String>)>>> = OnceLock::new();
    let memo = MEMO.get_or_init(|| Mutex::new(Vec::new()));
    if let Some(hit) = memo.lock().ok().and_then(|memo| {
        memo.iter().find(|(key, _)| key == trace).map(|(_, found)| found.clone())
    }) {
        return hit;
    }
    let found = read_vintage(trace);
    if let Ok(mut memo) = memo.lock() {
        memo.push((trace.to_path_buf(), found.clone()));
    }
    found
}

/// The procgen version a capture directory was taken at; `None` without a readable `world.json`.
pub(crate) fn procgen(dir: &Path) -> Option<u32> {
    vintage(dir).ok().and_then(|v| v.procgen())
}

/// Reorders sibling asset dumps (`<sibling>/<file>` paths) so those of `trace`'s procgen come first,
/// name order kept within each group. No-op when the trace's procgen is unknown.
///
/// Asset dumps do not vary with seed or size but **do** vary with the build, and sort order alone
/// can hand a trace another build's dumps, whose extra prefab components read as arithmetic.
pub(crate) fn same_build_first(trace: &Path, dumps: &mut [PathBuf]) {
    let Some(want) = procgen(trace) else { return };
    dumps.sort_by_cached_key(|dump| dump.parent().and_then(procgen) != Some(want));
}

/// `spawnTimings` is skipped for the reason [`json::DUMP_NOISE`] exists: it is ~99% of a
/// `world.json` and the four members read below all precede it. [`crate::oracle::spawndump`] is the one reader that wants the key and parses its
/// own copy.
fn read_vintage(trace: &Path) -> Result<Vintage, String> {
    vintage_from(&trace.join("world.json"), &world_head(trace)?)
}

/// `world.json`'s top-level members, `spawnTimings` left out — see [`read_vintage`].
pub(crate) fn world_head(trace: &Path) -> Result<Value, String> {
    let path = trace.join("world.json");
    if let Some(root) = head_before_spawn_timings(&path) {
        return Ok(root);
    }
    let text = std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    json::parse_skipping(&text, &["spawnTimings"]).map_err(|e| format!("{}: {e}", path.display()))
}

fn vintage_from(path: &Path, root: &Value) -> Result<Vintage, String> {
    let number = |key: &str| {
        root.get(key).and_then(Value::i64).ok_or_else(|| format!("{}: no {key}", path.display()))
    };
    let identifier = root.get("seedIdentifier").and_then(Value::string).unwrap_or_default();
    Ok(Vintage {
        seed: number("seed")?,
        salt: number("salt")?,
        size: number("size")?,
        build: identifier.rsplit_once('_').map_or(identifier, |(head, _)| head).to_string(),
        custom: (root.get("custom").and_then(Value::bool) == Some(true)).then(|| {
            let member = |key: &str| root.get(key).map_or_else(|| "null".to_string(), Value::to_json);
            format!("{} {}", member("config"), member("overrides"))
        }),
    })
}

/// The top-level object up to its `spawnTimings` member, parsed from the first bytes of the file.
///
/// A whole `world.json` is read otherwise, and a same-world search reads ~38 of them to recover four
/// scalars. `None` — so the caller reads the whole file — whenever the key is not in the head or the
/// truncated object does not parse, which is also what a nested `spawnTimings` produces.
fn head_before_spawn_timings(path: &Path) -> Option<Value> {
    use std::io::Read;
    const HEAD: u64 = 1 << 20;
    let mut head = String::new();
    std::fs::File::open(path).ok()?.take(HEAD).read_to_string(&mut head).ok()?;
    let at = head.find("\"spawnTimings\"")?;
    let before = head[..at].trim_end().strip_suffix(',')?;
    json::parse(&format!("{before}}}")).ok()
}

/// Every capture that carries `file`, this one first and the rest **newest first**.
///
/// Newest first because having the file is not answering with it: dumps grew fields over time
/// (`dungeon.json` its `GenerateDungeonGrid` record, `dungeonrules.json` the `DungeonBaseLink`s),
/// and plain name order can hand back an old capture that has neither. Name order breaks ties so
/// the choice stays reproducible.
pub(crate) fn candidates(trace: &Path, file: &str) -> Result<Vec<PathBuf>, String> {
    let parent = trace.parent().ok_or("trace has no parent directory")?;
    let mut siblings: Vec<(std::time::SystemTime, PathBuf)> = std::fs::read_dir(parent)
        .map_err(|e| format!("{}: {e}", parent.display()))?
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
        .filter(|dir| dir != trace && dir.join(file).is_file())
        .map(|dir| {
            let at = dir
                .join(file)
                .metadata()
                .and_then(|m| m.modified())
                .unwrap_or(std::time::UNIX_EPOCH);
            (at, dir)
        })
        .collect();
    siblings.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));

    let mut out: Vec<PathBuf> = trace.join(file).is_file().then(|| trace.to_path_buf()).into_iter().collect();
    out.extend(siblings.into_iter().map(|(_, dir)| dir));
    Ok(out)
}

/// The nearest capture of the same world that carries `file` — this trace if it has it.
///
/// Returns the trace directory, not the file, because a caller usually needs a set of files that
/// have to come from one run together (`env_volumes.json` and `env_volume_checks.json`).
pub(crate) fn same_world(trace: &Path, file: &str) -> Result<PathBuf, String> {
    same_world_where(trace, file, |_| true)
}

/// [`same_world`], but the candidate also has to *answer*.
///
/// `accept` is handed the candidate's own copy of `file`. A local copy that fails it falls through
/// to the siblings rather than short-circuiting: a trace holding a dump too old to carry the field
/// a stage needs is the same problem as a trace holding none, and "the file is right there" is what
/// makes it hard to see.
pub(crate) fn same_world_where(
    trace: &Path,
    file: &str,
    accept: impl Fn(&Path) -> bool,
) -> Result<PathBuf, String> {
    // The trace's own copy needs no key — it is by construction the right world, and requiring a
    // parseable `world.json` to use it would make a self-sufficient trace depend on the search.
    let local = trace.join(file);
    if local.is_file() && accept(&local) {
        return Ok(trace.to_path_buf());
    }
    let want = vintage(trace)?;
    let mut rejected = Vec::new();
    for candidate in candidates(trace, file)?.into_iter().filter(|dir| dir != trace) {
        let found = match vintage(&candidate) {
            Ok(found) => found,
            Err(e) => {
                rejected.push(format!("{}: {e}", name(&candidate)));
                continue;
            }
        };
        if found != want {
            rejected.push(format!("{} is {found}", name(&candidate)));
        } else if !accept(&candidate.join(file)) {
            rejected.push(format!("{} has one that does not answer", name(&candidate)));
        } else {
            return Ok(candidate);
        }
    }
    Err(no_candidate(file, &format!("for {want}"), trace, &rejected))
}

/// The nearest capture carrying a `file` that answers, **without** the world key.
///
/// For asset dumps — the prefab library does not vary with seed or size, so any capture's copy is
/// as good as any other's and only completeness selects. Do not reach for this for run state: see
/// the module docs for what that costs.
pub(crate) fn asset_dump_where(
    trace: &Path,
    file: &str,
    accept: impl Fn(&Path) -> bool,
) -> Result<PathBuf, String> {
    let mut rejected = Vec::new();
    for candidate in candidates(trace, file)? {
        if accept(&candidate.join(file)) {
            return Ok(candidate);
        }
        rejected.push(format!("{} has one that does not answer", name(&candidate)));
    }
    Err(no_candidate(file, "with the fields this stage needs", trace, &rejected))
}

fn no_candidate(file: &str, want: &str, trace: &Path, rejected: &[String]) -> String {
    format!(
        "no {file} {want} in {} or any sibling — {}",
        name(trace),
        if rejected.is_empty() {
            "no capture has one at all".to_string()
        } else {
            format!("rejected {}", rejected.join("; "))
        }
    )
}

/// `"borrowed from <trace>"`, or nothing when the file was the trace's own. What a stage prints so
/// a clean run cannot be mistaken for a self-sufficient one.
pub(crate) fn borrowed_note(trace: &Path, from: &Path, file: &str) -> Option<String> {
    (from != trace).then(|| format!("{file} borrowed from {}", name(from)))
}

fn name(dir: &Path) -> String {
    dir.file_name().map_or_else(|| dir.display().to_string(), |n| n.to_string_lossy().into_owned())
}
