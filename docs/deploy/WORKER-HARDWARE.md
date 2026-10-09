# Picking worker hardware

Which box to rent for a seed-search fleet, and why the usual instincts pick the wrong one.

Numbers marked **measured** come from `worldgen-lab erosion --profile --bandwidth` on the dev box
(7800X3D, 16 threads, dual-channel DDR5). Everything else is modelled from them — see
[Verify before you buy](#verify-before-you-buy), which is the whole point of the section.

## The one rule

**Rank boxes by memory bandwidth per euro — but check core count clears the bar first.**

GB/s per euro is *not* maps per euro. PERF-CHAIN measures **188.3 CPU-seconds** and **1.37 TB** per
size-4500 map, so a box is capped by whichever runs out first:

```
maps/hr ~= min( 19.1 x threads x k , 1.60 x real-STREAM-GB/s )      k = per-thread speed vs a 7800X3D thread
```

Both constants are calibrated on the dev box's measured 70.8 maps/hr (the 1.60 already carries the
0.61 bus utilisation — phases leave the bus idle, so peak bandwidth is never fully spent). The
crossover is **one 7800X3D-equivalent thread per ~20 GB/s of peak**. Below that ratio a box is
core-bound and its extra bandwidth is unreachable.

This does not overturn the ranking, but it demotes one pick. Re-scored in maps/hr per euro:

| | maps/hr | bound by | per € |
|---|--:|---|--:|
| **KS-6** | 148 | bandwidth | **3.79** |
| KS-1-B | 64 | **cores** (4C/8T) | 3.21 |
| Server Room 4x E5-4667v3, populated | 262 | bandwidth | 2.71 |
| KS-5 | 36 | bandwidth | 2.03 |
| HOSTKEY dual EPYC | 197 | bandwidth | 1.79 |
| AX162-R | 294 | bandwidth | 1.48 |

`k` is estimated, not measured, so these move. Sweeping it 0.5x-1.5x leaves two conclusions standing:
**KS-6 beats KS-1-B at every value** (2.35 vs 1.61 at the pessimistic end, 3.79 vs 3.69 at the
optimistic), and the bandwidth-bound rows are `k`-independent. KS-1-B is still the right *probe* box —
it is just worse value than the GB/s table implied, because four cores cannot spend 77 GB/s.

**EXPO is a lever you only have on hardware you own.** Rented servers run JEDEC speeds and ECC RDIMM
platforms have no EXPO/XMP at all, so it never appears in a hosting comparison — but it is worth 1.33x
on the dev box (§12A), still unapplied as of 2026-09-04.

Erosion is bandwidth-bound, not compute-bound, and that is measured three ways:

| evidence | number |
|---|---|
| the stage's three big passes, as a share of the machine's streaming ceiling | **76-87%** |
| what 4x the threads buys (4 -> 16) on `adjust water` and `erode` | **1.00x, 0.99x** |
| memory traffic moved per size-4500 generation | **1.13 TB** |

**"Four threads saturate the bus" is true of those two passes and false of the stage.** Measured
2026-09-11 on the whole stage at 4500, bit-exact at every row, wall and CPU from
`Process.TotalProcessorTime`:

| threads | wall | CPU-s | cores used | implied GB/s of 957 |
|--:|--:|--:|--:|--:|
| 16 | 21.6s | 209.5 | 9.71 | 44.4 |
| 8 | 22.2s | 154.5 | 6.97 | 43.1 |
| 6 | 24.8s | 129.7 | 5.23 | 38.6 |
| 4 | 30.8s | 111.6 | 3.62 | 31.0 |
| 2 | 45.4s | 87.3 | 1.92 | 21.1 |

Four threads reach only **61% of the bus**, not 100%; the stage needs about **eight** to get within
3% of its best wall. So core count is *not* irrelevant — a box needs roughly one core per 6 GB/s of
real bandwidth before the bus becomes its limit, and below that ratio it is core-bound however good
its DIMMs are. That is the same crossover the model in §"The one rule" states; this table is the
measurement behind it rather than an extrapolation from two passes.

The knee still matters for a fleet, in the other direction: 16 threads buys 2.8% of wall over 8 for
**36% more CPU-seconds**. On a box packing concurrent maps, spend the cores on more maps.

