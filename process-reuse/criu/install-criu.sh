#!/usr/bin/env bash
# Installs CRIU on the capture box (Debian 11 / kernel 5.10) and reports whether the kernel
# actually supports checkpointing, which is a separate question from whether the binary installed.
set -euo pipefail

echo "== before =="
uname -r
command -v criu >/dev/null && criu --version || echo "criu not installed"

echo
echo "== installing =="
export DEBIAN_FRONTEND=noninteractive
apt-get update -qq
apt-get install -y -qq criu

echo
echo "== version =="
criu --version

echo
echo "== kernel feature check =="
# `criu check` exits non-zero when an optional feature is missing, which is not necessarily fatal
# for our use, so the exit code is reported rather than allowed to abort the script.
if criu check; then
    echo "RESULT: criu check passed"
else
    echo "RESULT: criu check reported missing features (exit $?) — see above"
fi

echo
echo "== extended check (includes optional features) =="
criu check --all || true
