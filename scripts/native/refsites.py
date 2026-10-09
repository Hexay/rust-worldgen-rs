"""Find the CODE that references PhysX's ray-triangle culling epsilon in UnityPlayer.dll.

The constant 2**-46 sits in .rdata; the comparison against it is RIP-relative, so the byte search
that located the literal does not locate the routine. This maps sections, finds the literal's
virtual addresses, then scans .text for any 4-byte displacement that resolves to one of them —
which is what `comiss xmm, [rip+disp32]` looks like from the outside.

Prints code VAs and the file offsets to hand to objdump.

  py -3 refsites.py <dll>
"""
import struct, sys

path = sys.argv[1]
data = open(path, "rb").read()

pe = struct.unpack_from("<I", data, 0x3C)[0]
assert data[pe:pe + 4] == b"PE\0\0", "not a PE"
n_sections = struct.unpack_from("<H", data, pe + 6)[0]
opt_size = struct.unpack_from("<H", data, pe + 20)[0]
magic = struct.unpack_from("<H", data, pe + 24)[0]
image_base = struct.unpack_from("<Q" if magic == 0x20B else "<I", data, pe + 24 + (24 if magic == 0x20B else 28))[0]
sec_off = pe + 24 + opt_size

sections = []
for i in range(n_sections):
    o = sec_off + 40 * i
    name = data[o:o + 8].rstrip(b"\0").decode("latin1")
    vsize, va, rawsize, raw = struct.unpack_from("<IIII", data, o + 8)
    sections.append((name, va, vsize, raw, rawsize))
    print(f"  {name:8} VA {va:#010x} size {vsize:#010x} raw {raw:#010x}")

def file_to_va(off):
    for _, va, vsize, raw, rawsize in sections:
        if raw <= off < raw + rawsize:
            return image_base + va + (off - raw)
    return None

def section_of(name):
    for s in sections:
        if s[0] == name:
            return s
    return None

needle = struct.pack("<f", 2.0 ** -46)
lit_vas = set()
start = 0
while True:
    at = data.find(needle, start)
    if at < 0:
        break
    start = at + 1
    va = file_to_va(at)
    if va is not None:
        lit_vas.add(va)
print(f"\n{len(lit_vas)} literal VAs for 2**-46")

text = section_of(".text")
if text is None:
    sys.exit("no .text")
_, tva, tvsize, traw, trawsize = text
hits = []
for i in range(trawsize - 4):
    disp = struct.unpack_from("<i", data, traw + i)[0]
    if -0x8000000 < disp < 0x8000000:
        target = image_base + tva + i + 4 + disp
        if target in lit_vas:
            hits.append((image_base + tva + i, traw + i))
print(f"{len(hits)} RIP-relative references from .text")
for va, off in hits[:40]:
    print(f"  code ~{va:#012x}  file {off:#010x}")
