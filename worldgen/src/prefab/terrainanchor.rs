//! `TerrainAnchor` and `TerrainAnchorEx.ApplyTerrainAnchors` — the gate that decides whether a
//! monument's footprint sits on terrain it can legally sit on, and drops it to the right height.
//!
//! It is both a filter and a mutation: it returns false when the anchors cannot agree on a height,
//! and otherwise writes `pos.y`. `PlaceMonuments` calls it after scoring but before `CheckPlacement`.

use crate::formats::json::Value;
use crate::unity::quat::{self, Quat};
use crate::terrain::sample::Sampler;
use crate::prefab::spawnfilter::SpawnFilter;
use crate::unity::{self, v3, Vec3};

#[derive(Clone, Copy, Debug)]
pub struct TerrainAnchor {
    pub(crate) extents: f32,
    pub(crate) offset: f32,
    pub(crate) radius: f32,
    pub(crate) slope_scale: f32,
    pub(crate) world_position: Vec3,
}

impl Band {
    /// The band as offsets from the anchor's arm, which is what the walk intersects.
    fn relative(&self, arm_y: f32) -> (f32, f32) {
        ((self.min as f64 - arm_y as f64) as f32, (self.max as f64 - arm_y as f64) as f32)
    }
}

/// `Apply`'s first line, which depends on the rotation alone.
fn tilt(rot: Quat) -> f32 {
    unity::inverse_lerp(0.0, 90.0, unity::UP.angle(rot.rotate(unity::UP)))
}

/// The band of heights one anchor will accept, relative to the terrain under it.
struct Band {
    height: f32,
    min: f32,
    max: f32,
}

impl TerrainAnchor {
    /// `TerrainAnchor.Apply`. `num`, `num2` and `num3` are `float` locals, so each narrows once.
    /// `tilt` is [`tilt`] of the walk's rotation, taken once per walk rather than once per anchor.
    fn apply(&self, sampler: &Sampler, pos: Vec3, scale: Vec3, tilt: f32) -> Band {
        let slope = (1.0 + self.slope_scale as f64 * tilt as f64) as f32;
        let extents = (self.extents as f64 * scale.y as f64 * slope as f64) as f32;
        let offset = (self.offset as f64 * scale.y as f64 * slope as f64) as f32;

        let height = sampler.get_height(pos);
        let mut band = Band {
            height,
            min: (height as f64 - offset as f64 - extents as f64) as f32,
            max: (height as f64 - offset as f64 + extents as f64) as f32,
        };
        if !(self.radius > 0.0) {
            return band;
        }

        // The bounds are inclusive on both ends and are *not* clamped to the map — the sampler's
        // own index clamp is what keeps them in range, exactly as in the game.
        let index = |norm: f32| sampler.height_index(norm);
        let x0 = index(sampler.normalize_x((pos.x as f64 - self.radius as f64) as f32));
        let x1 = index(sampler.normalize_x((pos.x as f64 + self.radius as f64) as f32));
        let z0 = index(sampler.normalize_z((pos.z as f64 - self.radius as f64) as f32));
        let z1 = index(sampler.normalize_z((pos.z as f64 + self.radius as f64) as f32));
        for z in z0..=z1 {
            for x in x0..=x1 {
                if band.max < band.min {
                    return band;
                }
                let sample = sampler.get_height_at(x, z);
                band.min = unity::max(band.min, (sample as f64 - offset as f64 - extents as f64) as f32);
                band.max = unity::min(band.max, (sample as f64 - offset as f64 + extents as f64) as f32);
            }
        }
        band
    }
}

/// `TerrainAnchorMode`. Only the arm changes — the walk, the rejects and the 1 m floor are shared.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub(crate) enum AnchorMode {
    /// The mean anchor height, clamped. What `PlaceMonuments` and every `PlaceDecorUniform`
    /// instance in the corpus use.
    #[default]
    MinimizeError,
    MinimizeMovement,
    /// The C# `switch` has no case for this — it is the `default` arm, `pos.y = num3`. Every
    /// `PlaceCliffsUniform` instance uses it.
    MaximizeHeight,
}

