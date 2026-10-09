//! `MAPX_ROADSIDE_STREAM=<path>` — one record per candidate [`super::place`] scored, in call order,
//! for `scripts/capture/roadside_diff.py` to align against the game's `roadside-<order>.json`
//! (`probe/RoadsideTrace.cs`). The first differing record names the candidate and the gate.

use std::io::Write;

use crate::stagekit::monument::placement::Funnel;
use crate::unity::quat::Quat;
use crate::unity::Vec3;

pub(crate) struct Stream {
    out: std::io::BufWriter<std::fs::File>,
}

impl Stream {
    pub(crate) fn open(path: Option<&std::path::Path>) -> Option<Stream> {
        let path = path?;
        let file = std::fs::File::create(path)
            .unwrap_or_else(|e| panic!("MAPX_ROADSIDE_STREAM {path:?}: {e}"));
        Some(Stream { out: std::io::BufWriter::new(file) })
    }

    /// `reached` is how far down the gate chain the candidate got, in the comparer's units: 0 never
    /// reached ApplyTerrainFilters, 1-4 failed filters/anchors/placement/a later gate, 5 accepted.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn record(
        &mut self,
        round: usize,
        slot: usize,
        road: usize,
        accepted_so_far: usize,
        pos: Vec3,
        rot: Quat,
        distances: Option<(f32, f32)>,
        funnel: &Funnel,
    ) {
        let reached = if funnel.beat_best == 0 {
            0
        } else if funnel.past_filters == 0 {
            1
        } else if funnel.past_anchors == 0 {
            2
        } else if funnel.past_placement == 0 {
            3
        } else if funnel.accepted == 0 {
            4
        } else {
            5
        };
        let (same, different) = match distances {
            Some((s, d)) => (s.to_bits().to_string(), d.to_bits().to_string()),
            None => ("null".into(), "null".into()),
        };
        writeln!(
            self.out,
            "[{round},{slot},{accepted_so_far},[{},{},{}],[{},{},{},{}],{same},{different},{reached},{road}]",
            pos.x.to_bits(),
            pos.y.to_bits(),
            pos.z.to_bits(),
            rot.x.to_bits(),
            rot.y.to_bits(),
            rot.z.to_bits(),
            rot.w.to_bits(),
        )
        .expect("MAPX_ROADSIDE_STREAM write");
    }
}
