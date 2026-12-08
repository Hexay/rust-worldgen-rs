"""Extract the build-keyed artefacts `worldgen generate` reads in place of a trace.

    py -3 scripts/bake/artefacts.py --build <build> [--traces DIR] [--out DIR]

Writes <out>/<build>/ (default out: <tree>/artefacts) — layout and rationale in
docs/guides/QUICKSTART.md "Artefacts". Probe dumps only, never game files. Fails, naming the
traces, when two full captures of the build disagree on the schedule.
"""
import argparse
import hashlib
import json
import os
import re
import shutil
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
SCHEDULE_KEYS = ("kind", "order", "type", "declaredOn", "seedIn", "fields")
VINTAGE_KEYS = ("seed", "salt", "size", "seedIdentifier")
# Asset state: static per build, found by sibling search. Run state (dungeon.json, prefabs.json,
# env_volumes.json, placement-matrices.json, ...) is never copied — the artefact must not let a
# trace-free run borrow a captured world.
ASSET_DUMPS = ("monuments.json", "assetrules.json", "decor.json", "dungeonrules.json")
# The pins scripts/verify/mapcheck.sh passes today; the artefact must answer exactly as they do.
DEFAULT_RULES = "{build}-6000-1337-rules"
DEFAULT_ASSET_RULES = "{build}-4500-1337-assetrules"


def main_tree() -> Path:
    common = os.popen(f'git -C "{ROOT}" rev-parse --path-format=absolute --git-common-dir').read().strip()
    return Path(common).parent if common else ROOT


def vintage(trace: Path) -> dict:
    # world.json is ~99% spawnTimings; the four scalars precede it.
    text = (trace / "world.json").read_bytes().decode("utf-8")
    at = text.find('"spawnTimings"')
    if at >= 0:
        text = text[:at].rstrip().rstrip(",") + "}"
    world = json.loads(text)
    return {key: world[key] for key in VINTAGE_KEYS}


def procgen(v: dict) -> str:
    # seedIdentifier is <config hash>_<procgen>_<run name>.
    return v["seedIdentifier"].split("_")[1]


def stage_records(trace: Path) -> list:
    """The records schedule.rs parses: kind=stage with a seed. Nested twins are kept; it drops them."""
    out = []
    for line in (trace / "stages.jsonl").read_bytes().decode("utf-8").splitlines():
        if line.strip():
            record = json.loads(line)
            if record.get("kind") == "stage" and record.get("seedIn") is not None:
                out.append(record)
    return out


def signature(records: list) -> list:
    """What generate consumes, with the seed as an offset: orders and timings move with the world."""
    base = records[0]["seedIn"]
    return [(r["type"], r.get("declaredOn"), r["seedIn"] - base, json.dumps(r.get("fields"), sort_keys=True))
            for r in records]


def world_traces(traces: Path, build: str) -> list:
    pattern = re.compile(rf"^{build}-(\d+)-(\d+)$")
    found = []
    for entry in sorted(traces.iterdir()):
        m = pattern.match(entry.name)
        if m and (entry / "stages.jsonl").is_file() and (entry / "world.json").is_file():
            found.append((int(m.group(1)), int(m.group(2)), entry))
    return found


def check_schedules(found: list) -> tuple:
    """(source trace, [verified rows]) — or exits naming every disagreement."""
    signatures = [(size, seed, trace, signature(stage_records(trace))) for size, seed, trace in found]
    source = min(signatures, key=lambda s: (s[0], s[1]))
    disagree = [trace.name for _, _, trace, sig in signatures if sig != source[3]]
    if disagree:
        sys.exit(f"schedule: {', '.join(disagree)} disagree with {source[2].name} — this build's "
                 "sequence is not size-independent; see QUICKSTART.md \"Sizes\" before shipping one")
    return source[2], [{"trace": t.name, "size": size, "seed": seed} for size, seed, t, _ in signatures]


def write(path: Path, text: str) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_bytes(text.encode("utf-8"))


def write_json(path: Path, value) -> None:
    write(path, json.dumps(value, indent=2) + "\n")


