#!/usr/bin/env bash
# Runs the twelve consolidated-helper stages at both sizes; one line per stage.
R=$(cd "$(dirname "$0")/.." && pwd)
TRACES=${MAPX_TRACES:-$R/traces}
export MAPX_MONUMENTS=$TRACES/4500-1337/monuments.json
EXE=$R/worldgen/target/release/worldgen-lab.exe

run() { # size trace order
  out=$("$EXE" stage --order "$3" --trace "$TRACES/$2" --size "$1" 2>&1 \
        | tr -s ' ' | tr '\n' '|' | sed 's/|/ | /g')
  printf 'size %-4s order %-4s %s\n' "$1" "$3" "$out"
}

for o in 105 107 145 349 25 29 47 67 75 77 53 55; do run 1000 1000-12345-all $o; done
for o in 106 108 146 7218 25 29 47 67 75 77 53 55; do run 4500 4500-1337-all  $o; done
