#!/usr/bin/env bash
set -euo pipefail
root=$(cd "$(dirname "$0")/.." && pwd)
core=$(realpath "${1:-$root/../Zurvan}")
profile=${PROFILE:-debug}
if [[ ${2:-} != isolated ]]; then
    exec unshare --user --map-root-user --net bash "$0" "$core" isolated
fi
ip link set lo up
export PATH="$core/target/$profile:$PATH"
TMPDIR=$(mktemp -d)
export TMPDIR
cd "$TMPDIR"
cleanup() {
    for pid in "${panel:-}" "${server:-}" "${standby:-}"; do
        if [[ -n "$pid" ]]; then kill "$pid" 2>/dev/null || true; fi
    done
    wait || true
    rm -rf -- "${TMPDIR:?}"
}
trap cleanup EXIT
export DIDVAN_ZURVAN_TOKEN=$(openssl rand -hex 32)
export DIDVAN_MASTER_KEY=$(openssl rand -hex 32)
export DIDVAN_INIT_USERNAME=admin DIDVAN_INIT_PASSWORD=$(openssl rand -hex 16)
export DIDVAN_DATABASE_URL="sqlite://$TMPDIR/didvan.db" DIDVAN_LISTEN=127.0.0.1:8443
export DIDVAN_EXTERNAL_CORE=1 DIDVAN_ZURVAN_API=http://127.0.0.1:9090
export NO_PROXY='*'
start_core() {
    ZURVAN_STACK_API=1 ZURVAN_LEDGER="$TMPDIR/core.ledger" sh "$core/packaging/stack.sh" &
    server=$!
    curl -fsS --retry 10 --retry-connrefused --retry-delay 1 "$DIDVAN_ZURVAN_API/health" >/dev/null
}
start_panel() {
    "$root/target/$profile/didvan-server" &
    panel=$!
    curl -fsS --retry 25 --retry-connrefused --retry-delay 1 http://127.0.0.1:8443/health
}
identity() {
    curl -fsS -H "Authorization: Bearer $DIDVAN_ZURVAN_TOKEN" "$DIDVAN_ZURVAN_API/api/v1/stats/snapshot" |
        python3 -c 'import json,sys; data=json.load(sys.stdin); assert data["durable"] and data["applied_lease"]; print(data["runtime_id"])'
}
start_core
test "$(curl -s -o /dev/null -w '%{http_code}' "$DIDVAN_ZURVAN_API/api/v1/stats/snapshot")" = 401
start_panel
first=$(identity)
if DIDVAN_LISTEN=127.0.0.1:8444 timeout 4 "$root/target/$profile/didvan-server"; then exit 1; else test "$?" = 1; fi
DIDVAN_HA_STANDBY=1 "$root/target/$profile/didvan-server" &
standby=$!
sleep 1
kill -0 "$standby"
kill -KILL "$panel"
wait "$panel" || true
panel=$standby
standby=''
curl -fsS --retry 15 --retry-all-errors --retry-delay 1 http://127.0.0.1:8443/health
kill -0 "$panel"
test "$first" = "$(identity)"
echo "PASS elected standby after SIGKILL with original ledger"
kill "$server"
wait "$server" || true
server=''
test "$(curl -s -o /dev/null -w '%{http_code}' http://127.0.0.1:8443/health)" = 503
kill "$panel"
wait "$panel" || true
panel=''
test -s didvan.db
test -s core.ledger
start_core
PATH="$root/target/$profile:$PATH" DIDVAN_HA_STANDBY=1 "$root/deploy/controller.sh" &
panel=$!
curl -fsS --retry 20 --retry-all-errors --retry-delay 1 http://127.0.0.1:8443/health
test "$(pgrep -P "$panel" -x didvan-server | wc -l)" = 2
owner=$(python3 - <<'PYTHON'
import os
inode = str(os.stat("didvan.db").st_ino)
with open("/proc/locks") as locks:
    matches = [line.split()[4] for line in locks if "FLOCK" in line and "->" not in line and line.split()[5].endswith(":" + inode)]
assert len(matches) == 1
print(matches[0])
PYTHON
)
test "$(ps -o ppid= -p "$owner" | tr -d ' ')" = "$panel"
kill -KILL "$owner"
sleep 2
curl -fsS --retry 20 --retry-all-errors --retry-delay 1 http://127.0.0.1:8443/health
test "$(pgrep -P "$panel" -x didvan-server | wc -l)" = 2
echo "PASS packaged standby replenished after writer failure"
test "$first" = "$(identity)"
echo "RustOps pair passed"
