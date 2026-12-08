# Monthly server diff

What changed in the game's worldgen code since last month, and which of our specs stopped being true.
Complements `task verify:all`: the traces prove the port still matches *our captures* (rows in
`scripts/verify/verify-all.sh`), this proves nothing moved in code paths those captures never touch.
Which build is targeted: [TARGET-BUILD](../status/TARGET-BUILD.md).

## Commands

```
task decomp:snapshot -- -Label build-291     # refresh snapshots/ from the installed server
task decomp:diff                             # what changed vs the last committed snapshot
task decomp:rot                              # are the bodies quoted in our specs still verbatim?
task decomp:tag                              # propose spec tags for untagged fences (-Apply to insert)
task decomp:regime -- <Type>.<Method>        # Burst or Mono at every call site
task decomp:gate -- <Type> ...               # installed build vs snapshot per class; no args = per custom setting
```

`decomp:gate` trusts or blocks custom-settings captures taken on a build other than the snapshot's —
see docs/guides/CUSTOM-CAPTURES.md. It shares `regime`'s `.decomp-cache/`.

`decomp:regime` serves porting rather than the monthly diff: it reports which compiler owns each call
site of a method, so you know which of the two transcriptions applies before writing any float maths
(docs/guides/PORTING-A-STAGE.md). It builds a gitignored full decompile under `.decomp-cache/<hash>/` on first
use because bodies outside the committed closure are needed for a caller search. **It searches call
sites only** — a Burst job that re-implements the logic rather than calling it is invisible to that,
so the jobs a type dispatches are listed alongside.

