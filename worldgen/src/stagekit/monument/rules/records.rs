//! Pulling records out of one `monuments.json`: the byte-scan object split, its cached layout, and
//! the per-name and per-folder scans over it.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::formats::json::{self, Value};

use super::{cost, index, SKIP};

pub(super) fn scan_folder(path: &Path, wanted: &str) -> Result<Vec<Value>, String> {
    if !layout(path)?.heads.iter().any(|head| head.may_be_in(wanted)) {
        return Ok(Vec::new());
    }
    let (text, layout) = cached_file(path)?;
    let mut found = Vec::new();
    let selecting = std::time::Instant::now();
    let mut parsing = 0u64;
    for ((start, end), head) in layout.ranges.iter().zip(&layout.heads) {
        if !head.may_be_in(wanted) {
            continue;
        }
        let slice = &text[*start..*end];
        let started = std::time::Instant::now();
        let entry = json::parse_skipping(slice, SKIP).map_err(|e| format!("{}: {e}", path.display()))?;
        parsing += started.elapsed().as_nanos() as u64;
        cost::add(&cost::PARSE_NS, started.elapsed().as_nanos() as u64);
        cost::add(&cost::PARSED_BYTES, slice.len() as u64);
        cost::add(&cost::PARSED_RECORDS, 1);
        let folder = entry
            .get("folder")
            .and_then(Value::string)
            .unwrap_or_default()
            .replace('\\', "/")
            .to_lowercase();
        if folder.trim_matches('/').ends_with(wanted) {
            found.push(entry);
        }
    }
    // Everything the walk did minus the parsing, so the two columns add up to the call.
    cost::add(&cost::SELECT_NS, (selecting.elapsed().as_nanos() as u64).saturating_sub(parsing));
    Ok(found)
}

/// A file's deflated text and its [`layout`]. The text is held for the process by
/// [`json::deflated_file`] — every caller wants a different folder out of the same file, and each
/// call restarts the candidate walk, so anything that evicts it reloads it once per ask.
fn cached_file(path: &Path) -> Result<(Arc<str>, Arc<index::Layout>), String> {
    let started = std::time::Instant::now();
    // Read and deflated in one streaming pass, so the 1.09 GB never becomes 1.09 GB of ranges, of
    // resident cache, of bytes handed to the parser once per folder, or even of one transient read.
    let text = json::deflated_file(path, SKIP)?;
    cost::add(&cost::READ_NS, started.elapsed().as_nanos() as u64);
    let layout = layout(path)?;
    // The sidecar and the text share a stamp, and deflating is deterministic, so this only trips if
    // the deflation itself changed under an unchanged source — which would be a bug worth stopping on.
    if layout.ranges.last().is_some_and(|&(_, end)| end > text.len()) {
        return Err(format!("{}: cached layout runs past the deflated text", path.display()));
    }
    Ok((text, layout))
}

/// Where a file's records begin and end and what each head says, from a disk sidecar beside the
/// deflate cache when one is current — computed once per capture rather than once per process.
///
/// Two costs it removes. A scan whose names or folder no head can match skips loading the file at
/// all: `read_present` asks every sibling capture about spawns no `monuments.json` holds. And a file
/// that is loaded skips the brace scan and head reads over its deflated text. Exact because the scans already skip every record
/// whose head cannot match, and unknown heads still say "might match".
fn layout(path: &Path) -> Result<Arc<index::Layout>, String> {
    static MEMO: std::sync::Mutex<Vec<(PathBuf, Arc<index::Layout>)>> = std::sync::Mutex::new(Vec::new());
    if let Some(hit) = MEMO.lock().ok().and_then(|memo| {
        memo.iter().find(|(seen, _)| seen == path).map(|(_, layout)| Arc::clone(layout))
    }) {
        return Ok(hit);
    }
    let layout = match json::sidecar_read(path, SKIP, "layout").and_then(|text| index::decode(&text)) {
        Some(layout) => Arc::new(layout),
        None => {
            let text = json::deflated_file(path, SKIP)?;
            let started = std::time::Instant::now();
            let ranges = object_ranges(&text);
            let heads = ranges.iter().map(|(start, end)| index::head(&text[*start..*end])).collect();
            cost::add(&cost::INDEX_NS, started.elapsed().as_nanos() as u64);
            let layout = index::Layout { ranges, heads };
            if let Some(text) = index::encode(&layout) {
                json::sidecar_write(path, SKIP, "layout", &text);
            }
            Arc::new(layout)
        }
    };
    if let Ok(mut memo) = MEMO.lock() {
        memo.push((path.to_path_buf(), Arc::clone(&layout)));
    }
    Ok(layout)
}

