# Performance and memory suite (WS10-8 on the 0.2.0 board): bench.ps1 and
# measure-memory.ps1 as one run. Starts a test copy of AfterGlow, draws five
# wallpapers on each path, and measures each: private memory, RAM, graphics
# memory, CPU (share of one core) and graphics card load. Writes a CSV, and
# flags any number more than 10% above the run it is compared with (the last
# CSV in the same folder, or -Compare).
#
#   powershell -File scripts\windows\perf-suite.ps1 -Exe <test copy's afterglow.exe>
#   ... -Paths gpu                 one path only (gpu, cpu; web for 0.1.x only)
#   ... -Wallpapers radar,satin    other wallpapers
#   ... -Compare perf\0.1.24.csv   compare with that run instead of the last one
#   ... -Paths web -Exe <0.1.24's afterglow.exe> -Out perf\0.1.24.csv
#                                  0.1.24's numbers (web wallpapers), to compare with
#
# Paths: gpu = native on the graphics card, cpu = native on the CPU (Rendering:
# CPU; a wallpaper without a CPU version yet is not drawn and the "drawn"
# column says so), web = an 0.1.x build's web wallpapers (since WS8-1 the app
# has no web path: its web code is in git history, the tag v0.1.25).
# Needs the real graphics card, so it runs on the owner's PC before each
# milestone, not in CI. Takes about 50 s per wallpaper and path.
#
# The test copy is a release build with its own identifier (see app-tests.ps1):
#   bun run tauri build --no-bundle --config '{"identifier":"com.wajenaqv.afterglow.apptest"}'
# Its settings are set for the run (pause rules off, nothing else on) and put back.
# Results go to perf at the top of the repository (not in git: kept on the
# machine that measured, so the next run compares with the last).

param(
    [Parameter(Mandatory = $true)][string]$Exe,
    [string]$Identifier = "com.wajenaqv.afterglow.apptest",
    [int]$Port = 47835,
    [string[]]$Paths = @("gpu", "cpu"),
    [string[]]$Wallpapers = @("jellyfish", "satin", "radar", "sakura", "blackhole"),
    [int]$Settle = 20,
    [int]$Seconds = 30,
    [string]$Out = "",
    [string]$Compare = "",
    # a rise over this share is flagged
    [double]$Flag = 0.10
)

$ErrorActionPreference = "Stop"
# lists given as one word with commas (powershell -File passes them that way)
$Paths = @($Paths -split ","); $Wallpapers = @($Wallpapers -split ",")
$Exe = (Resolve-Path $Exe).Path
$base = "http://127.0.0.1:$Port"
$log = Join-Path $env:APPDATA "$Identifier\afterglow.log"   # each identifier logs in its own folder (logfile.rs)
$folder = Join-Path (Split-Path $PSScriptRoot -Parent | Split-Path -Parent) "perf"
if (-not $Out) { $Out = Join-Path $folder ("{0}-{1}.csv" -f (Get-Date -Format "yyyy-MM-dd-HHmm"), $env:COMPUTERNAME) }
[void](New-Item -ItemType Directory -Force (Split-Path $Out -Parent))
if (-not $Compare) {
    # the newest earlier run (0.1.24.csv and the like are baselines, passed with -Compare)
    $last = Get-ChildItem (Split-Path $Out -Parent) -Filter *.csv -ErrorAction SilentlyContinue | Where-Object { $_.Name -notmatch "^0." } | Sort-Object LastWriteTime | Select-Object -Last 1
    if ($last) { $Compare = $last.FullName }
}

# ---- measuring (as native\bench.ps1) ----

