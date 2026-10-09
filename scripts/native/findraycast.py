"""Find PhysX's per-geometry raycast dispatch table in UnityPlayer.dll.

PhysX dispatches raycasts through a 7-entry array of function pointers indexed by
`PxGeometryType` (sphere, plane, capsule, box, convex, trianglemesh, heightfield). Several other
7-entry tables exist for overlap and sweep, and picking the wrong one leads to `sweep_triangleMesh`
— which composes the same world-to-vertex skew and is NOT the routine a raycast runs.

The discriminator is entry [0]: `raycast_sphere` solves a quadratic and so contains a `sqrtss`,
while the sphere entries of the overlap and sweep tables contain none. Entry [1] (`raycast_plane`)
is also tiny. Prints every 7-entry table with those two measured.

  py -3 findraycast.py <dll>
"""
import re, subprocess, sys

sys.path.insert(0, __file__.replace("\\", "/").rsplit("/", 1)[0])
from pemap import Image, owner  # noqa: E402

SQRT = re.compile(r"\bsqrtss\b")


def fingerprint(dll, va, span=0x400):
    out = subprocess.run(
        ["objdump", "-d", "-M", "intel", f"--start-address={va:#x}",
         f"--stop-address={va + span:#x}", dll],
        capture_output=True, text=True).stdout
    return len(SQRT.findall(out)), out.count("\n")


def main():
    dll = sys.argv[1]
    img = Image(dll)
    _, trva, tvsize, _, _ = img.section(".text")
    lo, hi = img.base + trva, img.base + trva + tvsize

    import struct
    tables = []
    for sec in (".rdata", ".data"):
        _, rva, vsize, raw, rawsize = img.section(sec)
        n = min(vsize, rawsize) // 8
        run = []
        for i in range(n):
            v = struct.unpack_from("<Q", img.data, raw + i * 8)[0]
            if lo <= v < hi:
                run.append(v)
            else:
                if len(run) == 7:
                    tables.append((sec, img.base + rva + (i - 7) * 8, list(run)))
                run = []

    # Exact-length runs miss any table that abuts another pointer array, so also slide a 7-wide
    # window over every run and report the ones whose heightfield slot is a known heightfield
    # raycast. That anchor is thunk-proof, which the `sqrtss` test on entry [0] is not.
    anchors = {int(a, 16) for a in sys.argv[2:]}
    if anchors:
        runs = []
        for sec in (".rdata", ".data"):
            _, rva, vsize, raw, rawsize = img.section(sec)
            n = min(vsize, rawsize) // 8
            run, start = [], 0
            for i in range(n + 1):
                v = struct.unpack_from("<Q", img.data, raw + i * 8)[0] if i < n else 0
                if lo <= v < hi:
                    if not run:
                        start = i
                    run.append(v)
                else:
                    if len(run) >= 7:
                        runs.append((sec, img.base + rva + start * 8, run))
                    run = []
        hits = 0
        for sec, at, run in runs:
            for j in range(len(run) - 6):
                w = run[j:j + 7]
                if w[6] in anchors or w[5] in anchors:
                    hits += 1
                    print(f"{sec} window at {at + j * 8:#012x} (run len {len(run)})")
                    for k, v in enumerate(w):
                        print(f"    [{k}] {v:#012x}{'  <== anchor' if v in anchors else ''}")
        print(f"{hits} windows matched an anchor\n")

    print(f"{len(tables)} seven-entry tables\n")
    for sec, at, entries in tables:
        sq, _ = fingerprint(dll, entries[0])
        f = owner(img, entries[0])
        size = ""
        if f:
            for b, e, _u in img._pdata:
                if img.base + b == f[0]:
                    size = f"{e - b:#x}"
                    break
        mark = "  <== raycast?" if sq else ""
        print(f"{sec} {at:#012x}  [0]={entries[0]:#012x} sqrt={sq} size={size} "
              f"[5]={entries[5]:#012x} [6]={entries[6]:#012x}{mark}")


main()