`RUST_MANAGED_DIR` selects the build; the Taskfile derives it from `RUST_SERVER_DIR` (default: the
target build's install, see [TARGET-BUILD](../status/TARGET-BUILD.md)). Point it at another install
to diff that build:

```
RUST_MANAGED_DIR=<install>/RustDedicated_Data/Managed task decomp:snapshot -- -Label <label>
```

## Monthly workflow

0. **Confirm the install actually updated.** `steamcmd` exits **0** when a depot download fails and
   prints `Error! App '258550' state is 0x6` mid-output, so a snapshot of a stale install looks like
   "nothing changed this month". Ground truth is `"buildid"` in
   `<steamapps>/appmanifest_258550.acf` (`task doctor` reports it) — `BUILD.txt` records it for
   exactly this reason. It should equal `TargetBuildID`, with `StateFlags` `4` and not `6`. If it
   does not, see "Update refuses to start" below.
1. `task decomp:snapshot` — rewrites `snapshots/` from the current install (~30 s).
2. `task decomp:diff` — index changes first (new/removed/re-signatured members across the whole
   assemblies), then body diffs inside the worldgen closure.
3. `task decomp:rot` — names the spec docs that no longer describe the build. Exit 1 if any are stale.
4. Re-read what it named, fix the specs, then commit `snapshots/` **on its own commit**.
5. `task decomp:gate` if any custom-settings capture is in use.
6. Only now decide which traces are worth re-capturing — [PROBE-RUNBOOK](PROBE-RUNBOOK.md) — and
   check the native DLLs ([NATIVE-READING](../spec/NATIVE-READING.md) "Is the native code
   unchanged?").

Steps 1–3 need no capture and no game run, which is the point: they run on day 0 of an update and tell
you where to spend the expensive part of the month.

### A new gate is not yet a behaviour change

A diff that adds a placement gate says the code changed, not that the world does. The gate may read
prefab data that no prefab carries, in which case porting it is speculative work with no oracle.

`probe-run.ps1 -AssetRules` answers it for ~10 minutes and 44 MB at size 1000: it dumps every
placement attribute for every prefab the run loads. Check the switches the gate actually reads, and
check the **control** in the same dump — a sweep that resolved nothing reports the same zero. The
other attribute columns being non-empty, and the relevant folders appearing in the folder census, is
what makes an absence mean something.

Worked example, build 25129933: `TerrainFootprint` was added to all five decor/cliff placers, and
**0 of 371 prefabs carry the attribute**, so both entry points no-op and the port needed no change.
Evidence was `traces/1000-12345-footprint` (deleted with the old corpus); the two switches that would turn it live are
`rejectAboveGap > 0` (changes which prefabs spawn) and a `ring` of >= 2 points with `opacity > 0`
(changes the height map).

## Branch policy

`snapshots/` lives on **`main` only** — it is ~7 MB a run, and a lane that regenerates it produces a
diff against its own branch point rather than against last month, which is noise in both directions.
Run `decomp:*` from `main` (or a worktree of it) and read the result from wherever you are working.
Never regenerate the snapshot to resolve a merge conflict in it: take `main`'s copy.

## What it covers

| tier | scope | what it catches |
|---|---|---|
| `snapshots/src/` | full bodies, transitive closure of the stage roots (count in `BUILD.txt`) | any change to code the port models |
| `snapshots/index/` | one line per declaration, **all three assemblies** | a new stage class, a removed type, a changed signature — including outside the closure |
| `decomp:rot` | bodies quoted in `specDocs`, incl. every `worldgen/src/**/*.rs` | our documentation drifting from the build |

Roots are the stage classes parsed out of `docs/spec/STAGE-GRAPH.md` plus `extraRoots` in
`scripts/decomp/config.json`, so the scope tracks the stage table instead of drifting from it. A root
that stops resolving is reported loudly — that is a stage class the build no longer has.

`decomp:rot` reads Rust doc comments as well as markdown: a `//! <!-- spec: ... -->` above a `//!
` ```csharp ` fence is checked exactly like a fence in a spec doc, so a transcription can live beside
the port that reads it. The glob is why — listing files by hand meant a newly ported stage went
unchecked until someone remembered to add it, which is how `boatpath.rs` shipped unverified.

## Extension classes are invisible to the closure

The closure walks *identifier tokens* in each root's source. An extension method is called as
`filter.Apply(...)`, so the static class that declares it — `TerrainFilterEx` — is named nowhere in
the caller and is never reached, however central it is. Every `*Ex` type in the port's model is
therefore an explicit `extraRoot`, and a new one must be added by hand. Same trap one level up:
`ProceduralObject` subclasses are discovered by the *stage* that instantiates them, not by a base-type
scan, which is how `AddToAlphaMap` — the alpha writer inside `ProcessProceduralObjects`, the one stage
still blocked — sat outside the snapshot while its two siblings were inside it.

The general check, worth re-running after any root change: cross the `"kind":"stage"` types in a
trace's `stages.jsonl` against the basenames under `snapshots/src/`. Anything that runs and has no
body is a gap; anything declared in the index but never seen running is scope.

## What it does not cover

- **The base layers.** Height, biome, splat and topology generation is native (`RustNative.dll`); no
  managed decompile can see it. Those stay trace-only. Automating a native diff needs Ghidra and an
  automatic way to resolve the entry points each build — see docs/spec/NATIVE-READING.md, currently run by hand.
- **Bodies outside the closure.** They appear at signature level only. A body change to an untracked
  type is invisible unless its signature moved. Widen `closureDepth` or add to `extraRoots` if that
  bites.
- **Anything Burst-compiled.** `[BurstCompile]` types decompile as their managed fallback; the AOT
  code that actually runs is native. docs/spec/GJK-SPEC.md covers why that matters.

## Gotchas

- **The ilspycmd pin is enforced, not documented.** A decompiler upgrade rewrites every body and
  manufactures a whole-assembly fake diff, so `snapshot.ps1` refuses to run on any version other than
  `config.json`'s `ilspycmdVersion`. `-AllowVersionDrift` overrides; if you use it, expect one
  enormous diff and record the version change in the commit.
- **Why 9.0.0.7889.** It targets net8.0 and runs on the 8.0/9.0 runtimes. 8.2.0 wants a .NET 6/7
  runtime, and `dotnet tool update -g ilspycmd` does not fix it: 10.1.1.8388 is a malformed package
  ("Settings file 'DotnetToolSettings.xml' was not found"). Install with
  `dotnet tool install -g ilspycmd --version 9.0.0.7889`.
- **`snapshots/.gitattributes` pins eol to LF.** Without it autocrlf rewrites the tree on checkout and
  every snapshot diffs whole-file against itself.
- **Determinism is the self-check.** Two runs against the same build must produce zero diff. If an
  unchanged build produces a diff, the tool is wrong, not the game.
- **Burst trampolines renumber every build.** `$BurstDirectCall` classes and their `$PostfixBurstDelegate`
  types embed a recompile-dependent index (`FillPointData_000057DB` → `_000057E9`), so each one shows
  up as one type added and one removed with an identical signature. `Get-RenumberInsensitive` does not
  collapse them — it only folds digits at the *end* of an identifier. Expect ~30 of these per update
  and read past them; a real change shows up in `-- members --` or in the body diff.
- The index is ~5 MB per snapshot. It compresses well and only the delta is stored per month.

## Update refuses to start

Symptom: every `app_update` dies immediately, exit code 0, and `content_log.txt` shows

```
CDepotDownloadMgr::BYldRequestDepotManifest(App: 258550, Depot: 258551,
  Manifest: <id>): Failed to get manifest request code, 'Access Denied'
AppID 258550 update canceled : Failed downloading 2 manifests (No connection)
```

This is **not** a login or network problem and a Steam account does not fix it — 258550 is
anonymous-downloadable, and the public manifest fetches `200 OK` in the same log. steamcmd needs a
request code for the **currently installed** manifest to use as a delta source. If the install came
from a rotating beta branch (`last-month` is the trap — that is how this box was installed), that
manifest stops being grantable and no delta can ever be computed.

Diagnose by comparing the denied id against the branch gids:

```
steamcmd +login anonymous +app_info_update 1 +app_info_print 258550 +quit
```

If the denied id is any branch other than `public`, clear `InstalledDepots` in
`appmanifest_258550.acf` to forbid a delta, then `+app_update 258550 validate`. `validate` rehashes
what is on disk and only pulls what differs, so this costs far less than a full reinstall (1.7 GB of
8 GB on 2026-09-03). Afterwards the install tracks `public` and updates normally.

Archive `RustDedicated_Data/Managed`, `Plugins/x86_64/{RustNative,lib_burst_generated}.dll` and
`UnityPlayer.dll` (~103 MB) before doing this — it overwrites the build in place, and that is
everything decompilation and docs/spec/NATIVE-READING.md need. Build 24253458 is kept at
`C:\rust-builds\287-24253458`.

## Spec tags

`decomp:rot` only checks fenced blocks that carry a tag on the preceding line:

```
<!-- spec: Assembly-CSharp/PlaceMonuments#Process -->
```

`<Assembly>/<Type>` is required and `#Member` is documentation only. Untagged fences are ignored,
which is how hand-written sketches and deliberately-superseded quotes opt out — `decomp:tag` proposes
tags but never tags what it cannot locate, and blocks it flags `ALREADY STALE` were matched loosely
and should be read before trusting.

Matching is per blank-line-separated chunk, not whole-block, because the docs stitch several methods
into one fence in reading order. Each chunk must appear verbatim modulo whitespace. Results are:

- **ok** — verbatim.
- **ok (decompiler local renumbering only)** — matches once `num4`/`num11`-style local numbering is
  collapsed. Caused by the build, not by a semantic change. Only digits are collapsed, so a swap
  between differently-named locals still reads as stale.
- **STALE** — the code moved, *or* the doc paraphrased a body it declares verbatim. Both need a human;
  the report prints the exact chunk that no longer appears.
