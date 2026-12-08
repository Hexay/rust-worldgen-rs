//! The per-prefab `DungeonBaseInfo` / `DungeonBaseLink` library, and the `GenerateDungeonBase`
//! record derived from this run's own spawns.
//!
//! The base-side counterpart of [`crate::stagekit::dungeon::bake`]. `GenerateDungeonBase` reads four things off
//! an entrance and nothing else — the transform, the `TerrainPathConnect` children's `Type`, and
//! `GetComponentInChildren<DungeonBaseLink>()` — so that is what this rebuilds. The *segments* it
//! assembles from come from `dungeonrules.json`, which is asset state a sibling search already
//! resolves, so only the entrances are missing without a capture.
//!
//! Produced by `tools/prefabbake --write-base`; see WORKER-PLAN §7.
//!
//! # Ownership is baked, not inferred
//!
//! An entrance owns the link and the connects in *its* `DungeonBaseInfo` subtree. Only entrance
//! links carry an anchor; segment prefabs' links do not. That split is recorded during the bake's walk
//! because composing a hierarchy into a matrix is what discards the parent chain; a reader holding
//! only matrices cannot recover it.

use std::collections::HashMap;
use std::path::Path;

use crate::formats::bake::fields;
use crate::formats::bake::height_maps::{read_chain, world_position, world_rotation, Level};
use crate::formats::json::{self, Value};
use crate::unity::matrix::Matrix4x4;
use crate::unity::quat::Quat;
use crate::stagekit::dungeon::base_dump::{Link, LinkType, Run, Socket, SocketType, Volume};
use crate::stagekit::dungeon::base_dump::Entrance;
use crate::stagekit::StageCtx;
use crate::unity::{v3, Vec3};

struct Anchor {
    name: String,
    local: Matrix4x4,
    chain: Vec<Level>,
}

struct BakedLink {
    kind: i64,
    cost: i64,
    max_floor: i64,
    max_count_local: i64,
    max_count_global: i64,
    max_count_identifier: i64,
    base_anchor: Option<usize>,
    sockets: Vec<BakedSocket>,
    volumes: Vec<Volume>,
}

struct BakedSocket {
    kind: i64,
    male: bool,
    female: bool,
    local_position: Vec3,
    local_rotation: Quat,
    /// Composed from the prefab root, so `forward` can be taken in world space after the placement
    /// is applied — which is what the dump records and what `FromToRotation` consumes.
    local: Matrix4x4,
    chain: Vec<Level>,
}

pub(crate) struct Library {
    anchors: HashMap<String, Vec<Anchor>>,
    links: HashMap<String, Vec<BakedLink>>,
}


/// The artefact is column-major, Unity's own flat layout; [`Matrix4x4`] here is row-major.
fn matrix(v: Option<&Value>) -> Result<Matrix4x4, String> {
    let a = v.map(Value::array).unwrap_or_default();
    if a.len() != 16 {
        return Err(format!("a local matrix has {} floats, not 16", a.len()));
    }
    let at = |i: usize| a[i].f32().unwrap_or(0.0);
    let mut m = [[0.0f32; 4]; 4];
    for c in 0..4 {
        for r in 0..4 {
            m[r][c] = at(c * 4 + r);
        }
    }
    Ok(Matrix4x4 { m })
}

fn link_type(value: i64) -> LinkType {
    match value {
        1 => LinkType::Corridor,
        2 => LinkType::End,
        _ => LinkType::Room,
    }
}

fn socket_type(value: i64) -> SocketType {
    match value {
        1 => SocketType::Vertical,
        2 => SocketType::Pillar,
        _ => SocketType::Horizontal,
    }
}

