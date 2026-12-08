//! Prefab id → path and footprint. A `.map` carries ids only, and an id is a table entry rather than
//! a hash (see `prefab::names`), so every op that matches by name needs this table supplied.

use std::collections::HashMap;
use std::path::Path;

use crate::formats::json::{self, Value};

#[derive(Clone, Debug)]
pub struct Entry {
    /// Lowercase asset path.
    pub path: String,
    /// `MonumentInfo.Bounds` in prefab space, for a record from a `monuments.json`.
    pub footprint: Option<Bounds>,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Bounds {
    pub center: [f32; 3],
    pub size: [f32; 3],
}

#[derive(Clone, Debug, Default)]
pub struct Catalog {
    entries: HashMap<u32, Entry>,
}

impl Catalog {
    pub fn get(&self, id: u32) -> Option<&Entry> {
        self.entries.get(&id)
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn insert(&mut self, id: u32, entry: Entry) {
        self.entries.insert(id, entry);
    }

    /// The path, if known. Unknown ids never match a name rule.
    pub fn path(&self, id: u32) -> Option<&str> {
        self.entries.get(&id).map(|e| e.path.as_str())
    }

    /// Whether `id` is a monument record whose path contains `target`.
    pub fn is_monument(&self, id: u32, target: &str) -> bool {
        self.entries.get(&id).is_some_and(|e| e.footprint.is_some() && e.path.contains(target))
    }

    /// `monuments.json` and `decor.json` from each rules directory that has them, then an optional
    /// `{"id": "path"}` table (`rustmap-assets stringpool --paths` output) for everything else.
    /// Monument records win over the plain table: only they carry a footprint.
    pub fn load(rules_dirs: &[&Path], names: Option<&Path>) -> Result<Catalog, String> {
        let mut catalog = Catalog::default();
        if let Some(names) = names {
            let text = std::fs::read_to_string(names).map_err(|e| format!("{}: {e}", names.display()))?;
            let Value::Object(map) = json::parse(&text).map_err(|e| format!("{}: {e}", names.display()))? else {
                return Err(format!("{}: want an {{\"id\": \"path\"}} object", names.display()));
            };
            for (id, path) in map {
                if let (Ok(id), Some(path)) = (id.parse::<u32>(), path.string()) {
                    catalog.insert(id, Entry { path: path.to_lowercase(), footprint: None });
                }
            }
        }
        for dir in rules_dirs {
            let decor = dir.join("decor.json");
            if decor.is_file() {
                for record in crate::prefab::monument::read(&decor)? {
                    catalog.insert(record.id, Entry { path: record.name.to_lowercase(), footprint: None });
                }
            }
            let monuments = dir.join("monuments.json");
            if monuments.is_file() {
                for record in crate::prefab::monument::read(&monuments)? {
                    if record.id == 0 {
                        continue;
                    }
                    let footprint = Some(Bounds { center: record.bounds_center, size: record.bounds_size });
                    catalog.insert(record.id, Entry { path: record.name.to_lowercase(), footprint });
                }
            }
        }
        if catalog.is_empty() {
            return Err("the prefab catalog is empty: pass --rules DIR (monuments.json, decor.json) or --names FILE".into());
        }
        Ok(catalog)
    }
}
