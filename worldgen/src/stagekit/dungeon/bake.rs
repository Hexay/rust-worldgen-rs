//! The per-prefab dungeon component libraries, and the entrances derived from this run's spawns.
//!
//! `GenerateDungeonGrid` and `GenerateDungeonBase` read their entrances from `dungeon.json`, which a
//! worker generating an uncaptured seed does not have. Most of an [`Entrance`] is derived state: the
//! entrances *are* the placed tunnel-entrance monuments, which is the correspondence
//! `dungeon_grid::check_entrances` already asserts in the other direction by validating a capture's
//! entrances against its spawns. What is not derivable from the port's own state is prefab component
//! data, and `tools/prefabbake` bakes it — see WORKER-PLAN §7.
//!
//! Two artefacts, because they answer two questions:
//!
//! - `MAPX_DUNGEON_PARTS` — `DungeonVolume` and `DungeonGridLink` per prefab, for `volume`/`link`.
//! - `MAPX_PATH_CONNECTS` — `TerrainPathConnect` per prefab plus the `DungeonGridInfo` anchors, for
//!   `path_connects`.
//!
//! # Two traps, both of which return a plausible wrong answer
//!
//! **The library key is the monument, not the entrance.** A `dungeon.json` entrance is named for its
//! `DungeonGridInfo` GameObject — `entrance_ferry_terminal` — and a *different* prefab,
//! `entrance_ferry_terminal.prefab`, carries a `DungeonGridLink` on a GameObject of that same name
//! with **different values**. The key here is the owning prefab's asset path, resolved from the
//! spawn's id through `assetrules`; matching on the entrance name silently selects the other record.
//!
//! **An entrance owns a subtree, not a prefab.** The game takes `pathConnects` from
//! `entrance.GetComponentsInChildren(...)` where `entrance` is the `DungeonGridInfo`, so a prefab's
//! connects are split between its entrances. `ferry_terminal_1` holds two `tunnel-node` connects and
//! the entrance owns one. Handing over every connect in the prefab invents a second Tunnel
//! connection, which is a routing input and would not announce itself.

mod read;
pub(crate) use read::open;
pub(crate) use read::matrix;
#[cfg(test)]
mod tests;

use std::collections::HashMap;

use crate::formats::json::Value;
use crate::unity::matrix::Matrix4x4;
use crate::unity::quat::Quat;
use crate::stagekit::dungeon::grid_dump::{GridLink, Volume};
use crate::stagekit::dungeon::runfile::{Blocker, Entrance, Run};
use crate::unity::gjk::Bounds;
use crate::stagekit::StageCtx;
use crate::unity::Vec3;

/// A `DungeonGridInfo` and the connects in its subtree, both composed from the prefab root.
pub(crate) struct Anchor {
    pub(crate) name: String,
    pub(crate) local: Matrix4x4,
    /// The per-level transforms `local` flattens, top-down below the prefab root. Empty for a bake
    /// that predates it; see [`entrances_from_spawns`] for why the walk needs them.
    pub(crate) chain: Vec<crate::formats::bake::height_maps::Level>,
}

pub(crate) struct Connect {
    #[cfg_attr(not(test), allow(dead_code))] // read only by tests
    pub(crate) name: String,
    /// `InfrastructureType` as the raw value. The stage filters on its own `ConnectionType`, so the
    /// whole list is carried and filtered at the call site — see [`Entrance::path_connects`].
    pub(crate) type_value: i32,
    pub(crate) local: Matrix4x4,
    /// Index into the prefab's anchors, from the bake. Not derivable here: composing the hierarchy
    /// into [`Connect::local`] is what discards the parent chain.
    pub(crate) anchor: Option<usize>,
    /// The same, for a `DungeonBaseInfo` — `GenerateDungeonBase`'s entrances hang off a different
    /// component and so a different subtree. See [`crate::stages::dungeon_base::bake`].
    pub(crate) base_anchor: Option<usize>,
    /// Index into [`Library::monuments`] for this prefab — the child `MonumentInfo` whose subtree
    /// holds this connect.
    pub(crate) monument: Option<usize>,
    /// The per-level transforms `local` flattens, as on [`Anchor::chain`]. Empty for an older bake.
    pub(crate) chain: Vec<crate::formats::bake::height_maps::Level>,
}

/// A `MonumentInfo` below a prefab's root, which registers in `TerrainMeta.Path.Monuments` on its
/// own when the prefab is placed. See `tools/prefabbake/ordered.rs` `ChildMonument`.
pub(crate) struct ChildMonument {
    pub(crate) name: String,
    pub(crate) type_value: i32,
    /// `Bounds.center`.
    pub(crate) center: Vec3,
    /// `Bounds.size`, already doubled from `m_Extent`.
    pub(crate) size: Vec3,
    pub(crate) local: Matrix4x4,
}

