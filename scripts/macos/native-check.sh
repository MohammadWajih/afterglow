#!/bin/bash
# The Mac test kit for the native walls (WS4-9, WS10-7): one command runs
# everything that needs no eyes, then writes one report.
#
#   scripts/macos/native-check.sh                 everything (about 30 minutes)
#   scripts/macos/native-check.sh --quick         no picture, reaction or number runs (about 12)
#   scripts/macos/native-check.sh --skip-build    use the test copy built last time
#   scripts/macos/native-check.sh --with-sleep    also sleep the display for 10 s and wake it
#
# Run it from Terminal on the Mac, in a checkout of the branch, with your own
# AfterGlow quit (menu bar -> Quit). Leave the Mac alone while it runs: it
# switches wallpapers, sends test messages and starts and stops a test copy
# of AfterGlow. Windows on the desktop are fine (the test copy's pause rules
# are off).
#
# What it does:
#   1. Builds a release test copy with its own identifier
#      (com.wajenaqv.afterglow.nativetest: its own settings, never hands over
#      to your AfterGlow) and its own endpoint port (AFTERGLOW_PORT).
#   2. The unit and logic tests of native/ and the app, then the live tests
#      (#[ignore]: the card, the screens, Core Text, the clock, power, media).
#   3. Unless --quick: the reaction tests and the picture tests on Metal,
#      and the test program behind the icons for 30 s (frame time, memory).
#   4. The test copy, drawn natively: start, every native wallpaper switched to
#      over the endpoint, messages, flash, a job, pause and resume, a second
#      launch; each checked in the log, with the process still up.
#   5. Unless --quick: CPU and memory on five wallpapers (Activity Monitor's
#      numbers, measured over 20 s).
#   6. Every forced failure (AFTERGLOW_FAIL) that applies to the Mac: each must
#      end in the walls drawn again or the system's own wallpaper (not drawn),
#      and the app still up.
#
# Everything goes to native/target/macos-check/<date-time>/: report.md (send
# that back), the log lines of each run, and every command's output.
#
# The system wallpaper: the app sets it black while it runs and puts yours back
# on Quit. The test copy is stopped with kill (Quit can't be sent from a
# script), so the kit saves macOS's wallpaper store first and puts it back at
# the end, even after Ctrl+C.
#
# Plain bash 3.2 (macOS's own), no Python.

set -u

ROOT=$(cd "$(dirname "$0")/../.." && pwd)
ID=com.wajenaqv.afterglow.nativetest
PORT=47834
QUICK=0
BUILD=1
SLEEP_TEST=0
for arg in "$@"; do
    case "$arg" in
        --quick) QUICK=1 ;;
        --skip-build) BUILD=0 ;;
        --with-sleep) SLEEP_TEST=1 ;;
        -h|--help) sed -n '2,40p' "$0"; exit 0 ;;
        *) echo "unknown option $arg (see --help)"; exit 2 ;;
    esac
done

if [ "$(uname)" != "Darwin" ]; then
    echo "This kit is for macOS."
    exit 2
fi

STAMP=$(date +%Y-%m-%d-%H%M%S)
OUT="$ROOT/native/target/macos-check/$STAMP"
mkdir -p "$OUT"
REPORT="$OUT/report.md"
RESULTS="$OUT/results.txt"   # one line per check: PASS|FAIL|INFO <tab> name <tab> note
: > "$RESULTS"
SUPPORT="$HOME/Library/Application Support"
LOG="$SUPPORT/$ID/afterglow.log"   # each identifier logs in its own folder (logfile.rs)
TEST_DIR="$SUPPORT/$ID"
STORE="$SUPPORT/com.apple.wallpaper/Store/Index.plist"
EXE="$ROOT/src-tauri/target/release/afterglow"
BEGAN=$(date +%s)
APP_PID=""

say() { printf '\n== %s\n' "$*"; }
record() { printf '%s\t%s\t%s\n' "$1" "$2" "${3:-}" >> "$RESULTS"; printf '   %s  %s %s\n' "$1" "$2" "${3:+($3)}"; }

# ---- safety: your AfterGlow, and the system wallpaper ----

if pgrep -f "AfterGlow.app/Contents/MacOS" > /dev/null; then
    echo "Your AfterGlow is running: quit it first (menu bar -> Quit), then run this again."
    exit 2
fi
pkill -9 -f "$EXE" 2> /dev/null

if [ -f "$STORE" ]; then
    cp "$STORE" "$OUT/wallpaper-store.plist"
