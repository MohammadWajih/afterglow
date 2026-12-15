# App tests (WS10-6 on the 0.2.0 board): drives a test copy of AfterGlow over
# its local endpoint and checks what it did from its log. No screenshots.
#
#   powershell -File scripts\windows\app-tests.ps1 -Exe <test copy's afterglow.exe>
#   ... -Steps start,wallpapers,signals   some steps only
#   ... -Renderer cpu                     the CPU path (wallpapers without a CPU
#                                         version yet are not drawn)
#   ... -Failures                         then the forced failures (native-failures.ps1)
#
# Steps, in order:
#   start       starts, listens on its own port, draws the saved wallpaper natively
#   double      a second launch doesn't stack a second app (the first stays, the second ends)
#   wallpapers  every wallpaper by the endpoint: drawn (natively or as web), the choice saved
#   step        next and previous go to another wallpaper
#   signals     a message, waiting apps, clear, flash; bad requests are refused
#   jobs        a job starting, needing you and ending
#   pause       pause, a message held while paused and replayed on resume, toggle-pause
#   sleep       every monitor covered by a window: the walls sleep, and wake when uncovered
#   clockwake   the clock asleep, a message held, the wake: still running (a crash, 2026-12-06)
#   alive       still running, no panic in the log
# The copy is ended with Stop-Process at the end (Quit from the tray is on the
# manual checklist) and Windows' own desktop picture put back.
#
# The test copy must be a release build with an identifier of its own, so it
# keeps its own settings and never hands over to another AfterGlow. Pick one no
# other running copy uses (other sessions run test copies too) and pass it:
#   bun run tauri build --no-bundle --config '{"identifier":"com.wajenaqv.afterglow.mytest"}'
#   ... app-tests.ps1 -Exe <that afterglow.exe> -Identifier com.wajenaqv.afterglow.mytest
# A copy that hands over to a running one with the same identifier ends at
# once: the script stops then and says so.
# Its settings are set for the run (pause rules off, jobs on) and put back.
#
# The log is %APPDATA%\<identifier>\afterglow.log (each copy its own). Started from the Claude app, APPDATA
# is its package copy of Roaming, so your own AfterGlow writes elsewhere; the
# script reads only the lines written after it starts the copy.
#
# The sleep step puts a black window over every monitor for about 15 s.

param(
    [Parameter(Mandatory = $true)][string]$Exe,
    [string]$Identifier = "com.wajenaqv.afterglow.apptest",
    [int]$Port = 47834,
    [string[]]$Steps = @("start", "double", "wallpapers", "step", "signals", "jobs", "pause", "sleep", "clockwake", "alive"),
    [ValidateSet("auto", "gpu", "cpu")][string]$Renderer = "auto",
    [string[]]$Wallpapers = @(),
    [int]$Timeout = 20,
    [switch]$Failures
)

$ErrorActionPreference = "Stop"
# lists given as one word with commas (powershell -File passes them that way)
$Steps = @($Steps -split ","); $Wallpapers = @($Wallpapers -split "," | Where-Object { $_ })
$Exe = (Resolve-Path $Exe).Path
$base = "http://127.0.0.1:$Port"
$log = Join-Path $env:APPDATA "$Identifier\afterglow.log"   # each identifier logs in its own folder (logfile.rs)
# the wallpaper the copy starts on and comes back to: one with a native
# version on the path tested (every wallpaper has one since WS1)
$homeWall = if ($Renderer -eq "cpu") { "radar" } else { "jellyfish" }
$all = @("jellyfish", "big-jellyfish", "blackcat", "clock", "shimmer", "pond", "undersea", "silk", "drape", "marble", "satin", "planet", "worldmap", "ink", "currents", "magnet", "paws", "sakura",
    "constellation", "silicon", "silicon-processor", "silicon-dark", "circuit", "attractor", "impossible", "radar", "dashboard", "cloudsea", "startrails", "blackhole")
if (-not $Wallpapers.Count) { $Wallpapers = $all }

# ---- the log ----

