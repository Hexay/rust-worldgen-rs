//! Scoring what a stage produced against the `-out` snapshot, and the verdict line.

use std::path::Path;

use worldgen::stagekit::path::PathList;
use worldgen::stagekit::{SpawnClaim, StageOut};
use worldgen::{oracle::verify, terrain::maps};

use super::super::args::Args;
use super::super::common::fail;
use super::exec::Env;

/// What the run could and could not actually score. A claim the capture holds no truth for, and a
/// claim whose truth never differs from the input, are both untested — see [`Tally::print_verdict`].
#[derive(Default)]
struct Tally {
    failures: usize,
    unscored: Vec<String>,
    scored: usize,
    vacuous: Vec<String>,
}

/// Returns the failure count.
pub(super) fn score_and_print_verdict(
    args: &Args,
    env: &Env,
    trace: &Path,
    input_dir: &Path,
    truth_dir: &Path,
    produced: StageOut,
) -> usize {
    let mut tally = Tally::default();

    // --out writes what the port produced, in the snapshot's own layout, so a residual can be
    // localised against the game's bytes instead of only counted. Without it the only handle on a
    // miss is "N bytes differ, first at offset M", which cannot answer *where* or *which prefab*.
    if let Some(dir) = &args.out {
        if let Err(e) = std::fs::create_dir_all(dir) {
            fail(&format!("--out {}: {e}", dir.display()));
        }
    }
    let mut check = |name: &str, actual: Vec<u8>, element: usize| {
        tally.score_layer(args.out.as_deref(), truth_dir, input_dir, name, actual, element)
    };

    if let Some(height) = produced.height {
        check("height", maps::to_bytes_i16(&height), 2);
    }
    if let Some(water) = produced.water {
        check("water", maps::to_bytes_i16(&water), 2);
    }
    if let Some(topology) = produced.topology {
        let bytes = topology.iter().flat_map(|v| v.to_le_bytes()).collect();
        check("topology", bytes, 4);
    }
    if let Some(biome) = produced.biome {
        check("biome", biome, 1);
    }
    if let Some(splat) = produced.splat {
        check("splat", splat, 1);
    }
    if let Some(alpha) = produced.alpha {
        check("alpha", alpha, 1);
    }
    if let Some(placement) = produced.placement {
        check("placement", placement.into_iter().map(u8::from).collect(), 1);
    }

    // Mesh chunks act only when ProcessProceduralObjects runs them, so no snapshot at this order holds
    // their truth; that stage's replay scores them. Counting them as scored printed `bit-exact` on nothing.
    if !produced.procedural.is_empty() {
        println!("  procedural {} chunks — scored downstream at ProcessProceduralObjects, not here", produced.procedural.len());
        tally.unscored.push("procedural".to_string());
    }

    tally.score_paths(truth_dir, &produced.paths);
    if let Some(claim) = &produced.prefabs {
        tally.score_prefabs(trace, claim, env.debug.spawn_blame);
    }

    // Before the verdict, and printed on a pass as well as a failure: a note explains a residual
    // when there is one, and warns that a `bit-exact` was reached on a fallback when there is not.
    worldgen::runtime::degraded::report("  ");

    tally.print_verdict();
    tally.failures
}

impl Tally {
    fn score_layer(
        &mut self,
        out: Option<&Path>,
        truth_dir: &Path,
        input_dir: &Path,
        name: &str,
        actual: Vec<u8>,
        element: usize,
    ) {
        if let Some(dir) = out {
            if let Err(e) = std::fs::write(dir.join(format!("{name}.bin")), &actual) {
                println!("  {name:9} --out failed: {e}");
            }
        }
        match std::fs::read(truth_dir.join(format!("{name}.bin"))) {
            Ok(expected) => {
                self.scored += 1;
                if !verify::layer(name, &actual, &expected, element) {
                    self.failures += 1;
                } else if std::fs::read(input_dir.join(format!("{name}.bin")))
                    .map(|before| before == expected)
                    .unwrap_or(false)
                {
                    // The game did not move this layer either, so matching it proves nothing.
                    self.vacuous.push(name.to_string());
                }
            }
            // The port claims a layer the capture does not hold: untestable, and worth saying so
            // loudly rather than counting as a pass.
            Err(_) => {
                println!("  {name:9} no {name}.bin in the -out snapshot");
                self.unscored.push(name.to_string());
            }
        }
    }

    // Paths are diffed per kind rather than as bytes: path::dump::diff reports which path, which node
    // and by how many ulps, where a byte count would only say the dump differs.
    fn score_paths(&mut self, truth_dir: &Path, paths: &[(&'static str, Vec<PathList>)]) {
        for (kind, ours) in paths {
            match worldgen::stagekit::path::dump::read(truth_dir, kind) {
                Ok(truth) => {
                    self.scored += 1;
                    self.failures += worldgen::stagekit::path::dump::diff(kind, ours, &truth);
                }
                Err(message) => {
                    println!("  {kind:9} no path truth: {message}");
                    self.unscored.push((*kind).to_string());
                }
            }
        }
    }

    // Prefabs are diffed per spawn: this tier's stages move no layer at all, so a byte count would
    // have nothing to count. The truth is the run-level dump filtered to the stage's own folders.
    fn score_prefabs(&mut self, trace: &Path, claim: &SpawnClaim, spawn_blame: bool) {
        match worldgen::oracle::spawndump::truth(trace, &claim.folders) {
            Ok(truth) => {
                self.scored += 1;
                self.failures += worldgen::oracle::spawndump::diff(&claim.spawned, &truth, spawn_blame);
                // Zero spawns matching zero spawns is a satisfied oracle that tested nothing.
                if truth.is_empty() && claim.spawned.is_empty() {
                    self.vacuous.push("prefabs".to_string());
                }
            }
            Err(message) => {
                println!("  prefabs   no spawn truth: {message}");
                self.failures += 1;
            }
        }
    }

    // Green for the wrong reason is worse than red: `verify.ps1` maps each marker to a SKIP row, so
    // they are reported as untested rather than counted as passes.
    // A claim the capture cannot score is only fatal when it is the ONLY claim: GenerateRailRing at
    // size 1000 scores `placement` bit-exact and has no Rail path truth, and that row is real
    // evidence that must not be thrown away. Partial coverage stays a pass and says what it missed.
    fn print_verdict(&self) {
        let Tally { failures, unscored, scored, vacuous } = self;
        let scored = *scored;
        if *failures == 0 {
            if !unscored.is_empty() && scored == 0 {
                println!("UNSCORED  the capture holds no truth for: {}", unscored.join(", "));
            } else if scored > 0 && vacuous.len() == scored {
                println!("VACUOUS  claimed {} — none differ from the -in snapshot", vacuous.join(", "));
            } else {
                if !unscored.is_empty() {
                    println!("PARTIAL  scored {scored}, no truth for: {}", unscored.join(", "));
                }
                println!("bit-exact");
            }
        }
    }
}
