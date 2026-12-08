//! Finding a `monuments.json` that actually captured the prefab rule arrays, and reading a few
//! records out of it without parsing the rest.
//!
//! Every *world* capture runs with `MAPX_MONUMENT_RULES=0`, so its
//! `terrainModifiers`/`terrainChecks`/`terrainFilters`/`terrainPlacements` arrays are
//! present and empty, which reads exactly like a prefab that has no rules. The rules live in a
//! separate rules capture, and since they are static prefab data rather than
//! per-run state, any such file answers for any trace — the same argument
//! [`crate::stagekit::monument::connects`] already makes for `pathConnects`.
//!
//! That file is ~1 GB because the dump re-serialises `PrefabAttribute.Library` under every record,
//! so it is never parsed whole: the top-level array is split by a byte scan and only the objects
//! that mention a requested prefab name reach the JSON parser.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::formats::json::{self, Value};
use crate::runtime::inputs::Inputs;

mod index;
mod records;

pub(crate) use records::objects;
use records::{scan, scan_folder};

/// Where the load's time goes, split three ways and accumulated across every call.
///
/// Its own instrument rather than a `profile::Shared` parameter because the callers are four stages
/// deep and none of them owns this decomposition.
pub mod cost {
    use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

    pub(crate) static READ_NS: AtomicU64 = AtomicU64::new(0);
    pub(crate) static INDEX_NS: AtomicU64 = AtomicU64::new(0);
    pub(crate) static SELECT_NS: AtomicU64 = AtomicU64::new(0);
    pub(crate) static PARSE_NS: AtomicU64 = AtomicU64::new(0);
    pub(crate) static PARSED_BYTES: AtomicU64 = AtomicU64::new(0);
    pub(crate) static PARSED_RECORDS: AtomicU64 = AtomicU64::new(0);

    pub(crate) fn add(counter: &AtomicU64, amount: u64) {
        counter.fetch_add(amount, Relaxed);
    }

    /// `(read, index, select, parse, bytes, records)` — seconds for the four phases, then what the
    /// parser was handed. Bytes and records are what turn "parsing is 10 s" into "parsing 126 MB is
    /// 10 s", which is the difference between a slow parser and too much handed to a fast one.
    pub(crate) fn read() -> (f64, f64, f64, f64, u64, u64) {
        let seconds = |counter: &AtomicU64| counter.load(Relaxed) as f64 / 1e9;
        (
            seconds(&READ_NS),
            seconds(&INDEX_NS),
            seconds(&SELECT_NS),
            seconds(&PARSE_NS),
            PARSED_BYTES.load(Relaxed),
            PARSED_RECORDS.load(Relaxed),
        )
    }

    pub fn table() -> String {
        let (read, index, select, parse, bytes, records) = read();
        if read + index + select + parse == 0.0 {
            return String::new();
        }
        format!(
            "\n  monuments.json load  read {read:.2}s, index {index:.2}s, select {select:.2}s, \
             parse {parse:.2}s\n  {records} records parsed, {} handed to the JSON parser \
             ({:.0} MB/s)\n",
            crate::runtime::mem::format_bytes(bytes as usize),
            if parse > 0.0 { bytes as f64 / parse / 1e6 } else { 0.0 },
        )
    }
}

/// See [`json::DUMP_NOISE`].
const SKIP: &[&str] = json::DUMP_NOISE;

/// The arrays whose emptiness distinguishes "captured, and this prefab has none" from "not
/// captured". A file where every requested prefab comes back with all five empty is rejected.
const RULE_KEYS: [&str; 5] = [
    "terrainFilters",
    "terrainAnchors",
    "terrainChecks",
    "terrainModifiers",
    "terrainPlacements",
];

