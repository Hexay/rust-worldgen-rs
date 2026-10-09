"""Solve for the vertices PhysX actually holds, from its own hit points and barycentrics.

Every captured input to the reconstruction has now been confirmed, and the arithmetic is exonerated
three ways, so the remaining suspect is the mesh: Unity cooks a MeshCollider before PhysX sees it,
and the trace records `sharedMesh.vertices`, not the cooked result.

That is testable offline without a new capture. For a cell,

    point = pose.transform(scale.transform(w*a + u*b + v*c))

so mapping PhysX's own `point` back through the (confirmed) pose and scale gives the interpolated
vertex-space impact, which is LINEAR in the three vertices. A triangle hit by n cells gives n
equations per axis in 3 unknowns, so any triangle with 4+ hits is overdetermined and pins its own
vertices down. Comparing those against the dumped ones asks the question directly.

The control is built in: solving is only meaningful if the residual is small. A triangle whose own
fit does not close cannot testify about the vertices.
"""
import struct
import sys

trace = sys.argv[1]


class R:
    def __init__(self, b):
        self.b, self.at = b, 0

    def done(self):
        return self.at >= len(self.b)

    def take(self, n):
        v = self.b[self.at:self.at + n]
        self.at += n
        return v

    def i32(self):
        return struct.unpack("<i", self.take(4))[0]

    def f32(self):
        return struct.unpack("<f", self.take(4))[0]

    def v3(self):
        return (self.f32(), self.f32(), self.f32())


objects = {}
r = R(open(trace + "/procobj-meshes.bin", "rb").read())
while not r.done():
    index = r.i32()
    r.take(r.i32())
    r.i32()
    pos = r.v3()
    rot = (r.f32(), r.f32(), r.f32(), r.f32())
    scale = r.v3()
    r.take(128)
    r.v3(), r.v3()
    nv, ni = r.i32(), r.i32()
    verts = [r.v3() for _ in range(nv)]
    idx = [r.i32() for _ in range(ni)]
    objects[index] = dict(pos=pos, rot=rot, scale=scale, verts=verts, idx=idx)

bary = {}
r = R(open(trace + "/procobj-bary.bin", "rb").read())
while not r.done():
    index = r.i32()
    x = (r.i32(), r.i32())
    z = (r.i32(), r.i32())
    n = (x[1] - x[0] + 1) * (z[1] - z[0] + 1)
    cells = []
    for _ in range(n):
        t = r.i32()
        w, u, v = r.f32(), r.f32(), r.f32()
        r.v3()
        p = r.v3()
        cells.append(None if t < 0 else (t, w, u, v, p))
    bary[index] = cells


def qnorm(q):
    s = 1.0 / (sum(c * c for c in q) ** 0.5)
    return tuple(c * s for c in q)


def rot_inv(q, v):
    """Rotate by the conjugate — undoes pose.transform's rotation."""
    x, y, z, w = q
    return rotate((-x, -y, -z, w), v)


def rotate(q, v):
    x, y, z, w = q
    vx, vy, vz = 2.0 * v[0], 2.0 * v[1], 2.0 * v[2]
    w2 = w * w - 0.5
    dot2 = x * vx + y * vy + z * vz
    return (vx * w2 + (y * vz - z * vy) * w + x * dot2,
            vy * w2 + (z * vx - x * vz) * w + y * dot2,
            vz * w2 + (x * vy - y * vx) * w + z * dot2)


def solve3(m, rhs):
    """Cramer on a 3x3 normal-equation system; None when near-singular."""
    def det(a):
        return (a[0][0] * (a[1][1] * a[2][2] - a[1][2] * a[2][1])
                - a[0][1] * (a[1][0] * a[2][2] - a[1][2] * a[2][0])
                + a[0][2] * (a[1][0] * a[2][1] - a[1][1] * a[2][0]))
    d = det(m)
    if abs(d) < 1e-18:
        return None
    out = []
    for c in range(3):
        mc = [[rhs[r0] if c2 == c else m[r0][c2] for c2 in range(3)] for r0 in range(3)]
        out.append(det(mc) / d)
    return out


