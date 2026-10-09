//! The water half against a `probe-run -ProcObj … -ProcObjWater` capture
//! (`MAPX_PROCOBJ_WATER_CAPTURE=<trace dir>`), split the way the height oracle is:
//!
//! 1. `water_capture_raycast` — our raycast over the game's OWN mesh, pose and cast origins against
//!    its per-cell hits. Isolates PhysX from everything upstream.
//! 2. `water_capture_objects` — our objects (`procobj-water-objects.bin` from a `generate` under
//!    `MAPX_PROCOBJ_DUMP`, named by `MAPX_PROCOBJ_REPLAY`) against the captured ones: position,
//!    `Collider.bounds` and vertices, bitwise. Isolates `GenerateRiverMeshes` and placement.
//!
//! Neither capture is in the corpus, so both are `ignore`d until one is named; see `testkit`.

use std::collections::HashMap;

use crate::oracle::procobj_reader::{pair, read_hits, read_objects, read_origins, Hits, Origins};
use crate::unity::physx::{raycast, Object};
use crate::stages::proc_objects::replay;
use crate::testkit::input;
use crate::unity::{v3, Vec3};

fn captured(dir: &std::path::Path) -> Vec<(Object, Hits, Origins)> {
    let read = |name: &str| std::fs::read(dir.join(name)).unwrap_or_else(|e| panic!("{name}: {e}"));
    let objects = read_objects(&read("procobj-water-meshes.bin")).unwrap();
    let hits = read_hits(&read("procobj-water-hits.bin")).unwrap();
    let mut origins: HashMap<i32, Origins> =
        read_origins(&read("procobj-water-origins.bin")).unwrap().into_iter().map(|o| (o.index, o)).collect();
    pair(objects, hits)
        .unwrap()
        .into_iter()
        .map(|(o, h)| {
            let origin = origins.remove(&o.index).expect("an origin block per object");
            (o, h, origin)
        })
        .collect()
}

#[test]
#[cfg_attr(not(procobj_water), ignore = "needs MAPX_PROCOBJ_WATER_CAPTURE")]
fn water_capture_raycast() {
    let dir = input("MAPX_PROCOBJ_WATER_CAPTURE");
    let (mut cells, mut exact, mut hit_miss, mut worst) = (0usize, 0usize, 0usize, 0i64);
    // The convex cylinders raycast a cooked hull, not these triangles; `water_capture_convex` scores them.
    for (object, hits, origins) in captured(&dir).into_iter().filter(|(o, ..)| !is_convex(o)) {
        let mut at = 0;
        let mut differ = 0;
        for z in hits.z.0..=hits.z.1 {
            for x in hits.x.0..=hits.x.1 {
                let theirs = hits.cells[at];
                at += 1;
                let ours = raycast::cast_mode(
                    &object,
                    origins.at(x, z),
                    v3(0.0, -1.0, 0.0),
                    origins.height,
                    object.scale,
                    raycast::Mode::DEFAULT,
                    None,
                );
                cells += 1;
                match (ours, theirs) {
                    (Some(a), Some(b)) if a.to_bits() == b.to_bits() => exact += 1,
                    (None, None) => exact += 1,
                    (Some(a), Some(b)) => {
                        differ += 1;
                        worst = worst.max((a.to_bits() as i64 - b.to_bits() as i64).abs());
                    }
                    _ => {
                        differ += 1;
                        hit_miss += 1;
                    }
                }
            }
        }
        if differ > 0 {
            println!("  {} #{} at {:?}: {differ} cells differ", object.name, object.index, object.position);
        }
    }
    println!("WATER RAYCAST {exact}/{cells} bit-exact, {hit_miss} hit/miss, worst {worst} ulps");
    assert_eq!(exact, cells, "our raycast disagrees with the game's over its own water meshes");
}

/// The objects whose captured hits a triangle cast cannot reproduce: the convex cylinders.
fn is_convex(object: &Object) -> bool {
    object.name.contains("LakeWaterBody") || object.name.contains("toxic_water_surface")
}