## Hard constraints

- **x86_64 with AVX2.** The kernels are AVX2 with runtime dispatch to a scalar reference path.
  Measured AVX2 wins: 9.8x on `angles`, 6.8x on `erode`, 4.3x on `flux`. Losing them costs ~4-5x
  overall. That rules out **all ARM** (Graviton, Ampere) until someone writes NEON kernels, and all
  pre-Haswell x86 (2013). Kimsufi's cheapest tiers — Xeon E5-16xx **v2** — are Ivy Bridge and fail
  this; they are the cheapest listings on the site and they are useless here.
- **~1 GB RAM per concurrent generation.** Peak commit at size 4500 is 931 MB (measured). Bandwidth
  runs out long before capacity does, so **do not buy RAM quantity** — buy RAM *width*.

## The catalogue, ranked

Kimsufi/OVH, from the live catalogue (`kimsufi.com/_data/kimsufi/mini-catalog-fr.json`), ex-VAT
monthly including mandatory addons. `peak` is theoretical (channels x MT/s x 8 B); real STREAM lands
near 60-70% of it, which is close enough to rank.

| €/mo | server | RAM | ch | peak GB/s | **GB/s per €** |
|--:|---|---|--:|--:|--:|
| **38.99** | **KS-6 — EPYC 7351P** | 128GB@2400 | 8 | 154 | **3.9** |
| **19.99** | **KS-1-B — Xeon D-2123IT** | 32GB@2400 | 4 | 77 | **3.8** |
| 61.99 | KS-7 — EPYC 7451 | 128GB@2400 | 8 | 154 | 2.5 |
| 17.99 | KS-5 — Xeon-E3 1270 v6 | 32GB@2400 | 2 | 38 | 2.1 |
| 18.99 | KS-2 — Xeon-D **1540** | 32GB@2133 | **2** | 34 | 1.8 |
| 37.99 | SYS-2 — Xeon-D 2141I | 32GB@2133 | 4 | 68 | 1.8 |
| 299.99 | RISE-XL — EPYC Turin 9455 | 128GB@4800 | 12 | 461 | 1.5 |
| 159.99 | RISE-4 — EPYC 7313 | 64GB@3200 | 8 | 205 | 1.3 |
| 64.99 | RISE-S — Ryzen 7 9700X | 64GB@5200 | 2 | 83 | 1.3 |
| 99.99 | RISE-M — Ryzen 9 9900X | 64GB@5600 | 2 | 90 | 0.9 |
| 149.99 | RISE-L — Ryzen 9 9950X | 128GB@3600 | 2 | 58 | 0.4 |

**"Xeon-D" hides a 2x split.** D-**1**xxx (Broadwell-DE, KS-1/KS-2) is **2**-channel; D-**2**xxx
(Skylake-D, KS-1-B/SYS-2) is 4. Verified against Intel ARK for D-1540 and D-2123IT. Same trap as
the EPYC one below: the family name says nothing, the generation digit says everything. KS-1-B
costs €1 more than KS-2 and has twice the memory bandwidth.

Modelling throughput as linear in bandwidth (which is what "bus-bound" means), against the dev box's
**measured** 44.3 GB/s and ~40 s per size-4500 candidate:

| | generations per euro |
|---|--:|
| KS-6 | **~3,700** |
| KS-1-B | ~3,600 |
| RISE-XL | ~1,500 |
| RISE-M | ~860 |

## Why the obvious choices are wrong

**Current-gen consumer is bad value.** RISE-L is a 16-core Ryzen 9950X at €150 and has *less*
bandwidth than the dev desktop, because it is dual-channel at DDR5-3600. Four times the price of
KS-6 for a third of the memory throughput.

**Budget hosts price by hardware age, not by bandwidth.** That is the whole arbitrage. On new
hardware a wide memory controller carries a large premium; on depreciated server parts it is nearly
free. A 2017 8-channel EPYC beats a 2024 dual-channel Ryzen by 4x on GB/s per euro. Any reasoning
from new-hardware list prices gets this backwards.

**"EPYC" does not mean a wide controller.** EPYC **4004/4005** (4244P, 4344P, 4464P, 4245P) are AM5
parts — Ryzen dies with ECC, **two** channels. OVH's Advance range sells them at €150-260 with
desktop bandwidth. Check the model number, not the brand: 7xxx/9xxx are SP3/SP5 and wide, 4xxx is
not.