/// The full records for `names`, from the first `monuments.json` in the trace collection that has
/// all of them *and* carries rules for at least one. The pin is `Inputs::rules_pin` — see
/// [`candidates`]. Every reader here returns records with `inputs.overrides`' prefab rules applied.
pub(crate) fn read(trace: &Path, inputs: &Inputs, names: &[String]) -> Result<HashMap<String, Arc<Value>>, String> {
    let pin = inputs.rules_pin();
    let mut rejected = Vec::new();
    for candidate in candidates(trace, pin) {
        let found = overridden(inputs, scan(&candidate, names)?);
        let missing: Vec<&str> =
            names.iter().filter(|n| !found.contains_key(*n)).map(String::as_str).collect();
        if !missing.is_empty() {
            rejected.push(format!("{}: no record for {}", candidate.display(), missing.join(", ")));
            continue;
        }
        if !found.values().any(|record| has_rules(record)) {
            rejected.push(format!("{}: rule arrays all empty", candidate.display()));
            continue;
        }
        borrowed(trace, pin, &candidate);
        return Ok(found);
    }
    Err(format!(
        "no monuments.json beside or under {} carries rule arrays for {} — every world capture runs \
         with MAPX_MONUMENT_RULES=0, so a dedicated rules trace has to be present\n    {}",
        trace.display(),
        names.join(", "),
        rejected.join("\n    ")
    ))
}

/// The records that exist for `names`, from the first `monuments.json` holding any of them — for a
/// caller that asks about spawns it does not know to be monuments, where [`read`]'s "every name or
/// refuse" rule would reject every file. Rule arrays are not required: the caller wants
/// `monumentInfo`, which a `MAPX_MONUMENT_RULES=0` capture still records.
pub(crate) fn read_present(
    trace: &Path,
    inputs: &Inputs,
    names: &[String],
) -> Result<HashMap<String, Arc<Value>>, String> {
    for candidate in candidates(trace, inputs.rules_pin()) {
        let found = scan(&candidate, names)?;
        if !found.is_empty() {
            return Ok(overridden(inputs, found));
        }
    }
    Ok(HashMap::new())
}

/// The prefab rules, applied as the probe applies them to the asset every load reads.
fn overridden(inputs: &Inputs, mut found: HashMap<String, Arc<Value>>) -> HashMap<String, Arc<Value>> {
    if !inputs.overrides.prefabs.is_empty() {
        found.values_mut().for_each(|record| inputs.overrides.patch_record(Arc::make_mut(record)));
    }
    found
}

/// Every record in one autospawn folder, in file order — which is `Prefab.Load` order, and so the
/// order `ArrayEx.Shuffle` permutes and `BubbleSort` stabilises against.
///
/// The dump spells the folder with Windows separators
/// (`assets\bundled\prefabs\autospawn\monument\offshore`); the match is on the normalised tail, so a
/// caller passes it as a stage's `ResourceFolder` does — `monument/offshore`.
fn read_folder(trace: &Path, inputs: &Inputs, folder: &str) -> Result<Vec<Value>, String> {
    let wanted = folder.replace('\\', "/").trim_matches('/').to_lowercase();
    let mut rejected = Vec::new();
    for candidate in candidates(trace, inputs.rules_pin()) {
        let mut found = scan_folder(&candidate, &wanted)?;
        if found.is_empty() {
            rejected.push(format!("{}: no record in {wanted}", candidate.display()));
            continue;
        }
        if !found.iter().any(has_rules) {
            rejected.push(format!("{}: rule arrays all empty", candidate.display()));
            continue;
        }
        found.iter_mut().for_each(|record| inputs.overrides.patch_record(record));
        return Ok(found);
    }
    Err(format!(
        "no monuments.json beside or under {} carries rule arrays for folder {wanted}\n    {}",
        trace.display(),
        rejected.join("\n    ")
    ))
}

