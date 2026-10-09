# Dot-source, don't run: this machine's external installs, each overridable from the environment.
# The bash twin is paths.sh; the Taskfile and worldgen's cli/env.rs carry the same default.
$RustServerDir = if ($env:RUST_SERVER_DIR) { $env:RUST_SERVER_DIR }
                 elseif ($IsLinux) { '/steam' }
                 else { 'C:/rust-builds/staging-25675327' }
