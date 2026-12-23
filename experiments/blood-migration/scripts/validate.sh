#!/usr/bin/env bash
# Runs every check of the experiment and says which ran. Exit status: 0 when
# all passed, 1 when one failed, 2 when none failed but some could not run.
#
#   scripts/validate.sh [stage...]     all stages by default; see `--list`
#
# Needs Blood 0.0.19, Rust (rust-toolchain.toml), Clang and a C compiler.
set -uo pipefail

root=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
work=${ZFB_WORK:-$root/target/validate}
mkdir -p "$work"
blood_version=0.0.19

names=() needs=()
stage() { names+=("$1"); needs+=("$2"); }
stage rust-fmt "cargo"
stage rust-clippy "cargo"
stage rust-test "cargo"
stage rust-build "cargo"
stage c-smoke "cargo cc"
stage c-smoke-asan "cargo clang"
stage backend-adapter "cargo clang cmake"
stage blood-version "blood"
stage blood-fetch "blood git"
stage blood-load "blood"
stage blood-check "blood"
stage blood-test "blood clang cargo"
stage blood-lint "blood"
stage blood-build "blood clang cargo"
stage native-window "blood clang cargo Xvfb xdotool import compare"

run_rust-fmt() { cd "$root/bridge/rust" && cargo fmt --check; }
run_rust-clippy() { cd "$root/bridge/rust" && cargo clippy $locked --all-targets -- -D warnings; }
run_rust-test() { cd "$root/bridge/rust" && cargo test $locked; }
run_rust-build() {
  cd "$root/bridge/rust" && cargo build $locked --release &&
    mkdir -p "$root/blood/zapfast_bridge/native" &&
    cp target/release/libzapfast_bridge.a "$root/blood/zapfast_bridge/native/"
}
run_c-smoke() {
  cc -std=c11 -Wall -Wextra -Werror -I "$root/bridge" "$root/bridge/c/smoke.c" \
    "$root/bridge/rust/target/release/libzapfast_bridge.a" -lpthread -ldl -lm -lgcc_s -o "$work/smoke" &&
    "$work/smoke"
}
run_c-smoke-asan() {
  clang -std=c11 -g -fsanitize=address,undefined -fno-sanitize-recover=all -I "$root/bridge" \
    "$root/bridge/c/smoke.c" "$root/bridge/rust/target/release/libzapfast_bridge.a" \
    -lpthread -ldl -lm -lgcc_s -o "$work/smoke-asan" &&
    ASAN_OPTIONS=detect_leaks=1 "$work/smoke-asan"
}
# Compiles the whole application, with the dependencies it is locked to: Cargo
# only adds this crate's own entries to the copied lock.
run_backend-adapter() {
  cd "$root/bridge/backend" || return 1
  mkdir -p .cargo && cp "$root/../../Cargo.lock" . &&
    sed -n '/^\[patch.crates-io\]/,/^\[target/{/^\[target/!p}' "$root/../../Cargo.toml" >.cargo/config.toml &&
    cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test
}
run_blood-version() { blood --version | tee /dev/stderr | grep -q "^blood $blood_version "; }
# Verifies the packages against the hashes in package.lock.
run_blood-fetch() { cd "$root/blood" && blood pkg fetch; }
run_blood-load() { cd "$root/blood" && blood load .; }
run_blood-check() { cd "$root/blood" && blood check; }
run_blood-lint() { cd "$root/blood" && blood lint zapfast_poc && blood lint zapfast_bridge && blood lint zapfast_bench; }

# Blood 0.0.19 cannot compile `ui`'s Linux window when `ui` is a fetched
# dependency (anomalyco/blood#229). It can when `ui` is a workspace member, as
# in Blood's own examples, so tests and programs are built in a scratch
# workspace holding the packages that `blood pkg fetch` verified, without their own
# tests, which need further packages and are not ours to run.
workspace() {
  rm -rf "$work/ws" && mkdir -p "$work/ws" && cp -r "$root"/blood/zapfast_* "$work/ws" || return 1
  sed -i 's/, source: \.Blood//; s/, allow_callbacks: \[[^]]*\]//' "$work/ws"/zapfast_*/package.blood
  local hash path members='"zapfast_poc", "zapfast_bridge", "zapfast_bench"'
  while read -r hash path; do
    mkdir -p "$work/ws/$path" && cp -r "$root/blood/.blood/pkgs/$hash/." "$work/ws/$path" || return 1
    members+=", \"$path\""
  done < <(sed -n 's/^ *hash: "blake3:\(.*\)"/\1/p; s/^ *path: "\(.*\)"/\1/p' "$root/blood/package.lock" | paste -d' ' - - | sort -k2)
  find "$work/ws/pkg" -name '*_tests.blood' -delete
  find "$work/ws/pkg" -name package.blood -exec sed -i '/^ *test_deps:/d; /name: "tests", marks/d' {} +
  echo "Workspace { members: [$members] }" >"$work/ws/workspace.blood"
  cat "$work/ws/workspace.blood"
  cd "$work/ws"
}
run_blood-test() { workspace && blood test zapfast_poc && blood test zapfast_bridge; }
run_blood-build() {
  workspace &&
    blood build zapfast_poc.main -o "$work/zapfast-poc" &&
    blood build zapfast_bridge.main -o "$work/zapfast-bridge" &&
    blood build zapfast_bench.main -o "$work/zapfast-bench" &&
    ls -l "$work"/zapfast-*
}

