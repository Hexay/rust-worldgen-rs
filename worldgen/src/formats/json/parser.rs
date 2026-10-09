use std::collections::BTreeMap;

use super::Value;

/// Advances past a string starting at its opening quote, without building it —
/// [`parse_string`] allocates, and [`deflate`](super::deflate) walks millions of strings it will never keep.
pub(super) fn skip_string(bytes: &[u8], at: &mut usize) -> Result<(), String> {
    *at += 1;
    let mut escaped = false;
    while let Some(byte) = bytes.get(*at) {
        *at += 1;
        match byte {
            _ if escaped => escaped = false,
            b'\\' => escaped = true,
            b'"' => return Ok(()),
            _ => {}
        }
    }
    Err("unterminated string".into())
}

/// [`parse`](super::parse), but the value of any key in `skip` is stepped over instead of built, at every depth.
///
/// For dumps that carry a large field nobody reads: every one of a `monuments.json` record's
/// `terrainAnchors` re-serialises a `prefabAttribute` blob holding the whole prefab id map, of which
/// the port reads nothing. `probe`'s own `AssetRuleSweep.cs` already drops the same key before
/// writing, so this is the reader catching up with what the writer decided.
///
/// A skipped key is **absent**, not null: `get` returns `None`, which is what a dump that never
/// wrote the field would give, so no caller can tell the two apart and none has to.
pub(crate) fn parse_skipping(text: &str, skip: &[&str]) -> Result<Value, String> {
    let bytes = text.as_bytes();
    let mut at = 0usize;
    let value = parse_value(bytes, &mut at, skip)?;
    skip_space(bytes, &mut at);
    if at != bytes.len() {
        return Err(format!("trailing input at byte {at}"));
    }
    Ok(value)
}

fn parse_value(bytes: &[u8], at: &mut usize, skip: &[&str]) -> Result<Value, String> {
    skip_space(bytes, at);
    match bytes.get(*at) {
        None => Err("unexpected end of input".into()),
        Some(b'{') => parse_object(bytes, at, skip),
        Some(b'[') => parse_array(bytes, at, skip),
        Some(b'"') => Ok(Value::String(parse_string(bytes, at)?)),
        Some(b't') => literal(bytes, at, "true", Value::Bool(true)),
        Some(b'f') => literal(bytes, at, "false", Value::Bool(false)),
        Some(b'n') => literal(bytes, at, "null", Value::Null),
        Some(_) => parse_number(bytes, at),
    }
}

fn parse_object(bytes: &[u8], at: &mut usize, skip: &[&str]) -> Result<Value, String> {
    *at += 1;
    let mut map = BTreeMap::new();
    skip_space(bytes, at);
    if bytes.get(*at) == Some(&b'}') {
        *at += 1;
        return Ok(Value::Object(map));
    }
    loop {
        skip_space(bytes, at);
        let key = parse_string(bytes, at)?;
        skip_space(bytes, at);
        expect(bytes, at, b':')?;
        if skip.contains(&key.as_str()) {
            skip_value(bytes, at)?;
        } else {
            map.insert(key, parse_value(bytes, at, skip)?);
        }
        skip_space(bytes, at);
        match bytes.get(*at) {
            Some(b',') => *at += 1,
            Some(b'}') => {
                *at += 1;
                return Ok(Value::Object(map));
            }
            _ => return Err(format!("expected , or }} at byte {at}")),
        }
    }
}

/// Steps over one value without building it — balanced braces and brackets, with string and escape
/// state so a delimiter inside a string cannot move the depth.
pub(super) fn skip_value(bytes: &[u8], at: &mut usize) -> Result<(), String> {
    skip_space(bytes, at);
    let mut depth = 0usize;
    let (mut in_string, mut escaped) = (false, false);
    while let Some(byte) = bytes.get(*at) {
        *at += 1;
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
            b'"' if depth == 0 => {
                // A bare string value: its closing quote ends the whole value.
                while let Some(byte) = bytes.get(*at) {
                    *at += 1;
                    match byte {
                        _ if escaped => escaped = false,
                        b'\\' => escaped = true,
                        b'"' => return Ok(()),
                        _ => {}
                    }
                }
                return Err("unterminated string".into());
            }
            b'"' => in_string = true,
            b'{' | b'[' => depth += 1,
            // A scalar — number, true, false, null — ends at the first delimiter, which the caller
            // still has to see, so step back onto it. Ordered BEFORE the closing-delimiter arm:
            // reversed, a `}` ending the enclosing object would decrement past zero.
            b',' | b'}' | b']' if depth == 0 => {
                *at -= 1;
                return Ok(());
            }
            b'}' | b']' => {
                depth -= 1;
                if depth == 0 {
                    return Ok(());
                }
            }
            _ => {}
        }
    }
    Err("unexpected end of input".into())
}

