//! Whole-map replays under each raycast mode, bounds rule, pose and search, scored against the capture.

use super::*;

#[test]
#[cfg_attr(not(all(traces, procobj_replay)), ignore = "needs MAPX_TRACES and MAPX_PROCOBJ_REPLAY")]
fn replay_height_variants() {
    let f = fixture();
    let chained = f.recorded.iter().filter(|r| r.placement.is_some()).count();
    println!("{} objects, {chained} with placement + chain", f.recorded.len());
    let (mut same, mut worst) = (0, 0.0f32);
    for r in f.recorded.iter().filter(|r| r.placement.is_some()) {
        let walked = height_maps::world_position(r.placement.unwrap(), &r.chain);
        let d = (walked.x - r.object.position.x).abs().max((walked.y - r.object.position.y).abs()).max((walked.z - r.object.position.z).abs());
        same += (d == 0.0) as usize;
        worst = worst.max(d);
    }
    println!("REPLAY position walked == matrix on {same}/{chained}, worst {worst:e} m");
    const SKEW: Mode = Mode { identity: false, geom_eps: false };
    const IDENT: Mode = Mode::DEFAULT;
    let variants = [
        ("skew     corner dumped", SKEW, Bounds::Corner, Pose::Dumped),
        ("identity corner dumped", IDENT, Bounds::Corner, Pose::Dumped),
        ("skew     corner unity", SKEW, Bounds::Corner, Pose::Unity),
        ("identity corner unity", IDENT, Bounds::Corner, Pose::Unity),
        ("identity physx  unity", IDENT, Bounds::Physx, Pose::Unity),
        ("identity physx  unity no-geomeps", Mode { identity: true, geom_eps: false }, Bounds::Physx, Pose::Unity),
        ("identity corner unity+pos", IDENT, Bounds::Corner, Pose::UnityPosition),
        ("identity corner root/div", IDENT, Bounds::Corner, Pose::RootNormDiv),
        ("identity corner root*recip", IDENT, Bounds::Corner, Pose::RootNormRecip),
        ("identity corner root wide-dot", IDENT, Bounds::Corner, Pose::RootNormWideDot),
        ("identity corner root rsqrt", IDENT, Bounds::Corner, Pose::RootNormRsqrt),
        ("identity corner root/div rev", IDENT, Bounds::Corner, Pose::RootNormDivRev),
        ("identity corner root/div pairs", IDENT, Bounds::Corner, Pose::RootNormDivPairs),
        ("identity corner root/div pairs-rev", IDENT, Bounds::Corner, Pose::RootNormDivPairsRev),
    ];
    let started = Instant::now();
    std::thread::scope(|s| {
        let (tx, rx) = std::sync::mpsc::channel();
        for &(label, mode, rule, pose) in &variants {
            let (tx, f) = (tx.clone(), &f);
            s.spawn(move || {
                let t = Instant::now();
                let (differ, big) = score(&run(f, mode, rule, pose, Search::Grid), &f.truth);
                tx.send(format!("REPLAY {label:24} differ {differ:6}  |d|>=3 {big:5}  ({:.1}s)", t.elapsed().as_secs_f64()))
                    .unwrap();
            });
        }
        drop(tx);
        for line in rx {
            println!("{line}");
        }
    });
    println!("replay total {:.1}s", started.elapsed().as_secs_f64());
}

/// Normalised root (division) against the plain root, cell by cell: where they disagree, which one
/// the game agrees with, grouped by object name and by whether the placer's quaternion was unit.
#[test]
#[cfg_attr(not(all(traces, procobj_replay)), ignore = "needs MAPX_TRACES and MAPX_PROCOBJ_REPLAY")]
fn replay_root_norm_cells() {
    let f = fixture();
    let (terrain, res) = (&f.terrain, f.terrain.height_res);
    let plain = run(&f, Mode::DEFAULT, Bounds::Physx, Pose::UnityPosition, Search::Grid);
    let norm = run(&f, Mode::DEFAULT, Bounds::Physx, Pose::RootNormDiv, Search::Grid);
    let mut tally = std::collections::BTreeMap::<String, [usize; 3]>::new();
    for r in &f.recorded {
        let Some(root) = r.placement else { continue };
        let q = root.rotation;
        let unit = (q.x * q.x + q.y * q.y + q.z * q.z + q.w * q.w).sqrt() == 1.0;
        let o = bounded(r, posed(r, Pose::RootNormDiv), Bounds::Physx);
        let (min, max) = o.bounds;
        let mut alone = f.input.clone();
        cast_over(terrain, Mode::DEFAULT, Search::Grid, &o, res, min, max, &mut alone, &mut Report::default());
        let index = |n: f32| crate::terrain::sample::index(n, res);
        let (x0, x1) = (index(crate::terrain::sample::normalize_x(terrain, min.x)), index(crate::terrain::sample::normalize_x(terrain, max.x)));
        let (z0, z1) = (index(crate::terrain::sample::normalize_z(terrain, min.z)), index(crate::terrain::sample::normalize_z(terrain, max.z)));
        for i in z0..=z1 {
            for j in x0..=x1 {
                let c = (i * res + j) as usize;
                if plain[c] == norm[c] || alone[c] != norm[c] {
                    continue;
                }
                let key = format!("{} |q|{}", o.name, if unit { "==1" } else { "!=1" });
                let e = tally.entry(key).or_default();
                e[0] += (norm[c] == f.truth[c]) as usize;
                e[1] += (plain[c] == f.truth[c]) as usize;
                e[2] += (norm[c] != f.truth[c] && plain[c] != f.truth[c]) as usize;
            }
        }
    }
    for (key, [n, p, neither]) in tally {
        println!("ROOTNORM {key:40} normalised right {n:5}  plain right {p:5}  neither {neither:4}");
    }
}

/// The grid must change nothing: every cell of the full map, against testing every triangle.
#[test]
#[cfg_attr(not(all(traces, procobj_replay)), ignore = "needs MAPX_TRACES and MAPX_PROCOBJ_REPLAY")]
fn grid_matches_brute() {
    let f = fixture();
    let (grid, brute) = std::thread::scope(|s| {
        let g = s.spawn(|| {
            let t = Instant::now();
            let h = run(&f, Mode::DEFAULT, Bounds::Physx, Pose::Dumped, Search::Grid);
            println!("grid  {:.1}s", t.elapsed().as_secs_f64());
            h
        });
        let b = s.spawn(|| {
            let t = Instant::now();
            let h = run(&f, Mode::DEFAULT, Bounds::Physx, Pose::Dumped, Search::Brute);
            println!("brute {:.1}s", t.elapsed().as_secs_f64());
            h
        });
        (g.join().unwrap(), b.join().unwrap())
    });
    let differ = grid.iter().zip(&brute).filter(|(a, b)| a != b).count();
    println!("GRID vs BRUTE: {differ} cells differ");
    assert_eq!(differ, 0);
}