/// [`read_folder`] through `Prefab.Load`'s `WorldConfig` filter: the records `FindPrefabNames`
/// keeps, still in file order. Filtered before the shuffle, as the game does, so the stage re-rolls
/// among what is left.
pub(crate) fn read_allowed(trace: &Path, inputs: &Inputs, folder: &str) -> Result<Vec<Value>, String> {
    let config = &inputs.config;
    let mut records = read_folder(trace, inputs, folder)?;
    if config.filters_prefabs() {
        records.retain(|record| config.allows(folder, record.get("name").and_then(Value::string).unwrap_or_default()));
    }
    Ok(records)
}

fn has_rules(entry: &Value) -> bool {
    RULE_KEYS.iter().any(|key| !entry.get(key).map(Value::array).unwrap_or_default().is_empty())
}

/// Note when the rules came from a capture other than the one being scored.
///
/// The fallback is what makes the corpus usable at all — a world capture runs with
/// `MAPX_MONUMENT_RULES=0`, so its own `monuments.json` carries names and nothing else — but it
/// silently crosses builds, and a prefab's `TerrainModifier` components are exactly the kind of
/// thing an update moves — a cross-build residual reads as arithmetic unless this note says so.
///
/// A `MAPX_RULES_TRACE` pin is still reported — which file the rules came from is worth saying
/// either way — but not as a vintage risk: the caller named that file on purpose.
fn borrowed(trace: &Path, pin: Option<&Path>, chosen: &Path) {
    if chosen.parent() == Some(trace) {
        return;
    }
    let dir = |p: &Path| {
        p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
    };
    let (from, want) = (dir(chosen.parent().unwrap_or(chosen)), dir(trace));
    let (effect, remedy) = if pin.is_some_and(|pin| chosen.starts_with(pin) || chosen == pin) {
        (
            format!("rules read from {from} — pinned by MAPX_RULES_TRACE"),
            "unset MAPX_RULES_TRACE to fall back to the trace collection".to_string(),
        )
    } else {
        let build = match (crate::formats::runstate::procgen(trace), chosen.parent().and_then(crate::formats::runstate::procgen)) {
            (Some(want), Some(got)) if want == got => format!("the same procgen ({got})"),
            _ => "possibly a different build: a modifier the update moved is applied at its old \
                  radius, fade or local position"
                .to_string(),
        };
        (
            format!("terrainFilters/Anchors/Checks/Modifiers/Placements read from {from} instead, {build}"),
            "re-capture this world with MAPX_MONUMENT_RULES=1, or capture a rules-only trace at \
             the same build and name it in MAPX_RULES_TRACE"
                .to_string(),
        )
    };
    crate::runtime::degraded::note(
        "monuments.json rule arrays",
        &format!("{want}/monuments.json — every array empty"),
        &effect,
        &remedy,
    );
}

/// The candidates, in the order [`read`] and [`read_folder`] try them.
///
/// `pin` (`Rules::pin`, `MAPX_RULES_TRACE`) names a trace directory (or a `monuments.json`
/// outright) to try first. Without it the fallback order is the trace's own file then its siblings,
/// same procgen first ([`crate::formats::runstate::same_build_first`]) and alphabetically within that.
fn candidates(trace: &Path, pin: Option<&Path>) -> Vec<PathBuf> {
    let mut candidates = Vec::new();
    if let Some(pin) = pin {
        candidates.push(if pin.is_dir() { pin.join("monuments.json") } else { pin.to_path_buf() });
    }
    candidates.push(trace.join("monuments.json"));
    if let Some(collection) = trace.parent() {
        let mut siblings: Vec<PathBuf> = std::fs::read_dir(collection)
            .into_iter()
            .flatten()
            .filter_map(|entry| entry.ok().map(|e| e.path().join("monuments.json")))
            .collect();
        siblings.sort();
        crate::formats::runstate::same_build_first(trace, &mut siblings);
        candidates.extend(siblings);
    }
    candidates.retain(|path| path.exists());
    candidates.dedup();
    candidates
}

#[cfg(test)]
mod tests;
