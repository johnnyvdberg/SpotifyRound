#!/bin/bash
# Compile every pipeline with the Pi 5's Mesa (shaderdb.sh) and check it
# against baseline.txt: fails if any shader lost threads or started spilling.
#
#   check.sh [checkout]            check (the checkout defaults to this repo)
#   check.sh [checkout] --update   accept the new table as the baseline
#
# About fifteen minutes, no Pi needed. The Pi's own `V3D_DEBUG=shaderdb` printed the
# same numbers for every shader when this was checked (2026-10-31).
set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd)
repo=$(cd "${1:-$here/../..}" && pwd)
table=$(mktemp -t v3d-check.XXXXXX)
"$here/shaderdb.sh" "$repo" "$table.raw" >"$table" 2>/dev/null || true
# The tests may fail (the noop shim draws nothing), but they must have run to
# the end: a build that failed or a test that timed out compiled only some of
# the pipelines, and is neither a pass nor a new baseline.
if ! grep -q "^== test .* exit status" "$table.raw"; then
    echo "FAILED: no test ran (the build failed?); see $table.raw" >&2
    exit 1
fi
if grep -q "^== test .* exit status 124" "$table.raw"; then
    echo "FAILED: a test timed out (SHADERDB_TIMEOUT); see $table.raw" >&2
    grep "^== test .* exit status 124" "$table.raw" >&2
    exit 1
fi
if [[ "${2:-}" == "--update" ]]; then
    # Lost threads and removed pipelines are what an update accepts; no
    # shaders at all (2) is not.
    status=0
    python3 "$here/check.py" "$here/baseline.txt" "$table" || status=$?
    if [[ $status -ge 2 ]]; then
        echo "baseline NOT updated" >&2
        exit 1
    fi
    cp "$table" "$here/baseline.txt"
    echo "baseline updated"
else
    python3 "$here/check.py" "$here/baseline.txt" "$table"
fi
