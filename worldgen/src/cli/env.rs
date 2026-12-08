//! The one place either binary reads `MAPX_*`: the library takes [`Inputs`], [`Switches`] and
//! [`Debug`] as values. Shared with `worldgen-lab` via `#[path]`, like `args.rs`.
//!
//! `var` (unset or non-UTF-8 is absent) and `var_os` are not interchangeable: each read's choice is
//! deliberate. The table is docs/guides/ENVIRONMENT.md.

use std::env;
use std::path::PathBuf;

use worldgen::runtime::inputs::{Bakes, Debug, Inputs, Rules, Switches};

use super::args::Args;

/// Builds a run input from the process environment (and, for [`Inputs`], the parsed flags).
pub trait FromEnv {
    fn from_env(args: &Args) -> Self;
}

fn string(name: &str) -> Option<String> {
    env::var(name).ok()
}

fn path(name: &str) -> Option<PathBuf> {
    env::var(name).ok().map(PathBuf::from)
}

fn os_path(name: &str) -> Option<PathBuf> {
    env::var_os(name).map(PathBuf::from)
}

fn set(name: &str) -> bool {
    env::var_os(name).is_some()
}

/// The dedicated server install: `RUST_SERVER_DIR`, else `port-build.env`'s default (via `build.rs`).
pub fn server_dir() -> String {
    string("RUST_SERVER_DIR").unwrap_or_else(|| env!("MAPX_DEFAULT_SERVER_DIR").to_string())
}

/// `--dll`, else the server install's `RustNative.dll`.
pub fn dll(args: &Args) -> String {
    args.dll.clone().unwrap_or_else(|| {
        format!("{}/RustDedicated_Data/Plugins/x86_64/RustNative.dll", server_dir())
    })
}

impl FromEnv for Inputs {
    fn from_env(args: &Args) -> Inputs {
        Inputs {
            schedule: args.schedule.clone(),
            dll: dll(args),
            bakes: Bakes {
                height_maps: path("MAPX_HEIGHT_MAPS"),
                path_meshes: path("MAPX_PATH_MESHES"),
                dungeon_parts: path("MAPX_DUNGEON_PARTS"),
                path_connects: path("MAPX_PATH_CONNECTS"),
                dungeon_base: path("MAPX_DUNGEON_BASE"),
                env_volumes: path("MAPX_ENV_VOLUMES"),
                footprints: path("MAPX_FOOTPRINTS"),
                placements: os_path("MAPX_PLACEMENTS"),
                // A string, not Path::join: the placement cache key hashes these exact bytes.
                monuments_bundle: os_path("MAPX_MONUMENTS_BUNDLE").or_else(|| {
                    Some(PathBuf::from(format!("{}/Bundles/shared/monuments.bundle", server_dir())))
                }),
            },
            rules: Rules {
                trace: args.rules.clone(),
                pin: os_path("MAPX_RULES_TRACE"),
                asset_rules: path("MAPX_ASSET_RULES"),
                monuments: path("MAPX_MONUMENTS"),
            },
            config: Default::default(),
            overrides: Default::default(),
        }
    }
}

impl FromEnv for worldgen::custom::Context {
    fn from_env(_: &Args) -> worldgen::custom::Context {
        worldgen::custom::Context { custom_prefabs: os_path("MAPX_CUSTOM_PREFABS") }
    }
}

impl FromEnv for Switches {
    fn from_env(_: &Args) -> Switches {
        Switches { wtl_exact: set("MAPX_WTL_EXACT") }
    }
}

impl FromEnv for Debug {
    fn from_env(_: &Args) -> Debug {
        Debug {
            // Presence-tested (`var_os`) by the funnel and parsed by the points report, so lossy.
            roadside_probe: env::var_os("MAPX_ROADSIDE_PROBE").map(|v| v.to_string_lossy().into_owned()),
            roadside_stream: os_path("MAPX_ROADSIDE_STREAM"),
            spawn_blame: set("MAPX_SPAWN_BLAME"),
            decor_roadside_probe: set("MAPX_DECOR_ROADSIDE_PROBE"),
            dungeon_fromto: path("MAPX_DUNGEON_FROMTO"),
            stage_dump: os_path("MAPX_STAGE_DUMP"),
            placed_dump: string("MAPX_PLACED_DUMP"),
            power_endpoints: set("MAPX_POWER_ENDPOINTS"),
            procobj_dump: os_path("MAPX_PROCOBJ_DUMP"),
            procobj_alpha: path("MAPX_PROCOBJ_ALPHA"),
            height_watch: string("MAPX_HEIGHT_WATCH"),
            water_watch: string("MAPX_WATER_WATCH"),
            rail_probe: set("MAPX_RAIL_PROBE"),
            height_trace: set("MAPX_HEIGHT_TRACE"),
            no_deflate_cache: set("MAPX_NO_DEFLATE_CACHE"),
        }
    }
}

/// `MAPX_BOUNDARY_DUMP=DIR` with `MAPX_BOUNDARY_ORDERS=3,5,…`: the stage orders `generate` writes
/// out — see `generate/dump.rs`. Absent unless both are set, since every stage would be gigabytes.
pub fn boundary_dump() -> Option<(PathBuf, Vec<u32>)> {
    let dir = os_path("MAPX_BOUNDARY_DUMP")?;
    let orders: Vec<u32> = string("MAPX_BOUNDARY_ORDERS")?
        .split(',')
        .filter_map(|o| o.trim().parse().ok())
        .collect();
    (!orders.is_empty()).then_some((dir, orders))
}
