# Runs the game on a computer without a player: once by script, once with the real mouse and keyboard.
param(
    [Parameter(Mandatory)] [string] $Exe,
    [string] $Out = "smoke",
    [switch] $SkipSong
)

$ErrorActionPreference = "Stop"
$Exe = (Resolve-Path $Exe).Path
$Scripts = $PSScriptRoot
New-Item -ItemType Directory -Force $Out | Out-Null
$Out = (Resolve-Path $Out).Path
$Data = Join-Path ([IO.Path]::GetTempPath()) "urlate-smoke"
$SlowFrame = 100 #ms

Add-Type -AssemblyName System.Drawing
Add-Type -Namespace Smoke -Name User -MemberDefinition @"
    [StructLayout(LayoutKind.Sequential)] public struct Point { public int X; public int Y; }
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern IntPtr FindWindowW(string name, string title);
    [DllImport("user32.dll")] public static extern bool ClientToScreen(IntPtr window, ref Point point);
    [DllImport("user32.dll")] public static extern bool GetClientRect(IntPtr window, int[] rect);
    [DllImport("user32.dll")] public static extern int GetSystemMetrics(int index);
    [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
    [DllImport("user32.dll")] public static extern void mouse_event(uint flags, int x, int y, int data, UIntPtr extra);
    [DllImport("user32.dll")] public static extern void keybd_event(byte key, byte scan, uint flags, UIntPtr extra);
"@

# ---- Executable --------------------------------------------------------------

$bytes = [IO.File]::ReadAllBytes($Exe)
$machine = [BitConverter]::ToUInt16($bytes, [BitConverter]::ToInt32($bytes, 0x3C) + 4)
if ($machine -ne 0x8664) { throw "Not an x86-64 executable: 0x$($machine.ToString('X'))" }
$version = (Get-Item $Exe).VersionInfo
if ($version.ProductName -ne "URLATE") { throw "The version information is missing" }
Write-Host "$($version.ProductName) $($version.ProductVersion), x86-64, $($bytes.Length) bytes"

# ---- Helpers -----------------------------------------------------------------

# Without the notice about a newer version, which lies over the menu
function Start-Game([string] $Script, [string] $Song, [bool] $IsAuto) {
    New-Item -ItemType Directory -Force $Data | Out-Null
    @{ songName = $Song; autoPlay = $IsAuto } | ConvertTo-Json | Set-Content (Join-Path $Data "select.json")
    @{ hasSeenTutorial = $true } | ConvertTo-Json | Set-Content (Join-Path $Data "device.json")
    $options = "--warp", "--window", "1280x720", "--lang", "ko", "--data", "`"$Data`"", "--releases", "none", "--script", "`"$Scripts\$Script.txt`""
    $log = Join-Path $Out $Script
    Start-Process $Exe $options -PassThru -WorkingDirectory $Out -RedirectStandardOutput "$log.log" -RedirectStandardError "$log.err"
}

function Wait-Game($Game, [string] $Script, [int] $Seconds) {
    $handle = $Game.Handle
    if (-not $Game.WaitForExit($Seconds * 1000)) {
        Save-Desktop "$Script-stuck"
        $Game.Kill()
        throw "$Script did not end"
    }
    $log = Get-Content (Join-Path $Out "$Script.log")
    $log | Write-Host
    if ($Game.ExitCode -ne 0) { throw "$Script ended with $($Game.ExitCode)" }
    if ($log -match "^no ") { throw "$Script did not get through" }
    $log
}

function Save-Desktop([string] $Name) {
    $size = [Drawing.Size]::new([Smoke.User]::GetSystemMetrics(0), [Smoke.User]::GetSystemMetrics(1))
    $image = [Drawing.Bitmap]::new($size.Width, $size.Height)
    [Drawing.Graphics]::FromImage($image).CopyFromScreen(0, 0, 0, 0, $size)
    $image.Save((Join-Path $Out "desktop-$Name.png"))
}

function Wait-Shot($Game, [string] $Name) {
    $file = Join-Path $Out "hands-$Name.png"
    $limit = (Get-Date).AddSeconds(90)
    while (-not (Test-Path $file)) {
        if ((Get-Date) -gt $limit) {
            Save-Desktop "stuck"
            $Game.Kill()
            throw "The game did not get to $Name"
        }
        if ($Game.HasExited) { throw "The game ended before $Name" }
        Start-Sleep -Milliseconds 50
    }
}

function Send-Key([byte] $Key) {
    [Smoke.User]::keybd_event($Key, 0, 0, [UIntPtr]::Zero)
    Start-Sleep -Milliseconds 40
    [Smoke.User]::keybd_event($Key, 0, 2, [UIntPtr]::Zero)
}

function Send-Click {
    [Smoke.User]::mouse_event(2, 0, 0, 0, [UIntPtr]::Zero)
    Start-Sleep -Milliseconds 40
    [Smoke.User]::mouse_event(4, 0, 0, 0, [UIntPtr]::Zero)
}

function Move-To([double] $X, [double] $Y) {
    $window = [Smoke.User]::FindWindowW("URLATE", [NullString]::Value)
    $rect = [int[]]::new(4)
    if (-not [Smoke.User]::GetClientRect($window, $rect)) { throw "The window is gone" }
    $point = [Smoke.User+Point]@{ X = [int]($rect[2] * $X); Y = [int]($rect[3] * $Y) }
    [Smoke.User]::ClientToScreen($window, [ref] $point) | Out-Null
    [Smoke.User]::SetCursorPos($point.X, $point.Y) | Out-Null
    Start-Sleep -Milliseconds 100
}

# ---- By script ---------------------------------------------------------------

if (-not $SkipSong) {
    $game = Start-Game "smoke" "yeah" $true
    $log = Wait-Game $game "smoke" 300
    if (-not ($log -match "rank SS")) {
        $longest = $log | Select-Object -Skip 2 | ForEach-Object { if ($_ -match "up to (\d+) ms") { [int]$Matches[1] } } | Measure-Object -Maximum
        if ($longest.Maximum -lt $SlowFrame) { throw "The auto play was not perfect" }
        Write-Host "::warning::The auto play missed notes on a computer that took $($longest.Maximum) ms for a frame"
    }
}

# ---- By hand -----------------------------------------------------------------

$game = Start-Game "hands" "aimai" $false
Wait-Shot $game "warning"
Save-Desktop "warning"
Send-Key 0x20
Wait-Shot $game "movie-1"
Send-Key 0x20
Wait-Shot $game "movie-2"
Move-To 0.5 0.5
Send-Click
Wait-Shot $game "menu"
Save-Desktop "menu"
Move-To 0.275 0.45
Send-Click
Wait-Shot $game "select"
Send-Key 0x0D
Wait-Shot $game "ready"
Send-Click
Wait-Shot $game "play"
for ($i = 0; $i -lt 10; $i++) {
    [Smoke.User]::mouse_event(1, 12, 6, 0, [UIntPtr]::Zero)
    Start-Sleep -Milliseconds 20
}
Send-Key 0x5A
Wait-Shot $game "moved"
Send-Key 0x7A
Wait-Shot $game "fullscreen"
Save-Desktop "fullscreen"
Send-Key 0x1B
Wait-Shot $game "paused"
Send-Key 0x1B
Start-Sleep -Milliseconds 800
Send-Click
Wait-Game $game "hands" 120 | Out-Null
