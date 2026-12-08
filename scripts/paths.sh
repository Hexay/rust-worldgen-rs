#!/usr/bin/env bash
# Source, don't run: exports port-build.env's PORT_BUILD, PORT_PROTOCOL and RUST_SERVER_DIR; a
# variable already in the environment wins. The PowerShell twin is paths.ps1.
while IFS='=' read -r _key _value || [ -n "$_key" ]; do
  _key=${_key//[[:space:]]/}
  case $_key in ''|\#*) continue ;; esac
  [ -n "${!_key:-}" ] || export "$_key=${_value%$'\r'}"
done < "$(dirname "${BASH_SOURCE[0]}")/../port-build.env"
unset _key _value
