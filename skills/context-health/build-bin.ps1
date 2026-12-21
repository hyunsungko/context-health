$ErrorActionPreference = 'Stop'
$root = $PSScriptRoot
$cargoHome = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { Join-Path $env:USERPROFILE '.cargo' }
$rustupHome = if ($env:RUSTUP_HOME) { $env:RUSTUP_HOME } else { Join-Path $env:USERPROFILE '.rustup' }
$target = Join-Path $env:TEMP 'context-health-build'
$flags = @('-C', 'target-feature=+crt-static', '-C', 'link-arg=/Brepro',
    "--remap-path-prefix=$cargoHome=cargo",
    "--remap-path-prefix=$rustupHome=rustup",
    "--remap-path-prefix=$root=context-health",
    "--remap-path-prefix=$env:USERPROFILE=home")
$env:CARGO_ENCODED_RUSTFLAGS = $flags -join [char]0x1f
cargo build --release --locked --manifest-path (Join-Path $root 'Cargo.toml') --target-dir $target
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
Remove-Item Env:CARGO_ENCODED_RUSTFLAGS
$bin = Join-Path $root 'bin'
New-Item -ItemType Directory -Force $bin | Out-Null
Copy-Item (Join-Path $target 'release\context-health.exe') (Join-Path $bin 'context-health.exe') -Force
& (Join-Path $bin 'context-health.exe') --version
