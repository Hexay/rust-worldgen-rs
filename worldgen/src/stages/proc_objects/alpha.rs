//! The `AddToAlphaMap` half: capture or library objects, cross-checked, then rasterised.

use crate::unity::gjk::Bounds;
use crate::terrain::splatmap::{self, Eval};
use crate::unity::{v3, Vec3};

use crate::stagekit::StageCtx;
use super::raster::{self, Cell};
use super::{cells, face_points, read_dump, Object};

/// Every intermediate the dump also holds, checked against it. Returns the disagreements, so the
/// caller can report all of them rather than the first — a transform that is an ulp off shows up
/// here as four wrong points, and that is a different diagnosis from one wrong point.
pub(super) fn cross_check(object: &Object, points: &[Vec3; 4], cells: &[Cell; 4]) -> Vec<String> {
    let mut out = Vec::new();
    for i in 0..4 {
        let (ours, theirs) = (points[i], object.points[i]);
        let same = [(ours.x, theirs.x), (ours.y, theirs.y), (ours.z, theirs.z)]
            .iter()
            .all(|(a, b)| a.to_bits() == b.to_bits());
        if !same {
            out.push(format!("{} point {i}: {ours:?} vs traced {theirs:?}", object.name));
        }
        if cells[i] != object.cells[i] {
            out.push(format!(
                "{} cell {i}: {:?} vs traced {:?}",
                object.name, cells[i], object.cells[i]
            ));
        }
    }
    out
}

/// The library-composed objects against the captured ones — the oracle for [`derived_alpha`].
///
/// Matched by **name and then by nearest position**, not by index: the capture's order is Unity's
/// instantiation order and the port's is spawn order, and nothing says they agree. A derived object
/// with no captured counterpart within a metre is reported as such rather than paired with whatever
/// was closest.
///
/// Reports the OBB points, not just the transform. The transform is three numbers that can each be
/// slightly wrong in ways that cancel; the four points are what the rasteriser actually consumes.
fn cross_check_derived(ctx: &StageCtx, captured: &[Object], derived: &[Object]) -> Vec<String> {
    let mine: Vec<&Object> = derived.iter().filter(|o| o.stage_order == ctx.order).collect();
    let theirs: Vec<&Object> = captured.iter().filter(|o| o.stage_order == ctx.order).collect();
    let mut out = Vec::new();
    if mine.len() != theirs.len() {
        out.push(format!(
            "derived {} AddToAlphaMap at order {}, the capture records {}",
            mine.len(),
            ctx.order,
            theirs.len()
        ));
    }
    let res = ctx.terrain.splat_res;
    for object in &mine {
        let gap = |a: Vec3, b: Vec3| {
            ((a.x - b.x).powi(2) + (a.y - b.y).powi(2) + (a.z - b.z).powi(2)).sqrt()
        };
        let Some(best) = theirs
            .iter()
            .filter(|t| t.name == object.name)
            .min_by(|a, b| {
                gap(a.position, object.position)
                    .total_cmp(&gap(b.position, object.position))
            })
        else {
            out.push(format!("derived {} has no captured counterpart", object.name));
            continue;
        };
        let distance = gap(best.position, object.position);
        if distance > 1.0 {
            out.push(format!(
                "derived {} is {distance:.3} m from the nearest captured one, so the pairing is \
                 not trustworthy and the comparison below is skipped",
                object.name
            ));
            continue;
        }
        let ours = face_points(object);
        let expected = face_points(best);
        for i in 0..4 {
            let error = gap(ours[i], expected[i]);
            if error > 1e-3 {
                out.push(format!(
                    "derived {} point {i} is {error:.6} m from the captured one",
                    object.name
                ));
            }
        }
        // The cells are what the rasteriser consumes, so they are checked even when the points
        // agree: an error below the metre threshold can still cross a cell boundary.
        let (a, b) = (cells(ctx.terrain, &ours, res), best.cells);
        if a != b {
            out.push(format!("derived {} lands on cells {a:?}, the capture on {b:?}", object.name));
        }
    }
    out
}

/// The `AddToAlphaMap` objects this run placed, composed from the library.
///
/// The counterpart of [`height::apply`](super::height::apply) for the alpha half, and it needs no collider — an OBB from
/// the GameObject's world transform and the component's own `bounds`.
///
/// **The transform goes through a decomposition, and that is the risk.** `OBB(Transform, Bounds)`
/// forwards to `OBB(position, lossyScale, rotation, bounds)`, so a composed world matrix has to be
/// taken apart again — the step `readback-pose-differs-from-composed` is about. When the capture is
/// present [`cross_check_derived`] scores the result against the game's own four points, which is
/// what makes this checkable rather than plausible.
fn derived_alpha(ctx: &StageCtx) -> Result<Vec<Object>, String> {
    let path = ctx.inputs.bakes.height_maps.as_deref()
        .ok_or_else(|| "MAPX_HEIGHT_MAPS is unset, so no AddToAlphaMap library".to_string())?;
    let library = crate::formats::bake::height_maps::Library::shared(path)?;
    // Same as `halves::load_prefabs`: no spawn, nothing to name.
    if ctx.spawns.is_empty() {
        return Ok(Vec::new());
    }
    let rules = ctx.asset_rules()?;

    let mut out = Vec::new();
    for spawn in ctx.spawns.iter() {
        let Some(prefab) = rules.by_id(spawn.id) else { continue };
        for object in library.alpha_objects(&prefab.name) {
            let placement = crate::unity::matrix::Matrix4x4::trs(
                spawn.position,
                crate::unity::quat::Quat::euler(spawn.euler.x, spawn.euler.y, spawn.euler.z),
                spawn.scale,
            );
            let world = crate::unity::matrix::multiply(&placement, &object.local);
            let (position, rotation, lossy_scale) = crate::unity::matrix::decompose(&world);
            out.push(Object {
                stage_order: ctx.order,
                order: 0,
                name: object.name.clone(),
                position,
                rotation,
                lossy_scale,
                // `from_size`, not a literal: `Bounds` stores half-extents and the library carries
                // the doubled `Bounds.size` the OBB constructor takes.
                bounds: Bounds::from_size(object.center, object.size),
                // Filled by the caller from the same spelling the captured path uses, so the two
                // agree by construction rather than by a second transcription.
                points: [v3(0.0, 0.0, 0.0); 4],
                cells: [Cell { x: 0, y: 0 }; 4],
                writes: 0,
                derived: true,
            });
        }
    }
    Ok(out)
}

