//! The invariant checker: replays the ops over the input one at a time, checks each op's stated
//! invariant on its own before/after pair, then checks the end state is a well-formed `.map` and,
//! when given the produced output, that it is the replay's end state byte for byte.
//!
//! Per-op invariants (and what each op must leave untouched) are listed in
//! docs/guides/CUSTOM-POSTPROCESS.md.

mod prefabs;
mod terrain;

use crate::formats::mapfile::{proto, WorldData};

use super::catalog::Catalog;
use super::ops::PostOps;
use super::{geom, step, steps, Op};

pub struct Verdict {
    pub op: String,
    pub failures: Vec<String>,
    pub notes: Vec<String>,
}

impl Verdict {
    pub fn pass(&self) -> bool {
        self.failures.is_empty()
    }
}

#[derive(Default)]
pub(super) struct Findings {
    pub failures: Vec<String>,
    pub notes: Vec<String>,
}

impl Findings {
    pub fn fail(&mut self, message: String) {
        // A broken op tends to break every cell; the first few say everything.
        if self.failures.len() < 8 {
            self.failures.push(message);
        }
    }
}

pub fn run(input: &WorldData, output: Option<&WorldData>, ops: &PostOps, catalog: &Catalog) -> Vec<Verdict> {
    let mut verdicts = Vec::new();
    let mut state = input.clone();
    for op in steps(ops) {
        let before = state.clone();
        let mut findings = Findings::default();
        match step(&mut state, op, ops.seed, catalog) {
            Ok(summary) => {
                findings.notes.push(summary);
                untouched(op, &before, &state, &mut findings);
                match op {
                    Op::Remove(_, _) | Op::Thin(_, _) => prefabs::removal(op, &before, &state, catalog, &mut findings),
                    Op::Custom(rule) => prefabs::custom(rule, &before, &state, catalog, &mut findings),
                    Op::Flatten(rule) => terrain::flatten(rule, &before, &state, catalog, &mut findings),
                    Op::Heightmap(r) => terrain::heights(r, &before, &state, &mut findings),
                    Op::Splatmap(r) => terrain::splats(r, &before, &state, &mut findings),
                }
            }
            Err(e) => findings.fail(format!("the op refused: {e}")),
        }
        verdicts.push(Verdict { op: op.label(), failures: findings.failures, notes: findings.notes });
    }
    let mut end = Findings::default();
    structure(&state, &mut end);
    if let Some(output) = output {
        if proto::serialize(output) != proto::serialize(&state) {
            end.fail("the output is not the replay of these ops over the input".into());
        } else {
            end.notes.push("output == replay of the ops over the input".into());
        }
    }
    verdicts.push(Verdict { op: "end state".into(), failures: end.failures, notes: end.notes });
    verdicts
}

/// What each op may write: prefab ops only the prefab list, terrain ops only their layers.
fn untouched(op: Op, before: &WorldData, after: &WorldData, findings: &mut Findings) {
    let touches: &[&str] = match op {
        Op::Remove(..) | Op::Thin(..) | Op::Custom(_) => &[],
        Op::Flatten(_) => &super::flatten::LAYERS,
        Op::Heightmap(_) => &super::resample::HEIGHT_LAYERS,
        Op::Splatmap(_) => &["splat", "biome", "alpha", "topology"],
    };
    let prefab_op = matches!(op, Op::Remove(..) | Op::Thin(..) | Op::Custom(_));
    if !prefab_op && !prefabs::same_list(&before.prefabs, &after.prefabs) {
        findings.fail("the prefab list changed".into());
    }
    if before.size != after.size {
        findings.fail("the world size changed".into());
    }
    let names = |w: &WorldData| w.maps.iter().map(|m| m.name.clone()).collect::<Vec<_>>();
    if names(before) != names(after) {
        findings.fail("the set or order of layers changed".into());
    }
    for map in &before.maps {
        if !touches.contains(&map.name.as_str()) && geom::layer(after, &map.name) != Some(map.data.as_slice()) {
            findings.fail(format!("layer {} changed", map.name));
        }
    }
    let paths = |w: &WorldData| proto::serialize(&WorldData { paths: w.paths.clone(), ..Default::default() });
    if paths(before) != paths(after) {
        findings.fail("the path list changed".into());
    }
}

/// What `WorldSetup` needs to load the map: the seven layers, a square height grid shared by
/// `terrain`, and every side layer at the splat resolution.
pub(super) fn structure(world: &WorldData, findings: &mut Findings) {
    for name in ["terrain", "height", "splat", "biome", "topology", "alpha", "water"] {
        if geom::layer(world, name).is_none() {
            findings.fail(format!("layer {name} is missing"));
        }
    }
    let len = |name| geom::layer(world, name).map_or(0, <[u8]>::len);
    let Some(hres) = geom::side(len("height"), 1, 2) else {
        findings.fail(format!("height: {} bytes is not a square i16 grid", len("height")));
        return;
    };
    if len("terrain") != len("height") {
        findings.fail(format!("terrain is {} bytes, height {}: the server sizes from height and loads terrain", len("terrain"), len("height")));
    }
    if len("water") != 0 && len("water") != len("height") {
        findings.fail(format!("water is {} bytes, height {}", len("water"), len("height")));
    }
    let Some(sres) = geom::side(len("splat"), 8, 1) else {
        findings.fail(format!("splat: {} bytes is not 8 square planes", len("splat")));
        return;
    };
    let cells = sres * sres;
    if len("biome") == 0 || len("biome") % cells != 0 {
        findings.fail(format!("biome: {} bytes is not whole {sres}x{sres} planes", len("biome")));
    }
    for (name, want) in [("topology", cells * 4), ("alpha", cells)] {
        if len(name) != 0 && len(name) != want {
            findings.fail(format!("{name}: {} bytes, want {want} at splat resolution {sres}", len(name)));
        }
    }
    findings.notes.push(format!("height {hres}x{hres}, splat {sres}x{sres}, {} prefabs, {} paths", world.prefabs.len(), world.paths.len()));
}
