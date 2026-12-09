# Builds riff.o for Windows (x64) and packs it as a .zip in dist/.
#
#   pwsh scripts/package-windows.ps1
#
# Run it on Windows with the MSVC toolchain (or let the "Windows release"
# GitHub workflow run it). The exe isn't code-signed: SmartScreen asks to
# confirm the first launch (More info > Run anyway).
$ErrorActionPreference = 'Stop'
Set-Location (Join-Path $PSScriptRoot '..')
$root = (Get-Location).Path
$version = (Select-String -Path Cargo.toml -Pattern '^version\s*=\s*"(.+)"' | Select-Object -First 1).Matches[0].Groups[1].Value

# Keep local paths out of the binary (one flag per \x1f-separated field).
$env:CARGO_ENCODED_RUSTFLAGS = "--remap-path-prefix=$root=.`u{1f}-Ctarget-feature=+crt-static"
cargo build --release -p riffo --target x86_64-pc-windows-msvc
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

$name = "riffo-$version-windows-x64"
$stage = "dist/$name"
if (Test-Path dist) { Remove-Item -Recurse -Force dist }
New-Item -ItemType Directory -Force $stage | Out-Null
Copy-Item target/x86_64-pc-windows-msvc/release/riffo.exe "$stage/riffo.exe"
Copy-Item LICENSE-MIT, LICENSE-APACHE, THIRD_PARTY_NOTICES.md $stage
Compress-Archive -Path $stage -DestinationPath "dist/$name.zip"
Write-Host "Built dist/$name.zip"
