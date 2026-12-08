"""Artefact-by-artefact comparison of two probe traces, and the first stage where they part.

    py -3 scripts/capture/tracediff.py <traceA> <traceB> [--ignore-world KEY,...]

Compares what both traces hold: final layers, prefabs/paths, every stage record in stages.jsonl,
every snapshot boundary (following -in same-as.txt pointers), monument draw/score streams and the
JSON dumps. Exit code 0 only when every shared artefact is identical. See docs/guides/CUSTOM-CAPTURES.md.
"""
import argparse
import hashlib
import json
import re
import sys
from pathlib import Path

# Per-run identity, not world content.
WORLD_VOLATILE = {"seedIdentifier", "mapFileName", "spawnTimings", "configFile", "configString",
                  "overrides", "custom"}
STAGE_VOLATILE = {"ms"}


def digest(path):
    h = hashlib.sha256()
    with open(path, "rb") as f:
        for chunk in iter(lambda: f.read(1 << 20), b""):
            h.update(chunk)
    return h.hexdigest()


def byte_diff(a, b):
    """Differing byte count, or None when the sizes differ."""
    da, db = a.read_bytes(), b.read_bytes()
    if len(da) != len(db):
        return None
    return sum(1 for x, y in zip(da, db) if x != y)


def snapshot_dir(root, name):
    d = root / "snapshots" / name
    pointer = d / "same-as.txt"
    if pointer.exists():
        return root / "snapshots" / pointer.read_text().strip()
    return d


def order_of(name):
    m = re.match(r"(\d+)-", name)
    return int(m.group(1)) if m else -1


def stage_records(path):
    out = {}
    if not path.exists():
        return out
    for line in path.read_text(encoding="utf-8").splitlines():
        if '"kind":"stage"' not in line:
            continue
        r = json.loads(line)
        for k in STAGE_VOLATILE:
            r.pop(k, None)
        out.setdefault(r["order"], []).append(r)
    return out


def compare_files(label, a, b, rows, detail_bytes=False):
    if not (a.exists() and b.exists()):
        return
    same = a.stat().st_size == b.stat().st_size and digest(a) == digest(b)
    note = ""
    if not same and detail_bytes:
        n = byte_diff(a, b)
        note = "size differs" if n is None else f"{n} byte(s) differ"
    rows.append((label, same, note))


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("a", type=Path)
    ap.add_argument("b", type=Path)
    ap.add_argument("--ignore-world", default="", help="extra world.json keys to skip")
    args = ap.parse_args()
    a, b = args.a, args.b
    rows = []

    for f in sorted((a / "layers").glob("*.bin")):
        compare_files(f"layers/{f.name}", f, b / "layers" / f.name, rows, detail_bytes=True)
    for name in ["prefabs.json", "paths.json", "monuments.json", "decor.json", "dungeon.json",
                 "dungeonrules.json", "placer-counters.json", "terrain.json", "statics.json",
                 "env_volumes.json", "placement-matrices.json"]:
        compare_files(name, a / name, b / name, rows)
    for f in sorted(a.glob("monument-*.bin")):
        compare_files(f.name, f, b / f.name, rows)

    wa, wb = a / "world.json", b / "world.json"
    if wa.exists() and wb.exists():
        skip = WORLD_VOLATILE | {k for k in args.ignore_world.split(",") if k}
        ja, jb = json.loads(wa.read_text()), json.loads(wb.read_text())
        keys = sorted((set(ja) | set(jb)) - skip)
        bad = [k for k in keys if ja.get(k) != jb.get(k)]
        rows.append(("world.json", not bad, ", ".join(bad)))

    sa, sb = stage_records(a / "stages.jsonl"), stage_records(b / "stages.jsonl")
    stage_diff = [o for o in sorted(set(sa) | set(sb)) if sa.get(o) != sb.get(o)]
    if sa and sb:
        first = stage_diff[0] if stage_diff else None
        rows.append(("stages.jsonl records", not stage_diff,
                     f"{len(stage_diff)} order(s) differ, first {first}" if stage_diff else f"{len(sa)} orders"))

    snaps = []
    if (a / "snapshots").exists() and (b / "snapshots").exists():
        names = sorted({p.name for p in (a / "snapshots").iterdir()} & {p.name for p in (b / "snapshots").iterdir()},
                       key=lambda n: (order_of(n), n))
        for name in names:
            da, db = snapshot_dir(a, name), snapshot_dir(b, name)
            files = sorted({p.name for p in da.iterdir()} & {p.name for p in db.iterdir()})
            bad = [f for f in files if digest(da / f) != digest(db / f)]
            snaps.append((name, bad, len(files)))
        diff_snaps = [s for s in snaps if s[1]]
        note = f"{len(snaps)} boundaries"
        if diff_snaps:
            note = f"{len(diff_snaps)}/{len(snaps)} differ, first {diff_snaps[0][0]} ({', '.join(diff_snaps[0][1])})"
        rows.append(("snapshots", not diff_snaps, note))

    print(f"A {a}\nB {b}\n")
    for label, same, note in rows:
        print(f"  {label:<32} {'SAME' if same else 'DIFF'}  {note}")
    if stage_diff:
        print("\nstage records that differ (order type: keys):")
        for o in stage_diff[:25]:
            ra, rb = (sa.get(o) or [{}])[0], (sb.get(o) or [{}])[0]
            keys = [k for k in sorted(set(ra) | set(rb)) if ra.get(k) != rb.get(k)]
            if "fields" in keys:
                fa, fb = ra.get("fields") or {}, rb.get("fields") or {}
                keys.remove("fields")
                keys += [f"fields.{k}" for k in sorted(set(fa) | set(fb)) if fa.get(k) != fb.get(k)]
            print(f"  {o:>4} {ra.get('type') or rb.get('type')}: {', '.join(keys)}")
    if snaps and any(s[1] for s in snaps):
        print("\nsnapshot boundaries that differ (name: files):")
        for name, bad, _ in [s for s in snaps if s[1]][:25]:
            print(f"  {name}: {', '.join(bad)}")
    diffs = sum(1 for _, same, _ in rows if not same)
    print(f"\n{len(rows)} artefact group(s), {diffs} differ")
    return 1 if diffs else 0


if __name__ == "__main__":
    sys.exit(main())