# Opens the real window on a virtual display and uses it with real input. It
# proves the renderer, event loop and bridge run natively; how it looks is for
# a person to judge from the screenshots left in $work.
run_native-window() {
  local shots=$work/native window app
  rm -rf "$shots" && mkdir -p "$shots"
  Xvfb :97 -screen 0 1100x720x24 -nolisten tcp >"$shots/xvfb.log" 2>&1 &
  local display=$!
  trap 'kill $app $display 2>/dev/null' RETURN
  export DISPLAY=:97
  unset WAYLAND_DISPLAY
  sleep 1
  "$work/zapfast-bridge" >"$shots/app.log" 2>&1 &
  app=$!
  for _ in $(seq 100); do
    window=$(xdotool search --name '^ZapFast' 2>/dev/null | head -1)
    [ -n "$window" ] && break
    kill -0 $app 2>/dev/null || break
    sleep 0.1
  done
  if [ -z "$window" ]; then
    echo "no window appeared"
    cat "$shots/app.log"
    return 1
  fi
  sleep 2
  xdotool getwindowgeometry "$window"
  import -window "$window" "$shots/1-open.png"
  # The second chat row, then the composer.
  xdotool mousemove --window "$window" 260 250 click 1
  sleep 1
  xdotool mousemove --window "$window" 600 585 click 1
  sleep 0.5
  xdotool type --delay 30 "hello from a real window"
  xdotool key Return
  sleep 1
  import -window "$window" "$shots/2-sent.png"
  kill -0 $app || { echo "the window died"; cat "$shots/app.log"; return 1; }
  compare -metric AE "$shots/1-open.png" "$shots/2-sent.png" null: 2>"$shots/changed"
  echo "pixels changed by using it: $(cat "$shots/changed")"
  [ "$(cut -d' ' -f1 "$shots/changed")" != 0 ] || return 1
  # The rail's Quit button.
  xdotool mousemove --window "$window" 60 590 click 1
  for _ in $(seq 50); do kill -0 $app 2>/dev/null || break; sleep 0.1; done
  if kill -0 $app 2>/dev/null; then echo "Quit did not close it"; return 1; fi
  wait $app
  local code=$?
  cat "$shots/app.log"
  echo "exit status: $code"
  return $code
}

# GitHub keeps job logs where some readers cannot reach; annotations are not.
annotate() { # title file
  [ "${GITHUB_ACTIONS:-}" = true ] || return 0
  local text part=0
  text=$(sed 's/\x1b\[[0-9;]*m//g' "$2" | tail -c 10500)
  while [ -n "$text" ] && [ $part -lt 3 ]; do
    local piece=${text:0:3500}
    text=${text:3500}
    piece=${piece//%/%25} piece=${piece//$'\r'/%0D} piece=${piece//$'\n'/%0A}
    echo "::error title=$1 ($part)::$piece"
    part=$((part + 1))
  done
}

# What the tools said they counted, so "passed" is not taken on trust.
evidence() { grep -hE '^(test result: ok\. [1-9]|.*passed=|exit status)' "$1" | sed 's/; [0-9]* ignored.*//' | paste -sd'|' | cut -c1-240; }

if [ "${1:-}" = --list ]; then printf '%s\n' "${names[@]}"; exit 0; fi
for asked in "$@"; do
  printf '%s\n' "${names[@]}" | grep -qx -- "$asked" || { echo "unknown stage: $asked" >&2; exit 64; }
done

locked=${ZFB_LOCKED---locked}
summary=() failed=0 missing=0
for i in "${!names[@]}"; do
  name=${names[$i]}
  if [ $# -gt 0 ] && ! printf '%s\n' "$@" | grep -qx -- "$name"; then
    summary+=("$(printf '%-16s not asked for' "$name")")
    continue
  fi
  absent=
  for tool in ${needs[$i]}; do command -v "$tool" >/dev/null || absent+=" $tool"; done
  if [ -n "$absent" ]; then
    missing=1
    summary+=("$(printf '%-16s NOT RUN, missing:%s' "$name" "$absent")")
    continue
  fi
  echo "=== $name"
  log=$work/$name.log
  start=$(date +%s.%N)
  ("run_$name") 2>&1 | tee "$log"
  status=${PIPESTATUS[0]}
  took=$(echo "$(date +%s.%N) - $start" | bc)
  if [ "$status" = 0 ]; then
    summary+=("$(printf '%-16s passed   %7.1fs  %s' "$name" "$took" "$(evidence "$log")")")
  else
    failed=1
    summary+=("$(printf '%-16s FAILED (%s) %7.1fs' "$name" "$status" "$took")")
    annotate "$name" "$log"
  fi
done

echo "=== summary"
printf '%s\n' "${summary[@]}" | tee "$work/summary.txt"
if [ "${GITHUB_ACTIONS:-}" = true ]; then
  text=$(cat "$work/summary.txt")
  echo "::notice title=summary::${text//$'\n'/%0A}"
fi
[ $failed = 0 ] || exit 1
[ $missing = 0 ] || exit 2
