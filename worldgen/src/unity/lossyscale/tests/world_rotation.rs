use crate::oracle::procobj_reader::read_transforms;
use crate::unity::quat::{quat, Quat};

/// Quaternion products in each association the engine could use, `a·b` in Unity operand order.
fn product(a: Quat, b: Quat, spelling: u8) -> Quat {
    let (ax, ay, az, aw) = (a.x, a.y, a.z, a.w);
    let (bx, by, bz, bw) = (b.x, b.y, b.z, b.w);
    // Lanes as (p0, p1, p2, p3): x = aw·bx + ax·bw + ay·bz − az·by, and so on; w = aw·bw − ax·bx − ay·by − az·bz.
    let lanes = [
        (aw * bx, ax * bw, ay * bz, az * by),
        (aw * by, ay * bw, az * bx, ax * bz),
        (aw * bz, az * bw, ax * by, ay * bx),
    ];
    let v = |(p0, p1, p2, p3): (f32, f32, f32, f32)| match spelling {
        0 => ((p0 + p1) + p2) - p3,
        1 => (p0 + (p1 + p2)) - p3,
        2 => p0 + ((p1 + p2) - p3),
        _ => (p0 + p1) + (p2 - p3),
    };
    let w = match spelling {
        0 => ((aw * bw - ax * bx) - ay * by) - az * bz,
        1 => (aw * bw + -(ax * bx + ay * by)) - az * bz,
        2 => aw * bw + (-(ax * bx + ay * by) - az * bz),
        _ => (aw * bw - ax * bx) + (-(ay * by) - az * bz),
    };
    quat(v(lanes[0]), v(lanes[1]), v(lanes[2]), w)
}

/// `Transform.rotation` against every product spelling, folded top-down (`((root·r1)·r2)`) and
/// bottom-up (`root·(r1·r2)`), over the captured local chains. PhysX is handed this rotation, so
/// the spelling that reproduces the getters is the one the height raycast needs.
#[test]
#[cfg_attr(not(traces), ignore = "needs MAPX_TRACES")]
fn world_rotation_spellings_against_captured_getters() {
    let transforms =
        std::fs::read(crate::testkit::trace("25675327-1000-12345-procobj/procobj-transforms.bin")).unwrap();
    let transforms = read_transforms(&transforms).unwrap();
    let same = |a: Quat, b: Quat| {
        let bits = |q: Quat| [q.x.to_bits(), q.y.to_bits(), q.z.to_bits(), q.w.to_bits()];
        bits(a) == bits(b) || bits(a) == bits(quat(-b.x, -b.y, -b.z, -b.w))
    };
    for spelling in 0..4u8 {
        let (mut down, mut up) = (0, 0);
        for t in &transforms {
            let top_down: Vec<Quat> = t.chain.iter().rev().map(|l| l.local_rotation).collect();
            let fold_down = top_down[1..].iter().fold(top_down[0], |acc, &q| product(acc, q, spelling));
            let fold_up = top_down.iter().rev().copied().reduce(|acc, q| product(q, acc, spelling)).unwrap();
            down += same(fold_down, t.rotation) as usize;
            up += same(fold_up, t.rotation) as usize;
        }
        println!("ROTATION spelling {spelling}: top-down {down}/{n}, bottom-up {up}/{n}", n = transforms.len());
    }
    for t in &transforms {
        let top_down: Vec<Quat> = t.chain.iter().rev().map(|l| l.local_rotation).collect();
        let fold = top_down[1..].iter().fold(top_down[0], |acc, &q| acc.mul_native(q));
        if same(fold, t.rotation) {
            continue;
        }
        let m = (fold.x * fold.x + fold.y * fold.y + fold.z * fold.z + fold.w * fold.w).sqrt();
        let recip = 1.0 / m;
        let by_recip = quat(fold.x * recip, fold.y * recip, fold.z * recip, fold.w * recip);
        let by_div = quat(fold.x / m, fold.y / m, fold.z / m, fold.w / m);
        let ulps = |a: Quat, b: Quat| {
            let d = |x: f32, y: f32| (x.to_bits() as i64 - y.to_bits() as i64).abs();
            [d(a.x, b.x), d(a.y, b.y), d(a.z, b.z), d(a.w, b.w)]
        };
        println!(
            "ROTATION obj {} depth {} fold-vs-getter ulps {:?}  normalised: recip {} div {}  |q|^2-1 {:e}",
            t.index,
            t.chain.len(),
            ulps(fold, t.rotation),
            same(by_recip, t.rotation),
            same(by_div, t.rotation),
            m * m - 1.0
        );
    }
}
