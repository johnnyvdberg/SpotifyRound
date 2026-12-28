#!/bin/bash
# Estimate the Pi 5's GPU time per frame for the Nautilus and the Solar tour,
# without a Pi: count every draw's pixels on this machine's GPU driver (it
# must support pipeline statistics queries; Mesa's lavapipe does), then cost
# them with the Pi compiler's numbers in deploy/v3d-shaderdb/baseline.txt.
#
#   deploy/pi-estimate.sh [estimate.py options]   e.g. --ms-per-inst 0.03
#
# PI_ESTIMATE_SCENES picks the scenes (default "dive3d solar").
# PI_ESTIMATE_SEEDS picks the solar systems (default 5,23);
# PI_ESTIMATE_MOMENTS the moments a sea (default 3). Keep the baseline
# current (deploy/v3d-shaderdb/check.sh . --update) so new pipelines have
# rows. See deploy/v3d-shaderdb/estimate.py for the model and calibration.
set -euo pipefail
cd "$(dirname "$0")/.."
counts=()
for scene in ${PI_ESTIMATE_SCENES:-dive3d solar}; do
    cargo test --release "$scene::tests::pi_estimate" -- --ignored --exact --quiet
    counts+=("target/pi-estimate/$scene.tsv")
done
python3 deploy/v3d-shaderdb/estimate.py "${counts[@]}" "$@"