pub(super) fn run_alpha(ctx: &StageCtx) -> Result<Vec<u8>, String> {
    let Some(mut alpha) = ctx.input.alpha.clone() else {
        return Err(format!(
            "no alpha.bin at the -in boundary of order {} — this stage needs a \
             MAPX_SNAPSHOT_FULL=1 capture",
            ctx.order
        ));
    };

    // The capture when there is one, the library otherwise. **Absence-keyed**: a trace that records
    // the objects keeps scoring against them, and only a run with no capture falls back to the
    // derived transform — so no verified row silently changes path. The same rule the monument and
    // dungeon libraries follow.
    let path = ctx.trace.join("procobj-alpha.bin");
    let mut problems: Vec<String> = Vec::new();

    // **An ORACLE, never a source.** `MAPX_PROCOBJ_ALPHA` names a dump for a run whose own trace has
    // none — which is every `generate` run, since its trace is a work directory. Scoring against it
    // is the point; *using* it would let a trace-free run borrow the capture's objects and emit a
    // correct alpha layer it did not derive, which is precisely the vacuous pass PORT-STATUS §C is
    // about. The two drivers each have one half of what this check needs — `chain` has the dump and
    // no spawns, `generate` has spawns and no dump — so without this it is checkable in neither.
    if !path.exists() {
        if let (Ok(oracle), Ok(derived)) = (
            ctx.debug.procobj_alpha.as_deref().ok_or(()).and_then(|p| read_dump(p).map_err(|_| ())),
            derived_alpha(ctx),
        ) {
            problems.extend(cross_check_derived(ctx, &oracle, &derived));
        }
    }

    let objects = match read_dump(&path) {
        Ok(captured) => {
            // Both available: score the derivation against the game's own answers rather than
            // choosing between them silently. This is the only place the decomposition is checkable.
            if let Ok(derived) = derived_alpha(ctx) {
                problems.extend(cross_check_derived(ctx, &captured, &derived));
            }
            captured
        }
        Err(missing) => {
            crate::runtime::degraded::note(
                "procobj-alpha.bin",
                "the trace root",
                "AddToAlphaMap's OBB comes from its GameObject's world transform, which no capture \
                 records — the objects are composed from the prefab library instead",
                "score against traces/1000-12345-alpha, the only capture that carries one, which \
                 also checks the derivation",
            );
            derived_alpha(ctx).map_err(|e| format!("{missing}\n         and {e}"))?
        }
    };

    let res = ctx.terrain.splat_res;
    let zero = splatmap::float2byte(0.0, Eval::Mono);
    let mut writes = 0u64;
    let mut used = 0usize;

    for object in objects.iter().filter(|o| o.stage_order == ctx.order) {
        used += 1;
        let points = face_points(object);
        let cells = cells(ctx.terrain, &points, res);
        if !object.derived {
            problems.extend(cross_check(object, &points, &cells));
        }

        let mut fired = 0u32;
        raster::for_each(cells[0], cells[1], cells[2], cells[3], |x, z| {
            fired += 1;
            alpha[(z * res + x) as usize] = zero;
        });
        if !object.derived && fired != object.writes {
            problems.push(format!(
                "{} wrote {fired} cells, the trace recorded {}",
                object.name, object.writes
            ));
        }
        writes += u64::from(fired);
    }

    crate::say!("  {used} AddToAlphaMap objects at order {}, {writes} cells set", ctx.order);
    // Order 1 lands here too: `ProcessProceduralObjects` runs twice and the first pass finds
    // `WorldSetup.ProceduralObjects` empty, so its boundary is byte-identical. Returning the input
    // there would score a pass against a vacuous boundary, which is exactly the failure mode
    // PORT-STATUS §C is about — so no objects is a failure, at either order.
    if used == 0 {
        let orders: std::collections::BTreeSet<u32> =
            objects.iter().map(|o| o.stage_order).collect();
        return Err(format!(
            "{} records no AddToAlphaMap at order {} (it holds orders {orders:?}) — nothing to \
             rasterise, and this boundary is byte-identical without it",
            path.display(),
            ctx.order
        ));
    }
    for problem in &problems {
        crate::say!("  MISMATCH  {problem}");
    }
    if !problems.is_empty() {
        return Err(format!("{} intermediate(s) disagree with the trace", problems.len()));
    }

    Ok(alpha)
}