$script:from = 0
function Get-LogCount { if (Test-Path $log) { @(Get-Content $log).Count } else { 0 } }
# The lines written since the copy started (the log moves to afterglow.old.log
# only when a copy starts, so a shorter log means it started over)
function Get-NewLines {
    if (-not (Test-Path $log)) { return @() }
    $lines = @(Get-Content $log)
    if ($lines.Count -lt $script:from) { $script:from = 0 }
    if ($lines.Count -le $script:from) { return @() }
    $lines[$script:from..($lines.Count - 1)]
}
# Wait for the patterns to show, in order, in the lines written after $since
# (a line count); returns the lines that matched (fewer if it timed out)
function Wait-Log([string[]]$patterns, [int]$since, [int]$seconds = $Timeout) {
    $start = Get-Date
    do {
        $lines = @(Get-NewLines)
        $skip = [math]::Max(0, $since - $script:from)
        $found = @()
        foreach ($line in ($lines | Select-Object -Skip $skip)) {
            if ($found.Count -lt $patterns.Count -and $line -match $patterns[$found.Count]) { $found += $line }
        }
        if ($found.Count -eq $patterns.Count) { return $found }
        Start-Sleep -Milliseconds 300
    } while (((Get-Date) - $start).TotalSeconds -lt $seconds)
    $found
}
# Where the log is now, as a count Wait-Log takes
function Get-Mark { $script:from + @(Get-NewLines).Count }

# ---- the endpoint ----

function Send-Post([string]$path, $body) {
    $json = if ($body -is [string]) { $body } else { $body | ConvertTo-Json -Compress }
    try {
        $r = Invoke-WebRequest -UseBasicParsing -Method Post -Uri "$base$path" -Body $json -ContentType "application/json" -TimeoutSec 5
        [pscustomobject]@{ status = [int]$r.StatusCode; body = $r.Content }
    } catch [System.Net.WebException] {
        $resp = $_.Exception.Response
        if (-not $resp) { return [pscustomobject]@{ status = 0; body = $_.Exception.Message } }
        $text = (New-Object System.IO.StreamReader $resp.GetResponseStream()).ReadToEnd()
        [pscustomobject]@{ status = [int]$resp.StatusCode; body = $text }
    }
}
function Send-Command($what, $id = $null) {
    $body = @{ do = $what }
    if ($id) { $body.id = $id }
    Send-Post "/command" $body
}

# ---- results ----

$results = New-Object System.Collections.ArrayList
function Add-Result([string]$step, [string]$check, [bool]$ok, [string]$detail = "") {
    [void]$results.Add([pscustomobject]@{ step = $step; check = $check; ok = $ok; detail = $detail })
    $mark = if ($ok) { "ok  " } else { "FAIL" }
    Write-Host ("{0} {1,-10} {2} {3}" -f $mark, $step, $check, $detail)
}

# ---- the desktop ----

Add-Type -Namespace AfterGlowAppTest -Name Desk -MemberDefinition @'
[DllImport("user32.dll", CharSet = CharSet.Unicode)]
public static extern bool SystemParametersInfo(uint action, uint param, System.Text.StringBuilder value, uint flags);
'@
# Put Windows' own wallpaper back over the layer the ended copy drew in
function Restore-Desktop {
    $path = New-Object System.Text.StringBuilder 520
    [void][AfterGlowAppTest.Desk]::SystemParametersInfo(0x73, 520, $path, 0)   # SPI_GETDESKWALLPAPER
    [void][AfterGlowAppTest.Desk]::SystemParametersInfo(0x14, 0, $path, 3)     # SPI_SETDESKWALLPAPER, update + broadcast
}

