# Dot-source, don't run: $PortBuild, $PortProtocol and $RustServerDir from port-build.env; a
# variable already in the environment wins. The bash twin is paths.sh.
$portEnv = Get-Content -Raw "$PSScriptRoot/../port-build.env" | ConvertFrom-StringData
$PortBuild = if ($env:PORT_BUILD) { $env:PORT_BUILD } else { $portEnv.PORT_BUILD }
$PortProtocol = [int]$(if ($env:PORT_PROTOCOL) { $env:PORT_PROTOCOL } else { $portEnv.PORT_PROTOCOL })
$RustServerDir = if ($env:RUST_SERVER_DIR) { $env:RUST_SERVER_DIR }
                 elseif ($IsLinux) { '/steam' }
                 else { $portEnv.RUST_SERVER_DIR }
