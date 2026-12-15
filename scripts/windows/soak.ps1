# Soak test (WS10-9 on the 0.2.0 board): a test copy of AfterGlow runs for
# hours while this script switches wallpapers, sends signals, pauses and
# resumes, and covers the monitors so the walls sleep and wake, all on a
# schedule. Every -Every seconds it writes a row: memory, CPU, graphics,
# handles, GDI/USER objects, threads, the walls' windows, how fast the
# endpoint answers. At the end, a summary: crashes, freezes, black desktops,
# trouble in the log, and growth over the run (memory, handles, ...).
# No screenshots: everything comes from the process, its windows and its log.
#
#   powershell -File scripts\windows\soak.ps1 -Exe <test copy's afterglow.exe> -Minutes 60
#   ... -Hours 8                      a long one (overnight)
#   ... -Renderer cpu                 the CPU path
#   ... -Identifier <id>              the identifier the copy was built with
#
# The test copy is a release build with its own identifier (as app-tests.ps1):
#   bun run tauri build --no-bundle --config '{"identifier":"com.wajenaqv.afterglow.soaktest"}'
# Its settings are set for the run (covered rule on, walls asleep after 3 s
# covered) and put back. Rows go to perf\soak-<date>.csv, the summary to
# perf\soak-<date>.txt (perf is not in git).
#
# What counts as what:
#   crash   the copy's process ended: noted with the log's last lines, and
#           started again so the run goes on
#   freeze  GET / on its endpoint unanswered for 5 s, twice in a row
#   black   a monitor that should show a native wallpaper has no visible
#           AfterGlowWall window of the copy's (not paused, not asleep), or
#           the walls stopped drawing: under 0.05% of a core and no graphics
#           load for 3 rows in a row while they should be drawing
#   trouble a log line with PANIC, "native wall stopped", "couldn't start" or
#           "not drawn until"
#   growth  after a warm-up (the first sixth of the run, at most 10 min), the
#           rise per hour by a straight line through the rows: flagged over
#           the limits below
# Each schedule step is also checked from the log (a switch taken, a held
# message replayed, the walls asleep and awake again).
#
# Every -CoverMinutes a black window covers every monitor for 20 s: don't
# work on the PC during the run (it also pauses the walls behind your windows).

param(
    [Parameter(Mandatory = $true)][string]$Exe,
    [string]$Identifier = "com.wajenaqv.afterglow.soaktest",
    [int]$Port = 47871,
    [double]$Minutes = 0,
    [double]$Hours = 0,
    [ValidateSet("auto", "gpu", "cpu")][string]$Renderer = "auto",
    [string[]]$Wallpapers = @(),
    # seconds between rows
    [int]$Every = 10,
    # schedule, in minutes (signals in seconds)
    [int]$SignalSecs = 30,
    [double]$SwitchMinutes = 2,
    [double]$PauseMinutes = 10,
    [double]$CoverMinutes = 15,
    # growth limits, per hour after the warm-up
    [double]$MemPerHour = 5,
    [double]$HandlesPerHour = 100,
    [double]$GuiPerHour = 20,
    [string]$Out = ""
)

$ErrorActionPreference = "Stop"
$Wallpapers = @($Wallpapers -split "," | Where-Object { $_ })
if (-not $Wallpapers.Count) {
    $Wallpapers = @("jellyfish", "big-jellyfish", "blackcat", "clock", "shimmer", "pond", "undersea", "silk", "drape", "marble", "satin", "planet", "worldmap", "ink", "currents", "magnet", "paws", "sakura",
        "constellation", "silicon", "silicon-processor", "silicon-dark", "circuit", "attractor", "impossible", "radar", "dashboard", "cloudsea", "startrails", "blackhole")
}
$total = if ($Hours -gt 0) { $Hours * 3600 } elseif ($Minutes -gt 0) { $Minutes * 60 } else { 3600 }
$Exe = (Resolve-Path $Exe).Path
$base = "http://127.0.0.1:$Port"
$log = Join-Path $env:APPDATA "$Identifier\afterglow.log"   # each identifier logs in its own folder (logfile.rs)
$folder = Join-Path (Split-Path $PSScriptRoot -Parent | Split-Path -Parent) "perf"
$stamp = Get-Date -Format "yyyy-MM-dd-HHmm"
if (-not $Out) { $Out = Join-Path $folder "soak-$stamp.csv" }
$summaryFile = [IO.Path]::ChangeExtension($Out, ".txt")
[void](New-Item -ItemType Directory -Force (Split-Path $Out -Parent))
$homeWall = if ($Renderer -eq "cpu") { "radar" } else { $Wallpapers[0] }

