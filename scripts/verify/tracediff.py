"""Byte-compare the artefacts of two captures — the determinism check.

Two runs of one seed and size at one build must produce identical bytes. If they do, a residual
against the port is a difference in what we feed the port, not nondeterminism in the game, and the
whole class of "maybe the generator is not reproducible" explanations is closed.

Reports per file rather than a single verdict: `procobj-meshes.bin` differing means the *inputs*
(pose, scale, vertices) moved, which is a different and much worse finding than `procobj-hits.bin`
differing, and one summary line would hide which.

    py -3 scripts/verify/tracediff.py traces/<a> traces/<b>
"""

import hashlib
import pathlib
import sys


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def first_difference(a, b):
    """Byte offset of the first difference, or None when one is a prefix of the other."""
    for i, (x, y) in enumerate(zip(a, b)):
        if x != y:
            return i
    return None


def main():
    a, b = pathlib.Path(sys.argv[1]), pathlib.Path(sys.argv[2])
    names = sorted({p.name for d in (a, b) for p in d.iterdir() if p.is_file()})
    worst = 0
    for name in names:
        pa, pb = a / name, b / name
        if not pa.exists() or not pb.exists():
            print(f"  {name:24} ONLY IN {'A' if pa.exists() else 'B'}")
            worst = max(worst, 2)
            continue
        # stages.jsonl and the logs carry timestamps and the per-run identity, so they cannot match
        # and their mismatch says nothing.
        note = "  (timestamped — expected to differ)" if name.endswith((".jsonl", ".log")) else ""
        da, db = digest(pa), digest(pb)
        if da == db:
            print(f"  {name:24} identical  {pa.stat().st_size:>10} bytes")
            continue
        ba, bb = pa.read_bytes(), pb.read_bytes()
        at = first_difference(ba, bb)
        where = f"first diff at byte {at}" if at is not None else "one is a prefix of the other"
        print(f"  {name:24} DIFFERS    {len(ba)} vs {len(bb)} bytes, {where}{note}")
        if not note:
            worst = max(worst, 1)
    print("\nidentical on every untimestamped artefact" if worst == 0 else
          "\nDIFFERENCES ABOVE — see per-file lines")
    return worst


if __name__ == "__main__":
    sys.exit(main())