fi
put_back_desktop() {
    if [ -n "$APP_PID" ]; then
        kill -9 "$APP_PID" 2> /dev/null
    fi
    pkill -9 -f "$EXE" 2> /dev/null
    if [ -f "$OUT/wallpaper-store.plist" ] && ! cmp -s "$OUT/wallpaper-store.plist" "$STORE"; then
        cp "$OUT/wallpaper-store.plist" "$STORE" && /usr/bin/killall WallpaperAgent 2> /dev/null
        echo "(your system wallpaper is back)"
    fi
    # so a later run backs up your wallpaper afresh, not an old copy
    rm -f "$TEST_DIR/wallpaper-store-backup.plist"
}
trap 'put_back_desktop; exit 130' INT TERM
trap put_back_desktop EXIT

# Run a command, keep its output in $OUT/<file>.txt, record PASS or FAIL
run_step() {
    local name="$1" file="$2"
    shift 2
    local t0=$(date +%s)
    printf '   ... %s\n' "$name"
    "$@" > "$OUT/$file.txt" 2>&1
    local code=$?
    local took=$(( $(date +%s) - t0 ))
    if [ $code -eq 0 ]; then record PASS "$name" "${took} s, $file.txt"; elif [ -n "${KNOWN:-}" ]; then record INFO "$name" "known failures, exit $code, ${took} s, $file.txt"; else record FAIL "$name" "exit $code, ${took} s, $file.txt"; fi
    return $code
}

# ---- 1. build ----

say "1. build the test copy"
cd "$ROOT" || exit 2
if [ $BUILD -eq 1 ]; then
    run_step "bun install" bun-install bun install --frozen-lockfile
    run_step "release test copy ($ID)" build bun run tauri build --no-bundle --config "{\"identifier\":\"$ID\"}"
fi
if [ ! -x "$EXE" ]; then
    record FAIL "test copy" "no $EXE"
    echo "No test copy to run: see $OUT/build.txt"
    exit 1
fi

# ---- 2. unit, logic and live tests ----

say "2. tests"
run_step "native unit tests" native-unit cargo test --manifest-path native/Cargo.toml --lib --locked
run_step "native hover tests (every wallpaper)" native-hover cargo test --manifest-path native/Cargo.toml --profile pictures --test hover
run_step "app unit tests" app-unit cargo test --manifest-path src-tauri/Cargo.toml --lib --locked
run_step "native live tests (card, screens, Core Text, clock)" native-live cargo test --manifest-path native/Cargo.toml --lib live_ -- --ignored --nocapture --test-threads 1
run_step "app live tests (power, media)" app-live cargo test --manifest-path src-tauri/Cargo.toml --lib live_ -- --ignored --nocapture --test-threads 1

if [ $QUICK -eq 0 ]; then
    # both have known failures (native/tests/reactions.rs KNOWN, the pictures' list on the board): the counts matter
    KNOWN=1 run_step "reaction tests on Metal" reactions cargo test --manifest-path native/Cargo.toml --profile pictures --test reactions -- --test-threads 1 --nocapture
    KNOWN=1 run_step "picture tests on Metal" pictures cargo run --manifest-path native/Cargo.toml --profile pictures --bin pictures -- --out "$OUT/pictures"
    record INFO "pictures: how many pass (Windows: 173 of 238)" "$(grep -E "stills pass" "$OUT/pictures.txt" | tail -1 | cut -d";" -f1)"
    run_step "test program behind the icons, 30 s" program-wallpaper cargo run --release --manifest-path native/Cargo.toml --bin afterglow-native -- --wallpaper --demo --scene jellyfish --seconds 30
fi

# ---- the test copy ----

# The test copy's settings for a run: the wallpaper, pause rules off, no first-run card
write_settings() {
    mkdir -p "$TEST_DIR"
    cat > "$TEST_DIR/settings.json" << EOF
{"wallpaper":"$1","renderer":"auto","pause_fullscreen":false,"pause_on_battery":false,"pause_covered":false,"setup_done":true,"apps_setup_done":true,"check_updates":false,"jobs":{"on":true}}
EOF
}

log_lines() { if [ -f "$LOG" ]; then wc -l < "$LOG" | tr -d ' '; else echo 0; fi; }
# The log since line $1
since() { if [ -f "$LOG" ]; then tail -n +$(( $1 + 1 )) "$LOG"; fi; }

# How many of the patterns (extended regexes, one per argument after $1)
# appear in that order in the log since line $1
in_order() {
    local from=$1
    shift
    local lines
    lines=$(since "$from")
    local at=1 n=0 pat hit
    for pat in "$@"; do
        hit=$(printf '%s\n' "$lines" | tail -n +$at | grep -n -E -m1 -- "$pat" | cut -d: -f1)
        [ -z "$hit" ] && break
        at=$(( at + hit ))
        n=$(( n + 1 ))
    done
    echo $n
}

