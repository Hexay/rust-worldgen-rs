//! A cross-process cache of the handful of prefab records a placer actually wants out of a dump.
//!
//! Every rule array a placer reads is prefab **asset** data, and the dumps that carry it are huge:
//! `decor.json` is 254 MB across twenty folders and the one `monuments.json` that captured the
//! monument folders' attribute library is 1.09 GB, where the two folders wanted out of it are
//! ~30 KB. `json::parse` over the whole of the latter peaks near 5 GB resident. A stage wants one
//! folder and pays for all of them.
//!
//! Two facts make a cache mandatory rather than nice:
//!
//! - `worldgen-lab stage` is a **fresh process per boundary**, and `scripts/verify/verify.ps1` runs fifteen
//!   placer boundaries per leg. An in-process memo saves nothing across them.
//! - The dumps never change. They are committed captures; nothing in this repo writes to `traces/`.
//!
//! So the slice is written once to `%TEMP%/worldgen-rule-slices/` and read back thereafter.
//!
//! # Why it cannot serve the wrong trace
//!
//! A wrong-trace hit would be a confident wrong answer, which is the worst failure mode this project
//! has. The cache therefore never trusts its own filename. Every entry is a pair — `NAME.json` and
//! `NAME.key` — and the key holds the **whole** identity in plain text: the canonical source path,
//! its length, its mtime in nanoseconds, and the needle that was sliced out of it. A hit requires a
//! byte-for-byte match of that string, so the hash in the filename is a bucket, not a decision. Any
//! mismatch, any missing or unreadable file, any slice that no longer parses falls straight through
//! to re-reading the source.
//!
//! The two files are written by rename, key last, so a crash mid-write leaves an entry that misses
//! rather than one that lies.

use std::path::Path;
use std::sync::{Arc, Mutex, OnceLock};

use crate::prefab::monument::{self, MonumentPrefab};

mod cut;
mod store;

pub(crate) use cut::records_containing;
use store::{entry, identity, store};

/// Where a placer's load goes, split the way [`crate::stagekit::monument::rules::cost`] splits the monument
/// one — a per-stage load that reads and parses is two costs, and only the split says which.
pub mod cost {
    use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

    pub(crate) static CACHE_NS: AtomicU64 = AtomicU64::new(0);
    pub(crate) static SOURCE_NS: AtomicU64 = AtomicU64::new(0);
    pub(crate) static CUT_NS: AtomicU64 = AtomicU64::new(0);
    pub(crate) static PARSE_NS: AtomicU64 = AtomicU64::new(0);
    pub(crate) static PARSED_BYTES: AtomicU64 = AtomicU64::new(0);
    pub(crate) static CALLS: AtomicU64 = AtomicU64::new(0);
    pub(crate) static MEMO_HITS: AtomicU64 = AtomicU64::new(0);

    pub(crate) fn add(counter: &AtomicU64, amount: u64) {
        counter.fetch_add(amount, Relaxed);
    }

    pub fn table() -> String {
        let seconds = |counter: &AtomicU64| counter.load(Relaxed) as f64 / 1e9;
        let (cache, source, cut, parse) =
            (seconds(&CACHE_NS), seconds(&SOURCE_NS), seconds(&CUT_NS), seconds(&PARSE_NS));
        let calls = CALLS.load(Relaxed);
        if calls == 0 {
            return String::new();
        }
        let bytes = PARSED_BYTES.load(Relaxed);
        format!(
            "\n  decor slice load  {calls} calls, {} served from the in-process memo\n  \
             cache read {cache:.2}s, source read {source:.2}s, cut {cut:.2}s, parse {parse:.2}s\n  \
             {} handed to the JSON parser ({:.0} MB/s)\n",
            MEMO_HITS.load(Relaxed),
            crate::runtime::mem::format_bytes(bytes as usize),
            if parse > 0.0 { bytes as f64 / parse / 1e6 } else { 0.0 },
        )
    }
}

