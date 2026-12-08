//! The flags of the post-generation ops (`generate --post`, `worldgen-lab post|post-check`).

use std::path::{Path, PathBuf};

pub(super) const POST_USAGE: &str = "  worldgen-lab post        --input IN.map --post OPS.json --out OUT.map [--rules DIR] [--names FILE]
  worldgen-lab post-check  --input IN.map --truth OUT.map --post OPS.json [--rules DIR] [--names FILE]

  post applies the ops to IN.map, writes OUT.map and checks every op's invariant; post-check checks
  an OUT.map made elsewhere (e.g. `generate --post`) against the IN.map it came from. `generate
  --post OPS.json` applies them before the .map is written. --rules is a rules trace holding
  monuments.json/decor.json (default: the build's artefacts); --names adds an {\"id\": \"path\"} table.
  Format and invariants: docs/guides/CUSTOM-POSTPROCESS.md.";

#[derive(Default)]
pub struct PostArgs {
    pub ops: Option<PathBuf>,
    pub names: Option<PathBuf>,
}

impl PostArgs {
    pub fn take(&mut self, flag: &str, value: &mut dyn FnMut() -> Result<String, String>) -> Result<bool, String> {
        match flag {
            "--post" => self.ops = Some(PathBuf::from(value()?)),
            "--names" => self.names = Some(PathBuf::from(value()?)),
            _ => return Ok(false),
        }
        Ok(true)
    }

    pub fn names(&self) -> Option<&Path> {
        self.names.as_deref()
    }
}