# Wait up to $2 s for the patterns in order since line $1; the count matched
wait_for() {
    local from=$1 timeout=$2
    shift 2
    local end=$(( $(date +%s) + timeout )) n=0
    while [ "$(date +%s)" -lt $end ]; do
        n=$(in_order "$from" "$@")
        [ "$n" -eq $# ] && break
        [ -n "$APP_PID" ] && ! kill -0 "$APP_PID" 2> /dev/null && break
        sleep 0.5
    done
    echo $n
}

start_app() {   # env assignments as arguments: AFTERGLOW_FAIL=lost ...
    env AFTERGLOW_PORT=$PORT AFTERGLOW_AWAY_SECS=100000 "$@" "$EXE" > /dev/null 2>&1 &
    APP_PID=$!
}
stop_app() {
    if [ -n "$APP_PID" ]; then
        kill "$APP_PID" 2> /dev/null
        sleep 1
        kill -9 "$APP_PID" 2> /dev/null
        wait "$APP_PID" 2> /dev/null
    fi
    APP_PID=""
    sleep 1
}
alive() { [ -n "$APP_PID" ] && kill -0 "$APP_PID" 2> /dev/null; }

post() {   # path, JSON: the HTTP status
    curl -s -o /dev/null -w '%{http_code}' -X POST "http://127.0.0.1:$PORT$1" -d "$2"
}

# Seconds of CPU a process has used ("1:02.50", "1:01:02.50" or "3-01:01:02")
cpu_seconds() {
    ps -o time= -p "$1" 2> /dev/null | awk '{
        t = $1; d = 0
        if (index(t, "-")) { split(t, a, "-"); d = a[1]; t = a[2] }
        n = split(t, p, ":"); s = 0
        for (i = 1; i <= n; i++) s = s * 60 + p[i]
        printf "%.2f", s + d * 86400 }'
}
# Memory in MB as Activity Monitor shows it (footprint), else resident
memory_mb() {
    local fp
    fp=$(footprint "$1" 2> /dev/null | grep -Eo 'Footprint: [0-9.]+ [KMG]?B' | head -1)
    if [ -n "$fp" ]; then
        echo "$fp" | awk '{ v = $2; if ($3 == "KB") v /= 1024; if ($3 == "GB") v *= 1024; printf "%.0f", v }'
    else
        ps -o rss= -p "$1" 2> /dev/null | awk '{ printf "%.0f", $1 / 1024 }'
    fi
}
# CPU % and MB of the given processes added up, over $1 seconds
measure() {
    local secs=$1
    shift
    local before=0 after=0 mb=0 p
    for p in "$@"; do before=$(echo "$before + $(cpu_seconds "$p")" | bc); done
    sleep "$secs"
    for p in "$@"; do
        after=$(echo "$after + $(cpu_seconds "$p")" | bc)
        mb=$(( mb + $(memory_mb "$p") ))
    done
    echo "$(echo "scale=1; ($after - $before) * 100 / $secs" | bc) % $mb MB"
}

NATIVE_WALLS="jellyfish big-jellyfish satin marble planet shimmer pond undersea cloudsea paws radar impossible silicon silicon-processor silicon-dark circuit currents magnet sakura constellation blackhole startrails clock attractor silk drape"
MEASURED="satin jellyfish blackhole planet marble"
BAD='PANIC|native wall stopped|couldn.t start|not drawn'

# ---- 4. the test copy, drawn natively ----

say "4. the test copy, drawn natively"
write_settings jellyfish
FROM=$(log_lines)
start_app
n=$(wait_for "$FROM" 40 "started, version" "jellyfish drawn natively" "native wall drawing on")
if [ "$n" -eq 3 ]; then
    record PASS "starts and draws natively" "$(since "$FROM" | grep -Eo 'native wall drawing on .*' | tail -1)"
else
    record FAIL "starts and draws natively" "$n of 3 log lines"
fi
since "$FROM" | grep -E 'native|monitor|screen|scale' | head -20 > "$OUT/start-lines.txt"