# The copy and every process under it (WebView2's too), with private memory, RAM and CPU seconds
function Get-Tree([int]$rootId) {
    $procs = Get-CimInstance Win32_Process
    $kids = @{}
    foreach ($p in $procs) { if (-not $kids.ContainsKey($p.ParentProcessId)) { $kids[$p.ParentProcessId] = @() }; $kids[$p.ParentProcessId] += $p }
    $out = @(); $todo = New-Object System.Collections.Queue
    $root = $procs | Where-Object ProcessId -eq $rootId
    if (-not $root) { return @() }
    $todo.Enqueue($root)
    while ($todo.Count) {
        $p = $todo.Dequeue()
        $out += [pscustomobject]@{ Id = $p.ProcessId; MB = $p.PrivatePageCount / 1MB; RamMB = $p.WorkingSetSize / 1MB; Cpu = ($p.KernelModeTime + $p.UserModeTime) / 1e7 }
        if ($kids.ContainsKey($p.ProcessId)) { foreach ($k in $kids[$p.ProcessId]) { $todo.Enqueue($k) } }
    }
    $out
}
# graphics memory of those processes, MB (dedicated + shared), from Windows' counters
function Get-GpuMemory($ids) {
    $sum = 0
    foreach ($name in "Dedicated Usage", "Shared Usage") {
        $c = Get-Counter "\GPU Process Memory(*)\$name" -ErrorAction SilentlyContinue
        foreach ($s in $c.CounterSamples) { if ($s.InstanceName -match "pid_(\d+)_" -and $ids -contains [int]$Matches[1]) { $sum += $s.CookedValue } }
    }
    $sum / 1MB
}
# how busy the graphics cards are with those processes, % (all engines added)
function Get-GpuLoad($ids) {
    $sum = 0
    $c = Get-Counter "\GPU Engine(*)\Utilization Percentage" -ErrorAction SilentlyContinue
    foreach ($s in $c.CounterSamples) { if ($s.InstanceName -match "pid_(\d+)_" -and $ids -contains [int]$Matches[1]) { $sum += $s.CookedValue } }
    $sum
}
function Measure-Copy([int]$rootId) {
    $a = Get-Tree $rootId; $t0 = Get-Date
    $load = @()
    while (((Get-Date) - $t0).TotalSeconds -lt $Seconds) { $load += Get-GpuLoad ($a.Id); Start-Sleep -Seconds 2 }
    $b = Get-Tree $rootId; $secs = ((Get-Date) - $t0).TotalSeconds
    $cpu = (($b | Measure-Object Cpu -Sum).Sum - ($a | Where-Object { $b.Id -contains $_.Id } | Measure-Object Cpu -Sum).Sum) / $secs * 100
    [ordered]@{
        private_mb  = [math]::Round(($b | Measure-Object MB -Sum).Sum, 1)
        ram_mb      = [math]::Round(($b | Measure-Object RamMB -Sum).Sum, 1)
        gpu_mem_mb  = [math]::Round((Get-GpuMemory ($b.Id)), 1)
        cpu_core    = [math]::Round($cpu, 1)
        gpu_load    = [math]::Round((($load | Measure-Object -Average).Average), 1)
        processes   = $b.Count
    }
}

# ---- the copy ----

Add-Type -Namespace AfterGlowPerf -Name Desk -MemberDefinition @'
[DllImport("user32.dll", CharSet = CharSet.Unicode)]
public static extern bool SystemParametersInfo(uint action, uint param, System.Text.StringBuilder value, uint flags);
'@
function Restore-Desktop {
    $path = New-Object System.Text.StringBuilder 520
    [void][AfterGlowPerf.Desk]::SystemParametersInfo(0x73, 520, $path, 0)
    [void][AfterGlowPerf.Desk]::SystemParametersInfo(0x14, 0, $path, 3)
}
$settingsDir = Join-Path $env:APPDATA $Identifier
$settings = Join-Path $settingsDir "settings.json"
$savedSettings = if (Test-Path $settings) { Get-Content $settings -Raw } else { $null }
function Set-RunSettings([string]$renderer) {
    $json = if ($savedSettings) { $savedSettings | ConvertFrom-Json } else { [pscustomobject]@{} }
    $set = [ordered]@{
        wallpaper = $Wallpapers[0]; renderer = $renderer; fps = 30; pause_fullscreen = $false; pause_on_battery = $false; pause_covered = $false
        oled = $false; setup_done = $true; apps_setup_done = $true; check_updates = $false
    }
    foreach ($k in $set.Keys) { $json | Add-Member -NotePropertyName $k -NotePropertyValue $set[$k] -Force }
    [void](New-Item -ItemType Directory -Force $settingsDir)
    [System.IO.File]::WriteAllText($settings, ($json | ConvertTo-Json -Depth 20), (New-Object System.Text.UTF8Encoding $false))
}
function Get-LogLines { if (Test-Path $log) { @(Get-Content $log) } else { @() } }
# the "<wallpaper> drawn ..." (or "not drawn ...") line after line $from, waiting
# up to 8 s (a switch that keeps the walls as they are writes none)
function Wait-Drawn([string]$wall, [int]$from) {
    $end = (Get-Date).AddSeconds(8)
    while ((Get-Date) -lt $end) {
        $lines = Get-LogLines
        if ($lines.Count -lt $from) { $from = 0 }
        $hit = $lines | Select-Object -Skip $from | Where-Object { $_ -match "afterglow: $([regex]::Escape($wall)) (not )?drawn " } | Select-Object -Last 1
        if ($hit) { return ($hit -replace ".*afterglow: \S+ ", "") }
        Start-Sleep -Milliseconds 300
    }
    "switched (no log line: the same kind of walls as before)"
}