# A black window over every monitor for $seconds, in a process of its own
# (AfterGlow counts a monitor covered when windows hide 95% of it)
function Start-Cover([int]$seconds) {
    $code = @"
Add-Type -AssemblyName System.Windows.Forms
`$forms = foreach (`$s in [System.Windows.Forms.Screen]::AllScreens) {
    `$f = New-Object System.Windows.Forms.Form
    `$f.FormBorderStyle = 'None'; `$f.StartPosition = 'Manual'; `$f.BackColor = 'Black'
    `$f.Bounds = `$s.Bounds; `$f.ShowInTaskbar = `$false; `$f.Text = 'AfterGlow app test cover'
    `$f.Show(); `$f
}
`$end = (Get-Date).AddSeconds($seconds)
while ((Get-Date) -lt `$end) { [System.Windows.Forms.Application]::DoEvents(); Start-Sleep -Milliseconds 50 }
`$forms | ForEach-Object { `$_.Close() }
"@
    $encoded = [Convert]::ToBase64String([Text.Encoding]::Unicode.GetBytes($code))
    Start-Process powershell -ArgumentList "-NoProfile", "-EncodedCommand", $encoded -WindowStyle Hidden -PassThru
}

# ---- the copy's settings for the run ----

$settingsDir = Join-Path $env:APPDATA $Identifier
$settings = Join-Path $settingsDir "settings.json"
$savedSettings = if (Test-Path $settings) { Get-Content $settings -Raw } else { $null }
function Set-RunSettings([bool]$covered) {
    $json = if ($savedSettings) { $savedSettings | ConvertFrom-Json } else { [pscustomobject]@{} }
    $set = [ordered]@{
        wallpaper = $homeWall; renderer = $Renderer; pause_fullscreen = $false; pause_on_battery = $false; pause_covered = $covered
        oled = $false; quiet_dnd = $false; setup_done = $true; apps_setup_done = $true; check_updates = $false
        jobs = [pscustomobject]@{ on = $true; awake = $false; after = 5 }
    }
    foreach ($k in $set.Keys) { $json | Add-Member -NotePropertyName $k -NotePropertyValue $set[$k] -Force }
    [void](New-Item -ItemType Directory -Force $settingsDir)
    # no byte-order mark: the file as the app writes it
    [System.IO.File]::WriteAllText($settings, ($json | ConvertTo-Json -Depth 20), (New-Object System.Text.UTF8Encoding $false))
}

# ---- starting and ending the copy ----

$script:proc = $null
function Start-Copy([bool]$covered = $false) {
    Set-RunSettings $covered
    $script:from = Get-LogCount
    $env:AFTERGLOW_PORT = "$Port"
    # the owner is away while this runs: no input for minutes must not count
    # as away, or messages are held for later
    $env:AFTERGLOW_AWAY_SECS = "1000000"
    $env:AFTERGLOW_UNLOAD_SECS = "3"
    Remove-Item Env:AFTERGLOW_FAIL -ErrorAction SilentlyContinue
    $script:proc = Start-Process -FilePath $Exe -PassThru
    $script:proc
}
function Stop-Copy {
    if ($script:proc -and -not $script:proc.HasExited) { Stop-Process -Id $script:proc.Id -Force }
    Start-Sleep -Seconds 1
    Restore-Desktop
}

# Something else on the port (your own AfterGlow on the default port is fine)
try {
    [void](Invoke-WebRequest -UseBasicParsing -Uri "$base/" -TimeoutSec 2)
    throw "something already answers on port ${Port}: end it or pass -Port"
} catch [System.Net.WebException] { }

try {
    # ---- start ----
    [void](Start-Copy)
    # a launch of an identifier already running hands over to that copy and ends
    if ($script:proc.WaitForExit(4000)) {
        throw "the copy ended at once: an AfterGlow with the identifier it was built with is already running (it handed over to it). Build a copy with an identifier of your own and pass it with -Identifier"
    }
    $found = Wait-Log @("--- started", "listening for signals on http://127.0.0.1:${Port}/") 0 30
    Add-Result "start" "starts and listens on port $Port" ($found.Count -eq 2) ($found | Select-Object -Last 1)
    if ($found.Count -lt 2) { throw "the copy didn't start; the rest can't run" }
    $drawn = Wait-Log @("--- started", "$homeWall drawn natively on", "native wall drawing on") 0 10
    Add-Result "start" "draws its wallpaper natively" ($drawn.Count -eq 3) ($drawn | Select-Object -Last 1)
    $hello = Invoke-WebRequest -UseBasicParsing -Uri "$base/" -TimeoutSec 5
    Add-Result "start" "GET / says how to use it" ($hello.StatusCode -eq 200 -and $hello.Content -match '"commands"')

    if ($Steps -contains "double") {
        $second = Start-Process -FilePath $Exe -PassThru
        $ended = $second.WaitForExit(15000)
        Add-Result "double" "a second launch ends by itself" $ended
        if (-not $ended) { Stop-Process -Id $second.Id -Force }
        Add-Result "double" "the first keeps running" (-not $script:proc.HasExited)
    }

    if ($Steps -contains "wallpapers") {
        # Each switch shows in the log: "native wall switched to <id>", or
        # "<id> drawn natively" / "<id> not drawn (why)" when the walls are built
        # again. One that fails shows too: the walls stop, a panic, or not drawn.
        # So: the switch is logged, then 3 s with no trouble, and still running.
        $trouble = "PANIC|native wall stopped|couldn't start|not drawn|drawn natively on"
        foreach ($w in $Wallpapers) {
            $mark = Get-Mark
            $r = Send-Command "wallpaper" $w
            $took = Wait-Log @("command wallpaper") $mark 5
            Start-Sleep -Seconds 3
            $lines = @(Get-NewLines | Select-Object -Skip ([math]::Max(0, $mark - $script:from)))
            # On the CPU path a wallpaper without a CPU version yet is not drawn
            # on purpose, and the next one rebuilds the walls ("drawn natively
            # on"): both expected there, and reported
            $expected = if ($Renderer -eq "cpu") { "has no CPU version|drawn natively on" } else { "^$" }
            $bad = @($lines | Where-Object { $_ -match $trouble -and $_ -notmatch $expected })
            $shown = @($lines | Where-Object { $_ -match "native wall switched (from \S+ )?to $([regex]::Escape($w))(:|$)|afterglow: $([regex]::Escape($w)) (not )?drawn " })
            $fell = @($lines | Where-Object { $_ -match $expected -and $_ -match "not drawn" })
            $how = if ($bad.Count) { ($bad[0] -replace "^\S+ \S+ afterglow: ", "") } elseif (-not $took.Count) { "the command wasn't logged" } elseif (-not $shown.Count) { "no switch in the log" } elseif ($fell.Count) { "not drawn: no CPU version yet" } else { "switched, no trouble in 3 s" }
            Add-Result "wallpapers" $w ($r.status -eq 200 -and $took.Count -eq 1 -and $shown.Count -and -not $bad.Count -and -not $script:proc.HasExited) $how
        }
        $saved = (Get-Content $settings -Raw | ConvertFrom-Json).wallpaper
        $last = $Wallpapers[-1]
        Add-Result "wallpapers" "the last one is saved" ($saved -eq $last) "settings: $saved"
        $r = Send-Command "wallpaper" "no-such-wallpaper"
        Add-Result "wallpapers" "an unknown one is refused" ($r.status -eq 400) $r.body
        # back home for the steps after
        [void](Send-Command "wallpaper" $homeWall)
        Start-Sleep -Seconds 2
    }

    if ($Steps -contains "step") {
        # the saved choice moves along the list, and back
        Start-Sleep -Milliseconds 500
        foreach ($way in "next", "previous") {
            $r = Send-Command $way
            Start-Sleep -Milliseconds 500
            $which = (Get-Content $settings -Raw | ConvertFrom-Json).wallpaper
            $want = if ($way -eq "next") { $which -ne $homeWall } else { $which -eq $homeWall }
            Add-Result "step" $way ($r.status -eq 200 -and $want) "now $which"
        }
    }

    if ($Steps -contains "signals") {
        $cases = @(
            @{ name = "a message"; body = @{ source = "whatsapp"; kind = "new"; colour = "#25d366"; afterglow = 4 }; log = "signal -> Pulse .*whatsapp" },
            @{ name = "waiting apps"; body = @{ source = "gmail"; kind = "unread"; count = 3 }; log = "signal -> Count { n: 3 }" },
            @{ name = "cleared"; body = @{ source = "gmail"; kind = "clear" }; log = "signal -> Count { n: 0 }" },
            @{ name = "a flash"; body = @{ source = "test"; kind = "flash" }; log = "signal -> Flash" }
        )
        foreach ($c in $cases) {
            $mark = Get-Mark
            $r = Send-Post "/signal" $c.body
            $line = Wait-Log @($c.log) $mark 5
            Add-Result "signals" $c.name ($r.status -eq 200 -and $line.Count -eq 1) ($line | Select-Object -First 1)
        }
        $bad = @(
            @{ name = "not JSON"; body = "{nope" },
            @{ name = "a bad source"; body = @{ source = "no spaces allowed"; kind = "new" } },
            @{ name = "a bad colour"; body = @{ source = "x"; kind = "new"; colour = "green" } }
        )
        foreach ($c in $bad) {
            $r = Send-Post "/signal" $c.body
            Add-Result "signals" "refuses $($c.name)" ($r.status -eq 400) $r.body
        }
        # a web page can't send signals
        try {
            $r = Invoke-WebRequest -UseBasicParsing -Method Post -Uri "$base/signal" -Headers @{ Origin = "https://example.com" } -Body '{"source":"x","kind":"flash"}' -ContentType "application/json"
            $status = [int]$r.StatusCode
        } catch [System.Net.WebException] { $status = [int]$_.Exception.Response.StatusCode }
        Add-Result "signals" "refuses a web page" ($status -eq 403) "status $status"
    }

    if ($Steps -contains "jobs") {
        $mark = Get-Mark
        $a = Send-Post "/job" @{ id = "apptest-1"; name = "app test"; state = "start" }
        $b = Send-Post "/job" @{ id = "apptest-1"; state = "done" }
        $line = Wait-Log @("job ") $mark 5
        Add-Result "jobs" "start and done" ($a.status -eq 200 -and $b.status -eq 200 -and $line.Count -eq 1) ($line | Select-Object -First 1)
        # needs you: glows after a grace of 4 s (jobs.rs GRACE)
        $mark = Get-Mark
        [void](Send-Post "/job" @{ id = "apptest-2"; name = "app test"; state = "start" })
        $n = Send-Post "/job" @{ id = "apptest-2"; state = "needs" }
        $line = Wait-Log @("job Needs", "a job -> pulse") $mark 12
        Add-Result "jobs" "needing you glows after 4 s" ($n.status -eq 200 -and $line.Count -eq 2) ($line | Select-Object -Last 1)
        [void](Send-Post "/job" @{ id = "apptest-2"; state = "end" })
        $r = Send-Post "/job" @{ id = "apptest-3"; state = "sideways" }
        Add-Result "jobs" "refuses an unknown state" ($r.status -eq 400) $r.body
    }

    if ($Steps -contains "pause") {
        $mark = Get-Mark
        $r = Send-Command "pause"
        $line = Wait-Log @("paused per monitor: \[true") $mark 5
        Add-Result "pause" "pause" ($r.status -eq 200 -and $line.Count -eq 1) ($line | Select-Object -Last 1)
        $mark = Get-Mark
        [void](Send-Post "/signal" @{ source = "whatsapp"; kind = "new" })
        $held = Wait-Log @("signal -> Pulse .*(held|missed)") $mark 5
        # Seen 2026-12-06: after the walls are built again under a new label (a
        # switch between drawn and not drawn, a wake from sleep), host.last_paused
        # keeps the old label's "running" flags, so signals::watching() thinks
        # a monitor shows and nothing is held (the CPU run, which switches to
        # wallpapers it can't draw and back, shows it)
        $why = if ($held.Count) { $held[0] } else { "not held: stale wall labels in host.last_paused after a rebuild?" }
        Add-Result "pause" "a message while paused is held" ($held.Count -eq 1) $why
        $mark = Get-Mark
        $r = Send-Command "resume"
        $line = Wait-Log @("paused per monitor: \[false") $mark 5
        Add-Result "pause" "resume" ($r.status -eq 200 -and $line.Count -eq 1) ($line | Select-Object -Last 1)
        $replay = Wait-Log @("you're back: replaying 1 missed") $mark 8
        Add-Result "pause" "the held message is replayed" ($replay.Count -eq 1) ($replay | Select-Object -First 1)
        $mark = Get-Mark
        [void](Send-Command "toggle-pause")
        [void](Send-Command "toggle-pause")
        $line = Wait-Log @("paused per monitor: \[true", "paused per monitor: \[false") $mark 5
        Add-Result "pause" "toggle-pause twice" ($line.Count -eq 2)
    }

    if ($Steps -contains "sleep") {
        # again, with the covered rule on and walls sleeping after 3 s covered
        Stop-Copy
        [void](Start-Copy $true)
        $found = Wait-Log @("$homeWall drawn") 0 30
        if ($found.Count -and -not (Wait-Log @("paused per monitor: \[true") (Get-Mark) 3).Count) {
            $mark = Get-Mark
            $cover = Start-Cover 12
            $asleep = Wait-Log @("asleep: covered for 3 s") $mark 15
            Add-Result "sleep" "covered: the walls sleep" ($asleep.Count -eq 1) ($asleep | Select-Object -First 1)
            $cover.WaitForExit(20000) | Out-Null
            $awake = Wait-Log @("awake as", "drawn natively") $mark 15
            Add-Result "sleep" "uncovered: they wake and draw" ($awake.Count -eq 2) ($awake | Select-Object -Last 1)
        } else {
            Add-Result "sleep" "covered: the walls sleep" $false "skipped: the desktop was already covered by other windows when it started"
        }
    }

    if ($Steps -contains "clockwake") {
        # 2026-12-06: the clock, a message held while the walls slept, then the
        # wake: the app died ~4 s after the replay (an access violation making
        # the clock's scene: a WinRT factory cached on an ended walls thread)
        if (-not ($Steps -contains "sleep")) { Stop-Copy; [void](Start-Copy $true); [void](Wait-Log @("drawn") 0 30) }
        [void](Send-Command "wallpaper" "clock")
        Start-Sleep -Seconds 3
        $mark = Get-Mark
        $cover = Start-Cover 15
        $asleep = Wait-Log @("asleep: covered for 3 s") $mark 10
        [void](Send-Post "/signal" @{ source = "whatsapp"; kind = "flash" })
        $cover.WaitForExit(25000) | Out-Null
        $back = Wait-Log @("awake as", "clock drawn natively", "you're back: replaying") $mark 15
        Start-Sleep -Seconds 10
        $how = if (-not $asleep.Count) { "the walls didn't sleep under the cover" } elseif ($script:proc.HasExited) { "ended with $($script:proc.ExitCode)" } else { $back | Select-Object -Last 1 }
        Add-Result "clockwake" "the clock wakes with a held message and keeps running" ($asleep.Count -eq 1 -and $back.Count -eq 3 -and -not $script:proc.HasExited) $how
    }

    if ($Steps -contains "alive") {
        Add-Result "alive" "still running" (-not $script:proc.HasExited)
        $panics = @(Get-NewLines | Where-Object { $_ -match "PANIC" })
        Add-Result "alive" "no panic in the log" ($panics.Count -eq 0) ($panics | Select-Object -First 1)
    }
} finally {
    Stop-Copy
    if ($null -ne $savedSettings) { [System.IO.File]::WriteAllText($settings, $savedSettings, (New-Object System.Text.UTF8Encoding $false)) }
    Remove-Item Env:AFTERGLOW_PORT, Env:AFTERGLOW_AWAY_SECS, Env:AFTERGLOW_UNLOAD_SECS -ErrorAction SilentlyContinue
}

$failed = @($results | Where-Object { -not $_.ok })
"{0} of {1} checks passed" -f ($results.Count - $failed.Count), $results.Count
if ($Failures) {
    # the forced failures (WS2-4), on the same copy
    & (Join-Path $PSScriptRoot "native-failures.ps1") -Exe $Exe -Identifier $Identifier -Port $Port -Wallpaper jellyfish
    if ($LASTEXITCODE -ne 0) { exit 1 }
}
if ($failed.Count) {
    "failed:"
    $failed | Format-Table -AutoSize step, check, detail
    exit 1
}
