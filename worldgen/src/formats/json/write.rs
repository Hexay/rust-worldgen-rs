//! Serialising a [`Value`] — for machine-read output lines (`--progress jsonl`, `search` hits).

use std::fmt::Write;

use super::Value;

/// `text` as a JSON string literal, quotes included.
pub fn quote(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

impl Value {
    /// One line, keys in `BTreeMap` order. A non-finite number is written `null`, which JSON
    /// cannot otherwise express.
    pub fn to_json(&self) -> String {
        let mut out = String::new();
        self.write_into(&mut out);
        out
    }

    fn write_into(&self, out: &mut String) {
        match self {
            Value::Null => out.push_str("null"),
            Value::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
            Value::Number(n) if n.is_finite() => {
                let _ = write!(out, "{n}");
            }
            Value::Number(_) => out.push_str("null"),
            Value::String(text) => out.push_str(&quote(text)),
            Value::Array(items) => {
                out.push('[');
                for (i, item) in items.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    item.write_into(out);
                }
                out.push(']');
            }
            Value::Object(map) => {
                out.push('{');
                for (i, (key, value)) in map.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    out.push_str(&quote(key));
                    out.push(':');
                    value.write_into(out);
                }
                out.push('}');
            }
        }
    }
}

/// `{key: value, ..}` from pairs — the shape every output line is built in.
pub fn object<K: Into<String>>(pairs: impl IntoIterator<Item = (K, Value)>) -> Value {
    Value::Object(pairs.into_iter().map(|(k, v)| (k.into(), v)).collect())
}

#[cfg(test)]
mod tests {
    use super::{object, quote};
    use crate::formats::json::{parse, Value};

    #[test]
    fn round_trips_through_the_parser() {
        let value = object([
            ("name", Value::String("PlaceMonuments \"Harbors\"\n\\".into())),
            ("index", Value::Number(3.0)),
            ("share", Value::Number(0.125)),
            ("list", Value::Array(vec![Value::Null, Value::Bool(true)])),
        ]);
        assert_eq!(parse(&value.to_json()).unwrap(), value);
        assert_eq!(quote("\u{1}"), "\"\\u0001\"");
        assert_eq!(Value::Number(12345.0).to_json(), "12345");
    }
}