$rows = @()
$machine = $env:COMPUTERNAME
$cards = (Get-CimInstance Win32_VideoController | ForEach-Object { $_.Name }) -join " + "
$monitors = @(Get-CimInstance -Namespace root\wmi -ClassName WmiMonitorBasicDisplayParams -ErrorAction SilentlyContinue | Where-Object Active).Count
try {
    foreach ($path in $Paths) {
        Set-RunSettings $(if ($path -eq "web") { "auto" } else { $path })
        $from = (Get-LogLines).Count
        # web: only an 0.1.x build draws web wallpapers (they're its only path)
        $env:AFTERGLOW_PORT = "$Port"
        $env:AFTERGLOW_UNLOAD_SECS = "-1"
        $proc = Start-Process -FilePath $Exe -PassThru
        try {
            $first = $true
            foreach ($w in $Wallpapers) {
                $mark = (Get-LogLines).Count
                if ($first) { $mark = $from } else {
                    Invoke-RestMethod -Method Post -Uri "$base/command" -ContentType "application/json" -Body (@{ do = "wallpaper"; id = $w } | ConvertTo-Json -Compress) | Out-Null
                }
                $first = $false
                $drawn = Wait-Drawn $w $mark
                # how the walls draw: "on the CPU (...)" or "on <card>", the last such line
                $on = Get-LogLines | Select-Object -Skip $from | Where-Object { $_ -match "native wall drawing on " } | Select-Object -Last 1
                $on = if ($on -and $path -ne "web") { $on -replace ".*native wall drawing ", "" } else { "" }
                Write-Host -NoNewline ("{0,-4} {1,-12} {2} ... " -f $path, $w, $drawn)
                Start-Sleep -Seconds $Settle
                $m = Measure-Copy $proc.Id
                Write-Host ("{0} MB private, {1}% of a core, {2} MB graphics" -f $m.private_mb, $m.cpu_core, $m.gpu_mem_mb)
                $row = [ordered]@{ date = (Get-Date -Format "yyyy-MM-dd HH:mm"); machine = $machine; monitors = $monitors; path = $path; wallpaper = $w; drawn = $drawn; drawing = $on }
                foreach ($k in $m.Keys) { $row[$k] = $m[$k] }
                $row.cards = $cards
                $rows += [pscustomobject]$row
            }
        } finally {
            if (-not $proc.HasExited) { Stop-Process -Id $proc.Id -Force }
            Start-Sleep -Seconds 1
            Restore-Desktop
        }
    }
} finally {
    if ($null -ne $savedSettings) { [System.IO.File]::WriteAllText($settings, $savedSettings, (New-Object System.Text.UTF8Encoding $false)) }
    Remove-Item Env:AFTERGLOW_PORT, Env:AFTERGLOW_UNLOAD_SECS -ErrorAction SilentlyContinue
}

$rows | Export-Csv -NoTypeInformation -Encoding UTF8 $Out
Write-Host "wrote $Out"

# ---- compared with the last run (or -Compare) ----
$flags = @()
if ($Compare -and (Test-Path $Compare)) {
    $before = Import-Csv $Compare
    Write-Host "compared with $Compare"
    foreach ($r in $rows) {
        # the same wallpaper on the same path; a web run compares with the web path
        $b = $before | Where-Object { $_.wallpaper -eq $r.wallpaper -and $_.path -eq $r.path } | Select-Object -First 1
        if (-not $b) { $b = $before | Where-Object { $_.wallpaper -eq $r.wallpaper -and $_.path -eq "web" } | Select-Object -First 1 }
        if (-not $b) { continue }
        foreach ($k in "private_mb", "ram_mb", "gpu_mem_mb", "cpu_core", "gpu_load") {
            $was = [double]$b.$k; $now = [double]$r.$k
            # small numbers swing: a rise must also be over 1 (MB or % of a core)
            if ($was -gt 0 -and $now -gt $was * (1 + $Flag) -and $now - $was -gt 1) {
                $flags += [pscustomobject]@{ path = $r.path; wallpaper = $r.wallpaper; what = $k; was = $was; now = $now; rise = "{0:P0}" -f ($now / $was - 1); against = $b.path }
            }
        }
    }
}
$rows | Format-Table -AutoSize path, wallpaper, private_mb, ram_mb, gpu_mem_mb, cpu_core, gpu_load, @{ n = "drawn"; e = { $_.drawn.Substring(0, [math]::Min(40, $_.drawn.Length)) } }
if ($flags.Count) {
    Write-Host "rises over $("{0:P0}" -f $Flag):"
    $flags | Format-Table -AutoSize
    exit 1
}