/// Cooking variants scored through PhysX's compiled cook + `raycast_convexMesh` (`--features physx`).
#[test]
#[cfg_attr(not(procobj_water), ignore = "needs MAPX_PROCOBJ_WATER_CAPTURE")]
fn water_capture_convex() {
    use crate::unity::physx::convex::{self, flag, Cooking};
    let dir = input("MAPX_PROCOBJ_WATER_CAPTURE");
    let base = Cooking::default();
    let variants: Vec<(&str, Cooking)> = vec![
        ("default", base),
        ("shift", Cooking { flags: base.flags | flag::SHIFT_VERTICES, ..base }),
        ("zero-area", Cooking { flags: base.flags | flag::CHECK_ZERO_AREA_TRIANGLES, ..base }),
        ("shift+zero-area", Cooking { flags: base.flags | flag::SHIFT_VERTICES | flag::CHECK_ZERO_AREA_TRIANGLES, ..base }),
        ("plane-shift", Cooking { flags: base.flags | flag::PLANE_SHIFTING, ..base }),
    ];
    let objects: Vec<_> = captured(&dir).into_iter().filter(|(o, ..)| is_convex(o)).collect();
    let cells: usize = objects.iter().map(|(_, h, _)| h.cells.len()).sum();
    let score = |cast: &dyn Fn(&Object, Vec3, f32) -> Option<f32>| {
        let mut exact = 0;
        for (object, hits, origins) in &objects {
            let mut at = 0;
            for z in hits.z.0..=hits.z.1 {
                for x in hits.x.0..=hits.x.1 {
                    let ours = cast(object, origins.at(x, z), origins.height);
                    exact += usize::from(ours.map(f32::to_bits) == hits.cells[at].map(f32::to_bits));
                    at += 1;
                }
            }
        }
        exact
    };
    let down = v3(0.0, -1.0, 0.0);
    let triangles = score(&|o, origin, max| {
        raycast::cast_mode(o, origin, down, max, o.scale, raycast::Mode::DEFAULT, None)
    });
    println!("CONVEX {} objects, {cells} cells; triangle cast {triangles}", objects.len());
    // The hull the stage reads — `convex_hulls.json` after its JSON round trip — needs no PhysX.
    if let Ok(path) = std::env::var("MAPX_HEIGHT_MAPS") {
        let library = crate::formats::bake::height_maps::Library::read(std::path::Path::new(&path)).unwrap();
        let hulls: Vec<_> = library.meshes.iter().filter_map(|m| m.hull.as_ref()).collect();
        assert_eq!(hulls.len(), 1, "one convex mesh, the cylinder");
        let baked = score(&|o, origin, max| convex::cast(hulls[0], o, origin, down, max, o.scale));
        println!("  baked hull: {baked}/{cells}");
        assert_eq!(baked, cells, "the baked hull disagrees with the game");
    }
    for (name, cooking) in variants {
        let hulls: Vec<_> = objects.iter().map(|(o, ..)| convex::cook_physx(&o.vertices, cooking)).collect();
        let Some(first) = hulls.first().and_then(|h| h.as_ref()) else {
            println!("  {name}: cooking failed (or the physx feature is off)");
            continue;
        };
        let by_name: HashMap<i32, &convex::Hull> =
            objects.iter().zip(&hulls).filter_map(|((o, ..), h)| h.as_ref().map(|h| (o.index, h))).collect();
        let exact = score(&|o, origin, max| convex::cast_physx(by_name[&o.index], o, origin, down, max, o.scale));
        println!("  {name}: {} planes, {} vertices -> {exact}/{cells}", first.planes.len(), first.vertices.len());
        if name == "default" {
            let ported = score(&|o, origin, max| convex::cast(by_name[&o.index], o, origin, down, max, o.scale));
            let bounds = objects
                .iter()
                .filter(|(o, ..)| {
                    convex::tight_bounds(by_name[&o.index], o, o.scale)
                        .map(|(lo, hi)| crate::unity::gjk::Bounds::from_min_max(lo, hi))
                        .is_some_and(|b| bits(b.min()) == bits(o.bounds.0) && bits(b.max()) == bits(o.bounds.1))
                })
                .count();
            println!("  port over the same hulls: {ported}/{cells}, bounds {bounds}/{}", objects.len());
            if ported != cells {
                convex_breakdown(&objects, &by_name);
            }
        }
    }
}