/// [`scan_uncached`] through a per-(file, name) memo, absences included.
///
/// The records are static prefab data in a committed capture, and the monument stages ask for the
/// placed list — which only grows — once per instance, re-parsing the same records each time.
/// Per name and not per list, because no two instances
/// ask for the same list. Exact: `scan_uncached` keeps the first record per name in file order, and
/// asking it for a subset of the names finds the same first record for each. Shared, not cloned: a
/// record is a large tree and a deep copy per ask costs what the parse did.
pub(super) fn scan(path: &Path, names: &[String]) -> Result<HashMap<String, Arc<Value>>, String> {
    type Memo = HashMap<(std::path::PathBuf, String), Option<Arc<Value>>>;
    static MEMO: std::sync::OnceLock<std::sync::Mutex<Memo>> = std::sync::OnceLock::new();
    let memo = MEMO.get_or_init(Default::default);
    let key = |name: &str| (path.to_path_buf(), name.to_string());

    let missing: Vec<String> = {
        let held = memo.lock().map_err(|_| "monument record memo poisoned")?;
        names.iter().filter(|n| !held.contains_key(&key(n))).cloned().collect()
    };
    if !missing.is_empty() {
        let mut found = scan_uncached(path, &missing)?;
        let mut held = memo.lock().map_err(|_| "monument record memo poisoned")?;
        for name in missing {
            let record = found.remove(&name).map(Arc::new);
            held.insert(key(&name), record);
        }
    }
    let held = memo.lock().map_err(|_| "monument record memo poisoned")?;
    Ok(names
        .iter()
        .filter_map(|n| held.get(&key(n)).cloned().flatten().map(|record| (n.clone(), record)))
        .collect())
}

fn scan_uncached(path: &Path, names: &[String]) -> Result<HashMap<String, Value>, String> {
    if !layout(path)?.heads.iter().any(|head| head.may_be_named(names)) {
        return Ok(HashMap::new());
    }
    let (text, layout) = cached_file(path)?;
    let mut found = HashMap::new();
    for ((start, end), head) in layout.ranges.iter().zip(&layout.heads) {
        if !head.may_be_named(names) {
            continue;
        }
        let entry = json::parse_skipping(&text[*start..*end], SKIP)
            .map_err(|e| format!("{}: {e}", path.display()))?;
        // The name has to be re-checked after parsing: a record's serialised attribute table
        // mentions prefab paths of its own, so a textual hit is a candidate, not a match.
        let Some(name) = entry.get("name").and_then(Value::string) else { continue };
        if let Some(name) = names.iter().find(|wanted| *wanted == name) {
            found.entry(name.clone()).or_insert(entry);
        }
    }
    Ok(found)
}

/// The top-level array's object slices. A byte scan rather than a parse: brace depth, with string
/// and escape state so a brace inside a string cannot move it.
///
/// Shared with [`crate::stagekit::monument::connects`], which reads a different section of the same files and
/// needs the same "do not parse a gigabyte to read 200 KB of it" property.
pub(crate) fn objects(text: &str) -> Vec<&str> {
    object_ranges(text).into_iter().map(|(start, end)| &text[start..end]).collect()
}

/// [`objects`] as offsets, so the scan can be cached with the text it describes — a `&str` cannot
/// be, since it borrows the buffer the cache owns.
fn object_ranges(text: &str) -> Vec<(usize, usize)> {
    let bytes = text.as_bytes();
    let mut slices = Vec::new();
    let (mut depth, mut start) = (0usize, 0usize);
    let (mut in_string, mut escaped) = (false, false);
    for (at, byte) in bytes.iter().enumerate() {
        if in_string {
            match byte {
                _ if escaped => escaped = false,
                b'\\' => escaped = true,
                b'"' => in_string = false,
                _ => {}
            }
            continue;
        }
        match byte {
            b'"' => in_string = true,
            b'{' => {
                if depth == 0 {
                    start = at;
                }
                depth += 1;
            }
            b'}' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    slices.push((start, at + 1));
                }
            }
            _ => {}
        }
    }
    slices
}
