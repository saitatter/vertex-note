# SPDX-License-Identifier: AGPL-3.0-or-later
# Creates the installer and the portable archive. See ../README.md.
param([string] $Binary = "", [string] $Output = "")

$ErrorActionPreference = "Stop"
$root = Resolve-Path (Join-Path $PSScriptRoot "../..")
if (-not $Binary) { $Binary = Join-Path $root "target/release/vertex-note.exe" }
if (-not $Output) { $Output = Join-Path $root "target/packages" }
$Binary = (Resolve-Path $Binary).Path
New-Item -ItemType Directory -Force $Output | Out-Null
$Output = (Resolve-Path $Output).Path

$version = [regex]::Match((Get-Content (Join-Path $root "Cargo.toml") -Raw), '(?m)^version = "(.+?)"').Groups[1].Value
$name = "vertex-note-preview-$version-windows-x86_64"

$folder = Join-Path $Output $name
if (Test-Path $folder) { Remove-Item -Recurse -Force $folder }
New-Item -ItemType Directory $folder | Out-Null
Copy-Item $Binary, (Join-Path $root "LICENSE") $folder
Compress-Archive -Force -Path $folder -DestinationPath "$folder.zip"
Remove-Item -Recurse -Force $folder

$makensis = Get-Command makensis -ErrorAction SilentlyContinue
$makensis = if ($makensis) { $makensis.Source } else { "${env:ProgramFiles(x86)}\NSIS\makensis.exe" }
& $makensis /V2 "/DVERSION=$version" "/DBINARY=$Binary" "/DOUTPUT=$folder-setup.exe" (Join-Path $PSScriptRoot "vertex-note.nsi")
if ($LASTEXITCODE -ne 0) { throw "makensis failed" }
Get-ChildItem $Output -Filter "$name*" | ForEach-Object { $_.FullName }
