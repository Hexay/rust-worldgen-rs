use super::parser::{skip_space, skip_string, skip_value};

/// `text` with every `skip` key's value rewritten to `0`, and nothing else touched.
///
/// [`parse_skipping`](super::parse_skipping) avoids *building* the noise but still has to walk past it, so a reader that
/// asks the same file many questions walks all of it every time. Deflating once turns the document
/// itself into the few MB it describes (about 1% of `monuments.json`), which is worth doing wherever
/// the text is then cached.
///
/// The key is kept and only its value replaced, so the record's key *set* is unchanged and a reader
/// that tests for the key's presence still sees what the dump wrote. Downstream
/// [`parse_skipping`](super::parse_skipping) with the same list removes it either way, so no caller can tell.
///
/// Compares the key's raw bytes, so a name spelled with a `\u` escape does not match — true of
/// [`parse_object`](super::parser::parse_object) as well in reverse, and no key in these dumps is escaped.
#[cfg(test)]
pub(crate) fn deflate(text: &str, skip: &[&str]) -> String {
    // The output is the input minus whole values, so every byte kept was a byte of valid UTF-8.
    String::from_utf8(deflate_bytes(text.as_bytes(), skip)).unwrap_or_else(|_| text.to_string())
}

fn deflate_bytes(bytes: &[u8], skip: &[&str]) -> Vec<u8> {
    if skip.is_empty() {
        return bytes.to_vec();
    }
    let mut out = Vec::new();
    let (mut at, mut copied) = (0usize, 0usize);
    while at < bytes.len() {
        if bytes[at] != b'"' {
            at += 1;
            continue;
        }
        let start = at;
        if skip_string(bytes, &mut at).is_err() {
            break;
        }
        let mut probe = at;
        skip_space(bytes, &mut probe);
        let key = &bytes[start + 1..at - 1];
        if bytes.get(probe) != Some(&b':') || !skip.iter().any(|name| name.as_bytes() == key) {
            continue;
        }
        let mut after = probe + 1;
        if skip_value(bytes, &mut after).is_err() {
            break;
        }
        out.extend_from_slice(&bytes[copied..at]);
        out.extend_from_slice(b":0");
        copied = after;
        at = after;
    }
    out.extend_from_slice(&bytes[copied..]);
    out
}

/// [`deflate`] of a file, memoised on the path and skip list — the shared form for dumps that
/// several stages read whole.
///
/// Sound for the same reason every other memo in the port is: `traces/` holds committed captures and
/// nothing here writes to it. Held for the process because deflating is what makes holding it cheap
/// — `dungeonrules.json` is 662 MB on disk and a few MB after this, so the cache costs less than the
/// second read it removes.
///
/// `skip` is part of the key and must be: keyed on the path alone, a caller asking for a narrower
/// deflation than an earlier one would be handed the earlier one and silently read a key as absent
/// that the file does carry. Every caller passes [`DUMP_NOISE`](super::DUMP_NOISE) today, so this costs nothing and
/// closes the trap before someone does not.
pub(crate) fn deflated_file(path: &std::path::Path, skip: &[&str]) -> Result<std::sync::Arc<str>, String> {
    use std::sync::{Arc, Mutex, OnceLock};
    type Key = (std::path::PathBuf, Vec<String>);
    static MEMO: OnceLock<Mutex<Vec<(Key, Arc<str>)>>> = OnceLock::new();
    let memo = MEMO.get_or_init(|| Mutex::new(Vec::new()));
    let key: Key = (path.to_path_buf(), skip.iter().map(|name| name.to_string()).collect());
    if let Some(hit) = memo
        .lock()
        .ok()
        .and_then(|memo| memo.iter().find(|(seen, _)| *seen == key).map(|(_, t)| Arc::clone(t)))
    {
        return Ok(hit);
    }
    let text: Arc<str> = match sidecar_read(path, skip, "txt") {
        Some(cached) => cached.into(),
        None => {
            let text = deflate_stream(path, skip)?;
            sidecar_write(path, skip, "txt", &text);
            text.into()
        }
    };
    if let Ok(mut memo) = memo.lock() {
        memo.push((key, Arc::clone(&text)));
    }
    Ok(text)
}

/// The stamp a cache entry has to match its source on: length and modification time.
///
/// **Not a content hash.** Hashing `monuments.json` means reading its 1.09 GB, which is the cost the
/// cache exists to remove. Length-and-mtime is sound *here* because `traces/` holds committed
/// captures that nothing in the port writes — the same assumption the in-process memo above already
/// rests on. Set `MAPX_NO_DEFLATE_CACHE=1` while hand-editing a dump — see [`set_disk_cache`].
fn source_stamp(path: &std::path::Path) -> Option<String> {
    let meta = std::fs::metadata(path).ok()?;
    let modified = meta.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?;
    Some(format!("mapx-deflate1 {} {} {}", meta.len(), modified.as_secs(), modified.subsec_nanos()))
}

static DISK_CACHE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);

/// Whether [`deflated_file`] reads and writes its on-disk cache. Process-wide; see `pipeline::install_process_sinks`.
pub(crate) fn set_disk_cache(enabled: bool) {
    DISK_CACHE.store(enabled, std::sync::atomic::Ordering::Relaxed);
}

