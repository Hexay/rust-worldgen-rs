# PROBE-RUNBOOK

How to take a capture safely. Which build to capture and whether a corpus exists:
[TARGET-BUILD](../status/TARGET-BUILD.md). The closed build-287 capture plan (§A-G) is in
[history/PROBE-RUNBOOK-287.md](../history/PROBE-RUNBOOK-287.md).

## Preconditions — check all four before the first capture

1. **No `RustDedicated` running.** `Get-Process RustDedicated -ErrorAction SilentlyContinue` must
   return nothing. `probe-run.ps1` overwrites `HarmonyMods/MapExplorer.WorldProbe.dll` in the shared
   server install; a live server holds the old one and the new one lands mid-run.
2. **Disk.** Check free space first. On build 287 a size-1000 `-AllStages` capture was ~850 MB and a
   size-4500 one 13.5 GB, plus roughly the same again in per-run identity directories under
   `<RUST_SERVER_DIR>/server/`, which the script does not clean up. Delete stale identities first.
3. **The target build.** `"buildid"` in the install's `appmanifest_258550.acf` and `Protocol:` in the
   server log must match [TARGET-BUILD](../status/TARGET-BUILD.md). A capture from any other build
   grades STALE, not PASS.
4. **Deploy from the tree you mean.** `task probe:deploy` builds whatever tree it is run from; a
   deploy from a stale worktree silently captures the old probe.

## Tasks

| task | what it captures |
|---|---|
| `task probe:run -- -Seed S -Size N -Verify` | a world trace, collected and audited |
| `task probe:rules -- -Name <build>-1000-12345-rules` | monument rules at the installed build (`MAPX_RULES_TRACE` names it) |
| `task probe:placers -- -Seed S -Size N` | decor prefab rules and the placer funnel |
| `task probe:custom -- ...` | a non-vanilla world (§H) |
| `task probe:collect -- <run dir>` | copy a run's output back into `traces/` |

`probe-run.ps1` boots with `+server.autouploadmap false +server.autouploadmapimages false`; any
other boot must pass them too, then check the log for "uploaded to backend". Wait on the artefact (the `.map` size holding steady), not on the
trace being complete — killing early truncates the `.map`.

## H. Custom-settings captures

`-WorldConfig <file>` and `-Overrides <file>` (any profile) capture a non-vanilla world and audit
that the server applied it; `task decomp:gate` decides whether such a capture on another build is
trusted. See [CUSTOM-CAPTURES](CUSTOM-CAPTURES.md).
