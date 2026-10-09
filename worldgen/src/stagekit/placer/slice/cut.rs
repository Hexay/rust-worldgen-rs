//! Cutting the wanted records out of a dump's raw text without parsing it.

/// A JSON array of the top-level records of `text` whose own span contains `needle`, minified.
///
/// A brace walk rather than a parse: the dump that carries the monument folders' rules is 1.09 GB
/// and building a `Value` for the whole of it costs about 5 GB of resident memory, where the two
/// folders wanted out of it are ~30 KB. Escapes are skipped inside strings so a `\"` or a Windows
/// path separator cannot desynchronise the depth counter.
///
/// The kept records have their layout whitespace dropped. The dumps are pretty-printed at two
/// spaces per level and a decor folder is genuinely large — `decor/coastal_rocks_large` is 50 MB of
/// anchors and filters — so writing them back verbatim would put a second copy of most of
/// `decor.json` in `%TEMP%`. Only whitespace *outside* strings goes, which no JSON value depends on.
pub(crate) fn records_containing(text: &str, needle: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = String::from("[");
    let mut first = true;
    let mut depth = 0usize;
    let mut start = 0usize;
    let mut in_string = false;
    let mut escaped = false;

    for (at, byte) in bytes.iter().enumerate() {
        if in_string {
            if escaped {
                escaped = false;
            } else if *byte == b'\\' {
                escaped = true;
            } else if *byte == b'"' {
                in_string = false;
            }
            continue;
        }
        match byte {
            b'"' => in_string = true,
            b'{' | b'[' => {
                if depth == 1 && *byte == b'{' {
                    start = at;
                }
                depth += 1;
            }
            b'}' | b']' => {
                depth -= 1;
                if depth == 1 && *byte == b'}' {
                    let record = &text[start..=at];
                    if record.contains(needle) {
                        if !first {
                            out.push(',');
                        }
                        push_minified(&mut out, record);
                        first = false;
                    }
                }
            }
            _ => {}
        }
    }
    out.push(']');
    out
}

/// Appends `record` with its layout whitespace removed. Whitespace inside a string literal is part
/// of the value and is kept; a `\"` cannot end a string.
fn push_minified(out: &mut String, record: &str) {
    let mut in_string = false;
    let mut escaped = false;
    for c in record.chars() {
        if in_string {
            if escaped {
                escaped = false;
            } else if c == '\\' {
                escaped = true;
            } else if c == '"' {
                in_string = false;
            }
        } else if c == '"' {
            in_string = true;
        } else if c.is_ascii_whitespace() {
            continue;
        }
        out.push(c);
    }
}