#[derive(Default)]
pub(crate) struct Parts {
    pub(crate) volume: Option<Volume>,
    pub(crate) link: Option<GridLink>,
}

/// A `DungeonGridBlocker` in a prefab: its serialized `bounds` and the levels below the root.
pub(crate) struct BakedBlocker {
    pub(crate) center: Vec3,
    pub(crate) size: Vec3,
    pub(crate) chain: Vec<crate::formats::bake::height_maps::Level>,
}

pub(crate) struct Library {
    parts: HashMap<String, Parts>,
    anchors: HashMap<String, Vec<Anchor>>,
    connects: HashMap<String, Vec<Connect>>,
    monuments: HashMap<String, Vec<ChildMonument>>,
    blockers: HashMap<String, Vec<BakedBlocker>>,
    /// Whether the bake carries the `blockers` key at all; an older one cannot say "none".
    has_blockers: bool,
}

impl Library {
    pub(crate) fn monuments(&self, prefab: &str) -> &[ChildMonument] {
        self.monuments.get(prefab).map(Vec::as_slice).unwrap_or(&[])
    }

    pub(crate) fn parts(&self, prefab: &str) -> Option<&Parts> {
        self.parts.get(prefab)
    }

    pub(crate) fn anchors(&self, prefab: &str) -> &[Anchor] {
        self.anchors.get(prefab).map(Vec::as_slice).unwrap_or(&[])
    }

    pub(crate) fn connects(&self, prefab: &str) -> &[Connect] {
        self.connects.get(prefab).map(Vec::as_slice).unwrap_or(&[])
    }

    /// Whether the bake walked this prefab at all — `anchors` returns `&[]` for both "walked, none"
    /// and "never seen", and only the first is evidence of no entrance.
    pub(crate) fn covers(&self, prefab: &str) -> bool {
        self.anchors.contains_key(prefab)
    }
}

/// Errors naming every placed Monument whose prefab the connects bake never walked (or whose id no
/// asset rule resolves): for those, "no entrance" is an unknown rather than an answer.
pub(crate) fn require_baked_monuments(ctx: &StageCtx, library: &Library) -> Result<(), String> {
    let rules = ctx.asset_rules()?;
    let unbaked: Vec<String> = ctx
        .spawns
        .iter()
        .filter(|s| s.category == "Monument")
        .filter_map(|s| match rules.by_id(s.id) {
            Some(prefab) if library.covers(&prefab.name) => None,
            Some(prefab) => Some(prefab.name.clone()),
            None => Some(format!("prefab id {} (no asset rule)", s.id)),
        })
        .collect();
    if unbaked.is_empty() {
        return Ok(());
    }
    Err(format!(
        "no entrance was derived, but {} placed Monument prefab(s) are not in the connects bake, so \
         whether they carry one is unknown: {} — rebuild it with tools/prefabbake --write-connects",
        unbaked.len(),
        unbaked.join(", ")
    ))
}

/// `TerrainMeta.Path.DungeonGridEntrances` rebuilt from this run's own spawns.
///
/// One [`Entrance`] per `DungeonGridInfo` in a placed prefab, in spawn order then anchor order. A
/// prefab carrying no anchor contributes none, which is how every monument that is not a tunnel
/// entrance falls out without being special-cased.
pub(crate) fn entrances_from_spawns(ctx: &StageCtx, library: &Library) -> Result<Vec<Entrance>, String> {
    let rules = ctx.asset_rules()?;
    let mut out = Vec::new();

    for spawn in ctx.spawns.iter().filter(|s| s.category == "Monument") {
        let Some(prefab) = rules.by_id(spawn.id) else { continue };
        let anchors = library.anchors(&prefab.name);
        if anchors.is_empty() {
            continue;
        }
        // The placement `AddPrefab` applies, Euler round trip included — the same composition
        // `placer::scene_from_ctx` builds for the volume gate.
        let placement = Matrix4x4::trs(
            spawn.position,
            Quat::euler(spawn.euler.x, spawn.euler.y, spawn.euler.z),
            spawn.scale,
        );
        let parts = library.parts(&prefab.name).ok_or_else(|| {
            format!(
                "{} places a DungeonGridInfo but carries no DungeonVolume or DungeonGridLink in \
                 the bake — the entrance cannot be built",
                prefab.name
            )
        })?;
        let volume = parts.volume.ok_or_else(|| {
            format!("{} has no DungeonVolume, which GetBounds needs", prefab.name)
        })?;
        let link = parts.link.ok_or_else(|| {
            format!("{} has no DungeonGridLink, which the descent needs", prefab.name)
        })?;

        for (index, anchor) in anchors.iter().enumerate() {
            // The game reads `entrance.transform.position/.rotation`: Unity's per-level walk from the
            // stored root, not a flattened matrix decomposed (which is not bit-exact; see
            // research/archive/2026-10-01-bitexact/dungeon-105.md). A chainless bake keeps the matrix route.
            let (position, rotation) = if anchor.chain.is_empty() {
                let (position, rotation, _) =
                    crate::unity::matrix::decompose(&crate::unity::matrix::multiply(&placement, &anchor.local));
                (position, rotation)
            } else {
                let root = spawn.transform_root();
                (
                    crate::formats::bake::height_maps::world_position(root, &anchor.chain),
                    crate::formats::bake::height_maps::world_rotation(root, &anchor.chain),
                )
            };
            let path_connects = library
                .connects(&prefab.name)
                .iter()
                .filter(|c| c.anchor == Some(index))
                .map(|c| {
                    let at = crate::unity::matrix::multiply(&placement, &c.local);
                    (type_name(c.type_value).to_string(), crate::unity::matrix::decompose(&at).0)
                })
                .collect();
            out.push(Entrance {
                name: anchor.name.clone(),
                position,
                rotation,
                path_connects,
                volume,
                link,
            });
        }
    }
    Ok(out)
}

