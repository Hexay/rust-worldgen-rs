"""What a capture is worth, per registered stage, before anyone scores it.

    py -3 scripts/capture/coverage.py <trace> [more traces...]

`verify.ps1` says PASS/FAIL/SKIP; this says whether a PASS could have meant anything. For every
instance in the capture's `stages.jsonl` it reports whether the boundary the sweep would score is
byte-identical in and out — docs/status/COVERAGE.md's claim D. A registered stage on a NOMOVE boundary scores
`bit-exact` by copying its input, which is why `cli/stage.rs` now calls that VACUOUS.

Exit code is the number of registered instances that would be vacuous, so a capture's coverage
value is known before 13 GB is spent on the next one. Instances that move a layer and are NOT
registered are printed too: those are the porting queue.

Every boundary lands in exactly one of four buckets and they are asserted to sum. The fourth --
unregistered AND moving nothing -- was omitted until 2026-09-02, so `GenerateRoadMeshes`,
`GenerateRailMeshes`, `GenerateWireMeshes`, `GenerateRiverMeshes` and `CollateTrainTracks` appeared
in no line of the output at either size. Six of 93 rows at 4500 simply vanished, and the report read
as if the queue were the whole of what was left. They are unported and they are also unfalsifiable
in this corpus: the capture records layers, and their output is mesh, so a port of them would score
`bit-exact` against nothing. That is a capture-design gap and it belongs on the page saying so.
"""
import importlib.util
import os
import re
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(HERE)
REGISTRY = os.path.join(ROOT, 'worldgen', 'src', 'stages', 'registry.rs')

_spec = importlib.util.spec_from_file_location('tracelayers', os.path.join(HERE, 'layers.py'))
tracelayers = importlib.util.module_from_spec(_spec)
_spec.loader.exec_module(tracelayers)

ENTRY = re.compile(r'StageImpl\s*\{\s*class:\s*"([^"]+)"\s*,\s*description:\s*'
                   r'(?:None|Some\("([^"]+)"\))')


def registrations(path=REGISTRY):
    """`registry.rs::all()` as a set of classes and a set of (class, description) pairs.

    Read from the source rather than passed in: a lane that registers a stage and forgets to update
    a script argument would otherwise show its own stage as unported.
    """
    text = open(path, encoding='utf-8').read()
    body = text[text.index('pub fn all()'):]
    classes, instances = set(), set()
    for cls, description in ENTRY.findall(body):
        if description:
            instances.add((cls, description))
        else:
            classes.add(cls)
    return classes, instances


def registered(classes, instances, cls, description):
    """`registry::find` — an instance-keyed entry wins, else the class-keyed one."""
    return (cls, description) in instances or cls in classes


def report(trace, classes, instances):
    rows = sorted(tracelayers.moved_layers(trace), key=lambda r: r[1])
    if not rows:
        print(f"{trace}: no snapshotted boundaries")
        return 0

    vacuous, scoreable, queue, dark = [], 0, [], []
    for _, order, cls, description, moved in rows:
        if registered(classes, instances, cls, description):
            if moved:
                scoreable += 1
            else:
                vacuous.append((order, cls, description))
        elif moved:
            queue.append((order, cls, description, moved))
        else:
            dark.append((order, cls, description))

    # The four buckets partition the boundaries. Asserted rather than trusted: the fourth one was
    # missing for months and its absence was invisible precisely because nothing summed the rest.
    assert scoreable + len(vacuous) + len(queue) + len(dark) == len(rows)

    print(f"== {trace}")
    print(f"   {len(rows)} snapshotted boundaries | {scoreable} registered and scoreable | "
          f"{len(vacuous)} registered and VACUOUS | {len(queue)} unported but scoreable | "
          f"{len(dark)} unported and UNSCOREABLE")
    if vacuous:
        print("   registered, nothing to score here (a PASS would only prove the copy):")
        for order, cls, description in vacuous:
            print(f"     @{order:<5d} {cls:28s} {description}")
    if queue:
        print("   moves a layer, not registered - the porting queue:")
        for order, cls, description, moved in queue:
            print(f"     @{order:<5d} {cls:28s} {description:30s} "
                  f"{' '.join(n.split('.')[0] for n in moved)}")
    if dark:
        print("   not registered, and no layer moves here - porting it would be unfalsifiable:")
        for order, cls, description in dark:
            print(f"     @{order:<5d} {cls:28s} {description}")
    return len(vacuous)


def main():
    if len(sys.argv) < 2:
        raise SystemExit(__doc__)
    classes, instances = registrations()
    total = 0
    for trace in sys.argv[1:]:
        total += report(trace, classes, instances)
        print()
    return total


if __name__ == '__main__':
    sys.exit(main())
