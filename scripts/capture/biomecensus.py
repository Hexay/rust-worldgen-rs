"""Which biomes and topologies a world contains, and how many cells each stage's filter admits.

    py -3 scripts/capture/biomecensus.py <layer-dir> [stages.jsonl-or-trace]

`<layer-dir>` holds `biome.bin`, `topology.bin` and `splat.bin` at the splat resolution — either a
`worldgen-lab layers --out DIR` directory or any snapshot directory inside a trace. The optional second
argument supplies the scene's `Filter` fields, so every `Place*` instance in that stage list is
scored against these layers.

Answers "would this stage find anything to do in this world?" without a capture. Two caveats, both
from the same fact — these are the *base* layers, before the road, rail, river and monument stages
write their own topology bits:

- a `TopologyNot: Road` term rejects nothing here that it would reject at the stage's real order,
  so the count is an upper bound;
- a filter whose *positive* term (`TopologyAny`/`TopologyAll`) names only bits no base layer sets
  cannot be answered at all. Those rows print `n/a` rather than 0, and the script says which bits.

A `0` on a row that is not `n/a` is conclusive: nothing in this world can pass that filter, because
no later stage clears a `TopologyNot` bit or changes which biome a cell is.
"""
import json
import os
import sys

import numpy as np

BIOMES = [("Arid", 1), ("Temperate", 2), ("Tundra", 4), ("Arctic", 8), ("Jungle", 16),
          ("DeepSea", 32)]
SPLATS = [("Dirt", 1), ("Snow", 2), ("Sand", 4), ("Rock", 8), ("Grass", 16), ("Forest", 32),
          ("Stones", 64), ("Gravel", 128)]
TOPOLOGIES = [
    "Field", "Cliff", "Summit", "Beachside", "Beach", "Forest", "Forestside", "Ocean", "Oceanside",
    "Decor", "Monument", "Road", "Roadside", "Swamp", "River", "Riverside", "Lake", "Lakeside",
    "Offshore", "Rail", "Railside", "Building", "Cliffside", "Mountain", "Clutter", "Alt", "Tier0",
    "Tier1", "Tier2", "Mainland", "Hilltop"]
TOPOLOGY_BITS = [(name, 1 << i) for i, name in enumerate(TOPOLOGIES)]
ANY = -1


def parse(text, table):
    text = text.strip()
    try:
        return int(text)
    except ValueError:
        pass
    mask = 0
    for name in text.split(','):
        name = name.strip()
        bit = dict(table).get(name)
        if bit is None:
            raise SystemExit(f"unknown flag {name!r}")
        mask |= bit
    return mask


def load(directory):
    """The three splat-resolution layers as (res, biome[c,z,x], topology[z,x], splat[c,z,x])."""
    topology = np.fromfile(os.path.join(directory, 'topology.bin'), dtype='<i4')
    res = int(round(len(topology) ** 0.5))
    if res * res != len(topology):
        raise SystemExit(f"{directory}: topology.bin is not square")
    biome = np.fromfile(os.path.join(directory, 'biome.bin'), dtype=np.uint8).reshape(-1, res, res)
    splat = np.fromfile(os.path.join(directory, 'splat.bin'), dtype=np.uint8).reshape(-1, res, res)
    return res, biome, topology.reshape(res, res), splat


def biome_max_bit(biome):
    """`GetBiomeMaxType` over every cell — `weight >= best`, so the LAST maximal channel wins."""
    best = np.zeros(biome.shape[1:], dtype=np.uint8)
    channel = np.zeros(biome.shape[1:], dtype=np.int32)
    for c in range(biome.shape[0]):
        take = biome[c] >= best
        best = np.where(take, biome[c], best)
        channel = np.where(take, c, channel)
    return (1 << channel).astype(np.int32)


def admits(filt, maxbit, topology, splat):
    """`SpawnFilter.GetFactor > 0.5` per cell, minus the placement-map term (no map here)."""
    keep = np.ones(topology.shape, dtype=bool)
    any_, all_, not_ = filt['topology_any'], filt['topology_all'], filt['topology_not']
    if any_ != 0 and (any_ != ANY or all_ != 0 or not_ != 0):
        if any_ != ANY:
            keep &= (topology & any_) != 0
        if not_ != 0:
            keep &= (topology & not_) == 0
        if all_ != 0:
            keep &= (topology & all_) == all_
    biome_type = filt['biome_type']
    if biome_type not in (0, ANY):
        keep &= (maxbit & biome_type) != 0
    splat_type = filt['splat_type']
    if splat_type not in (0, ANY):
        coverage = np.zeros(topology.shape, dtype=np.int32)
        for index, (_, bit) in enumerate(SPLATS):
            if splat_type & bit:
                coverage += splat[index]
        keep &= coverage > 127          # GetFactor returns coverage/255; test() wants > 0.5
    return int(keep.sum())


