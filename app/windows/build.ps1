# Builds the Windows app in target/windows: a program that needs no installation.
$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true
Set-Location "$PSScriptRoot/../.."

# Without it, the app would need the Visual C++ runtime.
$env:RUSTFLAGS = '-C target-feature=+crt-static'
cargo build --locked --release -p app
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

$out = 'target/windows'
if (Test-Path $out) { Remove-Item -Recurse $out }
New-Item -ItemType Directory $out | Out-Null
Copy-Item target/release/app.exe "$out/le-collegue.exe"
Compress-Archive "$out/le-collegue.exe" "$out/le-collegue-windows-x86_64.zip"
