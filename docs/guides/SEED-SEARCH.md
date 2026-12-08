# Seed search

`worldgen search` runs the port over a range of seeds and keeps the ones a filter accepts. Each
filter term is checked at the first stage boundary where its answer is known. A candidate that
fails a term is dropped there and never walks the rest of the pipeline.

```
worldgen search --size 2000 --seeds 1..5000 --schedule traces/<build>-2000-777 \
    --rules traces/<build>-1000-12345 --filter f.json [--jobs J] [--out hits.jsonl] \
    [--maps DIR] [--recycle N] [--timestamp 0]
```

The `generate` environment applies here too: `RUST_SERVER_DIR`, `MAPX_RULES_TRACE`,
`MAPX_ASSET_RULES` and the bakes (`scripts/bake/bake-env.sh`). `--schedule` is a trace of the target
build. One schedule per build covers every size. `--seeds` takes `A..B` (inclusive), `A,B,C`, or a
mix of the two.

## Output

- **stdout.** Prints a `HIT {json}` line per hit, a progress line every 30 s, and a closing table.
  The table gives the drops per stage boundary, the wall time, candidates/hour, and the mean seconds
  per candidate.
- **`--out`.** Writes one JSON line per hit. Each line holds `seed`, `size`, `values` (each term's
  measured value), `early` (provisional land and biomes), `profile` (final land, biomes, islands,
  and monument counts by RustMaps name), `gaps`, `map` and `seconds`. The last line is
  `{"summary":{…}}`. Its fields are `seeds`, `candidates`, `hits`, `errors`, `withGaps`, `aborts`
  (`[{at, after, count}]`), `abortsByTerm`, `jobs`, `seconds`, `meanCandidateSeconds` and
  `candidatesPerHour`.
- **`--maps DIR`.** Writes `DIR/<size>-<seed>.map` for each hit.
- **`<out>.workers.log`.** Collects the workers' stderr.
- **Exit code.** Equals the number of candidates that errored.

`gaps` lists stages that ran degraded. For example, the first `ProcessProceduralObjects` always has
an empty library. `GenerateDungeonGrid` needs a `dungeon.json` that only corpus seeds have. A hit
with gaps is still a hit, but the terms those stages touch are less certain.

## Filter

The filter is JSON in the shape of RustMaps' `MapSearchQueryDTO`. A field the port cannot answer
(`monuments`, `rivers`, `buildableRocks`) is refused, and so is any unknown field. Nothing is
silently ignored.

| field | shape | decided |
|---|---|---|
| `landPercentageOfMap` | `{min,max}` | provisional after `GenerateHeight`; final at end |
| `biomes` | `{Desert,Forest,Tundra,Snow,Jungle: {min,max}}` | provisional after `GenerateBiome` (not Jungle); final at end |
| `islands` | `{min,max}` | end (land components other than the largest, ≥ `islandMinArea` m², default 10000) |
| `largeMonuments` | `[{type, selectionStatus: Wanted\|NotWanted\|NoPreference, minCount, requiredBiomes, blockedBiomes}]` | after the last stage whose `ResourceFolder` holds it |
| `monumentSpacing` (ours) | `[{types:[…], minDistance}]` | after the last of those stages |
| `lakes canyons oases swamps caves mountains iceLakes waterWells lighthouses gasStations supermarkets warehouses icebergs` | `{min,max}` | after the placing stage |
| `size` | `{min,max}` | checked against `--size` |
| `slack` (ours) | `{land, biome}` | provisional tolerance, default `{3, 10}` |

Monument names map to prefab paths in `worldgen/src/search/catalog.rs`. Some of these mappings are
guesses that have not been checked against RustMaps. Sulfur, Stone and Hqm Quarry map to
`mining_quarry_a/b/c`, and Ranch and Large Barn map to `stables_a/b`. A `type` containing `/` is used
as a raw prefab path fragment.

`requiredBiomes` and `blockedBiomes` read the monument's biome at the end of the walk, because
later placements repaint biome. At the placing stage only the count is checked, as a necessary
condition.

### Slack calibration (2026-10-27)

Land and biome keep changing after their generator. Erosion and terrain placements move the land
mask, and monument placements paint biome. The early check drops a seed only if it misses the range
by more than the slack. The drift, final minus early, was measured with accept-all searches:

