use crate::oracle::procobj_reader::read_transforms;
use crate::unity::quat::{quat, Quat};
use crate::unity::{v3, Vec3};

/// The placer's quaternion (`spawnTimings`, the `World.Spawn` argument) against the prefab root's
/// STORED `localRotation`, per normalisation spelling — what the engine does to a rotation it is
/// handed, measured directly rather than through heights.
#[test]
#[cfg_attr(not(traces), ignore = "needs MAPX_TRACES")]
fn root_rotation_normalisation_against_capture() {
    let dir = crate::testkit::trace("25675327-1000-12345-procobj");
    let transforms = std::fs::read(dir.join("procobj-transforms.bin")).unwrap();
    let world = std::fs::read_to_string(dir.join("world.json")).unwrap();
    let transforms = read_transforms(&transforms).unwrap();
    let world = crate::formats::json::parse(&world).unwrap();
    let spawns: Vec<(Vec3, Quat)> = world
        .get("spawnTimings")
        .map(crate::formats::json::Value::array)
        .unwrap_or_default()
        .iter()
        .filter_map(|t| {
            let p = t.get("position")?.array();
            let r = t.get("rotation")?.array();
            let f = |a: &[crate::formats::json::Value], i: usize| a.get(i).and_then(crate::formats::json::Value::f32);
            Some((v3(f(p, 0)?, f(p, 1)?, f(p, 2)?), quat(f(r, 0)?, f(r, 1)?, f(r, 2)?, f(r, 3)?)))
        })
        .collect();
    let same = |a: Quat, b: Quat| {
        let bits = |q: Quat| [q.x.to_bits(), q.y.to_bits(), q.z.to_bits(), q.w.to_bits()];
        let zero = |q: Quat| quat(q.x + 0.0, q.y + 0.0, q.z + 0.0, q.w + 0.0);
        bits(zero(a)) == bits(zero(b)) || bits(zero(a)) == bits(zero(quat(-b.x, -b.y, -b.z, -b.w)))
    };
    let norms: [(&str, fn(Quat) -> Quat); 5] = [
        ("as handed", |q| q),
        ("divide", |q| {
            let m = (q.x * q.x + q.y * q.y + q.z * q.z + q.w * q.w).sqrt();
            quat(q.x / m, q.y / m, q.z / m, q.w / m)
        }),
        ("reciprocal", |q| {
            let k = 1.0 / (q.x * q.x + q.y * q.y + q.z * q.z + q.w * q.w).sqrt();
            quat(q.x * k, q.y * k, q.z * k, q.w * k)
        }),
        ("wide dot", |q| {
            let (x, y, z, w) = (q.x as f64, q.y as f64, q.z as f64, q.w as f64);
            let m = ((x * x + y * y + z * z + w * w) as f32).sqrt();
            quat(q.x / m, q.y / m, q.z / m, q.w / m)
        }),
        ("rsqrt+newton", |q| {
            let d = q.x * q.x + q.y * q.y + q.z * q.z + q.w * q.w;
            #[cfg(target_arch = "x86_64")]
            // SAFETY: SSE is baseline on x86_64 (the `cfg` above); these intrinsics take and return values only.
            let r = unsafe { std::arch::x86_64::_mm_cvtss_f32(std::arch::x86_64::_mm_rsqrt_ss(std::arch::x86_64::_mm_set_ss(d))) };
            #[cfg(not(target_arch = "x86_64"))]
            let r = 1.0 / d.sqrt();
            let k = r * (1.5 - 0.5 * d * r * r);
            quat(q.x * k, q.y * k, q.z * k, q.w * k)
        }),
    ];
    let mut paired = Vec::new();
    for t in &transforms {
        let root = t.chain.last().unwrap();
        let p = root.local_position;
        if let Some(&(_, handed)) = spawns.iter().find(|(s, _)| (s.x - p.x).abs() < 1e-3 && (s.z - p.z).abs() < 1e-3) {
            paired.push((t.index, handed, root.local_rotation));
        }
    }
    for (label, norm) in norms {
        let n = paired.iter().filter(|(_, handed, stored)| same(norm(*handed), *stored)).count();
        println!("ROOTROT {label:14} {n}/{}", paired.len());
    }
    // The dot's summation order and tree shape: every order of the four squares, summed as a chain
    // `((a+b)+c)+d` or as pairs `(a+b)+(c+d)`, then a divide or a reciprocal.
    let orders: Vec<[usize; 4]> = (0..24)
        .map(|mut k| {
            let mut pool = vec![0usize, 1, 2, 3];
            let mut order = [0usize; 4];
            for (slot, radix) in [(0, 6), (1, 2), (2, 1)] {
                order[slot] = pool.remove(k / radix);
                k %= radix;
            }
            order[3] = pool[0];
            order
        })
        .collect();
    for pairs in [false, true] {
        for recip in [false, true] {
            let best = orders
                .iter()
                .map(|o| {
                    let n = paired
                        .iter()
                        .filter(|(_, q, stored)| {
                            let s = [q.x * q.x, q.y * q.y, q.z * q.z, q.w * q.w];
                            let d = if pairs { (s[o[0]] + s[o[1]]) + (s[o[2]] + s[o[3]]) } else { ((s[o[0]] + s[o[1]]) + s[o[2]]) + s[o[3]] };
                            let m = d.sqrt();
                            let ours = if recip {
                                let k = 1.0 / m;
                                quat(q.x * k, q.y * k, q.z * k, q.w * k)
                            } else {
                                quat(q.x / m, q.y / m, q.z / m, q.w / m)
                            };
                            same(ours, *stored)
                        })
                        .count();
                    (n, *o)
                })
                .max_by_key(|(n, _)| *n)
                .unwrap();
            println!(
                "ROOTROT dot {} {} best order {:?} (0=x..3=w): {}/{}",
                if pairs { "pairs" } else { "chain" },
                if recip { "reciprocal" } else { "divide" },
                best.1,
                best.0,
                paired.len()
            );
        }
    }
    let divide = norms[1].1;
    for (index, handed, stored) in &paired {
        let ours = divide(*handed);
        if same(ours, *stored) {
            continue;
        }
        let d = handed.x * handed.x + handed.y * handed.y + handed.z * handed.z + handed.w * handed.w;
        let u = |a: f32, b: f32| a.to_bits() as i64 - b.to_bits() as i64;
        println!(
            "ROOTROT miss obj {index} |q|^2-1 {:e} handed {handed:?} stored {stored:?} divide-stored ulps [{} {} {} {}]",
            d - 1.0,
            u(ours.x, stored.x),
            u(ours.y, stored.y),
            u(ours.z, stored.z),
            u(ours.w, stored.w)
        );
    }
}