**Channels are worthless unless populated.** A 12-channel board with 8 DIMMs runs at two-thirds
speed and nothing in `htop` will say so. RISE-XL's 128 GB across a 12-channel Turin is almost
certainly 8x16 GB — so its real figure is likely ~307 GB/s, not the 461 in the table, and its value
ranking drops accordingly. Ask the host for DIMM count before buying anything wide.

## Picks

- **Best value — KS-6 (EPYC 7351P, 8ch, €38.99).** ~3.5x the dev box's bandwidth for €39. Two risks:
  it is **Zen 1**, which runs 256-bit AVX2 as two 128-bit halves (half rate), so if the extra
  bandwidth pushes the stage out of bus-bound the halved ALU throughput starts to bite; and Naples
  is 4 dies x 2 channels, so pin each worker with `--cpuset-cpus` *and* `--cpuset-mems` or remote
  memory eats the gain.
- **Cheap probe — KS-1-B (Xeon D-2123IT, 4ch, €19.99).** Full-rate AVX2 Skylake, no NUMA, ~1.7x the
  dev box's bandwidth for twenty euros. Nearly the same value as KS-6 at half the price and none of
  its two risks, so it is the low-risk way to get a second real datapoint — and if the Zen 1 AVX2
  concern turns out to bite, this is what to run instead.
- **Avoid** RISE-L / RISE-M / RISE-GAME (dual-channel at premium prices), OVH Advance (dual-channel
  wearing an EPYC badge), anything ARM, and the v2 Xeons.

KS-series stock is often empty — that is part of why it is cheap.

### KS-6's three complications

**1. In stock in the US — but only in a config that nearly doubles the price.** Query the **US**
endpoint and use the *regionalised* plan codes; `planCode=24sk602` against `eu.api.ovh.com` returns
nothing and reads as "no stock anywhere", which is wrong:

```
https://api.us.ovhcloud.com/1.0/dedicated/server/datacenter/availabilities   # 16207 rows, all regions
https://api.us.ovhcloud.com/1.0/order/catalog/public/eco?ovhSubsidiary=US    # USD, taxRate 0
```

Real codes are `24sk602-v1-{us,eu,ca}`, `26sk10b-v1-us`. Checked 2026-09-04, `vin` = Vint Hill VA:

| | maps/hr | $/mo orderable | per € | stock |
|---|--:|--:|--:|---|
| KS-6 128 GB base | 148 | 44 | *3.69* | **not in stock** |
| **KS-1-B 32 GB** | 64 | **24** | **2.94** | vin **1H-high** |
| KS-7 128 GB (EU/CA) | 148 | 70 | 2.32 | gra 1H-high |
| KS-5 32 GB | 36 | 20 | 2.00 | hil/vin 1H-low |
| **KS-6 256 GB** | 148 | **84** | 1.93 | vin 1H-low |
| SYS-4 128 GB | 148 | 129 | 1.26 | lon 1H-high |

**KS-6's only in-stock row is the 256 GB variant**, a forced +$40 addon — $84 not $44. The extra RAM
buys nothing here (8x32 GB populates the same 8 channels as 8x16), so it is pure cost and KS-6 drops
to **1.93, below KS-1-B and KS-7**. The base 128 GB config is the one worth 3.69 and it is exactly the
one that is never in stock.

So the best *orderable* box is **KS-1-B at $24 — 2.94 maps/hr per euro, and the only `1H-high` row in
the KS range**. Core-bound at 4C/8T, which is why it is not 3.69, but available in quantity, which
KS-6 is not. Contabo VPS 4 needs **10.1 GB/s** to beat it. Always price the config that is *in stock*,
not the headline SKU.

**2. The Zen 1 AVX2 risk has only 24% of margin.** KS-6 scores 3.79 *because* it is bandwidth-bound at
k=0.30. It flips to core-bound below **k=0.241**. Clock ratio alone (2.4-2.9 GHz vs the dev box's
~4.8) is ~0.55, and half-rate 256-bit AVX2 roughly halves that again — landing near 0.27, which is
inside the margin. The headline figure is therefore optimistic, and the AVX2 question is not a
side-risk but the thing that decides it.