| sample | land | biome (worst channel) |
|---|---|---|
| 2000, seeds 1..36 | +0.34 … +1.69 pp | Forest +5.34, Tundra −4.80 |
| 1000/12345 | +1.05 pp | Tundra −6.79, Jungle 0 → +6.18 |

At 1000, `GenerateBiome` wrote no jungle at all on 12345, so Jungle has no early check. The default
slack is about 1.5 times the worst drift seen. Re-measure at 4500 before trusting a tight biome
range there.

## Validation (2026-10-27, `RUST_SERVER_DIR=C:/rust-builds/staging-26139947`)

- **12345 corpus filter at 1000.** The filter wants Large Harbor, Fishing Village A, both oilrigs,
  Lighthouse and Underwater Lab A, does not want Fishing Village B or Small Harbor, and asks for
  spacing ≥100 m. Over seeds 12340..12350 the only hit is 12345, and its profile matches the game
  trace's monument list.
- **12345 inverted.** With `NotWanted` Large Harbor, 12345 is dropped after `PlaceMonuments
  "Harbors"` (stage 18 of 91).
- **777 corpus filter at 2000.** This is a 13-term filter. Over seeds 770..785 the only hit is 777,
  and its `--maps` output equals the golden `2000-777` hash `0ac0b4fa…`.

## Process design

`RustNative.dll` keeps seed-dependent global state from `generate_height`, and `GenerateTopology`
reads it. Running two candidates concurrently in one process is therefore unsafe. See
`claude_docs/research/2026-10-26-rustmaps-parity/rustnative-reuse-test.md`.

`search` runs `--jobs` worker processes (`worldgen search-worker`, which is internal). Each worker
walks its seeds one at a time and exits after `--recycle` seeds (default 32; 0 means never), which
bounds the per-process memos.

- **Default jobs.** `min(cores, 80% of free memory / per-job estimate)`. The estimate is
  0.45 GB + 1 GB × (size/4500)². This model has not been measured at 4500.
- **Threads.** Each worker gets `cores / jobs` threads.
- **Messages.** Workers print `@@search {json}` to stdout, because stages also write there.

## Progress contract: `generate --progress jsonl`

One JSON object per line goes to **stderr**:

```
{"event":"stage","name":"<stage label>","index":<0-based>,"total":<stages>}   # as each stage starts
{"event":"done","map":"<path>"}       # or "map":null without --out
{"event":"error","message":"..."}     # refusal, write failure, or panic
```

With `--progress jsonl` everything else the run would write to stderr (`env volumes: …`, emit
refusals, panic text) goes to stdout, so stderr is pure JSONL. The one exception is the
stale-binary banner, printed before arguments are parsed; skip any line that does not start with `{`.

## Stage-boundary hook

`pipeline::Driver::boundary(&Boundary) -> Flow` is called before each stage record, and once more
after the last (`index == total`). Returning `Flow::Abort` stops the walk. The default returns
`Continue`, so `generate` without an observer is byte-identical: `scripts/verify/golden.sh check`.

## Throughput (contaminated)

These numbers were measured on 2026-10-27 on a 16-core machine while about six other agents were
building and running, so treat them as lower bounds.

| run | jobs × threads | candidates | hits | wall | candidates/h | mean s/candidate |
|---|---|---|---|---|---|---|
| 1000, funnel filter (land ≥5, Large Harbor + Fishing Village A, no Underwater Lab A, lighthouse), seeds 1..100 and 12345 | 16 × 1 | 101 | 2 | 37.6 s | 9 680 | 5.4 (13.5 for a full walk) |
| 1000, the 12345 corpus filter, seeds 12340..12350 | 11 × 1 | 11 | 1 (12345) | 10.2 s | 3 880 | 6.5 |
| 2000, the 777 corpus filter, seeds 770..785 | 6 × 2 | 16 | 1 (777) | 65.2 s | 883 | 22.7 |
| 2000, accept-all, seeds 1..36 | 11 × 1 | 36 | 36 | 213.6 s | 607 | 59.2 |

In the funnel run, 27 candidates were dropped after `GenerateHeight` (land), 36 after Harbors, 34
after Fishing Villages, and 2 after Underwater Labs. Most monument terms resolve within the first
20 of the 91 stages. A rejected seed still costs about 40% of a full walk (5.4 s against 13.5 s),
because the base layers and setup come before the first decision.
`jobs` was chosen automatically from free memory each time, so it varies with what else was running.
