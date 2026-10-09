"""Find PhysX's `gXxxMap[eHEIGHTFIELD] = fn` registration stores, and the tables they patch.

PhysX keeps its per-geometry dispatch tables as plain globals and fills the heightfield slot at
runtime (`registerHeightFields_Raycasts` and friends), so a table is identified by the store into
its last slot rather than by scanning `.data` for pointer runs — several of the tables are rows of a
2D array and a run scan splits them on the lower triangle's NULLs.

Emits every `lea rax,[rip+a]; mov [rip+b],rax` pair in `.text` together with the 7 qwords ending at
the store target, which is the candidate table.
"""

import struct
import sys

from pemap import Image, owner

COUNT = 7  # PxGeometryType::eGEOMETRY_COUNT


def stores(img):
    """Every `lea rax,[rip+x]; mov [rip+y],rax` in `.text`, as (site, value_va, target_va)."""
    _, rva, vsize, foff, _ = img.section(".text")
    data, base = img.data, img.base + rva
    out = []
    at = foff
    end = foff + vsize
    while True:
        at = data.find(b"\x48\x8d\x05", at, end)
        if at < 0:
            return out
        if data[at + 7:at + 10] == b"\x48\x89\x05":
            va = base + (at - foff)
            value = va + 7 + struct.unpack_from("<i", data, at + 3)[0]
            target = va + 14 + struct.unpack_from("<i", data, at + 10)[0]
            out.append((va, value, target))
        at += 1


def main():
    img = Image(sys.argv[1])
    funcs = img.functions()
    _, trva, tvsize, _, _ = img.section(".text")
    lo, hi = img.base + trva, img.base + trva + tvsize

    for site, value, target in stores(img):
        if not lo <= value < hi:
            continue
        table = target - (COUNT - 1) * 8
        off = img.va_to_file(table)
        if off is None:
            continue
        slots = struct.unpack_from(f"<{COUNT}Q", img.data, off)
        # A dispatch table's every slot is code. A 2D table's row has NULLs in its lower triangle,
        # which is exactly what tells `gRaycastMap` apart from an overlap row.
        if not all(lo <= s < hi for s in slots):
            continue
        o = owner(img, site)
        print(f"store {site:#012x} in fn {o[0]:#012x}  value {value:#012x}  table {table:#012x}"
              if o else f"store {site:#012x}  value {value:#012x}  table {table:#012x}")
        for i, s in enumerate(slots):
            f = owner(img, s)
            print(f"    [{i}] {s:#012x}" + (f"  fn {f[0]:#012x}" if f else "  (no .pdata)"))


if __name__ == "__main__":
    main()
