"""Every reference to a virtual address in a PE: stored pointers and RIP-relative code operands.

`pemap.py callers` only sees `E8`/`E9` rel32, so a routine reached through a dispatch table looks
uncalled. This finds the other two ways an address appears: as an 8-byte value sitting in a data
section (a function-pointer table entry, which the table scan misses when a null entry breaks the
run), and as the target of a `lea`/`mov` RIP-relative operand in `.text`.

  py -3 xrefs.py <dll> <va> [va ...]
"""
import struct, sys

sys.path.insert(0, __file__.rsplit("\\", 1)[0].rsplit("/", 1)[0])
from pemap import Image  # noqa: E402


def main():
    img = Image(sys.argv[1])
    data = img.data
    _, trva, tvsize, traw, trawsize = img.section(".text")
    for a in sys.argv[2:]:
        va = int(a, 16)
        print(f"\n=== {va:#012x} ===")
        needle = struct.pack("<Q", va)
        start, stored = 0, []
        while True:
            at = data.find(needle, start)
            if at < 0:
                break
            start = at + 1
            for name, srva, vsize, raw, rawsize in img.sections:
                if raw <= at < raw + rawsize:
                    stored.append((name, img.base + srva + (at - raw)))
                    break
        for name, at in stored:
            print(f"  stored in {name} at {at:#012x}")
        n = min(tvsize, trawsize) - 4
        rip = 0
        for i in range(n):
            disp = struct.unpack_from("<i", data, traw + i)[0]
            if -0x8000000 < disp < 0x8000000 and img.base + trva + i + 4 + disp == va:
                print(f"  rip-relative operand ends at {img.base + trva + i:#012x}")
                rip += 1
                if rip > 12:
                    print("  ... more")
                    break
        if not stored and not rip:
            print("  no references found")


main()