def write_schedule(source: Path, out: Path) -> None:
    lines = [json.dumps({k: r[k] for k in SCHEDULE_KEYS if k in r}, separators=(",", ":"))
             for r in stage_records(source)]
    write(out / "schedule" / "stages.jsonl", "\n".join(lines) + "\n")
    write_json(out / "schedule" / "world.json", vintage(source))


def sha256(path: Path) -> str:
    h = hashlib.sha256()
    with open(path, "rb") as f:
        for block in iter(lambda: f.read(1 << 20), b""):
            h.update(block)
    return h.hexdigest()


def mirror_rules(traces: Path, build: str, out: Path) -> dict:
    """rules/<trace>/ for every capture of the build holding an asset dump: same names, same mtimes,
    a vintage-only world.json — so every sibling search (name order, same build first, newest
    first) walks the same candidates in the same order it walks in traces/."""
    rules = out / "rules"
    copies = {name: sorted(traces.glob(f"{build}-*/{name}")) for name in ASSET_DUMPS}
    # Byte-identical copies collapse to the newest, which a newest-first search would reach first.
    for name, found in copies.items():
        if len(found) > 1 and len({sha256(p) for p in found}) == 1:
            copies[name] = [max(found, key=lambda p: p.stat().st_mtime)]
    sources = {}
    for name, found in copies.items():
        for src in found:
            dest = rules / src.parent.name
            dest.mkdir(parents=True, exist_ok=True)
            shutil.copy2(src, dest / name)
            if (src.parent / "world.json").is_file() and not (dest / "world.json").exists():
                write_json(dest / "world.json", vintage(src.parent))
            sources.setdefault(name, []).append(src.parent.name)
    return sources


def main() -> None:
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("--build", required=True, help="steam buildid; traces are named <build>-...")
    ap.add_argument("--traces", type=Path, default=Path(os.environ.get("MAPX_TRACES", main_tree() / "traces")))
    ap.add_argument("--out", type=Path, default=ROOT / "artefacts")
    ap.add_argument("--rules", help="capture pinned for monument rules and decor (MAPX_RULES_TRACE)")
    ap.add_argument("--asset-rules", help="capture whose assetrules.json is merged first (MAPX_ASSET_RULES)")
    a = ap.parse_args()
    traces, build = a.traces, a.build
    pins = {"rules": a.rules or DEFAULT_RULES.format(build=build),
            "assetRules": a.asset_rules or DEFAULT_ASSET_RULES.format(build=build)}
    for need in (traces / pins["rules"] / "monuments.json", traces / pins["assetRules"] / "assetrules.json"):
        if not need.is_file():
            sys.exit(f"missing {need} — capture it (task probe:rules) or pass --rules/--asset-rules")

    found = world_traces(traces, build)
    if not found:
        sys.exit(f"no {build}-<size>-<seed> world trace with stages.jsonl under {traces}")
    builds = {procgen(vintage(t)) for _, _, t in found}
    if len(builds) != 1:
        sys.exit(f"captures named {build}-* report procgen {sorted(builds)} — one build per artefact")

    out = a.out / build
    if out.exists():
        shutil.rmtree(out)
    source, verified = check_schedules(found)
    write_schedule(source, out)
    sources = mirror_rules(traces, build, out)
    sources["schedule"] = [source.name]
    manifest = {
        "build": build,
        "procgen": builds.pop(),
        "schedule": {"sizeIndependent": True, "verifiedAgainst": verified},
        "pins": pins,
        "sources": sources,
        "sha256": {str(p.relative_to(out)).replace("\\", "/"): sha256(p)
                   for p in sorted(out.rglob("*")) if p.is_file()},
    }
    write_json(out / "manifest.json", manifest)
    sizes = sorted({v["size"] for v in verified})
    print(f"artefacts for build {build} (procgen {manifest['procgen']}) -> {out}")
    print(f"  schedule from {source.name}; identical in {len(verified)} captures at sizes {sizes}")
    for name, src in sources.items():
        print(f"  {name:18} <- {', '.join(src)}")


if __name__ == "__main__":
    main()
