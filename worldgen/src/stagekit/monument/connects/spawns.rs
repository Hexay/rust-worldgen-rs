//! The monument list rebuilt from this run's own `World.AddPrefab` calls.

use crate::formats::json::Value;
use crate::stagekit::monument::rules;
use crate::unity::quat;
use crate::stagekit::StageCtx;
use crate::unity::{v3, Vec3};

use super::library::prefab_connects;
use super::{place, stored_rotation, Connect, Monument};

/// `TerrainMeta.Path.Monuments` rebuilt from the port's own `World.AddPrefab` calls.
///
/// The list is an accumulator the game appends to as each monument stage spawns, so with no
/// `landmarks.json` it is exactly the `Monument`-category spawns made so far, in call order. Each
/// one's `Type` and `Bounds` are static prefab data from `monuments.json`, and its connectors go
/// through [`place`] — the same composition the captured path already falls back to.
///
/// **This inherits [`place`]'s residual and does not hide it.** Composing the prefab triple cannot
/// reproduce Unity's ancestor walk for a nested connector, which is worth a few times 1e-5 on point
/// 0 of a spur; `read` notes that on the captured path and the note fires here for the same reason.
/// There is no `$worldPosition` to prefer when nothing has been placed by the game.
pub(super) fn from_spawns(ctx: &StageCtx) -> Result<Vec<Monument>, String> {
    if ctx.spawns.is_empty() {
        return Ok(Vec::new());
    }
    let rules = ctx.asset_rules()?;
    // No root monument means no dungeon either — its entrances are monuments — so no children.
    let mut wanted: Vec<String> = ctx
        .spawns
        .iter()
        .filter(|spawn| spawn.category == "Monument")
        .filter_map(|spawn| rules.by_id(spawn.id).map(|prefab| prefab.name.clone()))
        .collect();
    if wanted.is_empty() {
        return Ok(Vec::new());
    }
    wanted.sort();
    wanted.dedup();
    let library = prefab_connects(ctx.trace, &wanted)?;
    let info = rules::read(ctx.trace, ctx.inputs, &wanted)?;
    let children = crate::stagekit::dungeon::bake::open(&ctx.inputs.bakes)?;

    crate::runtime::degraded::note(
        "$worldPosition",
        "landmarks.json pathConnects",
        "the monument list and its connector world positions are both derived from the port's own \
         AddPrefab calls — the connectors are recomposed from the prefab triple rather than read \
         back, which cannot reproduce Unity's ancestor walk for a nested connector",
        "run against a trace that carries landmarks.json; there is nothing to re-capture for a \
         world the game has never generated",
    );

    let root = |name: &str, spawn: &crate::formats::addprefab::Added| {
        let rotation = stored_rotation(spawn);
        let record = info.get(name);
        let extents = record
            .and_then(|r| r.path("monumentInfo.Bounds.size"))
            .and_then(Value::vec3)
            .map(|c| v3(c[0] * 0.5, c[1] * 0.5, c[2] * 0.5))
            .unwrap_or_default();
        Monument {
            kind: record
                .and_then(|r| r.path("monumentInfo.Type"))
                .and_then(Value::string)
                .unwrap_or_default()
                .to_string(),
            position: spawn.position,
            extents,
            connects: place(
                library.get(name).cloned().unwrap_or_default(),
                spawn.position,
                rotation,
                spawn.scale,
            ),
        }
    };

    // Every spawn in call order — which is `Awake` order, and so `Path.Monuments` order — adding its
    // root monument if it is one and then any `MonumentInfo` children it carries. The children come
    // from ANY category: `GenerateDungeonGrid`'s `intersection-b*-n` are `"Dungeon"` spawns, and
    // their `train_tunnel_double_entrance` anchors a rail spur at 4500/1337.
    let mut out = Vec::new();
    for spawn in ctx.spawns {
        let Some(prefab) = rules.by_id(spawn.id) else { continue };
        if spawn.category == "Monument" {
            out.push(root(&prefab.name, spawn));
        }
        out.extend(child_monuments(&children, &prefab.name, spawn));
    }
    Ok(out)
}

/// The `MonumentInfo` children a placed prefab registers. See [`world_of`].
fn child_monuments(
    library: &crate::stagekit::dungeon::bake::Library,
    prefab: &str,
    spawn: &crate::formats::addprefab::Added,
) -> Vec<Monument> {
    library
        .monuments(prefab)
        .iter()
        .enumerate()
        .map(|(index, child)| Monument {
            kind: monument_type(child.type_value).to_string(),
            position: world_of(spawn, &child.local).0,
            extents: v3(child.size.x * 0.5, child.size.y * 0.5, child.size.z * 0.5),
            connects: baked_connects(library, prefab, spawn, |c| c.monument == Some(index)),
        })
        .collect()
}

/// A prefab's baked connects, in the bake's pre-order — `GetComponentsInChildren` order.
fn baked_connects(
    library: &crate::stagekit::dungeon::bake::Library,
    prefab: &str,
    spawn: &crate::formats::addprefab::Added,
    keep: impl Fn(&crate::stagekit::dungeon::bake::Connect) -> bool,
) -> Vec<Connect> {
    library
        .connects(prefab)
        .iter()
        .filter(|c| keep(c))
        .map(|c| {
            // `transform.position` is the engine's per-level walk; decomposing the flattened matrix
            // is an ulp off under `intersection-bb*`'s rotated parents (4500/4242 Rail 3 point 0).
            // A chainless bake keeps the matrix route.
            let (position, rotation) = if c.chain.is_empty() {
                let (position, rotation, _) = world_of(spawn, &c.local);
                (position, rotation)
            } else {
                let root = spawn.transform_root();
                (
                    crate::formats::bake::height_maps::world_position(root, &c.chain),
                    crate::formats::bake::height_maps::world_rotation(root, &c.chain),
                )
            };
            Connect {
                kind: crate::stagekit::dungeon::bake::type_name(c.type_value).to_string(),
                position,
                forward: rotation.rotate_native(v3(0.0, 0.0, 1.0)),
                local_rotation: None,
            }
        })
        .collect()
}

/// A root-composed local placed by the placed prefab's transform, read back as Unity would — the
/// compose-then-decompose `dungeon::bake::entrances_from_spawns` uses, not a second transcription.
fn world_of(
    spawn: &crate::formats::addprefab::Added,
    local: &crate::unity::matrix::Matrix4x4,
) -> (Vec3, quat::Quat, Vec3) {
    let placement = crate::unity::matrix::Matrix4x4::trs(spawn.position, stored_rotation(spawn), spawn.scale);
    crate::unity::matrix::decompose(&crate::unity::matrix::multiply(&placement, local))
}

/// `MonumentType`, in declaration order.
fn monument_type(value: i32) -> &'static str {
    const NAMES: [&str; 12] = [
        "Cave", "Airport", "Building", "Town", "Radtown", "Lighthouse", "WaterWell", "Roadside",
        "Mountain", "Lake", "Oasis", "Canyon",
    ];
    NAMES.get(value as usize).copied().unwrap_or("Unknown")
}
