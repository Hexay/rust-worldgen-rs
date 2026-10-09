//! Cheap streamed "does this dump answer" probes over capture files.

use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

/// Whether `path` contains `needle` anywhere — the cheap "does this dump answer" probe.
///
/// Streamed rather than parsed because the dumps this is asked about are hundreds of MB each.
/// Absence still costs a full pass, which is the other reason [`candidates`](super::candidates) is
/// newest first — the dump that answers is normally the first one opened.
///
/// Reads as bytes, so `needle` should carry its JSON quotes and colon-free key form
/// (`"maxCountIdentifier"`) rather than a bare word that could match a value.
pub(crate) fn answers_with(path: &Path, needle: &str) -> bool {
    cached_scan(path, needle.as_bytes(), false)
}

/// Whether this capture can record the sign of a zero at all.
///
/// Captures predating `NegativeZeroConverter` cannot: Newtonsoft's `ToString("R")` dropped the
/// sign and every `-0f` came out as `0.0`. Scoring a `-0.0` the port really produced against a file
/// that could not have written one measures the converter, not the port.
///
/// A whole-token match, not a substring: `-0.04` is an ordinary negative number most
/// pre-converter captures contain, so a `contains("-0.0")` would call them all capable.
pub(crate) fn records_negative_zero(path: &Path) -> bool {
    cached_scan(path, b"-0.0", true)
}

/// [`scan`], memoised on `(path, needle, token)` for the same reason [`vintage`](super::vintage)
/// is: the files are committed captures and a resolution asks the same question of the same 662 MB
/// dump once per stage. Absence costs a full pass, so a repeated *no* is the expensive case.
fn cached_scan(path: &Path, needle: &[u8], token: bool) -> bool {
    type Key = (PathBuf, Vec<u8>, bool);
    static MEMO: OnceLock<Mutex<Vec<(Key, bool)>>> = OnceLock::new();
    let memo = MEMO.get_or_init(|| Mutex::new(Vec::new()));
    let key = (path.to_path_buf(), needle.to_vec(), token);
    if let Some(hit) = memo
        .lock()
        .ok()
        .and_then(|memo| memo.iter().find(|(k, _)| *k == key).map(|(_, found)| *found))
    {
        return hit;
    }
    let found = scan(path, needle, token);
    if let Ok(mut memo) = memo.lock() {
        memo.push((key, found));
    }
    found
}

/// Streaming search. `needle` must not be empty; `token` additionally rejects a hit followed by a
/// digit, which is how a serialised `-0.0` is told from the start of a `-0.04`.
fn scan(path: &Path, needle: &[u8], token: bool) -> bool {
    use std::io::Read;

    if needle.is_empty() {
        return true;
    }
    let Ok(mut file) = std::fs::File::open(path) else { return false };

    const CHUNK: usize = 4 << 20;
    // One byte beyond the needle so the lookahead never straddles a read either.
    let carry = needle.len();
    let mut window = vec![0u8; carry + CHUNK];
    let mut filled = 0;
    loop {
        let read = match file.read(&mut window[filled..]) {
            Ok(0) => return matches(&window[..filled], needle, token, true),
            Ok(read) => read,
            Err(_) => return false,
        };
        filled += read;
        if matches(&window[..filled], needle, token, false) {
            return true;
        }
        let keep = carry.min(filled);
        window.copy_within(filled - keep..filled, 0);
        filled = keep;
    }
}

/// First-byte skip search. `windows().any()` over 631 MB is one comparison per byte per needle byte;
/// this is one per byte until the first byte matches.
///
/// `at_eof` decides what a hit with nothing after it means: mid-file the lookahead byte is simply in
/// the next read and the carry will see it again, at the end there is no digit to worry about.
fn matches(haystack: &[u8], needle: &[u8], token: bool, at_eof: bool) -> bool {
    let Some((first, rest)) = needle.split_first() else { return true };
    let mut at = 0;
    while let Some(hit) = haystack[at..].iter().position(|byte| byte == first) {
        let start = at + hit;
        let Some(tail) = haystack.get(start + 1..start + 1 + rest.len()) else { return false };
        if tail == rest {
            if !token {
                return true;
            }
            match haystack.get(start + needle.len()) {
                Some(next) => {
                    if !next.is_ascii_digit() {
                        return true;
                    }
                }
                None => return at_eof,
            }
        }
        at = start + 1;
    }
    false
}
