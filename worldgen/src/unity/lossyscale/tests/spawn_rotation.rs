use super::super::rotation;
use crate::unity::quat::{quat, Quat};

/// `spawn-rotations.bin` (probe/SpawnRotationTrace.cs): every spawn's quaternion as handed, after
/// `AddPrefab`'s euler round trip, and as the root Transform stored it, raw bits. Scores the port's
/// round trip, then each normalisation spelling from the round-tripped value to the stored one.
#[test]
#[cfg_attr(not(traces), ignore = "needs MAPX_TRACES")]
fn spawn_rotation_path_against_capture() {
    let bytes = std::fs::read(crate::testkit::trace("25675327-1000-12345-procobj/spawn-rotations.bin")).unwrap();
    let f = |at: usize| f32::from_le_bytes(bytes[at..at + 4].try_into().unwrap());
    let q = |at: usize| quat(f(at), f(at + 4), f(at + 8), f(at + 12));
    const RECORD: usize = 16 * 4 + 12 + 1;
    let records: Vec<(Quat, Quat, Quat, Quat, bool)> = (0..bytes.len() / RECORD)
        .map(|k| {
            let at = k * RECORD;
            (q(at), q(at + 16), q(at + 32), q(at + 48), bytes[at + 76] != 0)
        })
        .collect();
    let bits = |a: Quat| [a.x.to_bits(), a.y.to_bits(), a.z.to_bits(), a.w.to_bits()];
    let exact = |a: Quat, b: Quat| bits(a) == bits(b);
    let (mut trip, mut parented) = (0, 0);
    for &(handed, euler, _, _, parent) in &records {
        trip += exact(crate::unity::quat::add_prefab_euler_round_trip(handed), euler) as usize;
        parented += parent as usize;
    }
    println!("SPAWNROT {} records, {parented} parented; port euler round trip exact {trip}/{}", records.len(), records.len());

    let rsqrt = |d: f32| {
        #[cfg(target_arch = "x86_64")]
        // SAFETY: SSE is baseline on x86_64 (the `cfg` above); these intrinsics take and return values only.
        let r = unsafe { std::arch::x86_64::_mm_cvtss_f32(std::arch::x86_64::_mm_rsqrt_ss(std::arch::x86_64::_mm_set_ss(d))) };
        #[cfg(not(target_arch = "x86_64"))]
        let r = 1.0 / d.sqrt();
        r * (1.5 - 0.5 * d * r * r)
    };
    let fma_chain = |q: Quat| q.w.mul_add(q.w, q.z.mul_add(q.z, q.y.mul_add(q.y, q.x * q.x)));
    let fma_pairs = |q: Quat| q.y.mul_add(q.y, q.x * q.x) + q.w.mul_add(q.w, q.z * q.z);
    let by = |q: Quat, m: f32, recip: bool| {
        if recip {
            let k = 1.0 / m;
            quat(q.x * k, q.y * k, q.z * k, q.w * k)
        } else {
            quat(q.x / m, q.y / m, q.z / m, q.w / m)
        }
    };
    for (label, dot) in [("fma chain", &fma_chain as &dyn Fn(Quat) -> f32), ("fma pairs", &fma_pairs)] {
        for recip in [false, true] {
            let roots: Vec<_> = records.iter().filter(|r| !r.4).collect();
            let n = roots.iter().filter(|r| exact(by(r.1, dot(r.1).sqrt(), recip), r.2)).count();
            println!("SPAWNROT {label} {} stored localRotation {n}/{}", if recip { "reciprocal" } else { "divide" }, roots.len());
        }
    }
    let spellings: [(&str, Box<dyn Fn(Quat) -> Quat>); 8] = [
        ("as handed", Box::new(|q| q)),
        ("NormalizeSafe (divide)", Box::new(|q: Quat| q.normalize_safe())),
        ("reciprocal", Box::new(|q: Quat| {
            let k = 1.0 / (((q.x * q.x + q.y * q.y) + q.z * q.z) + q.w * q.w).sqrt();
            quat(q.x * k, q.y * k, q.z * k, q.w * k)
        })),
        ("divide, pairs", Box::new(|q: Quat| {
            let m = ((q.x * q.x + q.y * q.y) + (q.z * q.z + q.w * q.w)).sqrt();
            quat(q.x / m, q.y / m, q.z / m, q.w / m)
        })),
        ("divide, wide dot", Box::new(|q: Quat| {
            let (x, y, z, w) = (q.x as f64, q.y as f64, q.z as f64, q.w as f64);
            let m = ((x * x + y * y + z * z + w * w) as f32).sqrt();
            quat(q.x / m, q.y / m, q.z / m, q.w / m)
        })),
        ("rsqrt+newton", Box::new(move |q: Quat| {
            let k = rsqrt(((q.x * q.x + q.y * q.y) + q.z * q.z) + q.w * q.w);
            quat(q.x * k, q.y * k, q.z * k, q.w * k)
        })),
        ("rsqrt+newton, pairs", Box::new(move |q: Quat| {
            let k = rsqrt((q.x * q.x + q.y * q.y) + (q.z * q.z + q.w * q.w));
            quat(q.x * k, q.y * k, q.z * k, q.w * k)
        })),
        // UnityPlayer 0x18005dd78 / 0x18005d9d3: mulps, pshufd 0x39 + addps, pshufd 0x4e + addps gives
        // each lane its own association; sqrtps, divps, and zero where !(1e-30 < dot).
        ("divide, per-lane dot", Box::new(|q: Quat| {
            let (a, b, c, d) = (q.x * q.x, q.y * q.y, q.z * q.z, q.w * q.w);
            let lane = |v: f32, dot: f32| if 1e-30 < dot { v / dot.sqrt() } else { 0.0 };
            let xz = (c + d) + (a + b);
            let yw = (d + a) + (b + c);
            quat(lane(q.x, xz), lane(q.y, yw), lane(q.z, xz), lane(q.w, yw))
        })),
    ];
    let roots: Vec<_> = records.iter().filter(|r| !r.4).collect();
    // Quaternion -> rotation matrix -> quaternion, Unity's `MatrixToQuaternion` (Shoemake: the trace
    // branch, else the largest diagonal), with and without its closing `Normalize`.
    let via_matrix = |q: Quat, normalise: bool| {
        let m = rotation(q);
        let g = |r: usize, c: usize| m[r][c];
        let trace = g(0, 0) + g(1, 1) + g(2, 2);
        let mut out = [0.0f32; 4];
        if trace > 0.0 {
            let root = (trace + 1.0).sqrt();
            out[3] = 0.5 * root;
            let k = 0.5 / root;
            out[0] = (g(2, 1) - g(1, 2)) * k;
            out[1] = (g(0, 2) - g(2, 0)) * k;
            out[2] = (g(1, 0) - g(0, 1)) * k;
        } else {
            let next = [1usize, 2, 0];
            let mut i = 0;
            if g(1, 1) > g(0, 0) {
                i = 1;
            }
            if g(2, 2) > g(i, i) {
                i = 2;
            }
            let (j, k2) = (next[i], next[next[i]]);
            let root = ((g(i, i) - g(j, j)) - g(k2, k2) + 1.0).sqrt();
            out[i] = 0.5 * root;
            let k = 0.5 / root;
            out[3] = (g(k2, j) - g(j, k2)) * k;
            out[j] = (g(j, i) + g(i, j)) * k;
            out[k2] = (g(k2, i) + g(i, k2)) * k;
        }
        let r = quat(out[0], out[1], out[2], out[3]);
        if normalise { r.normalize_safe() } else { r }
    };
    for normalise in [false, true] {
        let local = roots.iter().filter(|r| {
            let v = via_matrix(r.1, normalise);
            exact(v, r.2) || exact(quat(-v.x, -v.y, -v.z, -v.w), r.2)
        }).count();
        println!("SPAWNROT via matrix (normalise {normalise}) stored localRotation {local}/{}", roots.len());
    }
    for (label, norm) in &spellings {
        let local = roots.iter().filter(|r| exact(norm(r.1), r.2)).count();
        let world = roots.iter().filter(|r| exact(norm(r.1), r.3)).count();
        println!("SPAWNROT {label:24} stored localRotation {local}/{n}  rotation {world}/{n}", n = roots.len());
    }
    let changed = roots.iter().filter(|r| !exact(r.1, r.2)).count();
    println!("SPAWNROT stored differs from the round-tripped value on {changed}/{}", roots.len());

    // The misses of the best spelling, with the factor the engine applied solved per component
    // (stored / input, in f64) beside each candidate's own factor.
    let best = &spellings[7].1;
    for r in roots.iter().filter(|r| !exact(best(r.1), r.2)).take(12) {
        let (e, s) = (r.1, r.2);
        let ratio = |a: f32, b: f32| if a != 0.0 { b as f64 / a as f64 } else { f64::NAN };
        let chain = ((e.x * e.x + e.y * e.y) + e.z * e.z) + e.w * e.w;
        let pairs = (e.x * e.x + e.y * e.y) + (e.z * e.z + e.w * e.w);
        let u = |a: f32, b: f32| a.to_bits() as i64 - b.to_bits() as i64;
        let ours = best(e);
        println!(
            "SPAWNROT miss dot chain {:.9} pairs {:.9}  applied x{:.9} y{:.9} z{:.9} w{:.9}  1/sqrt(pairs) {:.9}  ours-stored ulps [{} {} {} {}]",
            chain, pairs, ratio(e.x, s.x), ratio(e.y, s.y), ratio(e.z, s.z), ratio(e.w, s.w),
            1.0 / (pairs as f64).sqrt(),
            u(ours.x, s.x), u(ours.y, s.y), u(ours.z, s.z), u(ours.w, s.w)
        );
    }
}