fn parse_array(bytes: &[u8], at: &mut usize, skip: &[&str]) -> Result<Value, String> {
    *at += 1;
    let mut items = Vec::new();
    skip_space(bytes, at);
    if bytes.get(*at) == Some(&b']') {
        *at += 1;
        return Ok(Value::Array(items));
    }
    loop {
        items.push(parse_value(bytes, at, skip)?);
        skip_space(bytes, at);
        match bytes.get(*at) {
            Some(b',') => *at += 1,
            Some(b']') => {
                *at += 1;
                return Ok(Value::Array(items));
            }
            _ => return Err(format!("expected , or ] at byte {at}")),
        }
    }
}

fn parse_string(bytes: &[u8], at: &mut usize) -> Result<String, String> {
    expect(bytes, at, b'"')?;
    let mut out = String::new();
    loop {
        match bytes.get(*at) {
            None => return Err("unterminated string".into()),
            Some(b'"') => {
                *at += 1;
                return Ok(out);
            }
            Some(b'\\') => {
                *at += 1;
                let escape = *bytes.get(*at).ok_or("unterminated escape")?;
                *at += 1;
                match escape {
                    b'n' => out.push('\n'),
                    b't' => out.push('\t'),
                    b'r' => out.push('\r'),
                    b'b' => out.push('\u{8}'),
                    b'f' => out.push('\u{c}'),
                    b'u' => {
                        let hex = bytes.get(*at..*at + 4).ok_or("short \\u escape")?;
                        let code = u32::from_str_radix(std::str::from_utf8(hex).map_err(|e| e.to_string())?, 16)
                            .map_err(|e| e.to_string())?;
                        *at += 4;
                        out.push(char::from_u32(code).unwrap_or('\u{fffd}'));
                    }
                    other => out.push(other as char),
                }
            }
            Some(_) => {
                // Copy the whole run up to the next quote or escape in one go. Decoding character
                // by character off `&bytes[*at..]` revalidates the rest of the file every time,
                // which is quadratic.
                let start = *at;
                while matches!(bytes.get(*at), Some(c) if *c != b'"' && *c != b'\\') {
                    *at += 1;
                }
                out.push_str(std::str::from_utf8(&bytes[start..*at]).map_err(|e| e.to_string())?);
            }
        }
    }
}

fn parse_number(bytes: &[u8], at: &mut usize) -> Result<Value, String> {
    let start = *at;
    while matches!(bytes.get(*at), Some(c) if matches!(c, b'-' | b'+' | b'.' | b'e' | b'E' | b'0'..=b'9')) {
        *at += 1;
    }
    std::str::from_utf8(&bytes[start..*at])
        .map_err(|e| e.to_string())?
        .parse::<f64>()
        .map(Value::Number)
        .map_err(|e| format!("bad number at byte {start}: {e}"))
}

fn literal(bytes: &[u8], at: &mut usize, word: &str, value: Value) -> Result<Value, String> {
    if bytes[*at..].starts_with(word.as_bytes()) {
        *at += word.len();
        return Ok(value);
    }
    Err(format!("expected {word} at byte {at}"))
}

fn expect(bytes: &[u8], at: &mut usize, byte: u8) -> Result<(), String> {
    if bytes.get(*at) == Some(&byte) {
        *at += 1;
        return Ok(());
    }
    Err(format!("expected {} at byte {at}", byte as char))
}

pub(super) fn skip_space(bytes: &[u8], at: &mut usize) {
    while matches!(bytes.get(*at), Some(b' ' | b'\t' | b'\n' | b'\r')) {
        *at += 1;
    }
}