if alive; then
    code=$(curl -s -o /dev/null -w '%{http_code}' "http://127.0.0.1:$PORT/")
    [ "$code" = 200 ] && record PASS "endpoint answers on port $PORT" || record FAIL "endpoint answers on port $PORT" "HTTP $code"

    # messages, flash, count, a job, pause and resume: the walls must take them all
    FROM2=$(log_lines)
    ok=1
    for call in \
        "/signal|{\"source\":\"kit\",\"kind\":\"new\",\"colour\":\"#ff8800\"}" \
        "/signal|{\"source\":\"kit-two\",\"kind\":\"new\",\"count\":3,\"colour\":\"#33aaff\"}" \
        "/signal|{\"source\":\"kit\",\"kind\":\"flash\"}" \
        "/job|{\"id\":\"kit-job\",\"state\":\"start\",\"name\":\"test job\"}" \
        "/job|{\"id\":\"kit-job\",\"state\":\"done\"}" \
        "/command|{\"do\":\"pause\"}" \
        "/command|{\"do\":\"resume\"}" \
        "/signal|{\"source\":\"kit\",\"kind\":\"clear\"}" \
        "/signal|{\"source\":\"kit-two\",\"kind\":\"clear\"}"; do
        code=$(post "${call%%|*}" "${call#*|}")
        if [ "$code" != 200 ]; then ok=0; record FAIL "endpoint ${call%%|*}" "HTTP $code for ${call#*|}"; fi
        sleep 1.5
    done
    sleep 2
    if [ $ok -eq 1 ] && alive && ! since "$FROM2" | grep -qE "$BAD"; then
        record PASS "messages, flash, count, job, pause, resume"
    else
        record FAIL "messages, flash, count, job, pause, resume" "see run-native.log"
    fi

    # every native wallpaper, switched to over the endpoint
    failed=""
    for w in $NATIVE_WALLS; do
        FROM2=$(log_lines)
        post /command "{\"do\":\"wallpaper\",\"id\":\"$w\"}" > /dev/null
        n=$(wait_for "$FROM2" 15 "($w drawn natively|native wall switched to $w\$)")
        sleep 4
        if [ "$n" -ne 1 ] || ! alive || since "$FROM2" | grep -qE "$BAD"; then failed="$failed $w"; fi
        alive || break
    done
    if [ -z "$failed" ]; then
        record PASS "every native wallpaper ($(echo $NATIVE_WALLS | wc -w | tr -d ' '))"
    else
        record FAIL "every native wallpaper" "failed:$failed"
    fi

    # a second launch: hands over (opens Settings) and ends; the first keeps drawing
    if alive; then
        env AFTERGLOW_PORT=$PORT "$EXE" > /dev/null 2>&1 &
        second=$!
        gone=0
        for _ in 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16; do
            if ! kill -0 $second 2> /dev/null; then gone=1; break; fi
            sleep 0.5
        done
        kill -9 $second 2> /dev/null
        if [ $gone -eq 1 ] && alive; then record PASS "second launch hands over"; else record FAIL "second launch hands over" "second still up: $((1 - gone)), first up: $(alive && echo 1 || echo 0)"; fi
    fi

    if [ $SLEEP_TEST -eq 1 ] && alive; then
        FROM2=$(log_lines)
        pmset displaysleepnow
        sleep 10
        caffeinate -u -t 2
        sleep 5
        if alive && ! since "$FROM2" | grep -qE "$BAD"; then record PASS "display sleep and wake"; else record FAIL "display sleep and wake" "see run-native.log"; fi
    fi
fi
alive || record FAIL "test copy still up after the native run"
since "$FROM" > "$OUT/run-native.log"
grep -c 'PANIC' "$OUT/run-native.log" > /dev/null && record INFO "panics in the native run" "$(grep -c PANIC "$OUT/run-native.log")"
stop_app

# ---- 5. numbers ----

numbers_for() {   # native (the only path since WS8-1)
    local kind=$1 w
    for w in $MEASURED; do
        write_settings "$w"
        local from
        from=$(log_lines)
        start_app
        wait_for "$from" 30 "$w drawn" > /dev/null
        sleep 10
        local pids="$APP_PID"
        # shellcheck disable=SC2086
        local m
        m=$(measure 20 $pids)
        if since "$from" | grep -qE 'native wall shown per monitor: \[[^]]*false|shown: false '; then
            m="$m, NOT VALID: hidden under a fullscreen app"
        fi
        record INFO "numbers $kind $w" "$m"
        printf '| %s | %s | %s |\n' "$w" "$kind" "$m" >> "$OUT/numbers.md"
        stop_app
    done
}
if [ $QUICK -eq 0 ]; then
    say "5. CPU and memory (20 s each, after 10 s)"
    printf '| wallpaper | drawn | CPU, memory |\n|---|---|---|\n' > "$OUT/numbers.md"
    numbers_for native
fi