impl Library {
    pub(crate) fn read(path: &Path) -> Result<Library, String> {
        let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let root = json::parse(&text).map_err(|e| format!("{}: {e}", path.display()))?;
        let mut anchors: HashMap<String, Vec<Anchor>> = HashMap::new();
        let mut links: HashMap<String, Vec<BakedLink>> = HashMap::new();

        for prefab in root.get("prefabs").map(Value::array).unwrap_or_default() {
            let name = prefab.get("name").and_then(Value::string).unwrap_or_default().to_string();
            let mut here = Vec::new();
            for entry in prefab.get("entrances").map(Value::array).unwrap_or_default() {
                here.push(Anchor {
                    name: entry.get("name").and_then(Value::string).unwrap_or_default().to_string(),
                    local: matrix(entry.get("local"))?,
                    chain: read_chain(entry),
                });
            }
            anchors.insert(name.clone(), here);

            let mut list = Vec::new();
            for entry in prefab.get("links").map(Value::array).unwrap_or_default() {
                let int = |k: &str| entry.get(k).and_then(Value::i64).unwrap_or(0);
                let mut sockets = Vec::new();
                for s in entry.get("sockets").map(Value::array).unwrap_or_default() {
                    sockets.push(BakedSocket {
                        kind: s.get("type").and_then(Value::i64).unwrap_or(0),
                        // Absent reads true: both default to `true` in the component, and a closed
                        // socket places nothing while reporting a clean run.
                        male: s.get("male").and_then(Value::bool).unwrap_or(true),
                        female: s.get("female").and_then(Value::bool).unwrap_or(true),
                        local_position: fields::vec3(s.get("localPosition")),
                        local_rotation: fields::rotation(s.get("localRotation")),
                        local: matrix(s.get("local"))?,
                        chain: read_chain(s),
                    });
                }
                let mut volumes = Vec::new();
                for v in entry.get("volumes").map(Value::array).unwrap_or_default() {
                    volumes.push(Volume {
                        center: fields::vec3(v.get("center")),
                        size: fields::vec3(v.get("size")),
                        local_position: fields::vec3(v.get("localPosition")),
                        local_rotation: fields::rotation(v.get("localRotation")),
                    });
                }
                list.push(BakedLink {
                    kind: int("type"),
                    cost: int("cost"),
                    max_floor: int("maxFloor"),
                    max_count_local: int("maxCountLocal"),
                    max_count_global: int("maxCountGlobal"),
                    max_count_identifier: int("maxCountIdentifier"),
                    base_anchor: entry.get("baseAnchor").and_then(Value::i64).map(|a| a as usize),
                    sockets,
                    volumes,
                });
            }
            links.insert(name, list);
        }

        if anchors.is_empty() {
            return Err(format!("{} lists no prefabs", path.display()));
        }
        Ok(Library { anchors, links })
    }
}

