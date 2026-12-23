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
stage blood-version "blood"
stage blood-load "blood"
stage blood-check "blood"
stage blood-test "blood clang cargo"
stage blood-lint "blood"
stage blood-build "blood clang cargo"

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
run_blood-version() { blood --version | tee /dev/stderr | grep -q "^blood $blood_version "; }
run_blood-load() { cd "$root/blood" && blood load .; }
run_blood-check() { cd "$root/blood" && blood check; }
run_blood-test() { cd "$root/blood" && blood test; }
run_blood-lint() { cd "$root/blood" && blood lint zapfast_poc && blood lint zapfast_bridge; }
run_blood-build() {
  cd "$root/blood" &&
    blood build zapfast_poc.main -o "$work/zapfast-poc" &&
    blood build zapfast_bridge.main -o "$work/zapfast-bridge" &&
    ls -l "$work/zapfast-poc" "$work/zapfast-bridge"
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
    summary+=("$(printf '%-16s passed   %7.1fs' "$name" "$took")")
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
