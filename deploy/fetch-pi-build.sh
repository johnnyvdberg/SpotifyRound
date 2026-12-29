#!/usr/bin/env bash
# On the Pi: download the release binaries CI built (.github/workflows/pi-build.yml)
# into target/pi/, instead of building them here.
#
#   deploy/fetch-pi-build.sh            the build of this checkout's commit (HEAD)
#   deploy/fetch-pi-build.sh --latest   the newest successful build of this branch
#
# Leaves target/pi/spotify-round and target/pi/spotify-round-tests, as
# deploy/build-for-pi.sh --tests does. Needs the GitHub CLI, signed in
# (`gh auth login`): artifacts need a token even from a public repository.
# A commit's build appears a while after it is pushed; until then this says so.
set -euo pipefail
cd "$(dirname "$0")/.."

latest=false
[[ ${1:-} == --latest ]] && latest=true

branch=$(git rev-parse --abbrev-ref HEAD)
head=$(git rev-parse HEAD)
query=(run list --workflow pi-build.yml --branch "$branch" --status success --limit 20
    --json databaseId,headSha)
if $latest; then
    run=$(gh "${query[@]}" --jq '.[0].databaseId // empty')
else
    run=$(gh "${query[@]}" --jq ".[] | select(.headSha == \"$head\") | .databaseId" | head -1)
fi
if [[ -z $run ]]; then
    echo "no successful Pi build of ${head:0:9} on $branch yet;" \
        "see \`gh run list --workflow pi-build.yml --branch $branch\`, or use --latest" >&2
    exit 1
fi

rm -rf target/pi.new
gh run download "$run" --name spotify-round-pi --dir target/pi.new
(cd target/pi.new && sha256sum --check --quiet SHA256SUMS)
chmod +x target/pi.new/spotify-round target/pi.new/spotify-round-tests
rm -rf target/pi
mv target/pi.new target/pi
built=$(cat target/pi/COMMIT)
echo "target/pi/: run $run, commit ${built:0:9}"
[[ $built == "$head" ]] || echo "note: built from ${built:0:9}, not this checkout's ${head:0:9}" >&2
