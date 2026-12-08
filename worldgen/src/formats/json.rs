//! A minimal JSON value tree.
//!
//! `path::dump` scans its manifest with string searches, which is fine for a flat file with three
//! known keys. `monuments.json` is 1.9 MB of nested objects and arrays whose shape varies per
//! prefab, and scanning that positionally is how you silently read the wrong field. The crate has
//! no dependencies by design, so this is the smallest thing that parses it correctly.

use std::collections::BTreeMap;

mod deflate;
mod parser;
pub(crate) mod raw_bits;
mod write;
pub use write::{object, quote};

#[cfg(test)]
pub(crate) use deflate::deflate;
pub(crate) use deflate::{deflated_file, set_disk_cache};
pub(crate) use deflate::{sidecar_read, sidecar_write};
pub(crate) use parser::parse_skipping;

#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Null,
    Bool(bool),
    Number(f64),
    String(String),
    Array(Vec<Value>),
    Object(BTreeMap<String, Value>),
}

impl Value {
    pub fn get(&self, key: &str) -> Option<&Value> {
        match self {
            Value::Object(map) => map.get(key),
            _ => None,
        }
    }

    /// Follows a dotted path — `monumentInfo.Bounds.size` — returning `None` at the first miss.
    pub fn path(&self, dotted: &str) -> Option<&Value> {
        dotted.split('.').try_fold(self, |value, key| value.get(key))
    }

    pub fn array(&self) -> &[Value] {
        match self {
            Value::Array(items) => items,
            _ => &[],
        }
    }

    /// Removes `key` and hands back its value, for a reader that *keeps* one of a dump's arrays.
    ///
    /// The alternative is `get(key).array().to_vec()`, which deep-copies a subtree out of a tree
    /// the reader is about to drop, at nearly the cost of the parse itself. Only worth reaching for where the array is retained; for a
    /// handful of scalars, `get` is clearer and copies nothing.
    pub(crate) fn take(&mut self, key: &str) -> Option<Value> {
        match self {
            Value::Object(map) => map.remove(key),
            _ => None,
        }
    }

    /// The array's items by value, or empty for any other shape. Pairs with [`Self::take`].
    pub(crate) fn into_array(self) -> Vec<Value> {
        match self {
            Value::Array(items) => items,
            _ => Vec::new(),
        }
    }

    pub fn string(&self) -> Option<&str> {
        match self {
            Value::String(text) => Some(text),
            _ => None,
        }
    }

    /// Numbers only. The probe writes enums as strings, so a caller wanting one of those has to
    /// ask for a string and map it — silently coercing here would hide that.
    pub(crate) fn number(&self) -> Option<f64> {
        match self {
            Value::Number(n) => Some(*n),
            _ => None,
        }
    }

    pub(crate) fn f32(&self) -> Option<f32> {
        self.number().map(|n| n as f32)
    }

    /// A JSON `true`/`false`. **Not** reachable through [`Self::i64`], which matches `Number` only —
    /// reading a bool with it yields `None`, and a caller that then defaults silently inverts the
    /// flag.
    pub(crate) fn bool(&self) -> Option<bool> {
        match self {
            Value::Bool(b) => Some(*b),
            _ => None,
        }
    }

    pub fn i64(&self) -> Option<i64> {
        self.number().map(|n| n as i64)
    }

    /// `[x, y, z]` or `{"x":..,"y":..,"z":..}` — the probe writes both spellings.
    pub fn vec3(&self) -> Option<[f32; 3]> {
        if let Value::Array(items) = self {
            if items.len() >= 3 {
                return Some([items[0].f32()?, items[1].f32()?, items[2].f32()?]);
            }
            return None;
        }
        Some([self.get("x")?.f32()?, self.get("y")?.f32()?, self.get("z")?.f32()?])
    }
}

/// The key every probe dump re-serialises under every nested component and nothing in the port
/// reads: `PrefabAttribute`'s serialised form, which carries the whole prefab id map.
///
/// It is the bulk of three separate dumps — ~99% of a `monuments.json` record (one per
/// `terrainAnchor`) and of a `dungeonrules.json` one (one per `terrainModifier`). `probe`'s own
/// `AssetRuleSweep.cs` drops the same key before writing; these are the readers of the dumps that
/// were written before it did.
///
/// Named here rather than at each call site so there is one place to add a key and one place that
/// says why. Pass it to [`parse_skipping`].
pub(crate) const DUMP_NOISE: &[&str] = &["prefabAttribute"];

pub fn parse(text: &str) -> Result<Value, String> {
    parse_skipping(text, &[])
}

#[cfg(test)]
mod tests;
