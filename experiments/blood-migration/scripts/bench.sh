#!/usr/bin/env bash
# Timings of the bridge in Rust and Blood, then start-up, memory and idle CPU
# of the native window. Run validate.sh's rust-build, blood-fetch and
# blood-build first. ZAPFAST=<binary built with `--features demo`> measures the
# application too: it draws and does far more, so that pair is context, not a
# comparison.
set -euo pipefail

root=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
work=${ZFB_WORK:-$root/target/validate}

echo "machine: $(nproc) x $(sed -n 's/^model name\s*: //p' /proc/cpuinfo | head -1), $(uname -r)"
(cd "$root/bridge/rust" && cargo run --locked --release --quiet --example bench)
"$work/zapfast-bench"

command -v Xvfb >/dev/null && command -v xdotool >/dev/null || { echo "window: NOT RUN, needs Xvfb and xdotool"; exit 2; }
Xvfb :98 -screen 0 1100x720x24 -nolisten tcp >"$work/bench-xvfb.log" 2>&1 &
display=$!
trap 'kill $display 2>/dev/null' EXIT
export DISPLAY=:98
unset WAYLAND_DISPLAY
for _ in $(seq 100); do [[ -S /tmp/.X11-unix/X98 ]] && break; sleep 0.1; done

# Times any thread of a process went to sleep.
sleeps() { cat /proc/"$1"/task/*/status | awk '/^voluntary_ctxt_switches/ {n += $2} END {print n}'; }

# Start-up is from exec to a visible window, not to its first frame.
window() { # label command...
  local label=$1 took=() app from pid
  shift
  for run in $(seq 10); do
    from=$(date +%s%N)
    "$@" >"$work/bench-$label.log" 2>&1 &
    app=$!
    until xdotool search --onlyvisible --name '^ZapFast' >/dev/null 2>&1; do
      kill -0 $app 2>/dev/null || { echo "$label: no window"; tail -5 "$work/bench-$label.log"; return 1; }
      sleep 0.005
    done
    took+=($((($(date +%s%N) - from) / 1000000)))
    [[ "$run" = 10 ]] || { kill $app; wait $app 2>/dev/null || true; sleep 0.3; }
  done
  sleep 5
  local before after slept woken
  before=$(awk '{print $14 + $15}' /proc/$app/stat)
  slept=$(sleeps $app)
  sleep 30
  after=$(awk '{print $14 + $15}' /proc/$app/stat)
  woken=$(sleeps $app)
  mapfile -t took < <(printf '%s\n' "${took[@]}" | sort -n)
  echo "$label startup_ms median=${took[4]} min=${took[0]} max=${took[9]} runs=10"
  echo "$label idle $(awk '/^(Rss|Pss):/ {printf "%s_kib=%s ", tolower(substr($1, 1, 3)), $2}' /proc/$app/smaps_rollup)cpu_percent=$(echo "scale=2; ($after - $before) * 100 / $(getconf CLK_TCK) / 30" | bc) wakeups_per_second=$(echo "scale=1; ($woken - $slept) / 30" | bc)"
  echo "$label binary_bytes=$(stat -Lc %s "$1")"
  kill $app
  wait $app 2>/dev/null || true
}
window blood "$work/zapfast-bridge"
# The same window without a worker to poll.
window blood-alone "$work/zapfast-poc"
[[ -z "${ZAPFAST:-}" ]] || window zapfast "$ZAPFAST" --demo --demo-size 980x620
