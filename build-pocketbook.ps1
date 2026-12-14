# Builds dist\comics-reader.app for PocketBook (ARMv7 Linux, glibc 2.17+).
# One-time setup:  pip install --user ziglang ; cargo install cargo-zigbuild ; rustup target add armv7-unknown-linux-gnueabi
$ErrorActionPreference = "Continue"
$zig = python -c "import ziglang,os;print(os.path.dirname(ziglang.__file__))"
$env:PATH = "$zig;$env:PATH"
Set-Location $PSScriptRoot
cargo zigbuild --release --target armv7-unknown-linux-gnueabi.2.17
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
New-Item -ItemType Directory -Force dist | Out-Null
Copy-Item target\armv7-unknown-linux-gnueabi\release\comics-reader dist\comics-reader.app -Force
Write-Host "Built dist\comics-reader.app - copy it to the reader's applications folder."
