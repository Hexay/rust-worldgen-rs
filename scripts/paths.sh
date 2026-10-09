#!/usr/bin/env bash
# Source, don't run: this machine's external installs, each overridable from the environment.
# The PowerShell twin is paths.ps1; the Taskfile and worldgen's cli/env.rs carry the same default.
export RUST_SERVER_DIR=${RUST_SERVER_DIR:-C:/rust-builds/staging-25675327}
