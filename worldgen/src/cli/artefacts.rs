//! What `generate` reads when no `--schedule` trace is given: the build-keyed artefacts
//! (`artefacts/<build>/`, from `task artefacts`) and bakes (`bakes/<build>/`, from `task bake`), the
//! build being the one installed at `RUST_SERVER_DIR`. Layout: docs/guides/QUICKSTART.md.
//!
//! The artefact directories are shaped like the traces they replace — `schedule/` like a schedule
//! trace, `rules/` like the trace collection with only its asset dumps left — so the library
//! resolves them through the same sibling searches, and `generate`'s work directory lands in
//! `rules/` exactly as it lands beside a rules trace.

use std::path::{Path, PathBuf};

use worldgen::runtime::inputs::{Bakes, Inputs};

use super::env;

/// One preflight finding. Only `Missing` stops a run.
pub enum Verdict {
    Ok,
    Warn(String),
    Missing(String),
}

pub struct Check {
    pub what: String,
    pub verdict: Verdict,
}

impl Check {
    pub fn of(what: impl Into<String>, problem: Option<String>) -> Check {
        Check { what: what.into(), verdict: problem.map_or(Verdict::Ok, Verdict::Missing) }
    }

    pub fn warn(what: impl Into<String>, warning: String) -> Check {
        Check { what: what.into(), verdict: Verdict::Warn(warning) }
    }

    pub fn missing(&self) -> bool {
        matches!(self.verdict, Verdict::Missing(_))
    }
}

/// The checkout this binary was built from — the default home of `artefacts/` and `bakes/`.
fn checkout() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).parent().map_or_else(|| PathBuf::from("."), Path::to_path_buf)
}

/// `MAPX_ARTEFACTS`, else `<checkout>/artefacts`.
pub fn artefacts_root() -> PathBuf {
    std::env::var_os("MAPX_ARTEFACTS").map_or_else(|| checkout().join("artefacts"), PathBuf::from)
}

/// `MAPX_BAKES`, else `<checkout>/bakes`.
pub fn bakes_root() -> PathBuf {
    std::env::var_os("MAPX_BAKES").map_or_else(|| checkout().join("bakes"), PathBuf::from)
}

/// `"buildid"` from the install's app manifest — never steamcmd's exit code. A `force_install_dir`
/// install keeps it in `<server>/steamapps`, a library install two directories up (as `bake.sh`).
pub fn server_build(server: &Path) -> Result<String, String> {
    if !server.is_dir() {
        return Err(format!("{} does not exist — install RustDedicated with steamcmd (app 258550, \
                            +force_install_dir) and set RUST_SERVER_DIR to it", server.display()));
    }
    let candidates =
        [server.join("steamapps/appmanifest_258550.acf"), server.join("../../appmanifest_258550.acf")];
    let acf = candidates.iter().find(|p| p.is_file()).ok_or_else(|| {
        format!("no appmanifest_258550.acf at {} or two directories up — RUST_SERVER_DIR must be a \
                 steamcmd install of RustDedicated", candidates[0].display())
    })?;
    let text = std::fs::read_to_string(acf).map_err(|e| format!("{}: {e}", acf.display()))?;
    text.lines()
        .find_map(|line| {
            let mut quoted = line.split('"').skip(1).step_by(2);
            (quoted.next() == Some("buildid")).then(|| quoted.next().map(str::to_string)).flatten()
        })
        .filter(|id| !id.is_empty())
        .ok_or_else(|| format!("{}: no \"buildid\"", acf.display()))
}

