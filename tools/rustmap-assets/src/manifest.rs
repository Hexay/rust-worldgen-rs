//! `Assets/manifest.asset` — the game's own table of asset guids, project paths and StringPool
//! ids, shipped inside `content.bundle`.
//!
//! Two of this repo's questions need it. A `.map` names prefabs by StringPool id, and a
//! `SpawnGroup` names its candidates by asset guid; neither is readable on its own. The manifest
//! answers both exactly, where `stringpool`'s heuristic scan of the bundle is a guess — the
//! manifest yields tens of thousands of ids against that scanner's hundreds.

use crate::object::{self, Value};
use crate::serialized::CLASS_ASSETBUNDLE;
use crate::{assetbundle, cache};
use std::collections::BTreeMap;
use std::io;
use std::path::Path;

#[derive(Default)]
pub struct Manifest {
    /// Asset guid -> project path.
    pub guids: BTreeMap<String, String>,
    /// StringPool id -> project path.
    pub pool: BTreeMap<u32, String>,
}

impl Manifest {
    pub fn read(bundle: &Path, cache_dir: &Path) -> io::Result<Self> {
        let cache::Unpacked { mut file, sf, .. } = cache::open(bundle, cache_dir)?;
        let ab = sf
            .objects
            .iter()
            .find(|o| o.class_id == CLASS_ASSETBUNDLE)
            .ok_or_else(|| bad("bundle has no AssetBundle object"))?;
        let entries = assetbundle::read(&mut file, ab.start, sf.base)?;
        let e = entries
            .iter()
            .find(|e| e.path.eq_ignore_ascii_case("assets/manifest.asset"))
            .ok_or_else(|| bad("bundle has no Assets/manifest.asset"))?;
        let obj = sf
            .objects
            .iter()
            .find(|o| o.path_id == e.path_id)
            .ok_or_else(|| bad("manifest.asset is not in the object table"))?;
        let v = object::read(&mut file, sf.nodes(obj), obj.start, obj.size, sf.base)?;

        let mut out = Manifest::default();
        // Both arrays carry guid -> path. `prefabProperties` is read second so a prefab's own
        // entry wins where the two disagree.
        for field in ["guidPaths", "prefabProperties"] {
            for item in v.get(field).and_then(Value::as_array).unwrap_or(&[]) {
                let (Some(g), Some(name)) = (
                    item.get("guid").and_then(Value::as_str),
                    item.get("name").and_then(Value::as_str),
                ) else {
                    continue;
                };
                if !g.is_empty() {
                    out.guids.insert(g.to_string(), name.to_string());
                }
            }
        }
        for item in v.get("pooledStrings").and_then(Value::as_array).unwrap_or(&[]) {
            let (Some(s), Some(h)) = (
                item.get("str").and_then(Value::as_str),
                item.get("hash").and_then(Value::as_i64),
            ) else {
                continue;
            };
            out.pool.insert(h as u32, s.to_string());
        }
        Ok(out)
    }

    pub fn write(&self, guids: &Path, pool: &Path) -> io::Result<()> {
        let rows = |it: Box<dyn Iterator<Item = (String, &String)> + '_>| {
            it.map(|(k, v)| format!("{k}\t{v}\n")).collect::<String>()
        };
        std::fs::write(guids, rows(Box::new(self.guids.iter().map(|(k, v)| (k.clone(), v)))))?;
        std::fs::write(pool, rows(Box::new(self.pool.iter().map(|(k, v)| (k.to_string(), v)))))
    }

    pub fn load(guids: &Path, pool: &Path) -> io::Result<Self> {
        let read = |p: &Path| -> io::Result<Vec<(String, String)>> {
            Ok(std::fs::read_to_string(p)?
                .lines()
                .filter_map(|l| l.split_once('\t'))
                .map(|(a, b)| (a.trim().to_string(), b.trim().to_string()))
                .collect())
        };
        Ok(Manifest {
            guids: read(guids)?.into_iter().collect(),
            pool: read(pool)?
                .into_iter()
                .filter_map(|(k, v)| k.parse().ok().map(|k| (k, v)))
                .collect(),
        })
    }

    /// A guid's project path, lowercased to match an AssetBundle container key.
    pub fn path_of(&self, guid: &str) -> Option<String> {
        self.guids.get(guid).map(|p| p.to_lowercase())
    }

    /// `crate_normal` from a guid; the guid's first 8 characters where it does not resolve.
    pub fn short(&self, guid: &str) -> String {
        match self.guids.get(guid) {
            Some(p) => short_name(p),
            None => guid.chars().take(8).collect(),
        }
    }
}

/// `.../crate_normal.prefab` -> `crate_normal`.
pub fn short_name(path: &str) -> String {
    path.rsplit('/').next().unwrap_or(path).trim_end_matches(".prefab").to_string()
}

fn bad(msg: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, msg.to_string())
}
