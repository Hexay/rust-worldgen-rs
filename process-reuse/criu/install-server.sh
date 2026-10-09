#!/usr/bin/env bash
# Installs the Linux Rust dedicated server for CRIU tier 3.
#
# CRIU is Linux-only and the Windows install cannot be checkpointed, so tier 3 needs its own copy.
# Installs into WSL's own filesystem rather than /mnt/c — the Windows drive is nearly full, and
# 9p-mounted paths are both slow and a poor idea to checkpoint against.
#
# ~10-20 GB and a long download. Safe to re-run: app_update resumes.
set -euo pipefail

SERVER_DIR="${SERVER_DIR:-/opt/mapx/steam}"
STEAMCMD="${STEAMCMD:-/opt/mapx/steamcmd}"
APPID=258550

echo "== prerequisites =="
# lib32gcc-s1 is required by the 32-bit steamcmd binary itself, not by the server.
sudo DEBIAN_FRONTEND=noninteractive apt-get update -qq
sudo DEBIAN_FRONTEND=noninteractive apt-get install -y -qq \
    lib32gcc-s1 lib32stdc++6 ca-certificates curl tar

echo
echo "== steamcmd =="
sudo mkdir -p "$STEAMCMD" "$SERVER_DIR"
sudo chown -R "$(id -u):$(id -g)" /opt/mapx

if [ ! -x "$STEAMCMD/steamcmd.sh" ]; then
    curl -sSL https://steamcdn-a.akamaihd.net/client/installer/steamcmd_linux.tar.gz \
        | tar -xz -C "$STEAMCMD"
    echo "installed steamcmd to $STEAMCMD"
else
    echo "steamcmd already present"
fi

echo
echo "== downloading app $APPID (this is the long part) =="
# +quit last so a failed update still exits; validate catches a half-finished earlier run.
"$STEAMCMD/steamcmd.sh" \
    +force_install_dir "$SERVER_DIR" \
    +login anonymous \
    +app_update "$APPID" validate \
    +quit

echo
echo "== result =="
if [ -x "$SERVER_DIR/RustDedicated" ]; then
    echo "RESULT: RustDedicated installed at $SERVER_DIR"
    du -sh "$SERVER_DIR"
    mkdir -p "$SERVER_DIR/HarmonyMods"
    echo "HarmonyMods ready — deploy MapExplorer.Rerun.dll into it before running feasibility.sh"
else
    echo "RESULT: FAILED — no RustDedicated at $SERVER_DIR"
    exit 1
fi