print("max|dv|/tol and mean are in units of the fit's own error bar: >1 is a real difference,")
print("<1 means the solve cannot see one and only bounds it.\n")
print(f"{'obj':>4} {'tris':>5} {'cells':>6} {'maxresid':>10} {'max ratio':>10} {'mean ratio':>10} "
      f"{'worst vertex':>34}")
for index in sorted(objects):
    o = objects[index]
    q = qnorm(o["rot"])
    groups = {}
    for cell in bary.get(index, []):
        if cell is None:
            continue
        t, w, u, v, p = cell
        # Map PhysX's world point back to vertex space through the confirmed pose and scale.
        d = (p[0] - o["pos"][0], p[1] - o["pos"][1], p[2] - o["pos"][2])
        local = rot_inv(q, d)
        local = (local[0] / o["scale"][0], local[1] / o["scale"][1], local[2] / o["scale"][2])
        groups.setdefault(t, []).append((w, u, v, local))

    worst_resid, worst_dv, sum_dv, n_dv, worst_desc = 0.0, 0.0, 0.0, 0, ""
    used_tris, used_cells = 0, 0
    for t, rows in groups.items():
        if len(rows) < 6:
            continue
        # Normal equations for [w u v] . [a b c] = local, shared across the three axes.
        m = [[0.0] * 3 for _ in range(3)]
        for w, u, v, _ in rows:
            coef = (w, u, v)
            for i in range(3):
                for j in range(3):
                    m[i][j] += coef[i] * coef[j]
        solved = []
        ok = True
        for axis in range(3):
            rhs = [0.0] * 3
            for w, u, v, local in rows:
                coef = (w, u, v)
                for i in range(3):
                    rhs[i] += coef[i] * local[axis]
            s = solve3(m, rhs)
            if s is None:
                ok = False
                break
            solved.append(s)
        if not ok:
            continue
        # Residual: does the fit actually close? Without this the comparison means nothing.
        resid = 0.0
        for w, u, v, local in rows:
            for axis in range(3):
                pred = w * solved[axis][0] + u * solved[axis][1] + v * solved[axis][2]
                resid = max(resid, abs(pred - local[axis]))
        # How far can that residual move each solved vertex? Cells hitting one triangle span a
        # narrow range of barycentrics, so the normal matrix is near-singular and noise amplifies.
        # sqrt(diag(M^-1)) is that amplification; without it a "difference" is unreadable.
        inv_diag = []
        for k in range(3):
            e = [1.0 if i == k else 0.0 for i in range(3)]
            col = solve3(m, e)
            inv_diag.append(abs(col[k]) if col else float("inf"))
        used_tris += 1
        used_cells += len(rows)
        worst_resid = max(worst_resid, resid)
        tri = o["idx"][t * 3:t * 3 + 3]
        for k in range(3):
            dumped = o["verts"][tri[k]]
            tol = resid * (inv_diag[k] ** 0.5) * (len(rows) ** 0.5)
            for axis in range(3):
                dv = abs(solved[axis][k] - dumped[axis])
                ratio = dv / tol if tol > 0 else float("inf")
                sum_dv += ratio
                n_dv += 1
                if ratio > worst_dv:
                    worst_dv = ratio
                    worst_desc = (f"t{t} v{tri[k]}[{'xyz'[axis]}] d={dv:.2e} tol={tol:.2e}")
    if used_tris == 0:
        print(f"{index:>4}     -      -   (no triangle reaches 6 hits)")
        continue
    print(f"{index:>4} {used_tris:>5} {used_cells:>6} {worst_resid:>10.3e} {worst_dv:>10.3e} "
          f"{sum_dv / max(n_dv, 1):>10.3e}   {worst_desc}")
