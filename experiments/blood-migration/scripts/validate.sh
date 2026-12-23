#!/usr/bin/env bash
# Probe: runs the PoC exactly as committed. Replaced by the staged version.
set -uo pipefail
cd "$(dirname "$0")/../blood/zapfast_poc"
log() { # name, command...
  local name=$1; shift
  local out; out=$(mktemp)
  local t0=$SECONDS
  "$@" >"$out" 2>&1; local rc=$?
  echo "== $name rc=$rc $((SECONDS-t0))s"; cat "$out"
  # Runner logs live on a blob host; annotations are readable from the API.
  local body; body=$(tail -c 12000 "$out" | sed 's/\x1b\[[0-9;]*m//g')
  local i=0
  while [ $((i*3600)) -lt ${#body} ] || [ $i = 0 ]; do
    local chunk=${body:$((i*3600)):3600}
    chunk=${chunk//%/%25}; chunk=${chunk//$'\r'/}; chunk=${chunk//$'\n'/%0A}
    echo "::notice title=$name rc=$rc part $i::$chunk"
    i=$((i+1)); [ $i -ge 4 ] && break
  done
}
log version blood --version
log lock blood pkg lock
log load blood load .
log check blood check
log test blood test
log lint blood lint zapfast_poc
log build blood build zapfast_poc.main -o /tmp/zapfast-poc
ls; cat package.lock 2>/dev/null
log lockfile sh -c 'cat package.lock; git status --short; clang --version; ls $HOME/blood'
