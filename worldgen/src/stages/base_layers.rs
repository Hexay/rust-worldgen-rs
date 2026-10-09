//! `GenerateHeight`, `GenerateBiome`, `GenerateTopology`, `GenerateSplat` as registry stages.
//!
//! The four generators are not reimplemented — [`crate::stages::base_layers::layers`] FFIs into the game's own
//! `RustNative.dll`. Each has its own boundary snapshot and moves exactly one layer.
//!
//! Each generator is scored on its own, from its own `-in` snapshot, rather than by re-deriving the
//! chain: `GenerateBiome`'s boundary already holds the height map its native call reads. That is
//! the difference between testing four functions and testing one pipeline.
//!
//! The seed and the world config come from the capture's `world.json`, not from defaults — a
//! generator run with the wrong tier percentages produces a plausible map that is not this world's.
//!
//! `RustNative` keeps process state: `generate_height` must run before the other three. See
//! [`warm_up`].

use std::sync::{Arc, Mutex, OnceLock};

use crate::runtime::config::WorldConfig;
use crate::formats::json::{self, Value};
use crate::terrain::native::RustNative;
use crate::math::seed;
use crate::stagekit::{StageCtx, StageOut};

pub mod layers;

pub(crate) fn height(ctx: &StageCtx) -> Result<StageOut, String> {
    let (native, world) = setup(ctx)?;
    let map = warm_height(ctx, &native, &world);
    Ok(StageOut { height: Some((*map).clone()), ..StageOut::default() })
}

pub(crate) fn biome(ctx: &StageCtx) -> Result<StageOut, String> {
    let (native, world) = setup(ctx)?;
    warm_up(ctx, &native, &world)?;
    let map = layers::biome(&native, ctx.terrain, world.seed, world.loot, world.biome,
        &world.config, &ctx.input.height);
    Ok(StageOut { biome: Some(map), ..StageOut::default() })
}

pub(crate) fn topology(ctx: &StageCtx) -> Result<StageOut, String> {
    let (native, world) = setup(ctx)?;
    warm_up(ctx, &native, &world)?;
    let map = layers::topology(&native, ctx.terrain, world.seed, world.loot, world.biome,
        &world.config, &ctx.input.height, &ctx.input.biome);
    Ok(StageOut { topology: Some(map), ..StageOut::default() })
}

pub(crate) fn splat(ctx: &StageCtx) -> Result<StageOut, String> {
    let (native, world) = setup(ctx)?;
    warm_up(ctx, &native, &world)?;
    let map = layers::splat(&native, ctx.terrain, world.seed, world.loot, world.biome,
        &ctx.input.height, &ctx.input.biome, &ctx.input.topology);
    Ok(StageOut { splat: Some(map), ..StageOut::default() })
}

/// **`RustNative` is not stateless across the four generators: `generate_height` has to run first
/// in the process or the three after it are wrong.** It is `generate_height` specifically, not
/// "some previous call", and it is process state rather than anything passed in. Callers that run
/// the four in order satisfy it by accident; a generator scored alone at its boundary does not.
///
/// `GenerateBiome` gets the warm-up too, though it does not strictly need it: one rule for all three.
///
/// The warm-up's height is compared against the boundary's rather than discarded. They agree on
/// both captures — `GenerateHeight` is bit-exact — so a disagreement would mean the boundary and
/// the derivation have come apart, and every map below it would be suspect.
fn warm_up(ctx: &StageCtx, native: &RustNative, world: &World) -> Result<(), String> {
    let height = warm_height(ctx, native, world);
    if *height != ctx.input.height {
        let differing = height.iter().zip(&ctx.input.height).filter(|(a, b)| a != b).count();
        return Err(format!(
            "the height map this stage's boundary carries is not the one generate_height produces \
             for seed {} — {differing} of {} cells differ. The base generators are only meaningful \
             against a boundary they agree with.",
            world.seed,
            height.len()
        ));
    }
    Ok(())
}

/// Everything `generate_height` reads: the library path, the terrain box, the seed and the two
/// angles, and every config percentage that reaches the call.
type WarmKey = (String, u32, u32, u32, u32, u32, [u32; 8]);