/// `TerrainMeta.Path.DungeonBaseEntrances` rebuilt from this run's own spawns.
///
/// **The link id is minted here and that is sound.** `Socket::id` is `(link id, index)` and exists
/// for reference identity — `IsOccupied` and `SocketMatches` skip a pair whose two sockets are the
/// same component. Any scheme that is unique per link and stable within the run satisfies that; the
/// game's value is a Unity instance id, which no asset carries and which is only comparable inside
/// the process that minted it.
pub(crate) fn entrances_from_spawns(ctx: &StageCtx, library: &Library) -> Result<Vec<Entrance>, String> {
    let rules = ctx.asset_rules()?;
    let connects = crate::stagekit::dungeon::bake::open(&ctx.inputs.bakes)?;
    let mut out = Vec::new();

    for spawn in ctx.spawns.iter().filter(|s| s.category == "Monument") {
        let Some(prefab) = rules.by_id(spawn.id) else { continue };
        let Some(anchors) = library.anchors.get(&prefab.name) else { continue };
        if anchors.is_empty() {
            continue;
        }
        let placement = Matrix4x4::trs(
            spawn.position,
            Quat::euler(spawn.euler.x, spawn.euler.y, spawn.euler.z),
            spawn.scale,
        );
        let baked = library.links.get(&prefab.name).map(Vec::as_slice).unwrap_or(&[]);

        let root = spawn.transform_root();
        for (index, anchor) in anchors.iter().enumerate() {
            // Unity's per-level walk from the stored root, as `dungeon_parts` does; a chainless bake keeps the matrix route.
            let (position, rotation) = if anchor.chain.is_empty() {
                let (position, rotation, _) =
                    crate::unity::matrix::decompose(&crate::unity::matrix::multiply(&placement, &anchor.local));
                (position, rotation)
            } else {
                (world_position(root, &anchor.chain), world_rotation(root, &anchor.chain))
            };

            let link = baked.iter().find(|l| l.base_anchor == Some(index)).ok_or_else(|| {
                format!(
                    "{} carries a DungeonBaseInfo with no DungeonBaseLink under it, so the \
                     entrance has nothing for a first placement to attach to",
                    prefab.name
                )
            })?;
            // Per run, not per monument: two labs' entrance sockets must never compare equal.
            let link_id = out.len() as i64 + 1;
            let sockets = link
                .sockets
                .iter()
                .enumerate()
                .map(|(at, s)| {
                    let world_rotation = if s.chain.is_empty() {
                        crate::unity::matrix::decompose(&crate::unity::matrix::multiply(&placement, &s.local)).1
                    } else {
                        world_rotation(root, &s.chain)
                    };
                    Socket {
                        id: (link_id, at),
                        kind: socket_type(s.kind),
                        male: s.male,
                        female: s.female,
                        local_position: s.local_position,
                        local_rotation: s.local_rotation,
                        // `transform.forward` is the object's +Z in world space, which is what the
                        // dump records and `FromToRotation` consumes.
                        forward: world_rotation.rotate(v3(0.0, 0.0, 1.0)),
                    }
                })
                .collect();

            let connect_types = connects
                .connects(&prefab.name)
                .iter()
                .filter(|c| c.base_anchor == Some(index))
                .map(|c| crate::stagekit::dungeon::bake::type_name(c.type_value).to_string())
                .collect();

            out.push(Entrance {
                name: anchor.name.clone(),
                position,
                rotation,
                connect_types,
                link: Link {
                    id: link_id,
                    kind: link_type(link.kind),
                    cost: link.cost as i32,
                    max_floor: link.max_floor as i32,
                    max_count_local: link.max_count_local as i32,
                    max_count_global: link.max_count_global as i32,
                    max_count_identifier: link.max_count_identifier as i32,
                    sockets,
                    volumes: link.volumes.clone(),
                },
            });
        }
    }
    Ok(out)
}

/// The `GenerateDungeonBase` record, with no `dungeon.json` behind it.
///
/// `segments` is left empty: it is `segmentsTotal`, the oracle the stage scores itself against, and
/// a world with no capture has none. The caller must skip scoring rather than compare against it —
/// an empty oracle would otherwise read as "every segment wrong" or, worse, as a vacuous pass.
pub(crate) fn derive_run(ctx: &StageCtx) -> Result<Run, String> {
    let path = ctx.inputs.bakes.dungeon_base.as_deref().ok_or_else(|| {
        "no dungeon.json for this world and MAPX_DUNGEON_BASE is unset — build the library with \
         tools/prefabbake --write-base"
            .to_string()
    })?;
    let library = Library::read(path)?;
    let field = |key: &str, fallback: &str| {
        ctx.fields.get(key).and_then(Value::string).unwrap_or(fallback).to_string()
    };
    let entrances = entrances_from_spawns(ctx, &library)?;
    // See `stagekit::dungeon::bake::derive_run`: an empty list is the game's no-op unless the bake has a gap.
    if entrances.is_empty() {
        crate::stagekit::dungeon::bake::require_baked_monuments(ctx, &crate::stagekit::dungeon::bake::open(&ctx.inputs.bakes)?)?;
    }
    Ok(Run {
        connection_type: field("ConnectionType", "UnderwaterLab"),
        entrance_folder: field("EntranceFolder", ""),
        link_folder: field("LinkFolder", ""),
        end_folder: field("EndFolder", ""),
        transition_folder: field("TransitionFolder", ""),
        entrances,
        segments: Vec::new(),
    })
}

#[cfg(test)]
mod tests;
