"""Which stages move a scoreable layer, and which are already ported.

    py -3 scripts/capture/layers.py traces/25675327-4500-1337[Class,Class,...]

For every `stage` record in a capture, resolves its `-in` and `-out` snapshots through
`same-as.txt` and reports the layers whose bytes differ. A stage that moves nothing has no oracle
at this size and no amount of porting will produce one — see docs/status/CAPTURE-GAPS.md. Pass the registered
classes as the second argument to mark them with `*`; `scripts/sweep.sh` shows how to read them out
of `registry.rs`.

`scripts/capture/coverage.py` imports [`moved_layers`] to answer the same question per *registered*
instance, before a capture is spent.
"""
import hashlib
import json
import os
import sys

LAYERS = ['height.bin', 'biome.bin', 'topology.bin', 'splat.bin', 'water.bin', 'alpha.bin',
          'placement.bin', 'paths.json']


def moved_layers(trace):
    """One `(ms, order, class, description, moved)` per stage boundary the capture snapshotted.

    `moved` is the list of layers whose bytes differ across the boundary — empty means the game
    itself wrote nothing there, so matching it proves nothing (docs/status/COVERAGE.md's claim D).
    """
    snap = os.path.join(trace, 'snapshots')
    digests = {}

    def resolve(directory):
        """Follow the dedup pointer `same-as.txt` to the directory that holds the bytes."""
        seen = set()
        while True:
            pointer = os.path.join(snap, directory, 'same-as.txt')
            if not os.path.exists(pointer) or directory in seen:
                return directory
            seen.add(directory)
            directory = open(pointer).read().strip()

    def digest(directory, name):
        key = (directory, name)
        if key not in digests:
            path = os.path.join(snap, directory, name)
            digests[key] = hashlib.blake2b(open(path, 'rb').read(), digest_size=8).hexdigest() \
                if os.path.exists(path) else None
        return digests[key]

    dirs = os.listdir(snap) if os.path.isdir(snap) else []
    rows = []
    for line in open(os.path.join(trace, 'stages.jsonl'), encoding='utf-8'):
        record = json.loads(line)
        if record.get('kind') != 'stage':
            continue
        tag = f"{record['order']:03d}-{record['type']}"
        if tag not in dirs or f"{tag}-in" not in dirs:
            continue
        before, after = resolve(f"{tag}-in"), resolve(tag)
        moved = [n for n in LAYERS if digest(before, n) != digest(after, n)]
        rows.append((record.get('ms', 0), record['order'], record['type'],
                     record.get('fields', {}).get('Description', ''), moved))
    return rows


def main():
    trace = sys.argv[1]
    registered = set(sys.argv[2].split(',')) if len(sys.argv) > 2 else set()
    rows = sorted(moved_layers(trace), reverse=True)

    print(f"{'ms@run':>9}  {'order':>5}  {'P':1} {'class':32s} {'instance':28s} layers moved")
    for ms, order, cls, desc, moved in rows:
        if moved:
            print(f"{ms:9.1f}  {order:5d}  {'*' if cls in registered else ' '} {cls:32s} "
                  f"{desc:28s} {' '.join(n.split('.')[0] for n in moved)}")

    print("\n-- byte-identical in and out; no layer oracle at this size:")
    for ms, order, cls, desc, moved in rows:
        if not moved:
            print(f"{ms:9.1f}  {order:5d}  {'*' if cls in registered else ' '} {cls:32s} {desc}")


if __name__ == '__main__':
    main()
