"""Map addresses in a PE to their containing function, and walk the static call graph.

`refsites.py` finds 34 places that reference the ray-triangle culling epsilon, but a reference is
not a routine: `intersectRayTriangle` is inlined everywhere and only ONE of those copies is on the
scaled-triangle-mesh raycast path. This resolves each site to the function that contains it using
the `.pdata` exception directory (every x64 function with a frame gets a RUNTIME_FUNCTION), then
builds a caller index by scanning `.text` for `E8`/`E9` rel32 whose target is a function start.

`-in` pointer tables matter too: PhysX dispatches raycasts through a per-geometry-type array of
function pointers in `.rdata`, so a function that appears in a 7-or-8 entry pointer run is a
dispatch leaf and its index names the geometry type.

  py -3 pemap.py <dll> containing <va> [va ...]
  py -3 pemap.py <dll> callers <va> [depth]
  py -3 pemap.py <dll> tables            # pointer runs in .rdata that land in .text
"""
import struct, sys
from collections import defaultdict


class Image:
    def __init__(self, path):
        self.data = data = open(path, "rb").read()
        pe = struct.unpack_from("<I", data, 0x3C)[0]
        assert data[pe:pe + 4] == b"PE\0\0", "not a PE"
        n_sections = struct.unpack_from("<H", data, pe + 6)[0]
        opt_size = struct.unpack_from("<H", data, pe + 20)[0]
        magic = struct.unpack_from("<H", data, pe + 24)[0]
        wide = magic == 0x20B
        self.base = struct.unpack_from("<Q" if wide else "<I", data,
                                       pe + 24 + (24 if wide else 28))[0]
        sec_off = pe + 24 + opt_size
        self.sections = []
        for i in range(n_sections):
            o = sec_off + 40 * i
            name = data[o:o + 8].rstrip(b"\0").decode("latin1")
            vsize, rva, rawsize, raw = struct.unpack_from("<IIII", data, o + 8)
            self.sections.append((name, rva, vsize, raw, rawsize))

    def section(self, name):
        for s in self.sections:
            if s[0] == name:
                return s
        raise KeyError(name)

    def rva_to_file(self, rva):
        for _, srva, vsize, raw, rawsize in self.sections:
            if srva <= rva < srva + max(vsize, rawsize):
                off = raw + (rva - srva)
                return off if off < len(self.data) else None
        return None

    def va_to_file(self, va):
        return self.rva_to_file(va - self.base)

    def in_text(self, va):
        _, rva, vsize, _, _ = self.section(".text")
        return rva <= va - self.base < rva + vsize

    def functions(self):
        """Sorted (start_va, end_va) from .pdata RUNTIME_FUNCTION entries."""
        _, rva, vsize, raw, rawsize = self.section(".pdata")
        out = []
        for o in range(raw, raw + min(vsize, rawsize), 12):
            begin, end, _unwind = struct.unpack_from("<III", self.data, o)
            if begin and end > begin:
                out.append((self.base + begin, self.base + end))
        out.sort()
        return out


def unwind_parent(img, begin_rva, unwind_rva):
    """If this RUNTIME_FUNCTION is a chained fragment, return the parent's (begin, unwind) RVAs.

    A big function compiled with separated cold/hot chunks gets one RUNTIME_FUNCTION per chunk, and
    only the first names the function. UNW_FLAG_CHAININFO (0x4) says the UNWIND_INFO is followed by
    the parent's RUNTIME_FUNCTION, so the chain walks back to the real entry point — which is what
    the call-graph scan needs, since nothing ever calls a fragment.
    """
    off = img.rva_to_file(unwind_rva)
    if off is None:
        return None
    ver_flags = img.data[off]
    if (ver_flags >> 3) & 0x4 == 0:
        return None
    count = img.data[off + 2]
    chain = off + 4 + 2 * ((count + 1) & ~1)
    pbegin, _pend, punwind = struct.unpack_from("<III", img.data, chain)
    return (pbegin, punwind) if pbegin and pbegin != begin_rva else None


def owner(img, va):
    """Walk chained unwind info from the fragment containing `va` to the owning function's start."""
    entries = getattr(img, "_pdata", None)
    if entries is None:
        _, rva, vsize, raw, rawsize = img.section(".pdata")
        entries = []
        for o in range(raw, raw + min(vsize, rawsize), 12):
            b, e, u = struct.unpack_from("<III", img.data, o)
            if b and e > b:
                entries.append((b, e, u))
        entries.sort()
        img._pdata = entries
    target = va - img.base
    lo, hi = 0, len(entries) - 1
    cur = None
    while lo <= hi:
        mid = (lo + hi) // 2
        b, e, u = entries[mid]
        if target < b:
            hi = mid - 1
        elif target >= e:
            lo = mid + 1
        else:
            cur = (b, u)
            break
    if cur is None:
        return None
    hops = 0
    while hops < 16:
        parent = unwind_parent(img, cur[0], cur[1])
        if parent is None:
            break
        cur = parent
        hops += 1
    return img.base + cur[0], hops


