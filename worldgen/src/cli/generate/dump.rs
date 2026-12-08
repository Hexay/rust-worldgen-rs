//! `MAPX_BOUNDARY_DUMP`: the walk's state after chosen stages, written in the probe's snapshot
//! layout (`<order:03>-<Class>/height.bin`, …) so anything that reads a capture reads these too.
//! Used by scripts/media/render-gif.py.

use std::path::Path;
use std::time::Duration;

use worldgen::pipeline::{Record, Walk};
use worldgen::terrain::maps::to_bytes_i16;

/// Where the walk was when a boundary was dumped: `stage` of `total` ended, after `elapsed` of
/// stage time (the sum of stage rows, so dump writes are not counted).
pub struct Clock {
    pub stage: usize,
    pub total: usize,
    pub elapsed: Duration,
}

/// Writes the layers, `clock.txt` (`stage total seconds`) and `prefabs.tsv` (`category id x y z`,
/// world metres) for one boundary.
pub fn write(root: &Path, record: &Record, walk: &Walk, clock: &Clock) -> std::io::Result<()> {
    let dir = root.join(format!("{:03}-{}", record.order, record.class));
    std::fs::create_dir_all(&dir)?;
    std::fs::write(
        dir.join("clock.txt"),
        format!("{} {} {:.3}\n", clock.stage, clock.total, clock.elapsed.as_secs_f64()),
    )?;
    let state = &walk.state;
    std::fs::write(dir.join("height.bin"), to_bytes_i16(&state.height))?;
    std::fs::write(dir.join("topology.bin"), state.topology.iter().flat_map(|v| v.to_le_bytes()).collect::<Vec<u8>>())?;
    std::fs::write(dir.join("biome.bin"), state.biome.as_slice())?;
    std::fs::write(dir.join("splat.bin"), &state.splat)?;
    if let Some(water) = &state.water {
        std::fs::write(dir.join("water.bin"), to_bytes_i16(water))?;
    }
    if let Some(alpha) = &state.alpha {
        std::fs::write(dir.join("alpha.bin"), alpha)?;
    }
    let mut tsv = String::new();
    for prefab in &walk.prefabs {
        let p = prefab.to_map();
        tsv.push_str(&format!("{}\t{}\t{}\t{}\t{}\n", p.category, p.id, p.position.x, p.position.y, p.position.z));
    }
    std::fs::write(dir.join("prefabs.tsv"), tsv)
}