def stage_records(path):
    if os.path.isdir(path):
        path = os.path.join(path, 'stages.jsonl')
    for line in open(path, encoding='utf-8'):
        record = json.loads(line)
        if record.get('kind') == 'stage' and 'Filter' in record.get('fields', {}):
            yield record


def brief(directory):
    """One line per world, for scanning candidate seeds: Mainland cells per biome."""
    res, biome, topology, _ = load(directory)
    maxbit = biome_max_bit(biome)
    mainland = (topology & (1 << TOPOLOGIES.index('Mainland'))) != 0
    land = int(mainland.sum())
    counts = [int(((maxbit == bit) & mainland).sum()) for _, bit in BIOMES[:5]]
    name = os.path.basename(os.path.normpath(directory))
    print(f"{name:24s} land {land:9d}  " +
          "  ".join(f"{n[:4]} {c:8d}" for (n, _), c in zip(BIOMES, counts)) +
          f"   biomes {sum(1 for c in counts if c)}")


def main():
    if sys.argv[1] == '--brief':
        for directory in sys.argv[2:]:
            brief(directory)
        return
    directory = sys.argv[1]
    res, biome, topology, splat = load(directory)
    maxbit = biome_max_bit(biome)
    cells = res * res

    print(f"{directory}  res {res}  {cells} cells")
    # Whole-map biome fractions are dominated by ocean, where no placer looks. Mainland is the
    # number that decides whether a biome-scoped stage has anywhere to go.
    mainland = (topology & (1 << TOPOLOGIES.index('Mainland'))) != 0
    land = int(mainland.sum())
    print(f"\nbiome (GetBiomeMaxType per cell)   [Mainland = {land} cells, "
          f"{100 * land / cells:.2f}%]:")
    for name, bit in BIOMES:
        count = int((maxbit == bit).sum())
        on_land = int(((maxbit == bit) & mainland).sum())
        if count or on_land:
            print(f"  {name:10s} {count:10d}  {100 * count / cells:6.2f}%     "
                  f"on Mainland {on_land:9d}  {100 * on_land / max(land, 1):6.2f}%")
    print("\ntopology bits present:")
    present = 0
    for name, bit in TOPOLOGY_BITS:
        count = int(((topology & bit) != 0).sum())
        if count:
            present |= bit
            print(f"  {name:10s} {count:10d}  {100 * count / cells:6.2f}%")
    absent = [name for name, bit in TOPOLOGY_BITS if not present & bit]
    print(f"  -- never set by the base layers: {', '.join(absent)}")

    if len(sys.argv) < 3:
        return
    print("\nfilter candidates (upper bound on the base layers):")
    print(f"{'order':>5}  {'class':26s} {'instance':30s} {'cells':>10s}   %")
    for record in stage_records(sys.argv[2]):
        f = record['fields']['Filter']
        filt = {
            'splat_type': parse(f.get('SplatType', '-1'), SPLATS),
            'biome_type': parse(f.get('BiomeType', '-1'), BIOMES),
            'topology_any': parse(f.get('TopologyAny', '-1'), TOPOLOGY_BITS),
            'topology_all': parse(f.get('TopologyAll', '0'), TOPOLOGY_BITS),
            'topology_not': parse(f.get('TopologyNot', '0'), TOPOLOGY_BITS),
        }
        # A positive term naming only bits the base layers never set is unanswerable here.
        undecidable = 0
        for term in ('topology_any', 'topology_all'):
            mask = filt[term]
            if mask not in (0, ANY) and not mask & present:
                undecidable |= mask
        head = (f"{record['order']:5d}  {record['type']:26s} "
                f"{record['fields'].get('Description', ''):30s}")
        if undecidable:
            names = ' '.join(n for n, b in TOPOLOGY_BITS if b & undecidable)
            print(f"{head} {'n/a':>10s}          needs {names}")
            continue
        count = admits(filt, maxbit, topology, splat)
        print(f"{head} {count:10d}  {100 * count / cells:6.2f}%")


if __name__ == '__main__':
    main()
