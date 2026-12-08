//! Prefab id -> asset path, for every record a placement dump has been read for in this process.
//!
//! A `.map` and the walk carry prefab ids only, and an id is a table entry, not a hash of the path,
//! so nothing can name a placed prefab without the dump that loaded it. [`super::monument::one`]
//! notes each record it parses; a reader asking after a stage has run gets every prefab that stage
//! could have placed. Lookup only — nothing here feeds generation.

use std::collections::HashMap;
use std::sync::{Mutex, PoisonError};

static NAMES: Mutex<Option<HashMap<u32, String>>> = Mutex::new(None);

pub(crate) fn note(id: u32, name: &str) {
    let mut names = NAMES.lock().unwrap_or_else(PoisonError::into_inner);
    let names = names.get_or_insert_with(HashMap::new);
    names.entry(id).or_insert_with(|| name.to_string());
}

/// The lowercased asset path, if a dump naming `id` has been read.
pub fn lookup(id: u32) -> Option<String> {
    let names = NAMES.lock().unwrap_or_else(PoisonError::into_inner);
    names.as_ref()?.get(&id).map(|name| name.to_lowercase())
}
