#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
[[ "$(uname -sm)" == "Linux x86_64" ]]
version=$(awk -F'"' '/^version = /{print $2; exit}' Cargo.toml)
app=didvan
names=(didvan didvan-agent didvan-migrate didvan-backup)
aliases=(didvan-server didvan-agent didvan-migrate didvan-backup)
bundle="$app-v$version-linux-x86_64"
out=${1:-dist}
mkdir -p "$out"
out=$(realpath "$out")
stage=$(mktemp -d)
trap 'rm -rf -- "$stage"' EXIT
mkdir "$stage/$bundle"
for i in "${!names[@]}"; do
    install -m755 "target/release/${aliases[i]}" "$stage/$bundle/${names[i]}"
done
cp LICENSE RELEASE.md packaging/didvan-backup.service packaging/backup.example.json packaging/didvan-ledger.service packaging/ledger.example.json packaging/backup-fleet.example.json "$stage/$bundle/"
cp packaging/install-managed.sh "$stage/$bundle/install.sh"
git rev-parse HEAD > "$stage/$bundle/REVISION"
echo "$version" > "$stage/$bundle/VERSION"
timestamp=$(git log -1 --format=%ct)
(cd "$stage/$bundle" && sha256sum "${names[@]}" install.sh VERSION REVISION LICENSE RELEASE.md didvan-backup.service backup.example.json didvan-ledger.service ledger.example.json backup-fleet.example.json > SHA256SUMS)
tar --sort=name --mtime="@$timestamp" --owner=0 --group=0 --numeric-owner -C "$stage" -czf "$out/$bundle.tar.gz" "$bundle"
(cd "$out" && sha256sum "$bundle.tar.gz" > SHA256SUMS)
