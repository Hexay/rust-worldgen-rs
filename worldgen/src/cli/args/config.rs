//! `generate`'s world-settings flags. Semantics: docs/guides/CUSTOM-GENERATOR.md.

use std::path::PathBuf;

pub(super) const CONFIG_USAGE: &str = "  worldgen generate ... [--custom SETTINGS.json | --world-config WORLDCONFIG.json]
                    [--overrides OVERRIDES.json] [--validate-only]

  --custom takes a RustMaps CustomMapSettings document; --world-config the game's own WorldConfig
  JSON, as `+world.configfile` reads it. A member this build cannot honour is refused by JSON pointer,
  never ignored: `unsupported custom setting: <path>[, ...]`, exit 2 (an `error` event under
  --progress jsonl). --overrides takes a mapx-overrides/1 file, the one the probe applies
  (docs/guides/CUSTOM-CAPTURES.md); it cannot join a --custom file that itself needs overrides.
  --validate-only stops after that check — no stage runs and no server DLL is
  needed — and ends in `{\"event\":\"done\",\"map\":null}`, exit 0. With --out FILE.map the settings the
  run used are written beside it as FILE.settings.json. See docs/guides/CUSTOM-GENERATOR.md.";

#[derive(Default)]
pub struct ConfigArgs {
    pub custom: Option<PathBuf>,
    pub world_config: Option<PathBuf>,
    pub overrides: Option<PathBuf>,
    pub validate_only: bool,
}

impl ConfigArgs {
    /// Whether `flag` is one of these; `value` yields its argument.
    pub fn take(&mut self, flag: &str, value: &mut dyn FnMut() -> Result<String, String>) -> Result<bool, String> {
        match flag {
            "--custom" => self.custom = Some(PathBuf::from(value()?)),
            "--world-config" => self.world_config = Some(PathBuf::from(value()?)),
            "--overrides" => self.overrides = Some(PathBuf::from(value()?)),
            "--validate-only" => self.validate_only = true,
            _ => return Ok(false),
        }
        Ok(true)
    }

    pub fn is_set(&self) -> bool {
        self.custom.is_some() || self.world_config.is_some() || self.overrides.is_some() || self.validate_only
    }

    pub(super) fn check(&self, command: &str) -> Result<(), String> {
        if self.is_set() && command != "generate" {
            return Err("--custom, --world-config, --overrides and --validate-only are generate flags".to_string());
        }
        if self.custom.is_some() && self.world_config.is_some() {
            return Err("--custom and --world-config are exclusive: pick one settings file".to_string());
        }
        if self.validate_only && self.custom.is_none() && self.world_config.is_none() && self.overrides.is_none() {
            return Err("--validate-only needs --custom, --world-config or --overrides".to_string());
        }
        Ok(())
    }
}
