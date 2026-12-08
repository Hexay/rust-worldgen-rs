//! `--custom` / `--world-config` / `--overrides` / `--post`: the `WorldConfig`, field overrides and
//! post-ops the run uses, and their record beside the map. Contract and file shape:
//! docs/guides/CUSTOM-GENERATOR.md.

use std::path::{Path, PathBuf};

use worldgen::formats::json::{self, object, Value};
use worldgen::formats::worldconfig;
use worldgen::postprocess::{self, PostOps};
use worldgen::runtime::config::WorldConfig;
use worldgen::runtime::overrides::{self, Overrides};

use super::super::args::Args;
use super::super::env::FromEnv;
use super::progress::Progress;

pub struct Settings {
    source: &'static str,
    custom: Option<Value>,
    /// What `+world.configfile` must hold for the game to build the same world; `None` for vanilla,
    /// which is a server started without one.
    file: Option<WorldConfig>,
    /// `World.Config` as the stages read it: `file` loaded, then the static overrides.
    pub loaded: WorldConfig,
    /// `--custom`'s stage/prefab/static writes, or the `--overrides` file: the probe's `-Overrides`.
    pub overrides: Overrides,
    /// Applied to the finished world: `--custom`'s class C members, or the `--post` file.
    pub post: PostOps,
}

/// Reads and checks the settings files, or ends the process: [`Progress::reject`] for settings this
/// build refuses, [`Progress::fail`] for a file it cannot read.
pub fn load(args: &Args, progress: Progress) -> Settings {
    let post_file = args.post.ops.as_deref()
        .map(|path| postprocess::parse::file(path).unwrap_or_else(|e| progress.fail(&format!("--post: {e}"))));
    let mut settings = world(args, progress);
    if let Some(ops) = post_file {
        if !settings.post.is_noop() {
            progress.reject("--post cannot be combined with a --custom file that sets post-processing members");
        }
        settings.post = ops;
    }
    if let Some(path) = &args.config.overrides {
        if !settings.overrides.is_empty() {
            progress.reject("--overrides cannot be combined with a --custom file that sets stage or prefab members");
        }
        settings.overrides = overrides::parse(&read(path, progress))
            .unwrap_or_else(|e| progress.reject(&format!("invalid overrides: {e}")));
    }
    settings.loaded = settings.overrides.world_config(&settings.loaded);
    settings
}

fn read(path: &Path, progress: Progress) -> String {
    std::fs::read_to_string(path).unwrap_or_else(|e| progress.fail(&format!("{}: {e}", path.display())))
}

fn world(args: &Args, progress: Progress) -> Settings {
    if let Some(path) = &args.config.custom {
        let text = read(path, progress);
        let ctx = worldgen::custom::Context::from_env(args);
        let plan = worldgen::custom::plan(&text, &ctx).unwrap_or_else(|e| progress.reject(&e.to_string()));
        let post = worldgen::custom::adapt::ops(&plan.post, args.seed, &ctx).unwrap_or_else(|e| progress.fail(&e));
        // `plan` parsed it, so this cannot fail.
        let custom = json::parse(&text).ok();
        return Settings {
            source: "custom",
            custom,
            file: Some(plan.world_config_file),
            loaded: plan.world_config,
            overrides: plan.stage_overrides,
            post,
        };
    }
    let (post, overrides) = (PostOps::default(), Overrides::default());
    if let Some(path) = &args.config.world_config {
        let raw = worldconfig::parse(&read(path, progress))
            .unwrap_or_else(|e| progress.reject(&format!("invalid world config: {e}")));
        return Settings { source: "world-config", custom: None, loaded: raw.loaded(), file: Some(raw), overrides, post };
    }
    Settings { source: "vanilla", custom: None, file: None, loaded: WorldConfig::default(), overrides, post }
}

/// `maps/x.map` → `maps/x.settings.json`.
pub fn path_beside(map: &Path) -> PathBuf {
    map.with_extension("settings.json")
}

impl Settings {
    /// `post` is in the `--post` file format, so `worldgen-lab post-check --post` takes it as is;
    /// `stageOverrides` is a `mapx-overrides/1` document, the probe's `-Overrides` file as is;
    /// `postApplied` is what each op reported.
    pub fn write_beside(&self, map: &Path, applied: &[String]) -> Result<PathBuf, String> {
        let path = path_beside(map);
        let post = if self.post.is_noop() { Value::Null } else { postprocess::parse::to_value(&self.post) };
        let stage_overrides = if self.overrides.is_empty() { Value::Null } else { self.overrides.to_value() };
        let record = object([
            ("source", Value::String(self.source.to_string())),
            ("custom", self.custom.clone().unwrap_or(Value::Null)),
            ("worldConfigFile", self.file.as_ref().map_or(Value::Null, worldconfig::to_value)),
            ("worldConfig", worldconfig::to_value(&self.loaded)),
            ("stageOverrides", stage_overrides),
            ("post", post),
            ("postApplied", Value::Array(applied.iter().cloned().map(Value::String).collect())),
        ]);
        std::fs::write(&path, record.to_json() + "\n").map_err(|e| format!("{}: {e}", path.display()))?;
        Ok(path)
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_settings_file_replaces_the_map_extension() {
        let beside = super::path_beside(std::path::Path::new("maps/x.map"));
        assert_eq!(beside, std::path::Path::new("maps/x.settings.json"));
    }
}
