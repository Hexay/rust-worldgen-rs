//! The two fields a lookup selects on, pulled off each record's head without parsing it.
//!
//! `monuments.json` records are ~300 KB each because the dump re-serialises
//! `PrefabAttribute.Library` under every one of them, and both keys a caller selects on sit in the
//! first few hundred bytes. Reading just those turns a folder lookup from a whole-file substring
//! search into a `Vec` scan over a few thousand short strings.
//!
//! # Depth, not `contains`
//!
//! A record's serialised attribute table has `"name"` and `"folder"` keys of its own, so a textual
//! search finds the wrong one as often as the right one — that is why [`super::scan`] re-checks the
//! name after parsing, and why this scan tracks brace depth and reads only keys at depth 1. The
//! re-check stays: this index selects *candidates*, and a record whose head this cannot read is
//! reported as unknown so the caller parses it rather than skipping it. Being conservative is the
//! whole safety argument — a missed candidate would silently change which prefabs a stage sees.

/// What a record's head says it is. `None` means the scan could not find the key, which a caller
/// must treat as "might match", never as "does not match".
#[derive(Default)]
pub(crate) struct Head {
    pub(crate) folder: Option<String>,
    pub(crate) name: Option<String>,
}

impl Head {
    /// Whether this record could be in `wanted`, a normalised folder tail. Unknown heads say yes.
    pub(crate) fn may_be_in(&self, wanted: &str) -> bool {
        match &self.folder {
            Some(folder) => folder.trim_matches('/').ends_with(wanted),
            None => true,
        }
    }

    /// Whether this record could be one of `names`. Unknown heads say yes.
    pub(crate) fn may_be_named(&self, names: &[String]) -> bool {
        match &self.name {
            Some(name) => names.iter().any(|wanted| wanted == name),
            None => true,
        }
    }
}

/// `folder` and `name` from one top-level object, stopping as soon as both are found.
///
/// The early stop is most of the win: both keys are in the record's first few hundred bytes and the
/// attribute library that follows is three orders of magnitude larger.
pub(crate) fn head(slice: &str) -> Head {
    let bytes = slice.as_bytes();
    let mut head = Head::default();
    let (mut depth, mut at) = (0usize, 0usize);
    let mut pending: Option<&'static str> = None;

    while at < bytes.len() {
        match bytes[at] {
            b'{' | b'[' => {
                depth += 1;
                at += 1;
            }
            b'}' | b']' => {
                depth = depth.saturating_sub(1);
                at += 1;
            }
            b'"' => {
                let Some((text, next)) = string_at(slice, at) else { break };
                match pending.take() {
                    // The value of a key we wanted. `folder` is normalised here rather than at the
                    // call site so the stored form matches what `Value::string` would have yielded
                    // after the caller's own `replace`/`to_lowercase`.
                    Some("folder") => head.folder = Some(text.replace('\\', "/").to_lowercase()),
                    Some("name") => head.name = Some(text.to_string()),
                    _ if depth == 1 && text == "folder" => pending = Some("folder"),
                    _ if depth == 1 && text == "name" => pending = Some("name"),
                    _ => {}
                }
                if head.folder.is_some() && head.name.is_some() {
                    break;
                }
                at = next;
            }
            _ => at += 1,
        }
    }
    head
}

/// Where each top-level record sits in the deflated text, and what its head says.
pub(crate) struct Layout {
    pub(crate) ranges: Vec<(usize, usize)>,
    pub(crate) heads: Vec<Head>,
}

const LAYOUT_FORMAT: &str = "layout1";

/// One line per record, `start\tend\t±folder\t±name`, `-` for unknown. `None` when a field holds a
/// tab or newline, which the format cannot carry — the caller then just skips the sidecar.
pub(crate) fn encode(layout: &Layout) -> Option<String> {
    let field = |value: &Option<String>| match value {
        Some(text) if text.contains(['\t', '\n']) => None,
        Some(text) => Some(format!("+{text}")),
        None => Some("-".to_string()),
    };
    let mut out = format!("{LAYOUT_FORMAT}\n");
    for ((start, end), head) in layout.ranges.iter().zip(&layout.heads) {
        out.push_str(&format!("{start}\t{end}\t{}\t{}\n", field(&head.folder)?, field(&head.name)?));
    }
    Some(out)
}

/// [`encode`]'s inverse; `None` on anything it would not have written.
pub(crate) fn decode(text: &str) -> Option<Layout> {
    let mut lines = text.split_terminator('\n');
    if lines.next()? != LAYOUT_FORMAT {
        return None;
    }
    let field = |raw: &str| match raw.strip_prefix('+') {
        Some(text) => Some(Some(text.to_string())),
        None if raw == "-" => Some(None),
        None => None,
    };
    let mut layout = Layout { ranges: Vec::new(), heads: Vec::new() };
    for line in lines {
        let mut parts = line.splitn(4, '\t');
        let start = parts.next()?.parse().ok()?;
        let end = parts.next()?.parse().ok()?;
        layout.ranges.push((start, end));
        layout.heads.push(Head { folder: field(parts.next()?)?, name: field(parts.next()?)? });
    }
    Some(layout)
}

/// The unescaped contents of the JSON string starting at `at`, and the offset just past it.
///
/// `None` on an unterminated string, which ends the scan rather than guessing — a truncated dump
/// should read as "cannot tell", and [`Head`]'s unknown fields already mean the caller will parse.
fn string_at(text: &str, at: usize) -> Option<(String, usize)> {
    let bytes = text.as_bytes();
    let mut out = String::new();
    let mut i = at + 1;
    while i < bytes.len() {
        match bytes[i] {
            b'"' => return Some((out, i + 1)),
            b'\\' => {
                let escaped = *bytes.get(i + 1)?;
                out.push(match escaped {
                    b'n' => '\n',
                    b't' => '\t',
                    b'r' => '\r',
                    b'b' => '\u{8}',
                    b'f' => '\u{c}',
                    // `\uXXXX` is left as-is: neither key ever carries one, and decoding it here
                    // would duplicate the parser this module exists to avoid calling.
                    other => other as char,
                });
                i += 2;
            }
            byte => {
                // Multi-byte UTF-8 is copied through by taking the char at this index rather than
                // the byte, so a non-ASCII folder name cannot split mid-sequence.
                let ch = text[i..].chars().next()?;
                out.push(if byte < 0x80 { byte as char } else { ch });
                i += ch.len_utf8();
            }
        }
    }
    None
}

#[cfg(test)]
mod tests;
