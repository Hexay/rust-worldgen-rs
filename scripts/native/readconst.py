"""Read float constants out of UnityPlayer.dll by virtual address.

The triangle test's bounds are emitted as `det*c1` and `det*c2` rather than `-enlarge*det` and
`det + enlarge*det`, so the enlarge value PhysX was compiled with can be read straight out of the
constant pool instead of guessed: c1 = -enlarge, c2 = 1 + enlarge.

  py -3 readconst.py <dll> <va> [va ...]
"""
import struct, sys

path, vas = sys.argv[1], [int(v, 16) for v in sys.argv[2:]]
data = open(path, "rb").read()
pe = struct.unpack_from("<I", data, 0x3C)[0]
n_sections = struct.unpack_from("<H", data, pe + 6)[0]
opt_size = struct.unpack_from("<H", data, pe + 20)[0]
magic = struct.unpack_from("<H", data, pe + 24)[0]
image_base = struct.unpack_from("<Q" if magic == 0x20B else "<I", data,
                                pe + 24 + (24 if magic == 0x20B else 28))[0]
sec_off = pe + 24 + opt_size
sections = []
for i in range(n_sections):
    o = sec_off + 40 * i
    name = data[o:o + 8].rstrip(b"\0").decode("latin1")
    vsize, va, rawsize, raw = struct.unpack_from("<IIII", data, o + 8)
    sections.append((name, va, vsize, raw, rawsize))

def va_to_file(va):
    rel = va - image_base
    for name, sva, vsize, raw, rawsize in sections:
        if sva <= rel < sva + max(vsize, rawsize):
            return raw + (rel - sva), name
    return None, None

for va in vas:
    off, name = va_to_file(va)
    if off is None:
        print(f"{va:#012x}: not mapped")
        continue
    f = struct.unpack_from("<f", data, off)[0]
    raw = struct.unpack_from("<I", data, off)[0]
    print(f"{va:#012x} [{name}] = {f!r}   bits {raw:#010x}")
