# Measures AfterGlow's memory per wallpaper (docs: the memory plan).
#
# Switches the running AfterGlow through every wallpaper with the local
# endpoint, lets each settle, and writes private memory per process type
# (the app, WebView2's browser, GPU, renderers, utilities) to a CSV.
#
#   powershell -File scripts\windows\measure-memory.ps1 [-Port 47811] [-Settle 25] [-Out memory.csv]
#   ... -Only jellyfish,silk        measure some wallpapers only
#   ... -Edge                       measure the edge strip instead (needs a
#                                   monitor covered by windows and edge on)
#
# It changes the wallpaper of the copy it talks to and puts the first one back
# at the end. Run it against a test copy (AFTERGLOW_PORT) to leave yours alone.

param(
    [int]$Port = 47811,
    [int]$Settle = 25,
    [int]$Samples = 3,
    [string]$Out = "memory.csv",
    [string[]]$Only = @(),
    [string]$Exe = "",
    [switch]$Edge
)

$ErrorActionPreference = "Stop"
$base = "http://127.0.0.1:$Port"

$walls = @("jellyfish", "big-jellyfish", "blackcat", "clock", "silk", "drape", "currents", "magnet", "paws", "sakura",
    "constellation", "silicon", "silicon-processor", "silicon-dark", "circuit", "attractor", "impossible", "radar", "dashboard", "cloudsea", "shimmer", "pond", "undersea", "marble", "satin", "startrails", "blackhole", "planet", "worldmap", "ink")
if ($Only.Count) { $walls = $Only }

# The AfterGlow process: the one whose path matches -Exe, else the only one running
function Get-Root {
    $all = Get-CimInstance Win32_Process -Filter "Name = 'afterglow.exe'"
    if ($Exe) { $all = $all | Where-Object { $_.ExecutablePath -eq (Resolve-Path $Exe).Path } }
    $all = @($all)
    if ($all.Count -ne 1) { throw "found $($all.Count) AfterGlow processes; pass -Exe to pick one" }
    $all[0]
}

# Every process under the root, each with its kind and private memory (MB)
function Get-Tree($root) {
    $procs = Get-CimInstance Win32_Process
    $kids = @{}
    foreach ($p in $procs) {
        if (-not $kids.ContainsKey($p.ParentProcessId)) { $kids[$p.ParentProcessId] = @() }
        $kids[$p.ParentProcessId] += $p
    }
    $out = @()
    $todo = New-Object System.Collections.Queue
    $todo.Enqueue($root)
    while ($todo.Count) {
        $p = $todo.Dequeue()
        $kind = "app"
        if ($p.Name -eq "msedgewebview2.exe") {
            $kind = "browser"
            if ($p.CommandLine -match "--type=([a-z-]+)") { $kind = $Matches[1] }
        } elseif ($p.Name -ne "afterglow.exe") { $kind = $p.Name }
        # PrivatePageCount is the commit charge in bytes, the "private" of Task Manager's details
        $out += [pscustomobject]@{ Pid = $p.ProcessId; Kind = $kind; MB = [math]::Round($p.PrivatePageCount / 1MB, 1) }
        if ($kids.ContainsKey($p.ProcessId)) { foreach ($k in $kids[$p.ProcessId]) { $todo.Enqueue($k) } }
    }
    $out
}

# One sample: MB per kind plus the total and how many renderers
function Get-Sample($root) {
    $tree = Get-Tree $root
    $row = [ordered]@{}
    foreach ($k in @("app", "browser", "gpu-process", "renderer", "utility")) {
        $row[$k] = [math]::Round((($tree | Where-Object Kind -eq $k | Measure-Object MB -Sum).Sum) + 0, 1)
    }
    $row["other"] = [math]::Round((($tree | Where-Object { @("app", "browser", "gpu-process", "renderer", "utility") -notcontains $_.Kind } | Measure-Object MB -Sum).Sum) + 0, 1)
    $row["total"] = [math]::Round((($tree | Measure-Object MB -Sum).Sum), 1)
    $row["renderers"] = @($tree | Where-Object Kind -eq "renderer").Count
    $row["renderer_mb"] = (($tree | Where-Object Kind -eq "renderer" | Sort-Object MB -Descending | ForEach-Object { $_.MB }) -join " ")
    $row
}

# The median of several samples a few seconds apart (memory breathes with GC)
function Get-Settled($root) {
    $rows = @()
    for ($i = 0; $i -lt $Samples; $i++) {
        $rows += , (Get-Sample $root)
        if ($i -lt $Samples - 1) { Start-Sleep -Seconds 3 }
    }
    $mid = [ordered]@{}
    foreach ($k in $rows[0].Keys) {
        if ($k -eq "renderer_mb") { $mid[$k] = $rows[-1][$k]; continue }
        $vals = $rows | ForEach-Object { $_[$k] } | Sort-Object
        $mid[$k] = $vals[[math]::Floor($vals.Count / 2)]
    }
    $mid
}

function Send($path, $body) {
    Invoke-RestMethod -Method Post -Uri "$base$path" -ContentType "application/json" -Body ($body | ConvertTo-Json -Compress) | Out-Null
}

$root = Get-Root
Write-Host "AfterGlow pid $($root.ProcessId), $($root.ExecutablePath)"
$results = @()

if ($Edge) {
    # Before: nothing waiting, so no edge strip
    Send "/signal" @{ source = "memtest"; kind = "clear" }
    Start-Sleep -Seconds 20
    $before = Get-Settled $root
    # A waiting app lights the edge on every covered monitor
    Send "/signal" @{ source = "memtest"; kind = "unread"; count = 3 }
    Start-Sleep -Seconds $Settle
    $during = Get-Settled $root
    Send "/signal" @{ source = "memtest"; kind = "clear" }
    foreach ($pair in @(@("no edge", $before), @("edge showing", $during))) {
        $pair[1].Insert(0, "wallpaper", $pair[0])
        $results += [pscustomobject]$pair[1]
    }
} else {
    foreach ($w in $walls) {
        Write-Host -NoNewline "$w ... "
        Send "/command" @{ do = "wallpaper"; id = $w }
        Start-Sleep -Seconds $Settle
        $s = Get-Settled $root
        Write-Host "$($s.total) MB (gpu $($s['gpu-process']), renderers $($s.renderer))"
        $s.Insert(0, "wallpaper", $w)
        $results += [pscustomobject]$s
    }
    Send "/command" @{ do = "wallpaper"; id = $walls[0] }
}

$results | Select-Object wallpaper, total, "gpu-process", renderer, renderers, renderer_mb, browser, utility, app, other |
    Export-Csv -NoTypeInformation -Encoding UTF8 $Out
Write-Host "wrote $Out"
$results | Sort-Object total -Descending | Format-Table wallpaper, total, "gpu-process", renderer, renderers, browser, utility, app -AutoSize