/// Where the default cook disagrees: hit/miss both ways, value ulps, and a few samples beside the
/// triangle cast.
fn convex_breakdown(
    objects: &[(Object, crate::oracle::procobj_reader::Hits, crate::oracle::procobj_reader::Origins)],
    hulls: &HashMap<i32, &crate::unity::physx::convex::Hull>,
) {
    use crate::unity::physx::convex;
    let down = v3(0.0, -1.0, 0.0);
    let (mut we_miss, mut they_miss, mut value, mut worst, mut shown) = (0, 0, 0, 0i64, 0);
    for (object, hits, origins) in objects {
        let mut at = 0;
        for z in hits.z.0..=hits.z.1 {
            for x in hits.x.0..=hits.x.1 {
                let origin = origins.at(x, z);
                let theirs = hits.cells[at];
                at += 1;
                let ours = convex::cast_physx(hulls[&object.index], object, origin, down, origins.height, object.scale);
                match (ours, theirs) {
                    (None, Some(_)) => we_miss += 1,
                    (Some(_), None) => they_miss += 1,
                    (Some(a), Some(b)) if a.to_bits() != b.to_bits() => {
                        value += 1;
                        worst = worst.max((a.to_bits() as i64 - b.to_bits() as i64).abs());
                    }
                    _ => continue,
                }
                if shown < 8 {
                    shown += 1;
                    let tri = raycast::cast_mode(object, origin, down, origins.height, object.scale, raycast::Mode::DEFAULT, None);
                    println!("    #{} ({x},{z}) origin {origin:?}: convex {ours:?} game {theirs:?} triangle {tri:?}", object.index);
                }
            }
        }
    }
    println!("    we miss {we_miss}, game misses {they_miss}, values differ {value} (worst {worst} ulps)");
    for (object, ..) in objects.iter().take(2) {
        println!("    #{} scale {:?} rotation {:?}", object.index, object.scale, object.rotation);
    }
    let extent = |vs: &[Vec3]| {
        vs.iter().fold((f32::MAX, f32::MIN, f32::MAX, f32::MIN), |a, v| (a.0.min(v.x), a.1.max(v.x), a.2.min(v.y), a.3.max(v.y)))
    };
    let (object, ..) = &objects[0];
    let hull = hulls[&object.index];
    println!("    source {} verts x/y extent {:?}; hull x/y extent {:?}", object.vertices.len(), extent(&object.vertices), extent(&hull.vertices));
    for p in &hull.planes {
        println!("    plane {p:?}");
    }
}

fn bits(v: Vec3) -> [u32; 3] {
    [v.x.to_bits(), v.y.to_bits(), v.z.to_bits()]
}

fn distance(a: Vec3, b: Vec3) -> f32 {
    v3(a.x - b.x, a.y - b.y, a.z - b.z).magnitude()
}

#[test]
#[cfg_attr(
    not(all(procobj_water, procobj_replay)),
    ignore = "needs MAPX_PROCOBJ_WATER_CAPTURE and MAPX_PROCOBJ_REPLAY"
)]
fn water_capture_objects() {
    let (capture, ours) = (input("MAPX_PROCOBJ_WATER_CAPTURE"), input("MAPX_PROCOBJ_REPLAY"));
    let ours = replay::read(&std::fs::read(ours.join("procobj-water-objects.bin")).unwrap()).unwrap();
    let theirs = captured(&capture);
    println!("WATER OBJECTS ours {} captured {}", ours.len(), theirs.len());
    let (mut unmatched, mut clean) = (0, 0);
    for (object, _, _) in &theirs {
        // Nearest by position: a mismatch in its last bits is the finding, not a reason to miss.
        let Some(mine) = ours.iter().min_by(|a, b| {
            distance(a.object.position, object.position).total_cmp(&distance(b.object.position, object.position))
        }) else {
            continue;
        };
        let mine = &mine.object;
        if distance(mine.position, object.position) > 0.5 {
            unmatched += 1;
            println!("  no port object near {} at {:?}", object.name, object.position);
            continue;
        }
        let mut faults = Vec::new();
        if bits(mine.position) != bits(object.position) {
            faults.push(format!("position {:?} vs {:?}", mine.position, object.position));
        }
        if bits(mine.bounds.0) != bits(object.bounds.0) || bits(mine.bounds.1) != bits(object.bounds.1) {
            faults.push(format!("bounds {:?} vs {:?}", mine.bounds, object.bounds));
        }
        if mine.vertices.len() != object.vertices.len() || mine.indices != object.indices {
            faults.push(format!(
                "topology {}v/{}i vs {}v/{}i",
                mine.vertices.len(),
                mine.indices.len(),
                object.vertices.len(),
                object.indices.len()
            ));
        } else {
            let off: Vec<usize> =
                (0..mine.vertices.len()).filter(|&i| bits(mine.vertices[i]) != bits(object.vertices[i])).collect();
            if let Some(&first) = off.first() {
                faults.push(format!(
                    "{} of {} vertices differ, first #{first} {:?} vs {:?}",
                    off.len(),
                    mine.vertices.len(),
                    mine.vertices[first],
                    object.vertices[first]
                ));
            }
        }
        if faults.is_empty() {
            clean += 1;
        } else {
            println!("  {} #{} at {:?}: {}", object.name, object.index, object.position, faults.join("; "));
        }
    }
    println!("WATER OBJECTS {clean}/{} bit-identical, {unmatched} unmatched", theirs.len());
    assert_eq!(clean, theirs.len());
}
