#!/usr/bin/env bash
set -euo pipefail
if [[ ! -f ${BASH_SOURCE[0]:-} ]]; then
    echo "Use a verified Didvan checkout or the signed didvan-install.py release asset." >&2
    exit 1
fi
exec python3 -I "$(dirname "$(realpath "${BASH_SOURCE[0]}")")/packaging/installer.py" "$@"
