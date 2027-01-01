#!/usr/bin/env bash
# Read-only check of the current user's running Playtime Tray.
set -euo pipefail

mapfile -t pids < <(pgrep -u "$UID" -x playtime-tray)
if (( ${#pids[@]} != 1 )); then
    echo "Expected one Playtime Tray process, found ${#pids[@]}. Run this from your desktop session." >&2
    exit 1
fi
proc="/proc/${pids[0]}"
exe=$(readlink "$proc/exe")
printf 'Running %s (PID %s)\n' "$exe" "${pids[0]}"
if [[ "$proc/exe" -ef /usr/bin/playtime-tray ]]; then
    echo "Matches the installed executable."
else
    echo "This process uses a different executable from /usr/bin/playtime-tray."
fi

# /proc/PID/stat gives user and kernel CPU ticks and the process start time.
sample_process() {
    awk '{print $14 + $15, $22}' "$proc/stat"
}

echo "Sampling CPU and memory for 10 seconds…"
read -r before start < <(sample_process)
read -r then_time _ < /proc/uptime
sleep 10
read -r now_time _ < /proc/uptime
read -r after end < <(sample_process)
if [[ "$start" != "$end" ]]; then
    echo "Playtime Tray restarted during sampling." >&2
    exit 1
fi
awk -v ticks="$((after - before))" -v hz="$(getconf CLK_TCK)" \
    -v start="$then_time" -v end="$now_time" '
    /^VmRSS:/ {
        printf "Average CPU %.2f%% of one core, resident memory %.1f MiB\n", 100*ticks/hz/(end-start), $2/1024
    }' "$proc/status"

# Reading smaps_rollup can be restricted even when /proc/PID/status is visible.
# Keep the original RSS reading for comparisons with earlier versions.
if ! awk '
    /^Pss:/ { pss = $2 }
    /^Private_(Clean|Dirty):/ { private_kb += $2 }
    /^Anonymous:/ { anon = $2 }
    END {
        if (pss == "") exit 1
        printf "Proportional share (PSS) %.1f MiB, private %.1f MiB, anonymous %.1f MiB\n", pss/1024, private_kb/1024, anon/1024
    }' "$proc/smaps_rollup" 2>/dev/null; then
    awk '/^RssAnon:/ { printf "Anonymous %.1f MiB (detailed breakdown unavailable)\n", $2/1024 }' "$proc/status"
fi