# ---- 6. forced failures ----

say "6. forced failures"
STARTING_1="native wall stopped \(.*while starting\)|native wall couldn.t start"
STARTING_2="not drawn \(drawing off"
for fail_case in adapter software-only device window surface panic-start panic lost; do
    write_settings jellyfish
    from=$(log_lines)
    start_app AFTERGLOW_FAIL=$fail_case
    case $fail_case in
        panic-start) set -- "PANIC in thread afterglow walls" "$STARTING_1" "$STARTING_2" ;;
        panic) set -- "native wall drawing on" "PANIC in thread afterglow walls" "drawing it again" "3 times in a minute" "$STARTING_2" ;;
        lost) set -- "native wall drawing on" "drawing it again" "drawing it again" "3 times in a minute" "$STARTING_2" ;;
        *) set -- "$STARTING_1" "$STARTING_2" ;;
    esac
    t0=$(date +%s)
    n=$(wait_for "$from" 45 "$@")
    sleep 2
    took=$(( $(date +%s) - t0 ))
    if [ "$n" -eq $# ] && alive; then
        record PASS "AFTERGLOW_FAIL=$fail_case" "${took} s"
    else
        record FAIL "AFTERGLOW_FAIL=$fail_case" "$n of $# log lines, up: $(alive && echo yes || echo no), ${took} s"
    fi
    since "$from" > "$OUT/fail-$fail_case.log"
    stop_app
done

# ---- the report ----

put_back_desktop
trap - EXIT
pass=$(grep -c '^PASS' "$RESULTS")
fail=$(grep -c '^FAIL' "$RESULTS")
mins=$(( ($(date +%s) - BEGAN + 59) / 60 ))
{
    echo "# Native walls on the Mac: kit report, $STAMP"
    echo
    echo "**$pass passed, $fail failed**, $mins min. Branch $(git -C "$ROOT" rev-parse --abbrev-ref HEAD) at $(git -C "$ROOT" rev-parse --short HEAD)."
    echo
    echo "## This Mac"
    echo '```'
    sw_vers
    sysctl -n machdep.cpu.brand_string hw.model
    pmset -g batt | tail -n +2
    system_profiler SPDisplaysDataType 2> /dev/null | grep -E 'Chipset|Metal|Resolution|Retina|Main Display|Connection|Display Type|UI Looks' | sed 's/^ *//'
    echo '```'
    echo
    echo "## Checks"
    echo
    echo "| | check | note |"
    echo "|---|---|---|"
    awk -F'\t' '{ printf "| %s | %s | %s |\n", $1, $2, $3 }' "$RESULTS"
    if [ -f "$OUT/numbers.md" ]; then
        echo
        echo "## Numbers (Activity Monitor's memory)"
        echo
        cat "$OUT/numbers.md"
    fi
    echo
    echo "## What the native run logged at start"
    echo '```'
    cat "$OUT/start-lines.txt"
    echo '```'
    for f in native-live app-live program-wallpaper; do
        if [ -f "$OUT/$f.txt" ]; then
            echo
            echo "## $f"
            echo '```'
            grep -vE '^\s*(Compiling|Finished|Running|Downloaded|Downloading|Blocking|Updating|Locking)' "$OUT/$f.txt" | tail -60
            echo '```'
        fi
    done
    if [ -f "$OUT/pictures.txt" ]; then
        echo
        echo "## Picture tests: the failures"
        echo '```'
        grep -E 'FAIL|stills pass' "$OUT/pictures.txt"
        echo '```'
    fi
    if [ -f "$OUT/reactions.txt" ]; then
        echo
        echo "## Reaction tests"
        echo '```'
        grep -E 'FAIL|failed|known|test result' "$OUT/reactions.txt" | tail -40
        echo '```'
    fi
    if [ "$fail" -gt 0 ]; then
        echo
        echo "## Log of each failed run"
        for f in "$OUT"/fail-*.log; do
            c=${f##*/fail-}; c=${c%.log}
            if grep -q "^FAIL	AFTERGLOW_FAIL=$c	" "$RESULTS"; then
                echo
                echo "### $c"
                echo '```'
                grep -vE '^\s+[0-9]+: |^\s+at ' "$f" | tail -30
                echo '```'
            fi
        done
    fi
    echo
    echo "Everything else (output of each step, the log of each run): $OUT"
} > "$REPORT"

echo
echo "$pass passed, $fail failed, $mins min."
echo "Report: $REPORT"
echo "Next: look at it on the desktop (behind the icons, every Space, hover, Quit)."
[ "$fail" -eq 0 ]
