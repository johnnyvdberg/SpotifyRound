#!/bin/bash
# Print Raspberry Pi 5 (V3D 7.1, Mesa v3dv) shader compile stats for every wgpu
# pipeline the idle scenes build (the Nautilus, the planet, the solar tour and
# the observatory and microscope),
# without Pi hardware. SHADERDB_TESTS picks other tests to run.
#
#   shaderdb.sh <path to a SpotifyRound checkout> [raw log file]
#
# Builds (once) a Docker image with Mesa 26.2.2 (what Raspberry Pi OS trixie
# ships) compiled with the broadcom Vulkan driver and the v3d noop drm-shim,
# builds the test in a Docker volume (not the checkout's target/), runs it with
# V3D_DEBUG=shaderdb and prints one line per compiled shader, labelled with the
# wgpu pipeline label and the entry point. The checkout is mounted read-only.
set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd)
repo=$(cd "${1:?usage: shaderdb.sh <repo checkout> [raw log]}" && pwd)
raw=${2:-$(mktemp -t v3d-shaderdb.XXXXXX)}
# One build directory for every checkout, so dependencies build once;
# inner.sh copies the checkout in with fresh times, so it is always rebuilt.
volume=v3d-shaderdb-target

# Behind a proxy (HTTPS_PROXY set): its settings go into the build and the
# run, the container shares the host's network (such a proxy often listens
# on the host's localhost), and SHADERDB_CA (default SSL_CERT_FILE), the CA
# of a proxy that intercepts TLS, is trusted inside.
ca=$(mktemp -d -t v3d-shaderdb-ca.XXXXXX)
trap 'rm -rf "$ca"' EXIT
net=()
build=(--build-context ca="$ca")
run=()
if [[ -n "${HTTPS_PROXY:-${https_proxy:-}}" ]]; then
    net=(--network host)
    for v in HTTPS_PROXY https_proxy NO_PROXY no_proxy; do
        if [[ -n "${!v:-}" ]]; then
            build+=(--build-arg "$v")
            run+=(-e "$v")
        fi
    done
    cert=${SHADERDB_CA:-${SSL_CERT_FILE:-}}
    if [[ -n "$cert" ]]; then
        cp "$cert" "$ca/ca.crt"
    fi
fi
if ! docker build "${net[@]}" "${build[@]}" -t v3d-shaderdb "$here" >"$raw.build" 2>&1; then
    echo "the image did not build; see $raw.build" >&2
    exit 1
fi

docker run --rm "${net[@]}" "${run[@]}" \
    -v "$repo":/src:ro \
    -v "$here":/w:ro \
    -v "$volume":/target \
    -v v3d-shaderdb-cargo:/usr/local/cargo/registry \
    -e SHADERDB_TIMEOUT="${SHADERDB_TIMEOUT:-300}" \
    ${SHADERDB_TESTS:+-e SHADERDB_TESTS="$SHADERDB_TESTS"} \
    v3d-shaderdb bash /w/inner.sh >"$raw" 2>&1 || true

python3 "$here/label.py" "$raw"
echo "(raw log: $raw)" >&2