impl AnchorMode {
    /// The probe writes the enum by name; absent is the field default, an unknown name an error.
    pub(crate) fn parse(name: Option<&str>) -> Result<AnchorMode, String> {
        match name {
            None | Some("MinimizeError") => Ok(AnchorMode::MinimizeError),
            Some("MinimizeMovement") => Ok(AnchorMode::MinimizeMovement),
            Some("MaximizeHeight") => Ok(AnchorMode::MaximizeHeight),
            Some(other) => Err(format!("unknown TerrainAnchorMode '{other}'")),
        }
    }
}

/// `TerrainAnchorEx.ApplyTerrainAnchors`, `TerrainAnchorMode.MinimizeError` — the mode
/// `PlaceMonuments` gets by calling the overload that omits the argument.
///
/// Returns false to reject the candidate; on success `pos.y` is the clamped mean anchor height.
pub fn apply(
    anchors: &[TerrainAnchor],
    sampler: &Sampler,
    filter: Option<&SpawnFilter>,
    pos: &mut Vec3,
    rot: Quat,
    scale: Vec3,
) -> bool {
    apply_mode(anchors, sampler, filter, AnchorMode::MinimizeError, pos, rot, scale)
}

/// The five-mode overload, which the decor and cliff placers call explicitly.
#[allow(clippy::too_many_arguments)]
pub(crate) fn apply_mode(
    anchors: &[TerrainAnchor],
    sampler: &Sampler,
    filter: Option<&SpawnFilter>,
    mode: AnchorMode,
    pos: &mut Vec3,
    rot: Quat,
    scale: Vec3,
) -> bool {
    match walk(anchors, sampler, filter, *pos, rot, scale) {
        Walk::Empty => true,
        Walk::FilterReject { .. } | Walk::BandCollapse { .. } => false,
        Walk::Band { lower, upper, mean } => {
            pos.y = match mode {
                AnchorMode::MinimizeError => unity::clamp(mean, lower, upper),
                AnchorMode::MinimizeMovement => unity::clamp(pos.y, lower, upper),
                AnchorMode::MaximizeHeight => upper,
            };
            true
        }
    }
}

/// Where the anchor walk ended. `apply_mode` reduces this to a bool and a `pos.y`;
/// `worldgen-lab replay` prints it, because "the anchors rejected" and "they rejected at anchor 12 of 84 with the
/// band 3 cm wide" are different findings and only the second names a next step.
pub enum Walk {
    Empty,
    /// The global `SpawnFilter` returned zero under anchor `at` — a reject that never reaches a band.
    FilterReject { at: usize },
    /// `upper < lower` at anchor `at`: the anchors cannot agree on a height.
    BandCollapse { at: usize, lower: f32, upper: f32 },
    /// The whole array agreed. `mean` is pre-clamp — `MinimizeError`'s `total / count`.
    Band { lower: f32, upper: f32, mean: f32 },
}

/// The walk itself, shared by [`apply_mode`] and the replay diagnostics so the two cannot drift.
/// The 1 m floor is applied here, because it is part of the band the caller then clamps into.
pub fn walk(
    anchors: &[TerrainAnchor],
    sampler: &Sampler,
    filter: Option<&SpawnFilter>,
    pos: Vec3,
    rot: Quat,
    scale: Vec3,
) -> Walk {
    if anchors.is_empty() {
        return Walk::Empty;
    }

    let tilt = tilt(rot);
    let mut total = 0.0f32;
    let mut lower = f32::MIN;
    let mut upper = f32::MAX;
    for (at_index, anchor) in anchors.iter().enumerate() {
        let arm = rot.rotate(quat::scale(anchor.world_position, scale));
        let at = pos + arm;
        if let Some(filter) = filter {
            if filter.factor(sampler, sampler.normalize_x(at.x), sampler.normalize_z(at.z), true, 0.0) == 0.0 {
                return Walk::FilterReject { at: at_index };
            }
        }

        let band = anchor.apply(sampler, at, scale, tilt);
        total = (total as f64 + (band.height as f64 - arm.y as f64)) as f32;
        let (low, high) = band.relative(arm.y);
        lower = unity::max(lower, low);
        upper = unity::min(upper, high);
        if upper < lower {
            return Walk::BandCollapse { at: at_index, lower, upper };
        }
    }

    // Lets a monument that could sit anywhere below 1 m still be pushed up to 1 m, but never
    // invents headroom that the anchors did not already allow.
    if upper > 1.0 && lower < 1.0 {
        lower = 1.0;
    }
    Walk::Band { lower, upper, mean: (total as f64 / anchors.len() as f64) as f32 }
}

