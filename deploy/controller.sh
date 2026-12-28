#!/bin/bash
set -eu
umask 077
if [[ ${DIDVAN_HA_STANDBY:-0} != 1 || $# != 0 ]]; then
    exec didvan-server "$@"
fi
[[ ${DIDVAN_EXTERNAL_CORE:-} == 1 ]] || exit 64
stop() {
    trap - TERM INT
    kill "$a" "$b" "$watch" 2>/dev/null || true
    wait || true
    exit 0
}
watchdog() {
    failures=0
    while sleep 5; do
        if curl -fsS --max-time 3 http://127.0.0.1:8443/live >/dev/null 2>&1; then
            failures=0
        else
            failures=$((failures+1))
            if ((failures >= 6)); then return 1; fi
        fi
    done
}
didvan-server & a=$!
didvan-server & b=$!
watchdog & watch=$!
trap stop TERM INT
while true; do
    wait -n -p ended "$a" "$b" "$watch" || true
    if [[ $ended == "$watch" ]]; then
        kill -KILL "$a" "$b" 2>/dev/null || true
        wait || true
        exit 1
    fi
    sleep 1
    if [[ $ended == "$a" ]]; then
        didvan-server & a=$!
    else
        didvan-server & b=$!
    fi
done
