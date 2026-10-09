//! Residual cells attributed to the objects and triangles that wrote them.

use super::*;

/// Every cell off by 3+ under the stage's own spelling, and for each the world-space triangle (f64)
/// whose height at the ray reproduces the side that hit: how far outside it the ray falls
/// (barycentric margin, negative = outside) and which way it faces. Separates an edge graze from a
/// culled face from a missing object.
#[test]
#[cfg_attr(not(all(traces, procobj_replay)), ignore = "needs MAPX_TRACES and MAPX_PROCOBJ_REPLAY")]
fn replay_big_cells() {
    let f = fixture();
    let (terrain, res) = (&f.terrain, f.terrain.height_res);
    let ours = run(&f, Mode::DEFAULT, Bounds::Physx, Pose::Unity, Search::Grid);
    let world_y = |s: i16| crate::math::mathx::short2float(s) as f64 * terrain.extent.y as f64 + terrain.position.y as f64;
    let mut kinds = std::collections::BTreeMap::<String, usize>::new();
    for c in 0..f.truth.len() {
        if (ours[c] as i32 - f.truth[c] as i32).abs() < 3 {
            continue;
        }
        let (i, j) = ((c / res as usize) as i32, (c % res as usize) as i32);
        let x = crate::terrain::sample::denormalize_x(terrain, crate::terrain::sample::coordinate(j, res)) as f64;
        let z = crate::terrain::sample::denormalize_z(terrain, crate::terrain::sample::coordinate(i, res)) as f64;
        let game_hit = f.truth[c] > ours[c];
        let target = world_y(if game_hit { f.truth[c] } else { ours[c] });
        // (object, ordinal, margin, normal y, |h - target|, scale)
        let mut best: Option<(String, usize, f64, f64, f64, Vec3)> = None;
        for r in &f.recorded {
            let (lo, hi) = r.object.bounds;
            if (x as f32) < lo.x - 2.0 || (x as f32) > hi.x + 2.0 || (z as f32) < lo.z - 2.0 || (z as f32) > hi.z + 2.0 {
                continue;
            }
            let m = &r.object.local_to_world;
            let w = |k: u32| {
                let v = r.object.vertices[k as usize];
                let row = |rr: usize| m[rr][0] as f64 * v.x as f64 + m[rr][1] as f64 * v.y as f64 + m[rr][2] as f64 * v.z as f64 + m[rr][3] as f64;
                [row(0), row(1), row(2)]
            };
            for (ordinal, t) in r.object.indices.as_chunks::<3>().0.iter().enumerate() {
                let [a, b, d] = t.map(w);
                let den = (b[2] - d[2]) * (a[0] - d[0]) + (d[0] - b[0]) * (a[2] - d[2]);
                if den.abs() < 1e-12 {
                    continue;
                }
                let l0 = ((b[2] - d[2]) * (x - d[0]) + (d[0] - b[0]) * (z - d[2])) / den;
                let l1 = ((d[2] - a[2]) * (x - d[0]) + (a[0] - d[0]) * (z - d[2])) / den;
                let l2 = 1.0 - l0 - l1;
                let margin = l0.min(l1).min(l2);
                if margin < -0.05 {
                    continue;
                }
                let h = l0 * a[1] + l1 * b[1] + l2 * d[1];
                let e1 = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
                let e2 = [d[0] - a[0], d[1] - a[1], d[2] - a[2]];
                let ny = e1[2] * e2[0] - e1[0] * e2[2];
                let err = (h - target).abs();
                if best.as_ref().is_none_or(|bb| err < bb.4) {
                    best = Some((r.object.name.clone(), ordinal, margin, ny, err, r.object.scale));
                }
            }
        }
        let kind = match &best {
            None => "no triangle near".to_string(),
            Some(b) if b.4 > 0.05 => "no triangle at that height".to_string(),
            Some(b) if b.3 < 0.0 => format!("{} hits a down-facing face", if game_hit { "game" } else { "port" }),
            Some(b) if b.2 < 1e-4 => format!("{} hits a triangle edge (margin<1e-4)", if game_hit { "game" } else { "port" }),
            Some(_) => format!("{} hits well inside a triangle", if game_hit { "game" } else { "port" }),
        };
        *kinds.entry(kind.clone()).or_default() += 1;
        println!(
            "BIG ({x:.2},{z:.2}) in {} port {} game {}  {kind}  {:?}",
            f.input[c], ours[c], f.truth[c],
            best.map(|b| format!("{} tri {} margin {:.2e} ny {:+.2e} dh {:.3} scale {:?}", b.0, b.1, b.2, b.3, b.4, b.5))
        );
    }
    for (kind, n) in kinds {
        println!("KIND {n:4}  {kind}");
    }
}