**3. Naples splits the 8 channels 4 ways.** Each die owns **2 channels = 38.4 GB/s**, so a worker
pinned to one node caps at ~37 maps/hr and you need **at least 4 pinned workers** to reach 148. This
is not optional tuning — and `--threads` cannot do it, because `Pool::run` wakes every worker
regardless of `Par.threads` (PERF-CHAIN). It has to be 4 containers with `--cpuset-cpus` *and*
`--cpuset-mems`. KS-1-B and the single-socket Xeons need none of this.

## Beyond OVH

Surveyed 2026-09-04 against the same metric. **Nothing rented beats KS-6/KS-1-B.** USD→EUR at 1.10.
Two catalogues are machine-readable and worth re-ranking before any buy, the same way the Kimsufi
mini-catalog is:

- Hetzner auction — `www.hetzner.com/_resources/app/data/app/live_data_sb.json` (needs a browser
  User-Agent; the widely-cited `live_data_sb_EUR.json` is 404 as of this survey)
- Server Room live stock — `serverroom.net/api/llm/readyservers/type/<T>/limit/100/format/json`

| GB/s per € | €/mo | box | why it loses |
|--:|--:|---|---|
| **1.02** | 66.70 | Hetzner auction best: Xeon E5-1650v3, 4x16GB, 4ch@2133 | 165 listings, 151 of them dual-channel consumer (i7-6700/7700, Ryzen 3600) |
| **1.5** | 199 | Hetzner AX162-R: EPYC 9454P, 12ch@4800 | 256 GB is 8 DIMMs — 8 of 12 channels, so 307 GB/s not 461. RISE-XL's trap exactly |
| **1.9** | 110 | HOSTKEY bm.v3-epyc-mini: dual EPYC, 128 GB | 8 DIMMs across 16 channels. Reaches 3.7 **only** if it is 16x8GB — unresolved, see below |
| **1.37** | 24.99 | Scaleway Dedibox Start-2-L: Xeon D-1531, 2ch@2133 | D-**1**xxx again — 34 GB/s. Same trap as KS-2 |
| **1.3** | 105 | Server Room D157: 4x E5-4650v3, 16ch@2133 | 273 GB/s *if* fully populated; ships 128 GB. Ceiling across all 60 of their AVX2 configs is 2.82, and no listing's RAM size reaches it |
| **0.98** | 175 | Server Room D105: 2x Gold 6130, 12ch@2666 | 128 GB = 8 DIMMs of 12 channels |
| **0.57** | 145 | ReliableSite clearance: Ryzen 7700, 2ch DDR5 | clearance lists are consumer parts; the DDR3 "Intel Special" tiers are pre-Haswell |
| **0.24** | ~288 | AWS c7a.8xlarge **spot** | 32 vCPU is 1/6 of a Genoa socket ≈ 77 GB/s. Cloud is ~15x off; exclude the category, spot included |

**The survey confirms the thesis rather than beating it.** Every host prices RAM by *capacity*, so the
cheap configuration of a wide box is always the under-populated one, and the populated configuration
is priced as a big-memory server. OVH is the outlier only because KS-6/KS-1-B ship fully populated at
a fixed price. Ranking by peak-if-populated finds a 2.8 ceiling; ranking by what is actually in the
listing, nothing clears 2.

**Ask DIMM count, not RAM size.** It decided every row above. One question — "how many modules, and is
every channel filled?" — is worth more than any further catalogue search, and HOSTKEY's €110 dual EPYC
is the only listing found where the answer could beat KS-6 (1.9 at 8 DIMMs, 3.7 at 16).

### VPS is the one untested category that could win

Shared-vCPU VPS are priced per core and per GB, and **memory bandwidth is not metered on any of
them** — the same "no cgroup for the bus" fact from §Containers, read as an opportunity instead of a
hazard. Whether that beats KS-6 depends entirely on the STREAM share a tenant actually gets, which no
provider publishes. What each would have to deliver to clear KS-6's 3.79 maps/hr per euro:

