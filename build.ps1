[CmdletBinding()]
param([switch]$Test)

$ErrorActionPreference = 'Stop'
$out = Join-Path $PSScriptRoot 'out'
$toolchain = Join-Path $out 'rust-toolchain'
$cargo = Join-Path $toolchain 'cargo\bin\cargo.exe'
if (Test-Path -LiteralPath $cargo -PathType Leaf) {
    $env:CARGO_HOME = Join-Path $toolchain 'cargo'
    $env:RUSTUP_HOME = Join-Path $toolchain 'rustup'
} else {
    $installed = Get-Command cargo.exe -ErrorAction SilentlyContinue
    if (!$installed) { throw 'Install Rust with the MSVC toolchain from rustup.rs before building Y.' }
    $cargo = $installed.Source
}
$env:CARGO_TARGET_DIR = Join-Path $out 'rust-target'
$manifest = Join-Path $PSScriptRoot 'Cargo.toml'
# Link the C runtime statically so Y runs without the Visual C++ redistributable.
$static = "target.'cfg(windows)'.rustflags=['-C','target-feature=+crt-static']"
Push-Location -LiteralPath $PSScriptRoot
try {
    if ($Test) {
        & $cargo --config $static test --locked --manifest-path $manifest
        if ($LASTEXITCODE) { throw 'Rust tests failed.' }
    }
    & $cargo --config $static build --release --locked --manifest-path $manifest
    if ($LASTEXITCODE) { throw 'Rust release build failed.' }
} finally {
    Pop-Location
}

$release = Join-Path $env:CARGO_TARGET_DIR 'release'
Copy-Item -LiteralPath (Join-Path $release 'y-desktop.exe') -Destination (Join-Path $out 'Y.exe') -Force
Copy-Item -LiteralPath (Join-Path $release 'y.exe') -Destination (Join-Path $out 'YHook.exe') -Force
Write-Output "Built $out\Y.exe and $out\YHook.exe"