# ---- Windows: the desktop, the walls' windows, GDI/USER objects ----

Add-Type -Namespace AfterGlowSoak -Name Win -MemberDefinition @'
[DllImport("user32.dll", CharSet = CharSet.Unicode)]
public static extern bool SystemParametersInfo(uint action, uint param, System.Text.StringBuilder value, uint flags);
[DllImport("user32.dll")]
public static extern uint GetGuiResources(IntPtr process, uint flags);
public delegate bool EnumProc(IntPtr hwnd, IntPtr lparam);
[DllImport("user32.dll")] static extern bool EnumWindows(EnumProc f, IntPtr l);
[DllImport("user32.dll")] static extern bool EnumChildWindows(IntPtr parent, EnumProc f, IntPtr l);
[DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr hwnd, out uint pid);
[DllImport("user32.dll")] static extern bool IsWindowVisible(IntPtr hwnd);
[DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetClassName(IntPtr hwnd, System.Text.StringBuilder s, int n);
// Visible windows of this class owned by pid, top-level or not (the walls
// are children of Explorer's WorkerW)
public static int Count(uint pid, string cls) {
    int n = 0;
    EnumProc look = (h, l) => {
        uint p; GetWindowThreadProcessId(h, out p);
        if (p == pid && IsWindowVisible(h)) {
            var s = new System.Text.StringBuilder(64); GetClassName(h, s, 64);
            if (s.ToString() == cls) n++;
        }
        return true;
    };
    EnumWindows((h, l) => { look(h, l); EnumChildWindows(h, look, IntPtr.Zero); return true; }, IntPtr.Zero);
    return n;
}
'@
function Restore-Desktop {
    $path = New-Object System.Text.StringBuilder 520
    [void][AfterGlowSoak.Win]::SystemParametersInfo(0x73, 520, $path, 0)
    [void][AfterGlowSoak.Win]::SystemParametersInfo(0x14, 0, $path, 3)
}
# A black window over every monitor for $seconds, in a process of its own (as app-tests.ps1)
function Start-Cover([int]$seconds) {
    $code = @"
Add-Type -AssemblyName System.Windows.Forms
`$forms = foreach (`$s in [System.Windows.Forms.Screen]::AllScreens) {
    `$f = New-Object System.Windows.Forms.Form
    `$f.FormBorderStyle = 'None'; `$f.StartPosition = 'Manual'; `$f.BackColor = 'Black'
    `$f.Bounds = `$s.Bounds; `$f.ShowInTaskbar = `$false; `$f.Text = 'AfterGlow soak cover'
    `$f.Show(); `$f
}
`$end = (Get-Date).AddSeconds($seconds)
while ((Get-Date) -lt `$end) { [System.Windows.Forms.Application]::DoEvents(); Start-Sleep -Milliseconds 50 }
`$forms | ForEach-Object { `$_.Close() }
"@
    $encoded = [Convert]::ToBase64String([Text.Encoding]::Unicode.GetBytes($code))
    Start-Process powershell -ArgumentList "-NoProfile", "-EncodedCommand", $encoded -WindowStyle Hidden -PassThru
}
Add-Type -AssemblyName System.Windows.Forms
$monitors = [System.Windows.Forms.Screen]::AllScreens.Count

# ---- measuring (perf-suite.ps1's) ----

# The copy and every process under it, with private memory, RAM, CPU seconds, handles, threads
function Get-Tree([int]$rootId) {
    $procs = Get-CimInstance Win32_Process
    $kids = @{}
    foreach ($p in $procs) { if (-not $kids.ContainsKey($p.ParentProcessId)) { $kids[$p.ParentProcessId] = @() }; $kids[$p.ParentProcessId] += $p }
    $tree = @(); $todo = New-Object System.Collections.Queue
    $root = $procs | Where-Object ProcessId -eq $rootId
    if (-not $root) { return @() }
    $todo.Enqueue($root)
    while ($todo.Count) {
        $p = $todo.Dequeue()
        $tree += [pscustomobject]@{ Id = $p.ProcessId; MB = $p.PrivatePageCount / 1MB; RamMB = $p.WorkingSetSize / 1MB; Cpu = ($p.KernelModeTime + $p.UserModeTime) / 1e7; Handles = $p.HandleCount; Threads = $p.ThreadCount }
        if ($kids.ContainsKey($p.ProcessId)) { foreach ($k in $kids[$p.ProcessId]) { $todo.Enqueue($k) } }
    }
    $tree
}
function Get-GpuMemory($ids) {
    $sum = 0
    foreach ($name in "Dedicated Usage", "Shared Usage") {
        $c = Get-Counter "\GPU Process Memory(*)\$name" -ErrorAction SilentlyContinue
        foreach ($s in $c.CounterSamples) { if ($s.InstanceName -match "pid_(\d+)_" -and $ids -contains [int]$Matches[1]) { $sum += $s.CookedValue } }
    }
    $sum / 1MB
}
function Get-GpuLoad($ids) {
    $sum = 0
    $c = Get-Counter "\GPU Engine(*)\Utilization Percentage" -ErrorAction SilentlyContinue
    foreach ($s in $c.CounterSamples) { if ($s.InstanceName -match "pid_(\d+)_" -and $ids -contains [int]$Matches[1]) { $sum += $s.CookedValue } }
    $sum
}

# ---- the log (only the lines written since the copy started) ----

$script:read = 0
function Get-LogCount { if (Test-Path $log) { @(Get-Content $log).Count } else { 0 } }
# lines written since the last call (a shorter log: a copy started over, read from the top)
function Read-NewLines {
    if (-not (Test-Path $log)) { return @() }
    $lines = @(Get-Content $log)
    if ($lines.Count -lt $script:read) { $script:read = 0 }
    $new = if ($lines.Count -gt $script:read) { $lines[$script:read..($lines.Count - 1)] } else { @() }
    $script:read = $lines.Count
    $new
}

# ---- the endpoint ----

function Send-Post([string]$path, $body) {
    $json = if ($body -is [string]) { $body } else { $body | ConvertTo-Json -Compress }
    try {
        $r = Invoke-WebRequest -UseBasicParsing -Method Post -Uri "$base$path" -Body $json -ContentType "application/json" -TimeoutSec 5
        [int]$r.StatusCode
    } catch { 0 }
}
function Send-Command($what, $id = $null) {
    $body = @{ do = $what }
    if ($id) { $body.id = $id }
    Send-Post "/command" $body
}
# ms GET / took, or -1 when it didn't answer in 5 s. A raw socket, not
# Invoke-WebRequest: measured 2026-12-06, Invoke-WebRequest itself sometimes
# takes 0.2-7 s in PowerShell 5.1 while the same GET over a socket at the
# same moment answers in 0-29 ms (and the app logs no slow request)
function Test-Endpoint {
    $t = [Diagnostics.Stopwatch]::StartNew()
    $c = New-Object Net.Sockets.TcpClient
    try {
        $wait = $c.BeginConnect("127.0.0.1", $Port, $null, $null)
        if (-not $wait.AsyncWaitHandle.WaitOne(5000) -or -not $c.Connected) { return -1 }
        $s = $c.GetStream(); $s.ReadTimeout = [math]::Max(1, 5000 - [int]$t.ElapsedMilliseconds)
        $ask = [Text.Encoding]::ASCII.GetBytes("GET / HTTP/1.1`r`nHost: 127.0.0.1`r`nConnection: close`r`n`r`n")
        $s.Write($ask, 0, $ask.Length)
        $buf = New-Object byte[] 4096; $got = ""
        while (($n = $s.Read($buf, 0, $buf.Length)) -gt 0) { $got += [Text.Encoding]::ASCII.GetString($buf, 0, $n) }
        if ($got -match "^HTTP/1\.[01] 200") { [int]$t.ElapsedMilliseconds } else { -1 }
    } catch { -1 } finally { $c.Close() }
}

# ---- the copy ----

$settingsDir = Join-Path $env:APPDATA $Identifier
$settings = Join-Path $settingsDir "settings.json"
$savedSettings = if (Test-Path $settings) { Get-Content $settings -Raw } else { $null }
function Set-RunSettings {
    $json = if ($savedSettings) { $savedSettings | ConvertFrom-Json } else { [pscustomobject]@{} }
    $set = [ordered]@{
        wallpaper = $homeWall; renderer = $Renderer; pause_fullscreen = $false; pause_on_battery = $false; pause_covered = $true
        oled = $false; quiet_dnd = $false; setup_done = $true; apps_setup_done = $true; check_updates = $false
        jobs = [pscustomobject]@{ on = $true; awake = $false; after = 5 }
    }
    foreach ($k in $set.Keys) { $json | Add-Member -NotePropertyName $k -NotePropertyValue $set[$k] -Force }
    [void](New-Item -ItemType Directory -Force $settingsDir)
    [System.IO.File]::WriteAllText($settings, ($json | ConvertTo-Json -Depth 20), (New-Object System.Text.UTF8Encoding $false))
}
$script:proc = $null
function Start-Copy {
    $env:AFTERGLOW_PORT = "$Port"
    $env:AFTERGLOW_AWAY_SECS = "1000000"
    $env:AFTERGLOW_UNLOAD_SECS = "3"
    Remove-Item Env:AFTERGLOW_FAIL -ErrorAction SilentlyContinue
    $script:proc = Start-Process -FilePath $Exe -PassThru
    # wait for it to listen
    $end = (Get-Date).AddSeconds(30)
    while ((Get-Date) -lt $end -and (Test-Endpoint) -lt 0) { Start-Sleep -Milliseconds 500 }
}

try {
    [void](Invoke-WebRequest -UseBasicParsing -Uri "$base/" -TimeoutSec 2)
    throw "something already answers on port ${Port}: end it or pass -Port"
} catch [System.Net.WebException] { }

# ---- the run ----

$rows = New-Object System.Collections.ArrayList
$events = New-Object System.Collections.ArrayList
function Add-Event([string]$kind, [string]$what, [bool]$ok = $true) {
    $t = [math]::Round(((Get-Date) - $script:t0).TotalMinutes, 1)
    [void]$events.Add([pscustomobject]@{ min = $t; kind = $kind; ok = $ok; what = $what })
    $mark = if ($ok) { "    " } else { "!!  " }
    Write-Host ("{0}{1,6} min  {2,-8} {3}" -f $mark, $t, $kind, $what)
}

# what the walls should be doing, from the log
# paused: every monitor paused (the pause command, or all covered); hidden:
# how many monitors are paused (a monitor behind a maximised window stays
# paused all run while the others still draw)
$state = @{ paused = $false; hidden = 0; asleep = $false; off = $false; wall = $homeWall }
function Update-State($lines) {
    foreach ($l in $lines) {
        if ($l -match "paused per monitor: \[(.*)\]") {
            $flags = @($Matches[1] -split ", ")
            $state.hidden = @($flags | Where-Object { $_ -eq "true" }).Count
            $state.paused = $state.hidden -eq $flags.Count
        }
        elseif ($l -match "asleep: covered") { $state.asleep = $true }
        elseif ($l -match "awake as") { $state.asleep = $false }
        elseif ($l -match " not drawn ") { $state.off = $true }
        elseif ($l -match "drawn natively on|native wall switched to") { $state.off = $false }
        if ($l -match "PANIC|native wall stopped|couldn't start|not drawn until") { Add-Event "trouble" ($l -replace "^\S+ \S+ ", "") $false }
    }
}

$signals = @(
    @{ source = "whatsapp"; kind = "new"; colour = "#25d366" },
    @{ source = "gmail"; kind = "unread"; count = 3 },
    @{ source = "slack"; kind = "new"; colour = "#e01e5a" },
    @{ source = "gmail"; kind = "clear" },
    @{ source = "soak"; kind = "flash" },
    @{ source = "teams"; kind = "new"; colour = "#6264a7" }
)
$counts = @{ switches = 0; signals = 0; signals_refused = 0; pauses = 0; covers = 0; crashes = 0; freezes = 0; black = 0; unanswered = 0 }

Set-RunSettings
$script:read = Get-LogCount
$script:t0 = Get-Date
Start-Copy
Update-State (Read-NewLines)
Add-Event "start" "pid $($script:proc.Id), $monitors monitor(s), $([math]::Round($total / 60)) min, renderer $Renderer"
$logStart = $script:read

$next = @{ signal = $SignalSecs; switch = $SwitchMinutes * 60; pause = $PauseMinutes * 60 / 2; cover = $CoverMinutes * 60 * 0.75 }
$wallIndex = 0
$pending = $null      # a schedule step to check from the log: @{ kind; until; patterns; found }
$resumeAt = $null; $quietRows = 0; $missing = 0; $silent = 0
$prev = $null
try {
    while (((Get-Date) - $script:t0).TotalSeconds -lt $total) {
        $tick = Get-Date
        $secs = ($tick - $script:t0).TotalSeconds

        # ---- a crash: note it, start again ----
        if ($script:proc.HasExited) {
            $counts.crashes++
            $tail = (Read-NewLines | Select-Object -Last 3) -join " | "
            Add-Event "crash" "exit code $($script:proc.ExitCode); log: $tail" $false
            Restore-Desktop
            Start-Copy
            $prev = $null
            Add-Event "start" "again, pid $($script:proc.Id)"
        }

        # ---- the schedule ----
        if ($resumeAt -and $tick -ge $resumeAt) {
            $s = Send-Command "resume"
            $pending = @{ kind = "resume"; until = $tick.AddSeconds(10); patterns = @("paused per monitor: \[.*false", "you're back: replaying"); found = 0; status = $s }
            $resumeAt = $null
        }
        elseif ($secs -ge $next.cover -and -not $resumeAt) {
            $next.cover += $CoverMinutes * 60
            $counts.covers++
            [void](Start-Cover 20)
            $pending = @{ kind = "cover"; until = $tick.AddSeconds(45); patterns = @("asleep: covered", "awake as", "drawn natively|native wall switched"); found = 0; status = 200 }
        }
        elseif ($secs -ge $next.pause -and -not $pending) {
            $next.pause += $PauseMinutes * 60
            $counts.pauses++
            $s = Send-Command "pause"
            Start-Sleep -Milliseconds 800
            # a message while paused: held, and replayed on resume
            [void](Send-Post "/signal" @{ source = "whatsapp"; kind = "new"; colour = "#25d366" })
            $counts.signals++
            $pending = @{ kind = "pause"; until = $tick.AddSeconds(10); patterns = @("paused per monitor: \[(true(, )?)+\]", "signal -> Pulse .*(held|missed)"); found = 0; status = $s }
            $resumeAt = $tick.AddSeconds(30)
        }
        elseif ($secs -ge $next.switch -and -not $pending -and -not $resumeAt) {
            $next.switch += $SwitchMinutes * 60
            $counts.switches++
            $wallIndex = ($wallIndex + 1) % $Wallpapers.Count
            $w = $Wallpapers[$wallIndex]
            $s = Send-Command "wallpaper" $w
            $state.wall = $w
            $pending = @{ kind = "switch"; until = $tick.AddSeconds(8); patterns = @("command wallpaper"); found = 0; status = $s; what = $w }
        }
        if ($secs -ge $next.signal) {
            $next.signal += $SignalSecs
            $sig = $signals[$counts.signals % $signals.Count]
            $s = Send-Post "/signal" $sig
            $counts.signals++
            if ($s -ne 200) { $counts.signals_refused++; Add-Event "signal" "$($sig.source) $($sig.kind): status $s" $false }
        }

        # ---- what it says ----
        $new = @(Read-NewLines)
        Update-State $new
        if ($pending) {
            foreach ($l in $new) { if ($pending.found -lt $pending.patterns.Count -and $l -match $pending.patterns[$pending.found]) { $pending.found++ } }
            $done = $pending.found -eq $pending.patterns.Count
            if ($done -or (Get-Date) -ge $pending.until) {
                $what = switch ($pending.kind) {
                    "switch" { "to $($pending.what)" }
                    "pause" { "paused, a message held" }
                    "resume" { "resumed, the held message replayed" }
                    "cover" { "covered 20 s: asleep, awake, drawing again" }
                }
                if (-not $done) { $what += " (saw $($pending.found) of $($pending.patterns.Count): $($pending.patterns[$pending.found]))" }
                Add-Event $pending.kind $what ($done -and $pending.status -eq 200)
                $pending = $null
            }
        }

        # ---- measure ----
        $ms = Test-Endpoint
        if ($ms -lt 0) {
            $counts.unanswered++; $silent++
            if ($silent -eq 2) { $counts.freezes++; Add-Event "freeze" "the endpoint didn't answer for 5 s, twice" $false }
        } else { $silent = 0 }
        $tree = @(Get-Tree $script:proc.Id)
        if (-not $tree.Count) { continue }
        $ids = $tree.Id
        $gdi = 0; $user = 0
        try {
            $h = [Diagnostics.Process]::GetProcessById($script:proc.Id).Handle
            $gdi = [AfterGlowSoak.Win]::GetGuiResources($h, 0); $user = [AfterGlowSoak.Win]::GetGuiResources($h, 1)
        } catch { }
        $load = Get-GpuLoad $ids
        $now = Get-Date
        $cpu = 0
        if ($prev) {
            $same = $prev.tree | Where-Object { $ids -contains $_.Id }
            $cpu = (($tree | Measure-Object Cpu -Sum).Sum - ($same | Measure-Object Cpu -Sum).Sum) / ($now - $prev.at).TotalSeconds * 100
        }
        $walls = [AfterGlowSoak.Win]::Count([uint32]$script:proc.Id, "AfterGlowWall")
        $edges = [AfterGlowSoak.Win]::Count([uint32]$script:proc.Id, "AfterGlowEdge")

        # ---- a black desktop ----
        $settled = -not $pending -and -not $resumeAt
        $shouldDraw = $settled -and -not $state.paused -and -not $state.asleep -and -not $state.off
        if ($shouldDraw -and $walls -lt $monitors) { $missing++ } else { $missing = 0 }
        if ($missing -eq 2) { $counts.black++; Add-Event "black" "$walls of $monitors walls showing on $($state.wall), not paused or asleep" $false }
        if ($shouldDraw -and $prev -and $cpu -lt 0.05 -and $load -lt 0.1) { $quietRows++ } else { $quietRows = 0 }
        if ($quietRows -eq 3) { $counts.black++; Add-Event "black" "$($state.wall) stopped drawing: $([math]::Round($cpu, 2))% of a core, no graphics load for 3 rows" $false }

        $row = [pscustomobject][ordered]@{
            min = [math]::Round(($now - $script:t0).TotalMinutes, 2); wallpaper = $state.wall; hidden = $state.hidden
            state = if ($state.asleep) { "asleep" } elseif ($state.paused) { "paused" } elseif ($state.off) { "not drawn" } else { "drawing" }
            private_mb = [math]::Round(($tree | Measure-Object MB -Sum).Sum, 1); ram_mb = [math]::Round(($tree | Measure-Object RamMB -Sum).Sum, 1)
            gpu_mem_mb = [math]::Round((Get-GpuMemory $ids), 1); cpu_core = [math]::Round($cpu, 2); gpu_load = [math]::Round($load, 1)
            handles = ($tree | Measure-Object Handles -Sum).Sum; threads = ($tree | Measure-Object Threads -Sum).Sum; gdi = $gdi; user = $user
            processes = $tree.Count; walls = $walls; edges = $edges; endpoint_ms = $ms; pid = $script:proc.Id
        }
        [void]$rows.Add($row)
        $prev = @{ tree = $tree; at = $now }
        if ($rows.Count % 30 -eq 1) {
            Write-Host ("        {0,6} min  {1} MB private, {2}% of a core, {3} handles, {4} GDI, {5} USER, {6} MB graphics" -f $row.min, $row.private_mb, $row.cpu_core, $row.handles, $row.gdi, $row.user, $row.gpu_mem_mb)
            $rows | Export-Csv -NoTypeInformation -Encoding UTF8 $Out
        }
        $left = $Every - ((Get-Date) - $tick).TotalSeconds
        if ($left -gt 0) { Start-Sleep -Milliseconds ([int]($left * 1000)) }
    }
} finally {
    if ($script:proc -and -not $script:proc.HasExited) { Stop-Process -Id $script:proc.Id -Force }
    Start-Sleep -Seconds 1
    Restore-Desktop
    if ($null -ne $savedSettings) { [System.IO.File]::WriteAllText($settings, $savedSettings, (New-Object System.Text.UTF8Encoding $false)) }
    Remove-Item Env:AFTERGLOW_PORT, Env:AFTERGLOW_AWAY_SECS, Env:AFTERGLOW_UNLOAD_SECS -ErrorAction SilentlyContinue
    $rows | Export-Csv -NoTypeInformation -Encoding UTF8 $Out
}

# ---- the summary ----

# rise per hour by least squares, over rows after the warm-up
function Get-Slope($xs, $ys) {
    $n = $xs.Count
    if ($n -lt 3) { return 0 }
    $mx = ($xs | Measure-Object -Average).Average; $my = ($ys | Measure-Object -Average).Average
    $num = 0; $den = 0
    for ($i = 0; $i -lt $n; $i++) { $num += ($xs[$i] - $mx) * ($ys[$i] - $my); $den += ($xs[$i] - $mx) * ($xs[$i] - $mx) }
    if ($den -eq 0) { 0 } else { $num / $den * 60 }
}
$ran = [math]::Round(((Get-Date) - $script:t0).TotalMinutes, 1)
$warm = [math]::Min(10, $ran / 6)
# one process lifetime only (a crash starts the counts over): the last copy's rows
$lastPid = if ($rows.Count) { $rows[-1].pid } else { 0 }
# asleep rows left out: the walls closed (memory falls to ~15 MB) are no baseline
$steady = @($rows | Where-Object { $_.min -ge $warm -and $_.pid -eq $lastPid -and $_.state -ne "asleep" })
$drawing = @($rows | Where-Object { $_.state -eq "drawing" -and $_.min -ge $warm })
$logLines = (Get-LogCount) - $logStart
$said = New-Object System.Collections.ArrayList
function Say($text) { [void]$said.Add($text) }
Say ("Soak {0}: {1} min on {2}, {3} monitor(s), renderer {4}, {5}" -f $stamp, $ran, $env:COMPUTERNAME, $monitors, $Renderer, (Split-Path $Exe -Leaf))
Say ("schedule: {0} wallpaper switches, {1} signals ({2} refused), {3} pause/resume, {4} covers (sleep/wake)" -f $counts.switches, $counts.signals, $counts.signals_refused, $counts.pauses, $counts.covers)
$failedSteps = @($events | Where-Object { -not $_.ok -and $_.kind -in "switch", "pause", "resume", "cover" })
Say ("steps checked from the log: {0} of {1} as expected" -f (@($events | Where-Object { $_.kind -in "switch", "pause", "resume", "cover" }).Count - $failedSteps.Count), @($events | Where-Object { $_.kind -in "switch", "pause", "resume", "cover" }).Count)
Say ("crashes {0}, freezes {1} (endpoint unanswered {2} times), black desktops {3}, trouble in the log {4}" -f $counts.crashes, $counts.freezes, $counts.unanswered, $counts.black, @($events | Where-Object kind -eq "trouble").Count)
Say ("log: {0} lines written ({1} per hour)" -f $logLines, [math]::Round($logLines / [math]::Max($ran, 1) * 60))
$behind = @($rows | Where-Object { $_.state -eq "drawing" -and [int]$_.hidden -gt 0 }).Count
if ($behind) { Say ("{0} of {1} rows drew with a monitor paused behind a window (not the run's own): those monitors weren't tested then" -f $behind, $rows.Count) }
$growth = @()
if ($steady.Count -ge 3) {
    $xs = @($steady | ForEach-Object { [double]$_.min })
    Say ""
    # under 20 min a line through the rows says little: shown, not judged
    $judge = ($xs[-1] - $xs[0]) -ge 20
    Say ("after the {0}-min warm-up ({1} rows, asleep ones left out){2}:" -f [math]::Round($warm, 1), $steady.Count, $(if ($judge) { "" } else { "; too short to judge growth" }))
    Say ("{0,-12} {1,9} {2,9} {3,9} {4,9} {5,11}" -f "", "start", "end", "min", "max", "per hour")
    foreach ($k in "private_mb", "ram_mb", "gpu_mem_mb", "handles", "threads", "gdi", "user") {
        $ys = @($steady | ForEach-Object { [double]$_.$k })
        $m = $ys | Measure-Object -Minimum -Maximum
        $slope = Get-Slope $xs $ys
        $limit = switch ($k) { "handles" { $HandlesPerHour } "threads" { 10 } { $_ -in "gdi", "user" } { $GuiPerHour } default { $MemPerHour } }
        # a straight line through a short run that rose and fell again isn't growth: the end must be up too
        $grew = $judge -and $slope -gt $limit -and ($ys[-1] - $ys[0]) -gt $limit * ($xs[-1] - $xs[0]) / 60 / 2
        if ($grew) { $growth += $k }
        Say ("{0,-12} {1,9} {2,9} {3,9} {4,9} {5,11}{6}" -f $k, $ys[0], $ys[-1], $m.Minimum, $m.Maximum, ("{0:+0.0;-0.0;0}" -f $slope), $(if ($grew) { "  GROWING" } else { "" }))
    }
    $c = @($drawing | ForEach-Object { [double]$_.cpu_core }) | Measure-Object -Average -Maximum
    $g = @($drawing | ForEach-Object { [double]$_.gpu_load }) | Measure-Object -Average -Maximum
    $e = @($rows | Where-Object { $_.endpoint_ms -ge 0 } | ForEach-Object { [double]$_.endpoint_ms }) | Measure-Object -Average -Maximum
    Say ("cpu (drawing): {0:0.0}% of a core on average, {1:0.0}% at most; graphics load {2:0.0}% average" -f $c.Average, $c.Maximum, $g.Average)
    Say ("endpoint: {0:0} ms on average, {1:0} ms at most" -f $e.Average, $e.Maximum)
    Say ""
    Say "per wallpaper while drawing (average):"
    $drawing | Group-Object wallpaper | Sort-Object Name | ForEach-Object {
        $p = ($_.Group | Measure-Object private_mb -Average).Average; $cc = ($_.Group | Measure-Object cpu_core -Average).Average
        Say ("  {0,-18} {1,6:0.0} MB private  {2,5:0.0}% of a core  ({3} rows)" -f $_.Name, $p, $cc, $_.Count)
    }
}
$bad = @($events | Where-Object { -not $_.ok })
if ($bad.Count) {
    Say ""
    Say "what went wrong:"
    $bad | ForEach-Object { Say ("  {0,6} min {1,-8} {2}" -f $_.min, $_.kind, $_.what) }
}
$pass = $counts.crashes -eq 0 -and $counts.freezes -eq 0 -and $counts.black -eq 0 -and -not @($events | Where-Object kind -eq "trouble").Count -and -not $growth.Count -and -not $failedSteps.Count
Say ""
Say $(if ($pass) { "PASS" } else { "FAIL" + $(if ($growth.Count) { " (growing: $($growth -join ', '))" } else { "" }) })
Say "rows: $Out"
$said | Set-Content -Encoding utf8 $summaryFile
$said | ForEach-Object { Write-Host $_ }
if (-not $pass) { exit 1 }