| | core cap | verdict |
|---|--:|---|
| Contabo VPS 4 (4 vCPU, €5.50) | 27 maps/hr | needs **13.0 GB/s** real STREAM |
| Contabo VPS 6 (6 vCPU, €7.50) | 40 maps/hr | needs **17.8 GB/s** |
| OVH VPS-1 (4 vCPU, €6.46) | 31 maps/hr | needs **15.3 GB/s** |
| Hetzner CX22 (2 shared vCPU, €3.79) | 21 maps/hr | needs **9.0 GB/s** |
| Contabo VPS 16 (16 vCPU, €37) | 107 maps/hr | **impossible** — core-bound |
| Hetzner CCX13 (2 dedicated vCPU, €12.49) | 21 maps/hr | **impossible** — core-bound |

Those thresholds are low enough to be plausible and cheap enough to settle: `--profile --bandwidth`
prints real STREAM, so €5.50 answers it. Two caveats. Buying *more* vCPU makes it worse, not better —
the big plans are core-bound before the bus matters, so the cheap small plans are the only candidates.
And sustained 100% CPU is what shared-vCPU fair-use clauses exist to stop: Hetzner throttles shared
plans above 20-33%, which likely disqualifies CX22 outright, and Contabo's clause is vague rather than
absent. **Read as: a fleet of small VPS is worth one €5.50 experiment, not a procurement plan.**

**Buying beats renting only where power is cheap.** A used dual EPYC 7551 + H11DSi + 16x16GB — 16
channels @2666, **341 GB/s** — lists around $1,030 (~€936). Over 24 months that is €39/mo, and at
~300 W the electricity is the whole decision:

| power price | €/mo all-in | GB/s per € |
|---|--:|--:|
| €0.15/kWh (US-ish) | ~69 | **4.9** |
| €0.30/kWh (DE-ish) | ~105 | 3.2 |

So it wins at US rates and loses at German ones — which is the same arbitrage read from the other
side, since KS-6's €39 already includes OVH's bulk power. Zen 1, so it carries KS-6's half-rate AVX2
risk too. Verify that risk on a €20 KS-1-B before spending €936 on it.

## Containers

Container overhead itself is nil: namespaces and cgroups, not virtualisation, and nothing in the
512-iteration loop touches a syscall. Three things do matter:

- **`available_parallelism` is cgroup-aware**, so `--threads 0` inside `--cpus=4` spawns 4 workers,
  not 16. The usual container failure — a host-sized pool getting CFS-throttled — does not apply.
- **There is no cgroup for memory bandwidth.** You can partition CPU and RAM; you cannot partition
  the bus. Packing N containers onto one box does *not* multiply throughput — they contend for the
  same GB/s while every CPU quota reports satisfied. Size the fleet by measured bandwidth per box,
  never by core count.
- **THP and NUMA are host settings** the container inherits. Check
  `/sys/kernel/mm/transparent_hugepage/enabled`; ~931 MB of streamed arrays is ~230k 4 KB pages.

## Verify before you buy

Every figure above except the dev-box row is theoretical. Two commands settle it on any candidate:

```
worldgen-lab erosion --size 4500 --input <snapshots> --threads 0 --profile --bandwidth
worldgen-lab erosion --size 4500 --input <snapshots> --threads 4  --profile   # vs --threads 16
```

The first prints the machine's real streaming ceiling and each pass's share of it. The second is the
bus-bound test: if 16 threads beat 4 by more than a few percent, that box is *not* bandwidth-bound
and this entire document's ranking does not apply to it — re-rank on whatever it is bound by.

One month of KS-6 is €39 to replace this whole table with measurements. There is no contract.

`scripts/perf/mem.ps1` runs on both platforms (pwsh, as on the capture box) and reports the right number
for each: peak commit on Windows, `VmHWM` from `/proc/<pid>/status` on Linux, plus cgroup v2
`memory.peak` when it can read it — which is the figure a container limit is actually set from.

**The Linux path has never been executed on Linux.** Its parse is unit-tested against a real-shaped
`/proc` sample and the Windows path is unchanged and green, but neither WSL nor Docker would start on
the dev box, so the end-to-end run is unverified. It is written to fail loudly rather than quietly:
a status file with no readable `VmHWM` throws, and a completed run that measured 0 MB exits 2 instead
of printing a zero that would read as "used no memory". **First Linux run: check it prints a
plausible peak, not that it merely exits 0.**
