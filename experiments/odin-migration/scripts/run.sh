#!/usr/bin/env bash
# Builds the three versions, checks them, and compares them on this machine.
# Linux x86_64 only, as Blood's window needs. Stops at the first failure.
#
#   scripts/run.sh [stage...]     build test bench window compare; all by default
#
# Needs Rust, Clang 19 and the libraries Blood's `ui` and eframe link to; the
# list is in .github/workflows/blood-migration.yml. `window` also needs xdotool
# and ImageMagick, and Xvfb when there is no display. Odin and Blood are
# downloaded into target/tools, checked against their published SHA-256.
set -euo pipefail

root=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
blood_experiment=$root/../blood-migration
out=$root/target
bin=$out/bin
results=$out/results
work=$blood_experiment/target/validate
library=$blood_experiment/bridge/rust/target/release/libzapfast_bridge.a
mkdir -p "$out/tools" "$bin" "$results"

fetch() { # directory url sha256
  local dir=$out/tools/$1 file=$out/tools/${2##*/}
  [[ -d "$dir" ]] && return
  curl --proto '=https' -fsSL -o "$file" "$2"
  echo "$3  $file" | sha256sum -c
  mkdir -p "$dir.part" && tar xzf "$file" -C "$dir.part" --strip-components=1
  mv "$dir.part" "$dir" && rm "$file"
}

tools() {
  # Pinned to commit 709b1cf.
  fetch odin https://github.com/odin-lang/Odin/releases/download/dev-2026-12/odin-linux-amd64-dev-2026-12.tar.gz \
    ba6a84b22abf05827792352b859a573ddca5c25c7fd1743ca9194609b11fec01
  export PATH=$out/tools/odin:$PATH
  odin version | tee /dev/stderr | grep -q 'dev-2026-12.*:709b1cf'
  if ! blood --version 2>/dev/null | grep -q '^blood 0\.0\.19 '; then
    fetch blood https://github.com/anomalyco/blood/releases/download/v0.0.19/blood-0.0.19-linux-x86_64.tar.gz \
      1ed9c1a22f26a5de04901a0cd2ac4e5dc86fc74dc1151231d30cc01f88a1b9c8
    PATH=$(dirname "$(find "$out/tools/blood" -name blood -type f | head -1)"):$PATH
    blood --version | grep '^blood 0\.0\.19 '
  fi
}

# The worker is one library for all three, so its speed is not what differs.
build_worker() {
  (cd "$blood_experiment/bridge/rust" &&
    CARGO_PROFILE_RELEASE_LTO=thin CARGO_PROFILE_RELEASE_CODEGEN_UNITS=1 cargo build -q --locked --release)
  mkdir -p "$blood_experiment/blood/zapfast_bridge/native"
  cp "$library" "$blood_experiment/blood/zapfast_bridge/native/"
}

# With the versions and patches the application is locked to: Cargo only adds
# this crate's own entries to the copied lock.
prepare_rust() {
  cd "$root/rust"
  mkdir -p .cargo && cp "$root/../../Cargo.lock" .
  sed -n '/^\[patch.crates-io\]/,/^\[target/{/^\[target/!p}' "$root/../../Cargo.toml" >.cargo/config.toml
  cargo fmt --check
  cargo clippy -q --release -- -D warnings
  rm -rf target/release
}
build_rust() {
  cd "$root/rust"
  cargo build -q --release
  cp target/release/bench "$bin/rust-bench"
  cp target/release/window "$bin/rust-window"
}

prepare_odin() { cd "$root/odin" && odin check window -vet -strict-style; }
build_odin() {
  cd "$root/odin"
  odin build bench -o:speed -vet -strict-style -out:"$bin/odin-bench"
  odin build window -o:speed -vet -strict-style -out:"$bin/odin-window"
}

# `zapfast_compare` joins the scratch workspace that validate.sh makes out of
# the frozen proof of concept. Its window takes no arguments, so the one with
# many chats is another build.
prepare_blood() {
  GITHUB_ACTIONS='' "$blood_experiment/scripts/validate.sh" blood-fetch blood-build
  cd "$work/ws"
  cp -r "$root/blood/zapfast_compare" .
  sed -i 's/members: \[/members: ["zapfast_compare", /' workspace.blood
}
build_blood() {
  cd "$work/ws"
  blood build zapfast_compare.main -o "$bin/blood-bench"
  blood build zapfast_bridge.main -o "$bin/blood-window"
}
finish_blood() {
  cd "$work/ws"
  sed -i 's/open("")/open("{\\"v\\":1,\\"extra_chats\\":20000}")/' zapfast_bridge/src/main.blood
  grep -q 20000 zapfast_bridge/src/main.blood
  blood build zapfast_bridge.main -o "$bin/blood-window-loaded"
}

# What is timed is the benchmark and the window, with the toolkit they use:
# nothing already built in Rust and Odin, but Blood keeps a cache of its own.
run_build() {
  local name from
  build_worker
  for name in rust odin blood; do
    ("prepare_$name")
    from=$(date +%s%N)
    ("build_$name")
    printf 'value\tbuild_ms\t%s\n' $((($(date +%s%N) - from) / 1000000)) >"$results/build-$name.tsv"
  done
  (finish_blood)
}

run_test() {
  [[ -f "$library" ]] || build_worker
  cd "$root/odin"
  odin test zapfast -vet -strict-style -out:"$bin/odin-test"
  odin test zapfast -vet -strict-style -sanitize:address -out:"$bin/odin-test-asan"
  odin test bridge -vet -strict-style -out:"$bin/odin-bridge-test"
  odin test bridge -vet -strict-style -sanitize:address -out:"$bin/odin-bridge-test-asan"
}

# Three passes, each language going first once.
run_bench() {
  local pass=0 order name
  rm -f "$results"/bench-*.tsv
  {
    echo "machine: $(nproc) x $(sed -n 's/^model name\s*: //p' /proc/cpuinfo | head -1), $(uname -r)"
    echo "governor: $(cat /sys/devices/system/cpu/cpu0/cpufreq/scaling_governor 2>/dev/null || echo unknown)"
  } | tee "$results/machine.txt"
  for order in "rust blood odin" "blood odin rust" "odin rust blood"; do
    pass=$((pass + 1))
    for name in $order; do
      echo "pass $pass: $name"
      "$bin/$name-bench" >"$results/bench-$pass-$name.tsv"
    done
  done
}

# Times any thread of a process went to sleep.
sleeps() { cat /proc/"$1"/task/*/status | awk '/^voluntary_ctxt_switches/ {n += $2} END {print n}'; }
ticks() { awk '{print $14 + $15}' "/proc/$1/stat"; }
pss() { awk '/^Pss:/ {print $2 * 1024}' "/proc/$1/smaps_rollup"; }

# Waits for the window of the process it started, which it leaves in `app`,
# with the window in `shown`.
app='' shown=''
launch() { # log command...
  local log=$1
  shift
  "$@" >"$log" 2>&1 &
  app=$!
  until shown=$(xdotool search --onlyvisible --name '^ZapFast' 2>/dev/null | head -1) && [[ -n "$shown" ]]; do
    kill -0 "$app" 2>/dev/null || { echo "no window"; cat "$log"; return 1; }
    sleep 0.005
  done
}

# Start-up is from exec to a visible window, not to its first frame.
measure_window() { # name
  local name=$1 from before slept took=() run log=$out/$1-window.log
  for run in $(seq 15); do
    from=$(date +%s%N)
    launch "$log" "$bin/$name-window"
    took+=($((($(date +%s%N) - from) / 1000)))
    [[ "$run" = 15 ]] || { kill "$app"; wait "$app" 2>/dev/null || true; sleep 0.3; }
  done
  sleep 5
  before=$(ticks "$app") slept=$(sleeps "$app")
  sleep 30
  {
    printf 'value\tstartup_us\t%s\n' "$(printf '%s\n' "${took[@]}" | sort -n | sed -n 8p)"
    printf 'value\tidle_pss_bytes\t%s\n' "$(pss "$app")"
    printf 'value\tidle_cpu_ms_in_30s\t%s\n' $((($(ticks "$app") - before) * 1000 / $(getconf CLK_TCK)))
    printf 'value\tidle_wakeups_in_30s\t%s\n' $(($(sleeps "$app") - slept))
    printf 'value\tbinary_bytes\t%s\n' "$(stat -Lc %s "$bin/$name-window")"
    printf 'value\tshared_libraries\t%s\n' "$(ldd "$bin/$name-window" | grep -c '=>')"
  } >"$results/window-$name.tsv"
  kill "$app" && wait "$app" 2>/dev/null || true
  if [[ -x "$bin/$name-window-loaded" ]]; then
    launch "$log" "$bin/$name-window-loaded"
  else
    launch "$log" "$bin/$name-window" '{"v":1,"extra_chats":20000}'
  fi
  sleep 8
  import -window "$shown" "$out/shots/$name-loaded.png"
  printf 'value\tpss_bytes_20000_chats\t%s\n' "$(pss "$app")" >>"$results/window-$name.tsv"
  kill "$app" && wait "$app" 2>/dev/null || true
}

# Opens a chat, answers it and quits, all with real input.
use_window() { # name, then x and y of the second chat, the composer and Quit
  local name=$1 shots=$out/shots/$1 code=0
  mkdir -p "$shots"
  launch "$out/$name-window.log" "$bin/$name-window"
  sleep 3
  # There may be no window manager to give it the keyboard.
  xdotool windowfocus "$shown"
  sleep 0.5
  import -window "$shown" "$shots/1-open.png"
  xdotool mousemove --window "$shown" "$2" "$3" click 1
  sleep 1
  xdotool mousemove --window "$shown" "$4" "$5" click 1
  sleep 0.5
  xdotool type --delay 30 "ola from a real window"
  sleep 0.5
  import -window "$shown" "$shots/2-typed.png"
  xdotool key Return
  sleep 1
  import -window "$shown" "$shots/3-sent.png"
  compare -metric AE "$shots/1-open.png" "$shots/3-sent.png" null: 2>"$shots/changed" || true
  echo "$name: $(cat "$shots/changed") pixels changed by using it"
  [[ "$(cut -d' ' -f1 "$shots/changed")" != 0 ]]
  xdotool mousemove --window "$shown" "$6" "$7" click 1
  timeout 10 tail --pid="$app" -f /dev/null || { echo "$name: Quit did not close it"; return 1; }
  wait "$app" || code=$?
  echo "$name: exit status $code"
  cat "$out/$name-window.log"
  [[ "$code" = 0 ]]
}

run_window() {
  if [[ -z "${DISPLAY:-}" ]]; then
    Xvfb :98 -screen 0 1100x720x24 -nolisten tcp >"$out/xvfb.log" 2>&1 &
    trap "kill $!" EXIT
    export DISPLAY=:98
    for _ in $(seq 100); do [[ -S /tmp/.X11-unix/X98 ]] && break; sleep 0.1; done
  fi
  unset WAYLAND_DISPLAY
  mkdir -p "$out/shots"
  use_window odin 150 165 600 598 940 18
  use_window rust 55 133 500 600 180 12
  measure_window rust
  measure_window blood
  measure_window odin
}

run_compare() { python3 "$root/scripts/compare.py" "$results" | tee "$results/report.md"; }

[[ $# -gt 0 ]] || set -- build test bench window compare
for stage in "$@"; do
  declare -F "run_$stage" >/dev/null || { echo "unknown stage: $stage" >&2; exit 64; }
done
tools
for stage in "$@"; do
  echo "=== $stage"
  ("run_$stage")
done