/// `<temp>/mapx-deflate/<fnv of path and skip list>.<ext>` — `txt` for the deflated text, other
/// extensions for things derived from it.
///
/// Keyed on the skip list as well as the path, for the reason the in-process memo is: a narrower
/// deflation handed to a caller expecting a wider one reads a present key as absent.
fn cache_path(path: &std::path::Path, skip: &[&str], ext: &str) -> Option<std::path::PathBuf> {
    if !DISK_CACHE.load(std::sync::atomic::Ordering::Relaxed) {
        return None;
    }
    let mut hash = 14695981039346656037u64;
    let mut eat = |bytes: &[u8]| {
        for byte in bytes {
            hash ^= u64::from(*byte);
            hash = hash.wrapping_mul(1099511628211);
        }
    };
    eat(path.to_string_lossy().as_bytes());
    for name in skip {
        eat(b"\0");
        eat(name.as_bytes());
    }
    Some(std::env::temp_dir().join("mapx-deflate").join(format!("{hash:016x}.{ext}")))
}

/// A disk-cached artefact of `path`'s deflation, if its stamp still matches the source.
pub(crate) fn sidecar_read(path: &std::path::Path, skip: &[&str], ext: &str) -> Option<String> {
    let stamp = source_stamp(path)?;
    let mut text = std::fs::read_to_string(cache_path(path, skip, ext)?).ok()?;
    let header_end = text.find('\n')?;
    if text[..header_end] != stamp {
        return None;
    }
    text.drain(..=header_end);
    Some(text)
}

/// Best-effort: a failure here costs the next process a deflation and nothing else, so every error
/// is dropped rather than surfaced. Written to a unique temporary and renamed, so a reader can
/// never observe a half-written entry and two racing writers cannot interleave.
pub(crate) fn sidecar_write(path: &std::path::Path, skip: &[&str], ext: &str, text: &str) {
    let (Some(stamp), Some(target)) = (source_stamp(path), cache_path(path, skip, ext)) else {
        return;
    };
    let Some(dir) = target.parent() else { return };
    if std::fs::create_dir_all(dir).is_err() {
        return;
    }
    let temp = target.with_extension(format!("{}.tmp", std::process::id()));
    if std::fs::write(&temp, format!("{stamp}\n{text}")).is_err() {
        return;
    }
    // Windows `rename` fails onto an existing path; losing that race is fine — the winner's entry
    // carries the same stamp and the same bytes.
    if std::fs::rename(&temp, &target).is_err() {
        let _ = std::fs::remove_file(&temp);
    }
}

/// [`deflate`] applied one top-level record at a time, so the file is never resident whole.
///
/// This is what makes deflating pay for itself twice. Reading `monuments.json` and deflating it
/// afterwards still puts the whole file in the process for as long as the read takes, and that is
/// the run's peak. Splitting on brace depth bounds the transient at one record plus the read
/// buffer, and the split is the same scan
/// [`crate::stagekit::monument::rules`] already trusts to find record boundaries.
///
/// Works in bytes, not `str`, so a chunk boundary can never land mid-codepoint. Everything outside a
/// record — the enclosing `[`, the commas, the layout — passes through untouched, so a file that is
/// one object rather than an array of them is simply a single record.
///
/// The scan only looks for the four bytes that can move its state and jumps between them, because a
/// `match` per byte over a GB-scale dump costs more than the whole-file read it replaces.
fn deflate_stream(path: &std::path::Path, skip: &[&str]) -> Result<String, String> {
    use std::io::Read;
    /// Deflate and release once this much is buffered — with a record boundary to cut at, which is
    /// what keeps a skipped value from straddling two calls to [`deflate_bytes`].
    const FLUSH: usize = 16 << 20;

    let fail = |e: std::io::Error| format!("{}: {e}", path.display());
    let mut file = std::fs::File::open(path).map_err(fail)?;
    let mut out: Vec<u8> = Vec::new();
    let mut pending: Vec<u8> = Vec::new();
    let mut chunk = vec![0u8; 4 << 20];
    let (mut depth, mut in_string) = (0usize, false);
    // How far the scan has got, and the last index that sat at top-level between records.
    let (mut scanned, mut cut) = (0usize, 0usize);

    loop {
        let read = file.read(&mut chunk).map_err(fail)?;
        if read == 0 {
            break;
        }
        pending.extend_from_slice(&chunk[..read]);
        while scanned < pending.len() {
            let rest = &pending[scanned..];
            if in_string {
                let Some(at) = rest.iter().position(|b| matches!(b, b'"' | b'\\')) else {
                    scanned = pending.len();
                    break;
                };
                // Past the backslash *and* the byte it escapes. Landing beyond the buffer is fine:
                // `scanned` indexes `pending`, which only grows, so the next read resumes there.
                scanned += at + if rest[at] == b'\\' { 2 } else { 1 };
                in_string = rest[at] == b'\\';
                continue;
            }
            let Some(at) = rest.iter().position(|b| matches!(b, b'"' | b'{' | b'}')) else {
                scanned = pending.len();
                break;
            };
            scanned += at;
            match rest[at] {
                b'"' => in_string = true,
                b'{' => depth += 1,
                _ => {
                    depth = depth.saturating_sub(1);
                    if depth == 0 {
                        cut = scanned + 1;
                    }
                }
            }
            scanned += 1;
        }
        if cut > 0 && pending.len() >= FLUSH {
            out.extend_from_slice(&deflate_bytes(&pending[..cut], skip));
            pending.drain(..cut);
            scanned = scanned.saturating_sub(cut);
            cut = 0;
        }
    }
    // A truncated final record is passed through rather than dropped, so a torn file fails in the
    // parser with its own message instead of silently losing its tail here.
    out.extend_from_slice(&deflate_bytes(&pending, skip));
    String::from_utf8(out).map_err(|_| format!("{}: not UTF-8", path.display()))
}
