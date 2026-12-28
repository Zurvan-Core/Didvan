#!/bin/bash
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
revision=$(git rev-parse HEAD)
branch=refs/heads/rustops-edge
[[ $(git ls-remote origin refs/heads/master | cut -f1) == "$revision" ]]
[[ $(gh run list -R Zurvan-Core/Didvan --workflow rustops.yml --commit "$revision" --limit 1 --json conclusion --jq '.[0].conclusion') == success ]]
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
export GIT_INDEX_FILE="$tmp/index"
git read-tree HEAD:deploy/edge
git show HEAD:deploy/edge/docker-compose.yml | sed "s|ghcr.io/zurvan-core/didvan:rustops|ghcr.io/zurvan-core/didvan:$revision|" > "$tmp/docker-compose.yml"
grep -q "image: ghcr.io/zurvan-core/didvan:$revision" "$tmp/docker-compose.yml"
blob=$(git hash-object -w "$tmp/docker-compose.yml")
git update-index --add --cacheinfo "100644,$blob,docker-compose.yml"
tree=$(git write-tree)
parent=()
if [[ -n $(git ls-remote origin "$branch") ]]; then
    git fetch origin "$branch"
    previous=$(git rev-parse FETCH_HEAD)
    [[ $(git rev-parse "$previous^{tree}") != "$tree" ]] || exit 0
    parent=(-p "$previous")
fi
release=$(git commit-tree "$tree" "${parent[@]}" -m "Pin RustOps edge to Didvan $revision")
git push origin "$release:$branch"
