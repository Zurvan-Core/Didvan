#!/bin/bash
set -eu
umask 077
: "${DIDVAN_ZURVAN_TOKEN:?}" "${DIDVAN_API_KEY:?}" "${DIDVAN_NODE_NAME:?}" "${DIDVAN_CONTROLLER_URL:?}"
[[ $DIDVAN_ZURVAN_TOKEN =~ ^[0-9a-fA-F]{64}$ ]] || exit 64
export ZURVAN_LEDGER="${ZURVAN_LEDGER:-$PWD/edge.ledger}" DIDVAN_ZURVAN_CONFIG="$PWD/edge.toml"
export DIDVAN_ZURVAN_API_URL=http://127.0.0.1:9090
unset DIDVAN_EXTERNAL_CORE ZURVAN_STACK_API
if [[ ! -e edge.toml ]]; then
    cat > edge.tmp <<TOML
[api]
secret = "$DIDVAN_ZURVAN_TOKEN"
rest_listen = "127.0.0.1:9090"
require_ledger = true
[[outbounds]]
tag = "direct"
type = "direct"
[route]
final = "direct"
TOML
    mv edge.tmp edge.toml
fi
env -u DIDVAN_API_KEY -u DIDVAN_ZURVAN_TOKEN zurvan run -c edge.toml &
core=$!
didvan-agent &
agent=$!
stop() {
    trap - TERM INT
    kill "$agent" "$core" 2>/dev/null || true
    wait || true
}
trap 'stop; exit 0' TERM INT
wait -n || true
stop
exit 1
