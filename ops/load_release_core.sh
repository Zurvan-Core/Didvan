#!/usr/bin/env bash
set -euo pipefail
revision=${1:?expected core revision}
version=${2:?expected core version}
archive_hash=${3:?expected archive SHA256}
stack_hash=${4:?expected launcher SHA256}
[[ "$revision" =~ ^[a-f0-9]{40}$ && "$version" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]]
[[ "$archive_hash" =~ ^[a-f0-9]{64}$ && "$stack_hash" =~ ^[a-f0-9]{64}$ ]]
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
cd "$work"
archive=zurvan-v${version}-linux-x86_64.tar.gz
curl -fsSL --retry 3 "https://github.com/Zurvan-Core/Zurvan/releases/download/v${version}/$archive" -o "$archive"
curl -fsSL --retry 3 "https://raw.githubusercontent.com/Zurvan-Core/Zurvan/$revision/packaging/stack.sh" -o stack
echo "$archive_hash  $archive" | sha256sum --strict -c -
echo "$stack_hash  stack" | sha256sum --strict -c -
tar -xzf "$archive" --strip-components=1
sha256sum --strict -c SHA256SUMS
[[ $(cat REVISION) == "$revision" ]]
docker build --builder default --label "org.opencontainers.image.revision=$revision" --tag "paired-core:$revision" -f - . <<'DOCKER'
FROM debian:bookworm-slim
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates curl && rm -rf /var/lib/apt/lists/* && install -d -o 10001 -g 10001 -m 700 /data
COPY zurvan /usr/local/bin/zurvan
COPY zurvan-reality /usr/local/bin/zurvan-reality
COPY REALITY-NOTICES /usr/share/doc/zurvan/
COPY --chmod=755 stack /usr/local/bin/stack
WORKDIR /data
USER 10001:10001
CMD ["/usr/local/bin/stack"]
DOCKER
