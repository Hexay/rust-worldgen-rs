"""Bucket an objdump listing by owning function and rank the functions by a fingerprint.

The ray-triangle culling epsilon turned out to sit only in heightfield code, so the mesh raycast
has to be found by shape instead of by constant. Its shape is distinctive: PhysX builds the
world-to-vertex skew from `PxMat33(PxQuat)`, which starts by doubling each quaternion component
(`addss xmmN,xmmN` — a self-add is otherwise rare), and inverts the mesh scale with three `divss`.

  py -3 fnscan.py <dll> <listing> [min_selfadd]
"""
import bisect, re, sys

sys.path.insert(0, __file__.replace("\\", "/").rsplit("/", 1)[0])
from pemap import Image  # noqa: E402

LINE = re.compile(r"^\s+([0-9a-f]+):\t(?:[0-9a-f]{2} )+\s*\t?(\S+)?\s*(.*)$")
SELF_ADD = re.compile(r"^adds[sd]\s+(xmm\d+),\1$")


def main():
    img = Image(sys.argv[1])
    listing = sys.argv[2]
    min_self = int(sys.argv[3]) if len(sys.argv) > 3 else 3

    # Function starts: .pdata begins, deduped through chained-unwind to real entry points.
    entries = []
    import struct
    _, _rva, vsize, raw, rawsize = img.section(".pdata")
    for o in range(raw, raw + min(vsize, rawsize), 12):
        b, e, u = struct.unpack_from("<III", img.data, o)
        if b and e > b:
            entries.append((b, e, u))
    entries.sort()
    img._pdata = entries
    from pemap import owner
    starts = sorted({owner(img, img.base + b)[0] for b, _, _ in entries})

    counts = {}
    for line in open(listing, "r", errors="replace"):
        m = LINE.match(line)
        if not m:
            continue
        va = int(m.group(1), 16)
        mnem = m.group(2) or ""
        rest = m.group(3) or ""
        i = bisect.bisect_right(starts, va) - 1
        if i < 0:
            continue
        c = counts.setdefault(starts[i], [0, 0, 0, 0, 0])
        if SELF_ADD.match(f"{mnem} {rest}".strip()):
            c[0] += 1
        if mnem == "divss":
            c[1] += 1
        elif mnem == "sqrtss":
            c[2] += 1
        elif mnem == "mulss":
            c[3] += 1
        c[4] += 1

    hits = [(f, c) for f, c in counts.items() if c[0] >= min_self]
    hits.sort(key=lambda kv: (-kv[1][0], -kv[1][3]))
    print(f"{len(hits)} functions with >= {min_self} self-adds\n")
    print(f"{'func':>14} {'selfadd':>8} {'div':>5} {'sqrt':>5} {'mul':>6} {'insns':>7}")
    for f, c in hits[:60]:
        print(f"{f:#014x} {c[0]:8d} {c[1]:5d} {c[2]:5d} {c[3]:6d} {c[4]:7d}")


main()