def containing(funcs, va):
    lo, hi = 0, len(funcs) - 1
    while lo <= hi:
        mid = (lo + hi) // 2
        s, e = funcs[mid]
        if va < s:
            hi = mid - 1
        elif va >= e:
            lo = mid + 1
        else:
            return s, e
    return None


def call_index(img, starts):
    """target_va -> [call_site_va]; E8 rel32 and E9 rel32 whose target is a known function start."""
    _, rva, vsize, raw, rawsize = img.section(".text")
    data, base = img.data, img.base
    edges = defaultdict(list)
    n = min(vsize, rawsize) - 5
    for i in range(n):
        op = data[raw + i]
        if op != 0xE8 and op != 0xE9:
            continue
        disp = struct.unpack_from("<i", data, raw + i + 1)[0]
        target = base + rva + i + 5 + disp
        if target in starts:
            edges[target].append(base + rva + i)
    return edges


def pointer_tables(img):
    """Runs of >=4 consecutive 8-byte values that all point into .text, reported with index."""
    _, trva, tvsize, _, _ = img.section(".text")
    lo, hi = img.base + trva, img.base + trva + tvsize
    runs = []
    for sec in (".rdata", ".data"):
        try:
            _, rva, vsize, raw, rawsize = img.section(sec)
        except KeyError:
            continue
        data = img.data
        n = min(vsize, rawsize) // 8
        run = []
        for i in range(n):
            v = struct.unpack_from("<Q", data, raw + i * 8)[0]
            if lo <= v < hi:
                run.append((img.base + rva + i * 8, v))
            else:
                if len(run) >= 4:
                    runs.append((sec, run))
                run = []
        if len(run) >= 4:
            runs.append((sec, run))
    return runs


def main():
    path, mode = sys.argv[1], sys.argv[2]
    img = Image(path)
    funcs = img.functions()
    starts = {s for s, _ in funcs}

    if mode == "containing":
        seen = {}
        for a in sys.argv[3:]:
            va = int(a, 16)
            f = containing(funcs, va)
            if f is None:
                print(f"{va:#012x}  -> no .pdata entry")
                continue
            seen.setdefault(f, []).append(va)
        print(f"{len(seen)} distinct functions over {len(sys.argv) - 3} sites\n")
        for (s, e), vas in sorted(seen.items()):
            off = img.va_to_file(s)
            print(f"func {s:#012x}-{e:#012x}  size {e - s:#7x}  file {off:#010x}  "
                  f"sites {' '.join(f'{v:#x}' for v in vas)}")

    elif mode == "owner":
        for a in sys.argv[3:]:
            va = int(a, 16)
            r = owner(img, va)
            print(f"{va:#012x} -> {r[0]:#012x} ({r[1]} chain hops), file {img.va_to_file(r[0]):#010x}"
                  if r else f"{va:#012x} -> not in .pdata")

    elif mode == "callers":
        root = int(sys.argv[3], 16)
        depth = int(sys.argv[4]) if len(sys.argv) > 4 else 2
        edges = call_index(img, starts)
        frontier = {owner(img, root)[0]}
        seen = set(frontier)
        for level in range(depth):
            nxt = set()
            print(f"\n--- level {level + 1} ---")
            for f in sorted(frontier):
                sites = edges.get(f, [])
                print(f"  {f:#012x}  {len(sites)} callers")
                for site in sites[:12]:
                    c = owner(img, site)
                    if c and c[0] not in seen:
                        nxt.add(c[0])
                    print(f"      from {site:#012x} in {c[0]:#012x}" if c else
                          f"      from {site:#012x} (no func)")
            seen |= nxt
            frontier = nxt
            if not frontier:
                break

    elif mode == "dump":
        start, count = int(sys.argv[3], 16), int(sys.argv[4])
        _, trva, tvsize, _, _ = img.section(".text")
        lo, hi = img.base + trva, img.base + trva + tvsize
        for i in range(count):
            va = start + i * 8
            off = img.va_to_file(va)
            if off is None:
                print(f"  {va:#012x}  <unmapped>")
                continue
            v = struct.unpack_from("<Q", img.data, off)[0]
            tag = ""
            if lo <= v < hi:
                o = owner(img, v)
                tag = f"  -> .text" + (f" (fn {o[0]:#012x})" if o else " (no .pdata)")
            print(f"  {va:#012x} [{i}] {v:#018x}{tag}")

    elif mode == "tables":
        for sec, run in pointer_tables(img):
            print(f"{sec} table at {run[0][0]:#012x}  {len(run)} entries")
            for i, (at, v) in enumerate(run):
                print(f"    [{i}] {v:#012x}")


if __name__ == "__main__":
    main()