/// The `"loadedFrom": "..."` literal that keys a prefab back to the stage that loads it. Spelled
/// with the dump's own separator so it matches the raw text, not a re-serialised form.
pub(crate) fn folder_needle(loaded_from: &str) -> String {
    format!("\"loadedFrom\": \"{loaded_from}\"")
}

/// The records of `source` naming `needle`, parsed — through the cache.
///
/// The caller still filters on `loaded_from`: a needle match is a substring test over the record's
/// whole span, so a record that merely mentions the folder elsewhere comes back too.
/// Shared rather than cloned because the memo below hands the same records to every stage that
/// loads the folder, and a decor record is a rule tree — copying it per stage would put back the
/// cost the memo exists to remove.
pub(crate) type Records = Arc<Vec<MonumentPrefab>>;

/// The memo, keyed on the same identity string the disk cache is keyed on — so it inherits the
/// staleness argument above rather than adding a second, weaker one.
///
/// The disk cache alone is a per-*process* win: `chain` runs 30 placer stages in one process and
/// twelve of them re-load a folder an earlier stage already had, each paying a 28 MB read and a
/// parse to reach the identical answer. A dump never changes, so the second answer is the first.
fn memo() -> &'static Mutex<Vec<(String, Records)>> {
    static MEMO: OnceLock<Mutex<Vec<(String, Records)>>> = OnceLock::new();
    MEMO.get_or_init(|| Mutex::new(Vec::new()))
}

pub(crate) fn records(source: &Path, needle: &str) -> Result<Records, String> {
    let id = identity(source, needle)?;
    cost::add(&cost::CALLS, 1);
    if let Some(hit) = memo().lock().ok().and_then(|memo| {
        memo.iter().find(|(key, _)| *key == id).map(|(_, records)| Arc::clone(records))
    }) {
        cost::add(&cost::MEMO_HITS, 1);
        return Ok(hit);
    }
    let records = Arc::new(build(source, needle, &id)?);
    if let Ok(mut memo) = memo().lock() {
        memo.push((id, Arc::clone(&records)));
    }
    Ok(records)
}

fn build(source: &Path, needle: &str, id: &str) -> Result<Vec<MonumentPrefab>, String> {
    let (slice_path, key_path) = entry(needle, id);
    let at = std::time::Instant::now();
    let cached = (std::fs::read_to_string(&key_path).ok().as_deref() == Some(id))
        .then(|| std::fs::read_to_string(&slice_path).ok())
        .flatten();
    cost::add(&cost::CACHE_NS, at.elapsed().as_nanos() as u64);
    if let Some(text) = cached {
        let at = std::time::Instant::now();
        // A cache that does not parse is a torn write, not a broken dump: fall through and rebuild.
        let parsed = monument::read_text(&text).ok();
        cost::add(&cost::PARSE_NS, at.elapsed().as_nanos() as u64);
        if let Some(prefabs) = parsed {
            cost::add(&cost::PARSED_BYTES, text.len() as u64);
            return Ok(prefabs);
        }
    }

    let at = std::time::Instant::now();
    let text = std::fs::read_to_string(source).map_err(|e| format!("{}: {e}", source.display()))?;
    cost::add(&cost::SOURCE_NS, at.elapsed().as_nanos() as u64);
    let at = std::time::Instant::now();
    let slice = records_containing(&text, needle);
    drop(text);
    cost::add(&cost::CUT_NS, at.elapsed().as_nanos() as u64);
    let at = std::time::Instant::now();
    let prefabs = monument::read_text(&slice).map_err(|e| format!("{}: {e}", source.display()))?;
    cost::add(&cost::PARSE_NS, at.elapsed().as_nanos() as u64);
    cost::add(&cost::PARSED_BYTES, slice.len() as u64);
    store(&slice_path, &key_path, id, &slice);
    Ok(prefabs)
}

#[cfg(test)]
mod tests;
