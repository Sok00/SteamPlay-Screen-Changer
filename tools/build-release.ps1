# SPDX-License-Identifier: GPL-3.0-or-later
# Builds the release files into dist\:
#   SteamPlay-Screen-Changer-<version>-Setup.exe     (installer)
#   SteamPlay-Screen-Changer-<version>-Portable.zip  (no installer)
#   SHA256SUMS.txt, SHA256SUMS.txt.sig (signed with the release key)
#   SIGNING-KEY.txt(.sig) after a key change (see tools\release-key.ps1 -Rotate)
# GitHub adds the source code archives to every release by itself.
#
# Usage (from the project folder):  powershell -File tools\build-release.ps1 [-TargetDir <cargo target dir>]

param([string]$TargetDir = "")

$ErrorActionPreference = "Stop"
$root = Split-Path -Parent $PSScriptRoot
Set-Location $root

$version = (Select-String -Path Cargo.toml -Pattern '^version\s*=\s*"([^"]+)"' | Select-Object -First 1).Matches[0].Groups[1].Value
$name = "SteamPlay-Screen-Changer-$version"
Write-Host "Version $version"

if ($TargetDir) { $env:CARGO_TARGET_DIR = $TargetDir } else { $TargetDir = Join-Path $root "target" }
# Keep personal paths out of the binary: Rust embeds source paths (e.g. of crates in
# C:\Users\<name>\.cargo) for panic messages. Map the user profile to "~".
$env:RUSTFLAGS = "--remap-path-prefix=$($env:USERPROFILE)=~"
cargo build --release
if ($LASTEXITCODE -ne 0) { throw "cargo build failed" }
cargo test --release
if ($LASTEXITCODE -ne 0) { throw "cargo test failed" }
$exe = Join-Path $TargetDir "release\SteamPlayScreenChanger.exe"

# Safety check: no user profile path may remain in the binary
$bytes = [IO.File]::ReadAllBytes($exe)
$text = [Text.Encoding]::ASCII.GetString($bytes) + [Text.Encoding]::Unicode.GetString($bytes)
if ($text.Contains($env:USERPROFILE) -or $text.Contains($env:USERPROFILE.Replace('\', '/'))) { throw "user profile path found in $exe" }


python tools\third_party_licenses.py
if ($LASTEXITCODE -ne 0) { throw "license collection failed" }

$dist = Join-Path $root "dist"
if (Test-Path $dist) { Remove-Item $dist -Recurse -Force }
New-Item -ItemType Directory $dist | Out-Null

# Installer
$iscc = @("$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe", "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe", "$env:ProgramFiles\Inno Setup 6\ISCC.exe") |
    Where-Object { Test-Path $_ } | Select-Object -First 1
if (-not $iscc) { throw "Inno Setup 6 not found (winget install JRSoftware.InnoSetup)" }
& $iscc /Q "/DAppVersion=$version" "/DSourceExe=$exe" installer\setup.iss
if ($LASTEXITCODE -ne 0) { throw "ISCC failed" }

# Portable zip
$stage = Join-Path $dist "$name-Portable"
New-Item -ItemType Directory $stage | Out-Null
Copy-Item $exe $stage
Copy-Item LICENSE (Join-Path $stage "LICENSE.txt")
Copy-Item THIRD-PARTY-LICENSES.txt $stage
Copy-Item installer\PORTABLE.txt (Join-Path $stage "README.txt")
Compress-Archive -Path "$stage\*" -DestinationPath (Join-Path $dist "$name-Portable.zip")
Remove-Item $stage -Recurse -Force

# Checksums
Get-ChildItem $dist -File | Where-Object Name -ne "SHA256SUMS.txt" | Sort-Object Name | ForEach-Object {
    "{0}  {1}" -f (Get-FileHash $_.FullName -Algorithm SHA256).Hash.ToLower(), $_.Name
} | Set-Content (Join-Path $dist "SHA256SUMS.txt") -Encoding ascii

# Signature: the app installs an update only if SHA256SUMS.txt is signed with the
# release key (private key stays in %USERPROFILE%\.steamplay-release-key, see tools\release-key.ps1).
& (Join-Path $PSScriptRoot "release-key.ps1") -Sign (Join-Path $dist "SHA256SUMS.txt")

# After a key change: the root-signed authorisation of the new signing key goes into
# every release, so copies that still trust the old key can take over the new one.
if (Test-Path release-keys\SIGNING-KEY.txt) {
    Copy-Item release-keys\SIGNING-KEY.txt, release-keys\SIGNING-KEY.txt.sig $dist
}

# Leak check: the private key must not be in the repository, the binary or the release files.
$tracked = git ls-files | ForEach-Object { Join-Path $root $_ }
$untracked = git ls-files --others --exclude-standard | ForEach-Object { Join-Path $root $_ }
$files = @($tracked) + @($untracked) + @($exe) + @(Get-ChildItem $dist -File | ForEach-Object FullName)
& (Join-Path $PSScriptRoot "release-key.ps1") -CheckLeak $files

Get-ChildItem $dist | Format-Table Name, Length -AutoSize