/// Each bake slot of [`Bakes`] with the file `task bake` writes it to. `monuments_bundle` is not a
/// bake: it already defaults to the server install's.
fn bake_slots(bakes: &mut Bakes) -> [(&mut Option<PathBuf>, &'static str); 8] {
    [
        (&mut bakes.env_volumes, "env_volumes.json"),
        (&mut bakes.height_maps, "height_maps.json"),
        (&mut bakes.dungeon_parts, "dungeon_parts.json"),
        (&mut bakes.path_connects, "path_connects.json"),
        (&mut bakes.dungeon_base, "dungeon_base.json"),
        (&mut bakes.footprints, "footprints.json"),
        (&mut bakes.path_meshes, "path_meshes.json"),
        (&mut bakes.placements, "placements.bin"),
    ]
}

/// Points every input `--schedule`, `--rules` and the `MAPX_*` variables left unset at the build's
/// artefacts and bakes, and reports what is absent. Returns the build it resolved, if any.
pub fn fill(inputs: &mut Inputs) -> (Option<String>, Vec<Check>) {
    let server = PathBuf::from(env::server_dir());
    let mut checks = vec![Check::of(
        format!("RustNative.dll  {}", inputs.dll),
        (!Path::new(&inputs.dll).is_file()).then(|| "not found — install RustDedicated (steamcmd app 258550) \
            and set RUST_SERVER_DIR to it".to_string()),
    )];
    let installed = server_build(&server);
    let chosen = std::env::var("MAPX_BUILD").ok();
    checks.push(match &installed {
        Ok(id) => Check::of(format!("server build  {id} at {}", server.display()), None),
        Err(problem) if chosen.is_some() => Check::warn(format!("server build  {}", server.display()), problem.clone()),
        Err(problem) => Check::of(format!("server build  {}", server.display()), Some(problem.clone())),
    });
    let build = match (chosen, installed) {
        (Some(chosen), Ok(installed)) if chosen != installed => {
            checks.push(Check::warn(
                format!("build  {chosen} (MAPX_BUILD)"),
                format!("the install is {installed}: a vintage cross, exact only while that build's \
                         RustNative.dll and bundles agree with {chosen}'s"),
            ));
            chosen
        }
        (Some(chosen), _) => chosen,
        (None, Ok(installed)) => installed,
        (None, Err(_)) => return (None, checks),
    };

    let dir = artefacts_root().join(&build);
    let manifest = Manifest::read(&dir);
    let absent: Vec<String> = match &manifest {
        Ok(manifest) => manifest.files.iter().filter(|f| !dir.join(f).is_file()).cloned().collect(),
        Err(problem) => vec![problem.clone()],
    };
    checks.push(Check::of(
        format!("artefacts  {}", dir.display()),
        (!absent.is_empty()).then(|| artefact_remedy(&build, &absent)),
    ));

    let baked = bakes_root().join(&build);
    let mut missing = Vec::new();
    for (slot, file) in bake_slots(&mut inputs.bakes) {
        let path = slot.get_or_insert_with(|| baked.join(file));
        if !path.is_file() {
            // Named by file when it is the default location, so a wholly absent bake reads as one line.
            missing.push(path.strip_prefix(&baked).unwrap_or(path).display().to_string());
        }
    }
    if let Some(heights) = &inputs.bakes.height_maps {
        let hulls = heights.with_file_name("convex_hulls.json");
        if heights.is_file() && !hulls.is_file() {
            missing.push(format!("{} (worldgen-lab cook-convex)", hulls.display()));
        }
    }
    checks.push(Check::of(
        format!("bakes  {}", baked.display()),
        (!missing.is_empty()).then(|| format!(
            "missing {} — run `task bake` against this install (it writes bakes/{build}/; MAPX_BAKES \
             or the MAPX_* variables point elsewhere)", missing.join(", "))),
    ));

    if let Ok(manifest) = manifest {
        let rules = dir.join("rules");
        inputs.schedule.get_or_insert_with(|| dir.join("schedule"));
        inputs.rules.trace.get_or_insert_with(|| rules.join(&manifest.rules_pin));
        inputs.rules.pin.get_or_insert_with(|| rules.join(&manifest.rules_pin));
        inputs.rules.asset_rules.get_or_insert_with(|| rules.join(&manifest.asset_rules_pin).join("assetrules.json"));
    }
    (Some(build), checks)
}

/// `manifest.json`, as `scripts/bake/artefacts.py` writes it.
pub struct Manifest {
    /// Every file the artefact holds, relative to its directory.
    pub files: Vec<String>,
    /// `rules/<pin>`: the capture `MAPX_RULES_TRACE` named when these tables were traces.
    pub rules_pin: String,
    /// `rules/<pin>/assetrules.json`: likewise for `MAPX_ASSET_RULES`.
    pub asset_rules_pin: String,
    /// Sizes the schedule was checked identical at.
    pub sizes: Vec<u32>,
}

impl Manifest {
    pub fn read(dir: &Path) -> Result<Manifest, String> {
        let path = dir.join("manifest.json");
        let text = std::fs::read_to_string(&path).map_err(|_| "manifest.json".to_string())?;
        let root = worldgen::formats::json::parse(&text).map_err(|e| format!("{}: {e}", path.display()))?;
        let pin = |key: &str| {
            root.get("pins").and_then(|p| p.get(key)).and_then(|v| v.string()).map(str::to_string)
                .ok_or_else(|| format!("{}: no pins.{key}", path.display()))
        };
        let files = match root.get("sha256") {
            Some(worldgen::formats::json::Value::Object(entries)) => entries.keys().cloned().collect(),
            _ => return Err(format!("{}: no sha256 file list", path.display())),
        };
        let mut sizes: Vec<u32> = root
            .get("schedule")
            .and_then(|s| s.get("verifiedAgainst"))
            .map(|v| v.array().iter().filter_map(|row| row.get("size")?.i64()).map(|s| s as u32).collect())
            .unwrap_or_default();
        sizes.sort_unstable();
        sizes.dedup();
        Ok(Manifest { files, rules_pin: pin("rules")?, asset_rules_pin: pin("assetRules")?, sizes })
    }
}

fn artefact_remedy(build: &str, absent: &[String]) -> String {
    let have: Vec<String> = std::fs::read_dir(artefacts_root())
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.path().join("manifest.json").is_file())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    let have = if have.is_empty() { "none".to_string() } else { have.join(", ") };
    format!(
        "missing {} — the schedule and rule tables are per build. Artefacts on disk: {have}. Either \
         run an install of one of those builds (RUST_SERVER_DIR), or bring {build} up: capture and \
         verify it (task probe:run, docs/guides/PROBE-RUNBOOK.md), then `task artefacts -- --build {build}`",
        absent.join(", "),
    )
}