/// Each object alone against the capture: of the cells it would raise, how many the game left
/// BELOW its value (impossible under a max-write unless the game never ran it). An object whose
/// every raise is contradicted was absent or inactive in the game; one or two is an edge graze.
#[test]
#[cfg_attr(not(all(traces, procobj_replay)), ignore = "needs MAPX_TRACES and MAPX_PROCOBJ_REPLAY")]
fn replay_contradicted_objects() {
    let f = fixture();
    let (terrain, res) = (&f.terrain, f.terrain.height_res);
    let mut rows = Vec::new();
    for r in &f.recorded {
        let o = bounded(r, posed(r, Pose::Unity), Bounds::Physx);
        let (min, max) = o.bounds;
        let index = |n: f32| crate::terrain::sample::index(n, res);
        let (x0, x1) = (index(crate::terrain::sample::normalize_x(terrain, min.x)), index(crate::terrain::sample::normalize_x(terrain, max.x)));
        let (z0, z1) = (index(crate::terrain::sample::normalize_z(terrain, min.z)), index(crate::terrain::sample::normalize_z(terrain, max.z)));
        let mut alone = f.input.clone();
        cast_over(terrain, Mode::DEFAULT, Search::Grid, &o, res, min, max, &mut alone, &mut Report::default());
        let (mut raised, mut contradicted) = (0, 0);
        for i in z0..=z1 {
            for j in x0..=x1 {
                let c = (i * res + j) as usize;
                if alone[c] > f.input[c] {
                    raised += 1;
                    contradicted += (f.truth[c] < alone[c]) as usize;
                }
            }
        }
        if contradicted > 0 {
            rows.push((contradicted, raised, o.name.clone(), o.position, o.scale));
        }
    }
    rows.sort_by_key(|r| std::cmp::Reverse(r.0));
    for (contradicted, raised, name, p, s) in rows.iter().take(25) {
        println!("CONTRA {contradicted:4} of {raised:5} raised  {name} at ({:.1},{:.1},{:.1}) scale {s:?}", p.x, p.y, p.z);
    }
    let whole = rows.iter().filter(|r| r.0 == r.1).count();
    println!("CONTRA objects contradicted somewhere {}, contradicted everywhere {whole}", rows.len());
}

