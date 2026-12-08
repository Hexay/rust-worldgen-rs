# Kickstart — resuming the port

The sessions that built this port were deleted by a transcript retention sweep (30-day default,
now raised). This repo and its docs are the only record. Paste the block below into a fresh
session started in `C:\Users\Hexay\rust-map-explorer`.

---

```
Resuming a bit-exact port of Rust's C# server world generation to Rust (the language).
The sessions where this was built were deleted by a transcript retention sweep, so the
repo and its docs are the only record. Do not assume I remember any of it.

GOAL, in order:
1. Bit-exact parity with RustDedicated build 286 worldgen, per (seed, size, salt, WorldConfig).
2. Then parallelism — the point of the port is speed.
3. Eventually: generate maps on a cheap lightweight worker instead of booting a full
   RustDedicated instance. That end state is what the design should serve.

START BY READING (do not touch code first):
  rust-seed-reversal/docs/spec/PORT-SPEC.md      the measured contract - stage graph, seed derivation,
                                       constants, what is scene data vs compiled code
  rust-seed-reversal/docs/spec/STAGE-GRAPH.md    all 91 stages in order with per-stage timings at both sizes
  rust-seed-reversal/docs/guides/BIT-EXACT-METHOD.md   how the six already-exact functions got there, and the
                                       four ways an oracle turned out to measure nothing
  rust-seed-reversal/docs/spec/PLACEMENT-SPEC.md, docs/spec/GJK-SPEC.md, docs/spec/NATIVE-READING.md   as needed per stage
  rust-seed-reversal/worldgen/src/     the port itself (single crate)
  rust-seed-reversal/Taskfile.yml      task verify:all, gen, cost, test:all, probe:*, lockstep
  The memory files under this project's memory dir, especially bit-exact-method,
  mono-narrows-at-locals, rust-worldgen-is-native, placemonuments-plan, self-validating-oracles.

DELIVERABLE FOR THIS SESSION - a written status + plan at rust-seed-reversal/docs/history/PORT-STATUS.md.
No stage implementation yet. I want to know where we actually are before spending tokens on code.

  A. Ground truth first. Run `task verify:all` and `task test:all` and report what passes,
     fails, or cannot run because a fixture or game install is missing. Fixtures are the four
     traces named at the top of PORT-SPEC. Report actual output, not what the docs claim.
  B. A table of all 91 stages x {ported and verified bit-exact / ported but unverified /
     stubbed / not started}, with the evidence for each verified claim (which trace, which
     scorer, what the scorer compares). BIT-EXACT-METHOD §3 says scorers written before
     2026-07-31 used `==`, which cannot see -0.0 vs +0.0 or a correctly reproduced NaN.
     Treat any pre-that-date verification as unproven until the scorer is checked.
  C. The parallelism plan, which is the part I care most about. Constraints from the spec:
     stageSeed(i) = worldSeed + i with no shared RNG state, but stages consume the maps
     earlier stages wrote, so the 91-stage sequence is a data dependency chain, not merely
     a convention. Assume cross-stage parallelism is unavailable until you prove otherwise
     from the actual read/write sets per stage - and if some stages genuinely are independent,
     show which and why.
     Intra-stage is where the budget is. From STAGE-GRAPH at size 4500 (274s total):
       GenerateErosion 65.2s (24%), PlaceCliffsUniform Hills Small 52.2s (19%),
       PlaceCliffsUniform Hills 39.9s (15%), PlaceDecorUniform Coastal Rocks 15.9s (6%)
       - four stages are 63% of the run.
     For each of those four: can it be parallelised without changing results bit-for-bit?
     Be specific about what breaks. Float addition is not associative, so any reduction or
     accumulation order change is a correctness change, not an optimisation. Say plainly
     where parallelism and bit-exactness genuinely conflict rather than assuming they don't.
  D. What the lightweight-worker end state requires that we do not have yet - remaining
     game-install dependencies, asset bundle reads, memory ceiling at 4500, and what the
     worker would actually need shipped alongside the binary.

RULES:
  - Always `cargo build/run --release`; debug is unusably slow on map-sized data.
  - Anything that can exceed 60s runs with run_in_background - that includes every release
    build, `task verify:all`, and any 4500 generation.
  - Bit-exactness beats speed at every decision. A fast wrong answer is worthless here;
    the whole product depends on matching the server exactly.
  - Do not claim a stage is exact because it looks right. Name the fixture and the scorer.
  - If something contradicts the docs, trust the measurement and say the doc is stale -
    docs/history/docs.md is already marked superseded by docs/spec/PORT-SPEC.md.
```
