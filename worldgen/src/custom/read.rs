//! Typed reads off a [`Value`], each error naming its JSON pointer. An object's members are checked
//! against the schema's list up front, as `additionalProperties: false` demands; `null` and absent
//! read alike, because the contract says a null field keeps vanilla.

use std::collections::BTreeMap;

use crate::formats::json::Value;

pub(super) type Parsed<T> = Result<T, String>;

pub(super) struct Obj<'a> {
    map: &'a BTreeMap<String, Value>,
    at: String,
}

/// `at` + `/key`, escaped per RFC 6901.
pub(super) fn pointer(at: &str, key: &str) -> String {
    format!("{at}/{}", key.replace('~', "~0").replace('/', "~1"))
}

pub(super) fn invalid(at: &str, what: &str) -> String {
    format!("{} {what}", if at.is_empty() { "/" } else { at })
}

impl<'a> Obj<'a> {
    pub(super) fn new(value: &'a Value, at: &str, members: &[&str]) -> Parsed<Obj<'a>> {
        let Value::Object(map) = value else { return Err(invalid(at, "must be an object")) };
        if let Some(unknown) = map.keys().find(|key| !members.contains(&key.as_str())) {
            return Err(invalid(&pointer(at, unknown), "is not a CustomMapSettings member"));
        }
        Ok(Obj { map, at: at.to_string() })
    }

    pub(super) fn at(&self, key: &str) -> String {
        pointer(&self.at, key)
    }

    fn get(&self, key: &str) -> Option<&'a Value> {
        self.map.get(key).filter(|value| !matches!(value, Value::Null))
    }

    pub(super) fn bool(&self, key: &str) -> Parsed<Option<bool>> {
        self.get(key).map(|v| v.bool().ok_or_else(|| invalid(&self.at(key), "must be true or false"))).transpose()
    }

    /// An absent or `null` flag reads as `false`, which is every flag's vanilla.
    pub(super) fn flag(&self, key: &str) -> Parsed<bool> {
        Ok(self.bool(key)?.unwrap_or(false))
    }

    pub(super) fn number(&self, key: &str, min: f64, max: f64) -> Parsed<Option<f64>> {
        let Some(value) = self.get(key) else { return Ok(None) };
        match value.number() {
            Some(n) if (min..=max).contains(&n) => Ok(Some(n)),
            Some(_) => Err(invalid(&self.at(key), &format!("must be between {min} and {max}"))),
            None => Err(invalid(&self.at(key), "must be a number")),
        }
    }

    pub(super) fn int(&self, key: &str, min: i32, max: i32) -> Parsed<Option<i32>> {
        let Some(n) = self.number(key, min as f64, max as f64)? else { return Ok(None) };
        if n.fract() != 0.0 {
            return Err(invalid(&self.at(key), "must be an integer"));
        }
        Ok(Some(n as i32))
    }

    pub(super) fn string(&self, key: &str) -> Parsed<Option<String>> {
        self.get(key)
            .map(|v| v.string().map(str::to_string).ok_or_else(|| invalid(&self.at(key), "must be a string")))
            .transpose()
    }

    pub(super) fn required_string(&self, key: &str) -> Parsed<String> {
        self.string(key)?.ok_or_else(|| invalid(&self.at(key), "is required"))
    }

    pub(super) fn choice(&self, key: &str, options: &[&str]) -> Parsed<Option<String>> {
        let Some(text) = self.string(key)? else { return Ok(None) };
        if !options.contains(&text.as_str()) {
            return Err(invalid(&self.at(key), &format!("must be one of {}", options.join(", "))));
        }
        Ok(Some(text))
    }

    /// Any non-null JSON, kept as given — for members this slice only has to detect.
    pub(super) fn raw(&self, key: &str) -> Option<&'a Value> {
        self.get(key)
    }

    pub(super) fn object<T>(&self, key: &str, parse: impl Fn(&Value, &str) -> Parsed<T>) -> Parsed<Option<T>> {
        self.get(key).map(|v| parse(v, &self.at(key))).transpose()
    }

    pub(super) fn array<T>(&self, key: &str, parse: impl Fn(&Value, &str) -> Parsed<T>) -> Parsed<Vec<T>> {
        match self.get(key) {
            None => Ok(Vec::new()),
            Some(Value::Array(items)) => {
                items.iter().enumerate().map(|(i, item)| parse(item, &pointer(&self.at(key), &i.to_string()))).collect()
            }
            Some(_) => Err(invalid(&self.at(key), "must be an array")),
        }
    }
}
