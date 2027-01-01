# Installs the game, lets it update itself from a server on this computer, and removes it again.
# The first download is broken on purpose, and the script tries again.
param(
    [Parameter(Mandatory)] [string] $Setup,
    [string] $Out = "smoke"
)

$ErrorActionPreference = "Stop"
$Setup = (Resolve-Path $Setup).Path
New-Item -ItemType Directory -Force $Out | Out-Null
$Out = (Resolve-Path $Out).Path
$Entry = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\URLATE_is1"
$Folder = Join-Path ([Environment]::GetFolderPath("LocalApplicationData")) "Programs\URLATE"
$Exe = Join-Path $Folder "urlate.exe"
$Data = Join-Path ([IO.Path]::GetTempPath()) "urlate-install-test"
$Port = 47811
$Version = "99.0.0"

if ((Test-Path $Entry) -or (Test-Path $Folder)) { throw "URLATE is installed here, and this test would remove it" }
if (Get-Process urlate -ErrorAction SilentlyContinue) { throw "URLATE is running" }

function Invoke-Setup([string] $File, [string[]] $Options) {
    $process = Start-Process $File (@("/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART") + $Options) -PassThru
    if (-not $process.WaitForExit(60000)) { $process.Kill(); throw "$File did not end" }
    if ($process.ExitCode -ne 0) { throw "$File ended with $($process.ExitCode)" }
}

function Get-Game { Get-Process urlate -ErrorAction SilentlyContinue | Where-Object Path -eq $Exe }

function Wait-Until([string] $What, [int] $Seconds, [scriptblock] $Test) {
    $limit = (Get-Date).AddSeconds($Seconds)
    while (-not (& $Test)) {
        if ((Get-Date) -gt $limit) { throw "Waited $Seconds s for: $What" }
        Start-Sleep -Milliseconds 100
    }
}

# ---- Server ------------------------------------------------------------------

$server = Start-ThreadJob -ArgumentList $Setup, $Port, $Version {
    param($Setup, $Port, $Version)
    $root = "http://localhost:$Port"
    $bytes = [IO.File]::ReadAllBytes($Setup)
    $asset = @{
        name = "URLATE-v$Version-windows-x64-setup.exe"; browser_download_url = "$root/setup"; size = $bytes.Length
        digest = "sha256:" + (Get-FileHash $Setup -Algorithm SHA256).Hash.ToLower()
    }
    $list = ConvertTo-Json -Depth 4 @(@{ tag_name = "v$Version"; html_url = "$root/page"; assets = @($asset) })
    $listener = [Net.HttpListener]::new()
    $listener.Prefixes.Add("$root/")
    $listener.Start()
    $downloads = 0
    while ($true) {
        $context = $listener.GetContext()
        $answer = $context.Response
        if ($context.Request.Url.AbsolutePath -eq "/stop") {
            $answer.Close()
            return $listener.Close()
        }
        if ($context.Request.Url.AbsolutePath -eq "/setup") {
            $downloads++
            "download $downloads"
            $body = $bytes.Clone()
            if ($downloads -eq 1) { $body[$body.Length / 2] = $body[$body.Length / 2] -bxor 1 }
        } else {
            $body = [Text.Encoding]::UTF8.GetBytes($list)
        }
        $answer.ContentLength64 = $body.Length
        $part = 512KB
        for ($i = 0; $i -lt $body.Length; $i += $part) {
            $answer.OutputStream.Write($body, $i, [Math]::Min($part, $body.Length - $i))
            if ($body.Length -gt $part) { Start-Sleep -Milliseconds 60 }
        }
        $answer.Close()
    }
}

$appData = $env:LOCALAPPDATA
try {
    # ---- Install -------------------------------------------------------------

    Invoke-Setup $Setup
    if (-not (Test-Path $Exe)) { throw "The game was not installed" }
    if (-not (Test-Path (Join-Path ([Environment]::GetFolderPath("Programs")) "URLATE.lnk"))) { throw "The start menu has no URLATE" }
    if (Get-Game) { throw "A silent install started the game" }
    $sum = (Get-FileHash $Exe).Hash
    Write-Host "Installed $((Get-ItemProperty $Entry).DisplayName)"

    # ---- Update --------------------------------------------------------------

    # Something the update has to replace
    [IO.File]::AppendAllText($Exe, "old")

    # The game and the one the installer starts keep their files here. --data would let them run beside each other.
    if (Test-Path $Data) { Remove-Item $Data -Recurse -Force }
    New-Item -ItemType Directory -Force "$Data\URLATE" | Out-Null
    '{ "hasSeenTutorial": true }' | Set-Content "$Data\URLATE\device.json"
    $env:LOCALAPPDATA = $Data
    $options = "--warp", "--window", "1280x720", "--lang", "ko", "--releases", "http://localhost:$Port/releases", "--script", "`"$PSScriptRoot\update.txt`""
    $old = Start-Process $Exe $options -PassThru -WorkingDirectory $Out
    $env:LOCALAPPDATA = $appData
    Wait-Until "the installer" 60 { $old.HasExited }
    if (Test-Path "$Out\update-stuck.png") { throw "The game did not start the installer" }
    Wait-Until "the new version to start" 45 { Get-Game }
    if ((Get-FileHash $Exe).Hash -ne $sum) { throw "The update did not replace the game" }
    $downloads = @(Receive-Job $server -Keep)
    if ($downloads.Count -ne 2) { throw "Expected a broken and a good download, got $($downloads.Count)" }
    Write-Host "Updated after a broken download, and the new version runs"
} finally {
    $env:LOCALAPPDATA = $appData
    Get-Game | Stop-Process -Force
    # A server that waits for a request cannot be stopped from outside
    if ($server.State -eq "Running") { Invoke-WebRequest "http://localhost:$Port/stop" -TimeoutSec 10 | Out-Null }
    Remove-Job $server -Force
    Copy-Item "$Data\URLATE\update\*.log" "$Out\setup.log" -ErrorAction SilentlyContinue
    $uninstaller = Join-Path $Folder "unins000.exe"
    if (Test-Path $uninstaller) {
        Wait-Until "the game to end" 10 { -not (Get-Game) }
        Invoke-Setup $uninstaller
    }
}

# ---- Uninstall ---------------------------------------------------------------

# The uninstaller deletes itself a moment later
Wait-Until "the files to go" 10 { -not (Test-Path $Folder) }
if (Test-Path $Entry) { throw "The uninstaller left its entry" }
Write-Host "Uninstalled"