/// The ±1 cells, attributed to the object whose own hit wrote our value, grouped by object name and
/// by raycast path — whether the residual is one family's or spread evenly.
#[test]
#[cfg_attr(not(all(traces, procobj_replay)), ignore = "needs MAPX_TRACES and MAPX_PROCOBJ_REPLAY")]
fn replay_small_by_object() {
    let f = fixture();
    let (terrain, res) = (&f.terrain, f.terrain.height_res);
    let ours = run(&f, Mode::DEFAULT, Bounds::Physx, Pose::UnityPosition, Search::Grid);
    let small: std::collections::HashSet<usize> =
        (0..ours.len()).filter(|&c| (ours[c] as i32 - f.truth[c] as i32).abs() == 1).collect();
    let mut by_name = std::collections::BTreeMap::<String, (usize, usize)>::new();
    let mut by_path = std::collections::BTreeMap::<&str, (usize, usize)>::new();
    let unit = v3(1.0, 1.0, 1.0);
    let mut targets = Vec::new();
    for r in &f.recorded {
        let o = bounded(r, posed(r, Pose::UnityPosition), Bounds::Physx);
        let (min, max) = o.bounds;
        let mut alone = f.input.clone();
        cast_over(terrain, Mode::DEFAULT, Search::Grid, &o, res, min, max, &mut alone, &mut Report::default());
        let index = |n: f32| crate::terrain::sample::index(n, res);
        let (x0, x1) = (index(crate::terrain::sample::normalize_x(terrain, min.x)), index(crate::terrain::sample::normalize_x(terrain, max.x)));
        let (z0, z1) = (index(crate::terrain::sample::normalize_z(terrain, min.z)), index(crate::terrain::sample::normalize_z(terrain, max.z)));
        let (mut wrote, mut off) = (0, 0);
        for i in z0..=z1 {
            for j in x0..=x1 {
                let c = (i * res + j) as usize;
                if alone[c] > f.input[c] && alone[c] == ours[c] {
                    wrote += 1;
                    off += small.contains(&c) as usize;
                }
            }
        }
        let path = if r.placement.is_none() { "mesh chunk" } else if o.scale == unit { "unit scale (BV4 matrix)" } else { "skew" };
        if off > 0 {
            targets.push((off, wrote, o.position, o.name.clone(), path));
        }
        let e = by_name.entry(o.name.clone()).or_default();
        (e.0, e.1) = (e.0 + wrote, e.1 + off);
        let e = by_path.entry(path).or_default();
        (e.0, e.1) = (e.0 + wrote, e.1 + off);
    }
    println!("SMALL {} cells at ±1", small.len());
    for (path, (wrote, off)) in by_path {
        println!("SMALL path {path:26} wrote {wrote:8}  ±1 {off:5}  ({:.3}%)", 100.0 * off as f64 / wrote.max(1) as f64);
    }
    let mut names: Vec<_> = by_name.into_iter().filter(|(_, v)| v.1 > 0).collect();
    names.sort_by_key(|n| std::cmp::Reverse(n.1 .1));
    for (name, (wrote, off)) in names.iter().take(12) {
        println!("SMALL name {name:34} wrote {wrote:8}  ±1 {off:5}  ({:.3}%)", 100.0 * *off as f64 / (*wrote).max(1) as f64);
    }
    // The capture list for `probe-run.ps1 -ProcObjAt`: the objects owning the most ±1 cells.
    targets.sort_by_key(|t| std::cmp::Reverse(t.0));
    let list: Vec<String> = targets.iter().take(40).map(|t| format!("{:.2},{:.2}", t.2.x, t.2.z)).collect();
    for t in targets.iter().take(40) {
        println!("SMALL target ±1 {:3} of {:6}  {} {} at ({:.2},{:.2})", t.0, t.1, t.3, t.4, t.2.x, t.2.z);
    }
    println!("SMALL AT {}", list.join(";"));
}

/// For each unit-scale sewer entrance the game's rays hit on top, the origin-height shift (ulps of
/// `bounds.max.y`) that best reproduces which cells hit — "the origin is an ulp out" vs "the
/// arithmetic is".
#[test]
#[cfg_attr(not(all(traces, procobj_replay)), ignore = "needs MAPX_TRACES and MAPX_PROCOBJ_REPLAY")]
fn replay_top_face_offsets() {
    let f = fixture();
    let (terrain, res) = (&f.terrain, f.terrain.height_res);
    for r in f.recorded.iter().filter(|r| r.object.name.contains("entrance")) {
        let o = bounded(r, posed(r, Pose::Unity), Bounds::Physx);
        let (min, max) = o.bounds;
        let top = crate::math::mathx::float2short_mono(crate::terrain::sample::normalize_y(terrain, max.y));
        let index = |n: f32| crate::terrain::sample::index(n, res);
        let (x0, x1) = (index(crate::terrain::sample::normalize_x(terrain, min.x)), index(crate::terrain::sample::normalize_x(terrain, max.x)));
        let (z0, z1) = (index(crate::terrain::sample::normalize_z(terrain, min.z)), index(crate::terrain::sample::normalize_z(terrain, max.z)));
        let cells: Vec<usize> = (z0..=z1).flat_map(|i| (x0..=x1).map(move |j| (i * res + j) as usize)).collect();
        let game_top = cells.iter().filter(|&&c| f.truth[c] == top).count();
        if game_top == 0 {
            continue;
        }
        let mut row = String::new();
        for shift in -2i32..=2 {
            let shifted = v3(max.x, f32::from_bits((max.y.to_bits() as i32 + shift) as u32), max.z);
            let mut height = f.input.clone();
            cast_over(terrain, Mode::DEFAULT, Search::Grid, &o, res, min, shifted, &mut height, &mut Report::default());
            let wrong = cells.iter().filter(|&&c| (height[c] == top) != (f.truth[c] == top)).count();
            row.push_str(&format!(" {shift:+}:{wrong}"));
        }
        println!("TOP {} at ({:.1},{:.1}) scale {:?} game-top {game_top} |{row}", o.name, o.position.x, o.position.z, o.scale);
    }
}
