# Packs the game into its installer and returns the path of it. Needs Inno Setup 6.
param(
    [Parameter(Mandatory)] [string] $Exe,
    [string] $Out = "target/installer"
)

$ErrorActionPreference = "Stop"
$Exe = (Resolve-Path $Exe).Path
New-Item -ItemType Directory -Force $Out | Out-Null
$Out = (Resolve-Path $Out).Path

$folders = "$env:LOCALAPPDATA\Programs", ${env:ProgramFiles(x86)}, $env:ProgramFiles
$compiler = $folders | ForEach-Object { Join-Path $_ "Inno Setup 6\ISCC.exe" } | Where-Object { Test-Path $_ } | Select-Object -First 1
if (-not $compiler) { throw "Inno Setup 6 is missing: winget install JRSoftware.InnoSetup" }

& $compiler /Qp "/DExe=$Exe" "/O$Out" "$PSScriptRoot\urlate.iss" | Out-Host
if ($LASTEXITCODE -ne 0) { throw "The installer could not be made" }
$version = (Get-Item $Exe).VersionInfo.ProductVersion
(Resolve-Path "$Out\URLATE-v$version-windows-x64-setup.exe").Path