/// [`apply_mode`] for `MaximizeHeight` with no anchor filter, starting at the two anchors in `hint`
/// and leaving in it the pair whose bounds crossed — a collapse is always a pair, one anchor's low
/// above another's high, so the next call tries the likeliest rejecting pair first.
///
/// Exact, though `walk`'s order is load-bearing in general: with no filter and no mean, the verdict
/// is whether the max of the lows passes the min of the highs, and a running max/min that crosses
/// at some prefix has crossed for every superset — so which order finds the crossing is free. On
/// success the highs are re-folded in library order, so even a signed-zero tie resolves as `walk`'s.
/// The 1 m floor only moves `lower`, which `MaximizeHeight` discards.
pub(crate) fn maximize_height_from(
    anchors: &[TerrainAnchor],
    sampler: &Sampler,
    pos: &mut Vec3,
    rot: Quat,
    scale: Vec3,
    hint: &mut [usize; 2],
) -> bool {
    const HELD: usize = 64;
    if anchors.len() > HELD {
        return apply_mode(anchors, sampler, None, AnchorMode::MaximizeHeight, pos, rot, scale);
    }
    if anchors.is_empty() {
        return true;
    }
    let tilt = tilt(rot);
    let last = anchors.len() - 1;
    let (first, second) = (hint[0].min(last), hint[1].min(last));
    let lead = [Some(first), (second != first).then_some(second)];
    let rest = (0..anchors.len()).filter(|&i| i != first && i != second);
    let mut highs = [0f32; HELD];
    let (mut lower, mut upper) = (f32::MIN, f32::MAX);
    // Which anchor holds each running bound, so a crossing can name its pair.
    let (mut lower_at, mut upper_at) = (first, first);
    for at_index in lead.into_iter().flatten().chain(rest) {
        let anchor = &anchors[at_index];
        let arm = rot.rotate(quat::scale(anchor.world_position, scale));
        let (low, high) = anchor.apply(sampler, *pos + arm, scale, tilt).relative(arm.y);
        highs[at_index] = high;
        if low > lower {
            lower_at = at_index;
        }
        if high < upper {
            upper_at = at_index;
        }
        lower = unity::max(lower, low);
        upper = unity::min(upper, high);
        if upper < lower {
            *hint = [lower_at, upper_at];
            return false;
        }
    }
    pos.y = highs[..anchors.len()].iter().fold(f32::MAX, |upper, &high| unity::min(upper, high));
    true
}

/// Reads the `terrainAnchors` array of `monuments.json`, in library order — which is load-bearing,
/// because the `upper < lower` test can reject part-way through the walk.
pub fn read(entries: &[Value]) -> Result<Vec<TerrainAnchor>, String> {
    entries
        .iter()
        .map(|entry| {
            let float = |key: &str, fallback: f32| entry.get(key).and_then(Value::f32).unwrap_or(fallback);
            let world = entry
                .get("worldPosition")
                .and_then(Value::vec3)
                .ok_or("terrain anchor without worldPosition")?;
            Ok(TerrainAnchor {
                extents: float("Extents", 1.0),
                offset: float("Offset", 0.0),
                radius: float("Radius", 0.0),
                slope_scale: float("SlopeScale", 0.0),
                world_position: v3(world[0], world[1], world[2]),
            })
        })
        .collect()
}

#[cfg(test)]
mod tests;
