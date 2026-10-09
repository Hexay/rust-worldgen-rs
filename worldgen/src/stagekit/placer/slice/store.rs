//! The store: entry naming, identity keys and atomic writes under `%TEMP%`.

use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

pub(super) fn cache_dir() -> PathBuf {
    std::env::temp_dir().join("worldgen-rule-slices")
}

/// Everything that decides whether a cached slice answers this question, as one comparable string.
///
/// Canonicalised, so two spellings of the same trace share an entry and a *different* file never
/// shares one. Length and mtime together are what makes a recaptured dump a miss rather than a
/// silent stale hit.
pub(super) fn identity(source: &Path, needle: &str) -> Result<String, String> {
    let meta = std::fs::metadata(source).map_err(|e| format!("{}: {e}", source.display()))?;
    let mtime = meta
        .modified()
        .ok()
        .and_then(|at| at.duration_since(UNIX_EPOCH).ok())
        .map(|since| since.as_nanos())
        .ok_or_else(|| format!("{}: no modification time", source.display()))?;
    let canonical = std::fs::canonicalize(source).unwrap_or_else(|_| source.to_path_buf());
    Ok(format!("{}\u{1}{}\u{1}{mtime}\u{1}{needle}", canonical.display(), meta.len()))
}

pub(super) fn entry(needle: &str, id: &str) -> (PathBuf, PathBuf) {
    let name = format!("{}-{:016x}", tag(needle), fnv1a64(id.as_bytes()));
    let dir = cache_dir();
    (dir.join(format!("{name}.json")), dir.join(format!("{name}.key")))
}

pub(super) fn store(slice_path: &Path, key_path: &Path, id: &str, slice: &str) {
    // Key last: an entry whose slice landed but whose key did not simply misses next time.
    if write_atomic(slice_path, slice.as_bytes()) {
        write_atomic(key_path, id.as_bytes());
    }
}

/// Best effort — a cache that cannot be written costs speed, never correctness, so a failure here is
/// not worth failing a stage over.
pub(super) fn write_atomic(path: &Path, bytes: &[u8]) -> bool {
    let Some(dir) = path.parent() else { return false };
    if std::fs::create_dir_all(dir).is_err() {
        return false;
    }
    let scratch = dir.join(format!(
        "{}.{}.tmp",
        path.file_name().and_then(|n| n.to_str()).unwrap_or("entry"),
        std::process::id()
    ));
    if std::fs::write(&scratch, bytes).is_err() {
        let _ = std::fs::remove_file(&scratch);
        return false;
    }
    if std::fs::rename(&scratch, path).is_err() {
        let _ = std::fs::remove_file(&scratch);
        return false;
    }
    true
}

/// A legible filename stem. Only a label — the `.key` file decides identity.
pub(super) fn tag(text: &str) -> String {
    let cleaned: String = text
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect();
    cleaned.chars().rev().take(48).collect::<Vec<_>>().into_iter().rev().collect()
}

/// FNV-1a. Spelled out rather than taken from `DefaultHasher`, whose output is not promised to be
/// stable across compiler versions — a bucket that moves on a rustc upgrade would silently orphan
/// every cached slice.
pub(super) fn fnv1a64(bytes: &[u8]) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    for byte in bytes {
        hash ^= *byte as u64;
        hash = hash.wrapping_mul(0x1000_0000_01b3);
    }
    hash
}
