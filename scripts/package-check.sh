#!/bin/bash
# Read-only package audit. No signing, installation, upload or program execution.
set -euo pipefail
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
all=0
if [ "${1:-}" = "--all" ]; then
  all=1
  shift
fi
if [ "$#" -eq 0 ]; then
  shopt -s nullglob
  candidates=("$(dirname "$ROOT")"/deliver/agker-*.fpk "$ROOT"/deliver/agker-*.fpk)
  [ "${#candidates[@]}" -gt 0 ] || { printf 'No deliver/*.fpk packages found\n' >&2; exit 1; }
  if [ "$all" -eq 1 ]; then
    set -- "${candidates[@]}"
  else
    # Historical packages predate mandatory files. Default to the newest
    # candidate; --all audits every retained package and reports each result.
    set -- "$(ls -1t "${candidates[@]}" | head -1)"
  fi
fi
status=0
for package in "$@"; do
  [ -f "$package" ] || { printf 'Not a file: %s\n' "$package" >&2; status=1; continue; }
  stage="$(mktemp -d)"
  trap 'rm -rf -- "$stage"' EXIT
  python3 -I "$ROOT/scripts/check-package.py" "$package" "$stage" || status=1
  sha256sum -- "$package" || status=1
  rm -rf -- "$stage"
  trap - EXIT
done
exit "$status"
