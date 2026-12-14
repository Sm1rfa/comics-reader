# Builds comics-reader for the PocketBook and makes the signed store release files
# (comics-reader-<version>.zip, manifest.json, manifest.json.sig) in .\release\
# using the publisher from ..\bgstore (Sm1rfa/bgstore). Attach the three files to the GitHub
# release v<version> of Sm1rfa/comics-reader.
#
#   .\release.ps1 -Version 0.1.0
param(
    [Parameter(Mandatory = $true)][string]$Version,
    [string]$Repo = "Sm1rfa/comics-reader",
    [string]$Store = "$PSScriptRoot\..\bgstore"
)
$ErrorActionPreference = "Continue"
Set-Location $PSScriptRoot

$cargoVersion = (Select-String -Path Cargo.toml -Pattern '^version\s*=\s*"(.+)"').Matches[0].Groups[1].Value
if ($cargoVersion -ne $Version) {
    Write-Warning "Cargo.toml says version $cargoVersion but you are releasing $Version."
}

& .\build-pocketbook.ps1
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

Push-Location $Store
cargo build --release -p bgstore-publish
$code = $LASTEXITCODE
Pop-Location
if ($code -ne 0) { exit $code }

New-Item -ItemType Directory -Force release | Out-Null
& "$Store\target\release\bgstore-publish.exe" release --meta store.json --version $Version --github $Repo `
    --file dist\comics-reader.app --out release
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
Write-Host "Release files are in .\release - attach them to the GitHub release v$Version of $Repo."