/// The `GenerateDungeonGrid` record, with no `dungeon.json` behind it.
///
/// The five folder names are **not** derived — they are on the stage record itself, so they come
/// from `ctx.fields` exactly as `ConnectionType` and `CellSize` already do. Only `entrances` is
/// rebuilt. A missing folder is an error rather than an empty string: `dump::folder` would resolve
/// `""` to no prefabs, and a grid stage with an empty tunnel set places nothing and then agrees with
/// every layer it did not touch — the worthless pass `runfile`'s header warns about.
pub(crate) fn derive_run(ctx: &StageCtx) -> Result<Run, String> {
    let folder = |key: &str| -> Result<String, String> {
        ctx.fields
            .get(key)
            .and_then(Value::string)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .ok_or_else(|| {
                format!("the GenerateDungeonGrid record carries no {key}, so its prefab set cannot \
                         be resolved and the stage would run on an empty folder")
            })
    };
    let library = open(&ctx.inputs.bakes)?;
    let entrances = entrances_from_spawns(ctx, &library)?;
    // An empty list is a real world (size 1000 often places no Main Monument): the game's foreach
    // over `DungeonGridEntrances` then spawns nothing. Only a bake gap makes it unknowable.
    if entrances.is_empty() {
        require_baked_monuments(ctx, &library)?;
    }
    Ok(Run {
        tunnel_folder: folder("TunnelFolder")?,
        station_folder: folder("StationFolder")?,
        upwards_folder: folder("UpwardsFolder")?,
        transition_folder: folder("TransitionFolder")?,
        link_folder: folder("LinkFolder")?,
        entrances,
        blockers: blockers_from_spawns(ctx, &library)?,
    })
}

/// `TerrainMeta.Path.DungeonGridBlockers` rebuilt from this run's own spawns: every active
/// `DungeonGridBlocker` in every placed prefab, posed by Unity's per-level walk from the root.
/// Order is irrelevant — the stage only ORs them into one cell mask.
pub(crate) fn blockers_from_spawns(ctx: &StageCtx, library: &Library) -> Result<Vec<Blocker>, String> {
    use crate::formats::bake::height_maps::{lossy_scale, world_position, world_rotation};
    if !library.has_blockers {
        return Err("the connects bake predates DungeonGridBlocker (no \"blockers\" key) — re-run \
                    task bake so tools/prefabbake records them"
            .to_string());
    }
    let rules = ctx.asset_rules()?;
    let mut out = Vec::new();
    for spawn in ctx.spawns.iter() {
        let Some(prefab) = rules.by_id(spawn.id) else { continue };
        let Some(baked) = library.blockers.get(&prefab.name) else { continue };
        let root = spawn.transform_root();
        for b in baked {
            out.push(Blocker {
                position: world_position(root, &b.chain),
                rotation: world_rotation(root, &b.chain),
                lossy_scale: lossy_scale(root, &b.chain),
                bounds: Bounds::from_size(b.center, b.size),
            });
        }
    }
    Ok(out)
}

/// `InfrastructureType`, by name because the stage compares `Type.ToString()` against its
/// `ConnectionType` field — the probe does the same and for the same reason.
pub(crate) fn type_name(value: i32) -> &'static str {
    match value {
        0 => "Road",
        1 => "Power",
        2 => "Trail",
        3 => "Tunnel",
        4 => "UnderwaterLab",
        5 => "Boat",
        6 => "Rail",
        _ => "Unknown",
    }
}