/// One `generate_height` per process per world, not one per stage that needs the library warm.
///
/// [`warm_up`] is load-bearing; *re-running* it is not — the call is deterministic once the state
/// exists. The boundary comparison still happens per stage, against the memoised map.
fn warm_height(ctx: &StageCtx, native: &RustNative, world: &World) -> Arc<Vec<i16>> {
    static MEMO: OnceLock<Mutex<Vec<(WarmKey, Arc<Vec<i16>>)>>> = OnceLock::new();
    let memo = MEMO.get_or_init(|| Mutex::new(Vec::new()));
    let key = warm_key(ctx, world);
    if let Some(hit) = memo
        .lock()
        .ok()
        .and_then(|memo| memo.iter().find(|(k, _)| *k == key).map(|(_, map)| Arc::clone(map)))
    {
        return hit;
    }
    let height = Arc::new(layers::height(native, ctx.terrain, world.seed, world.loot, world.biome,
        &world.config));
    if let Ok(mut memo) = memo.lock() {
        memo.push((key, Arc::clone(&height)));
    }
    height
}

fn warm_key(ctx: &StageCtx, world: &World) -> WarmKey {
    let config = &world.config;
    (
        ctx.dll.to_string(),
        ctx.terrain.size,
        ctx.terrain.position.y.to_bits(),
        world.seed,
        world.loot.to_bits(),
        world.biome.to_bits(),
        [
            config.tier0.to_bits(),
            config.tier1.to_bits(),
            config.tier2.to_bits(),
            config.biome_arid.to_bits(),
            config.biome_temperate.to_bits(),
            config.biome_tundra.to_bits(),
            config.biome_arctic.to_bits(),
            config.biome_jungle.to_bits(),
        ],
    )
}

#[derive(Clone)]
struct World {
    seed: u32,
    loot: f32,
    biome: f32,
    config: WorldConfig,
}

fn setup(ctx: &StageCtx) -> Result<(RustNative, World), String> {
    Ok((RustNative::load(ctx.dll)?, world(ctx)?))
}

/// [`read_world`] memoised on the trace directory, for the reason [`crate::formats::runstate::vintage`] is:
/// `world.json` is 53 MB at size 4500 and these four stages each need six scalars out of it.
/// Nothing in this repo writes to `traces/`.
fn world(ctx: &StageCtx) -> Result<World, String> {
    static MEMO: OnceLock<Mutex<Vec<(std::path::PathBuf, Result<World, String>)>>> =
        OnceLock::new();
    let memo = MEMO.get_or_init(|| Mutex::new(Vec::new()));
    if let Some(hit) = memo
        .lock()
        .ok()
        .and_then(|memo| memo.iter().find(|(key, _)| key == ctx.trace).map(|(_, w)| w.clone()))
    {
        return hit;
    }
    let found = read_world(ctx);
    if let Ok(mut memo) = memo.lock() {
        memo.push((ctx.trace.to_path_buf(), found.clone()));
    }
    found
}

/// The capture's `world.json`. `biomeAxisAngle` is recorded there *and* derivable from the seed, so
/// the two are compared: a mismatch means `seed::axis_angles` has drifted from the game, and every
/// map below it would be wrong in a way that looks like a generator bug.
fn read_world(ctx: &StageCtx) -> Result<World, String> {
    let path = ctx.trace.join("world.json");
    let text = std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    let root = json::parse(&text).map_err(|e| format!("{}: {e}", path.display()))?;

    let seed = root.get("seed").and_then(Value::i64).ok_or("world.json has no seed")? as u32;
    let (loot, biome) = seed::axis_angles(seed);
    if let Some(recorded) = root.get("biomeAxisAngle").and_then(Value::f32) {
        if recorded != biome {
            return Err(format!(
                "world.json records biomeAxisAngle {recorded} for seed {seed}, seed::axis_angles \
                 derives {biome} — the angle feeds every base generator, so fix that before \
                 reading anything into a map diff"
            ));
        }
    }

    let percentage = |key: &str, fallback: f32| {
        root.path(&format!("config.{key}")).and_then(Value::f32).unwrap_or(fallback)
    };
    let default = WorldConfig::default();
    Ok(World {
        seed,
        loot,
        biome,
        config: WorldConfig {
            tier0: percentage("PercentageTier0", default.tier0),
            tier1: percentage("PercentageTier1", default.tier1),
            tier2: percentage("PercentageTier2", default.tier2),
            biome_arid: percentage("PercentageBiomeArid", default.biome_arid),
            biome_temperate: percentage("PercentageBiomeTemperate", default.biome_temperate),
            biome_tundra: percentage("PercentageBiomeTundra", default.biome_tundra),
            biome_arctic: percentage("PercentageBiomeArctic", default.biome_arctic),
            biome_jungle: percentage("PercentageBiomeJungle", default.biome_jungle),
        },
    })
}
