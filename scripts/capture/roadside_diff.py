"""Align the game's PlaceMonumentsRoadside candidate stream against the port's; print the first split.

    py -3 scripts/capture/roadside_diff.py <trace>/roadside-072.json <port-stream.jsonl>

Game rows come from probe/RoadsideTrace.cs, port records from worldgen/src/roadside/stream.rs. Both
reduce to one record per candidate: pose bits, the two DistanceInfo minima, and `reached` — how far
down the gate chain it got (0 no gate, 1-4 failed filters/anchors/placement/later, 5 accepted).
"""
import json
import struct
import sys

GATE_LEVEL = {"filters": 1, "anchors": 2, "placement": 3, "checks": 4, "water": 4, "volumes": 4}


def f(bits):
    return struct.unpack("<f", struct.pack("<I", bits))[0]


def game_records(path):
    rows = json.load(open(path, encoding="utf-8"))
    records, current = [], None
    for kind, prefab, pos, rot, a, b in rows:
        if kind == "cand":
            current = {"prefab": prefab, "pos": pos, "rot": rot, "acc": a,
                       "dist": None, "reached": 0, "anchored": None}
            records.append(current)
        elif current is None:
            continue
        elif kind == "dist":
            current["dist"] = (a, b)
        elif current["reached"] >= 0 and kind in GATE_LEVEL:
            if kind == "anchors":
                current["anchored"] = b
            if a == 0:
                current["reached"] = -GATE_LEVEL[kind]
        elif current["reached"] >= 0 and kind == "envtype":
            # Process wants `!CheckEnvironmentVolumes`, so a true verdict is the reject.
            current["reached"] = -4 if a == 1 else 5
    for record in records:
        # A candidate with gate rows and no reject that never reached envtype failed nowhere
        # recorded — only possible if a gate row went missing, so flag it rather than guess.
        record["reached"] = abs(record["reached"])
    return records


def port_records(path):
    out = []
    for line in open(path, encoding="utf-8"):
        rnd, slot, acc, pos, rot, same, diff, reached, _road = json.loads(line)
        out.append({"round": rnd, "slot": slot, "acc": acc, "pos": pos, "rot": rot,
                    "dist": None if same is None else (same, diff), "reached": reached})
    return out


def show(tag, r):
    pos = ", ".join(f"{f(b):.4f}" for b in r["pos"])
    dist = "-" if r["dist"] is None else f"{f(r['dist'][0]):.3f}/{f(r['dist'][1]):.3f}"
    extra = f" round {r['round']} slot {r['slot']}" if "round" in r else f" {r['prefab']}"
    print(f"  {tag}: ({pos}) acc {r['acc']} dist {dist} reached {r['reached']}{extra}")


def main():
    game, port = game_records(sys.argv[1]), port_records(sys.argv[2])
    print(f"game {len(game)} candidates, port {len(port)}")
    for level in range(6):
        print(f"  reached {level}: game {sum(r['reached'] == level for r in game):7d}  "
              f"port {sum(r['reached'] == level for r in port):7d}")
    for i, (g, p) in enumerate(zip(game, port)):
        why = []
        if g["pos"] != p["pos"] or g["rot"] != p["rot"]:
            why.append("pose")
        if p["dist"] is not None and g["dist"] != p["dist"]:
            why.append("distance")
        if g["acc"] != p["acc"]:
            why.append("accepted-so-far")
        if g["reached"] != p["reached"]:
            why.append("gate")
        if why:
            print(f"first split at candidate {i}: {', '.join(why)}")
            for j in range(max(0, i - 2), i):
                show(f"same {j}", game[j])
            show("game", g)
            show("port", p)
            if g["anchored"]:
                print(f"  game anchored y {f(g['anchored'][1]):.4f}")
            return
    print("no split in the common prefix" + (" — lengths differ" if len(game) != len(port) else ""))


main()
