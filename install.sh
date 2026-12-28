#!/usr/bin/env bash
set -euo pipefail

DIDVAN_REPO="Zurvan-Core/Didvan"
ZURVAN_REPO="Zurvan-Core/Zurvan"
INSTALL_DIR="/usr/local/bin"
DATA_DIR="/var/lib/didvan"
CONFIG_DIR="/etc/didvan"
ZURVAN_DIR="/etc/zurvan"
ENV_FILE="$CONFIG_DIR/didvan.env"

C_RESET=$'\033[0m'
C_BOLD=$'\033[1m'
C_BLUE=$'\033[38;2;0;123;181m'
C_ORANGE=$'\033[38;2;240;135;0m'
C_GREY=$'\033[38;2;110;110;110m'
C_WHITE=$'\033[38;2;253;253;253m'

info() {
  printf "  %s▸%s %s\n" "$C_BLUE$C_BOLD" "$C_RESET" "$1"
}

ok() {
  printf "  %s✓%s %s\n" "$C_BLUE$C_BOLD" "$C_RESET" "$1"
}

warn() {
  printf "  %s!%s %s\n" "$C_ORANGE$C_BOLD" "$C_RESET" "$1" >&2
}

fail() {
  printf "  %s✗%s %s\n" "$C_ORANGE$C_BOLD" "$C_RESET" "$1" >&2
  exit 1
}

if [ "$(id -u)" -ne 0 ]; then
  fail "Please run this installer as root (curl -fsSL ... | sudo bash)"
fi

if [ "$(uname -s)" != "Linux" ]; then
  fail "Didvan server installer supports Linux only."
fi

RAW_ARCH="$(uname -m)"
case "$RAW_ARCH" in
  x86_64|amd64) ARCH="amd64" ;;
  aarch64|arm64) ARCH="arm64" ;;
  *) fail "Unsupported CPU architecture: $RAW_ARCH (supported: amd64, arm64)" ;;
esac

for dep in curl tar; do
  command -v "$dep" >/dev/null 2>&1 || fail "Missing required tool: $dep"
done

detect_github_token() {
  if [ -n "${GITHUB_TOKEN:-}" ]; then
    echo "$GITHUB_TOKEN"
    return 0
  fi
  if [ -n "${GH_TOKEN:-}" ]; then
    echo "$GH_TOKEN"
    return 0
  fi
  local cred_files=("$HOME/.git-credentials")
  if [ -n "${SUDO_USER:-}" ]; then
    local sudo_home
    sudo_home="$(getent passwd "$SUDO_USER" 2>/dev/null | cut -d: -f6 || true)"
    if [ -n "$sudo_home" ]; then
      cred_files+=("$sudo_home/.git-credentials")
    fi
  fi
  for f in "${cred_files[@]}"; do
    if [ -f "$f" ]; then
      local line tok
      line="$(grep -E 'github\.com' "$f" | head -n 1 || true)"
      if [ -n "$line" ]; then
        tok="$(printf '%s' "$line" | sed -E 's|^https?://[^:]+:([^@]+)@github\.com.*|\1|')"
        if [ -n "$tok" ] && [ "$tok" != "$line" ]; then
          echo "$tok"
          return 0
        fi
      fi
    fi
  done
  echo ""
}

GH_AUTH_TOKEN="$(detect_github_token)"

download_release_asset() {
  local repo="$1"
  local asset_name="$2"
  local out_file="$3"

  if [ -n "$GH_AUTH_TOKEN" ]; then
    local api_json asset_id
    api_json="$(curl -fsSL \
      -H "Authorization: Bearer ${GH_AUTH_TOKEN}" \
      -H "Accept: application/vnd.github+json" \
      "https://api.github.com/repos/${repo}/releases/latest" 2>/dev/null || true)"
    if [ -z "$api_json" ]; then
      api_json="$(curl -fsSL \
        -H "Authorization: Bearer ${GH_AUTH_TOKEN}" \
        -H "Accept: application/vnd.github+json" \
        "https://api.github.com/repos/${repo}/releases?per_page=1" 2>/dev/null || true)"
    fi
    asset_id="$(printf '%s' "$api_json" | tr ',' '\n' | awk -v name="\"name\":\"${asset_name}\"" '
      /"id":[0-9]+/ { id=$0; sub(/.*"id":/, "", id); sub(/[^0-9].*/, "", id) }
      index($0, name) > 0 { print id; exit }
    ' || true)"
    if [ -z "$asset_id" ] && command -v python3 >/dev/null 2>&1; then
      asset_id="$(printf '%s' "$api_json" | python3 -c '
import json, sys
target = sys.argv[1]
data = json.load(sys.stdin)
rel = data[0] if isinstance(data, list) and data else data
for a in rel.get("assets", []):
    if a.get("name") == target:
        print(a["id"])
        break
' "$asset_name" 2>/dev/null || true)"
    fi
    if [ -n "$asset_id" ]; then
      curl -fL --progress-bar \
        -H "Authorization: Bearer ${GH_AUTH_TOKEN}" \
        -H "Accept: application/octet-stream" \
        "https://api.github.com/repos/${repo}/releases/assets/${asset_id}" \
        -o "$out_file" \
        || fail "Failed to download ${asset_name} from ${repo} via GitHub API."
      return 0
    fi
  fi

  local public_url="https://github.com/${repo}/releases/latest/download/${asset_name}"
  curl -fL --progress-bar "$public_url" -o "$out_file" \
    || fail "Failed to download ${public_url}. If ${repo} is private, export GITHUB_TOKEN or store credentials in ~/.git-credentials and ensure a release is published."
}

rand_hex() {
  local bytes="$1"
  if command -v openssl >/dev/null 2>&1; then
    openssl rand -hex "$bytes"
  else
    head -c "$bytes" /dev/urandom | od -An -tx1 | tr -d ' \n'
  fi
}

rand_alnum() {
  local len="$1"
  if command -v openssl >/dev/null 2>&1; then
    openssl rand -base64 "$((len * 2))" | tr -dc 'A-Za-z0-9' | head -c "$len"
  else
    head -c "$((len * 2))" /dev/urandom | base64 | tr -dc 'A-Za-z0-9' | head -c "$len"
  fi
}

pick_random_port() {
  local port
  for _ in $(seq 1 60); do
    if command -v shuf >/dev/null 2>&1; then
      port="$(shuf -i 10000-60000 -n 1)"
    else
      port="$(( (RANDOM % 50000) + 10000 ))"
    fi
    if ! ss -tuln 2>/dev/null | grep -qE "[:.]${port}[[:space:]]"; then
      echo "$port"
      return 0
    fi
  done
  echo "18443"
}

printf "\n"
printf "%s%s  ╔══════════════════════════════════════════════════════╗%s\n" "$C_BLUE" "$C_BOLD" "$C_RESET"
printf "%s%s  ║%s  %s◈ DIDVAN INSTALLER%s  %sLinux %s%s                     %s%s║%s\n" \
  "$C_BLUE" "$C_BOLD" "$C_RESET" "$C_WHITE$C_BOLD" "$C_RESET" "$C_GREY" "$ARCH" "$C_RESET" "$C_BLUE" "$C_BOLD" "$C_RESET"
printf "%s%s  ╚══════════════════════════════════════════════════════╝%s\n\n" "$C_BLUE" "$C_BOLD" "$C_RESET"

TMP_DIR="$(mktemp -d)"
trap 'rm -rf "$TMP_DIR"' EXIT

mkdir -p "$DATA_DIR" "$CONFIG_DIR" "$ZURVAN_DIR"

DIDVAN_ASSET="didvan-linux-${ARCH}.tar.gz"
ZURVAN_ASSET="zurvan-linux-${ARCH}.tar.gz"

info "Downloading Didvan latest release (${DIDVAN_ASSET})..."
download_release_asset "$DIDVAN_REPO" "$DIDVAN_ASSET" "${TMP_DIR}/${DIDVAN_ASSET}"

info "Downloading Zurvan Core latest release (${ZURVAN_ASSET})..."
download_release_asset "$ZURVAN_REPO" "$ZURVAN_ASSET" "${TMP_DIR}/${ZURVAN_ASSET}"

mkdir -p "${TMP_DIR}/didvan" "${TMP_DIR}/zurvan"
tar -xzf "${TMP_DIR}/${DIDVAN_ASSET}" -C "${TMP_DIR}/didvan"
tar -xzf "${TMP_DIR}/${ZURVAN_ASSET}" -C "${TMP_DIR}/zurvan"

if systemctl is-active --quiet didvan.service 2>/dev/null; then
  info "Stopping running didvan.service for binary upgrade..."
  systemctl stop didvan.service
fi

info "Installing binaries to ${INSTALL_DIR}..."
install -m 755 "${TMP_DIR}/didvan/didvan-server" "${INSTALL_DIR}/didvan-server"
if [ -f "${TMP_DIR}/didvan/didvan-agent" ]; then
  install -m 755 "${TMP_DIR}/didvan/didvan-agent" "${INSTALL_DIR}/didvan-agent"
fi
if [ -f "${TMP_DIR}/didvan/didvan" ]; then
  install -m 755 "${TMP_DIR}/didvan/didvan" "${INSTALL_DIR}/didvan"
fi
install -m 755 "${TMP_DIR}/zurvan/zurvan" "${INSTALL_DIR}/zurvan"

FRESH_INSTALL="false"
if [ ! -f "$ENV_FILE" ]; then
  FRESH_INSTALL="true"
  PANEL_PORT="${DIDVAN_PORT:-$(pick_random_port)}"
  MASTER_KEY="${DIDVAN_MASTER_KEY:-$(rand_hex 32)}"
  PANEL_PATH="${DIDVAN_PANEL_PATH:-/$(rand_alnum 10 | tr '[:upper:]' '[:lower:]')}"
  umask 077
  cat > "$ENV_FILE" <<EOF
DIDVAN_LISTEN=0.0.0.0:${PANEL_PORT}
DIDVAN_PANEL_PATH=${PANEL_PATH}
DIDVAN_DATABASE_URL=sqlite://${DATA_DIR}/didvan.db
DIDVAN_MASTER_KEY=${MASTER_KEY}
DIDVAN_ZURVAN_BIN=${INSTALL_DIR}/zurvan
DIDVAN_ZURVAN_CONFIG=${ZURVAN_DIR}/config.toml
EOF
  chmod 600 "$ENV_FILE"
else
  PANEL_PORT="$(grep -E '^DIDVAN_LISTEN=' "$ENV_FILE" | head -n 1 | awk -F: '{print $NF}')"
  PANEL_PORT="${PANEL_PORT:-8443}"
  PANEL_PATH="$(grep -E '^DIDVAN_PANEL_PATH=' "$ENV_FILE" | head -n 1 | cut -d'=' -f2- || true)"
  PANEL_PATH="${PANEL_PATH:-/}"
fi

ADMIN_USER=""
ADMIN_PASS=""
if [ ! -f "${DATA_DIR}/didvan.db" ] || [ "$FRESH_INSTALL" = "true" ]; then
  ADMIN_USER="admin_$(rand_hex 3)"
  ADMIN_PASS="$(rand_alnum 20)"
  info "Generating local SuperAdmin credentials and initializing database..."
  "${INSTALL_DIR}/didvan-server" \
    --database-url "sqlite://${DATA_DIR}/didvan.db" \
    --init-only \
    --init-username "$ADMIN_USER" \
    --init-password "$ADMIN_PASS"
fi

set_env_var() {
  local key="$1"
  local val="$2"
  if grep -qE "^${key}=" "$ENV_FILE" 2>/dev/null; then
    sed -i "s|^${key}=.*|${key}=${val}|" "$ENV_FILE"
  else
    printf "%s=%s\n" "$key" "$val" >> "$ENV_FILE"
  fi
}

unset_env_var() {
  local key="$1"
  if grep -qE "^${key}=" "$ENV_FILE" 2>/dev/null; then
    sed -i "/^${key}=/d" "$ENV_FILE"
  fi
}

ensure_acme_sh() {
  if [ -x "${HOME}/.acme.sh/acme.sh" ]; then
    echo "${HOME}/.acme.sh/acme.sh"
    return 0
  fi
  if command -v acme.sh >/dev/null 2>&1; then
    command -v acme.sh
    return 0
  fi
  if ! command -v socat >/dev/null 2>&1; then
    if command -v apt-get >/dev/null 2>&1; then
      apt-get update -qq && apt-get install -y -qq socat >/dev/null 2>&1 || true
    elif command -v dnf >/dev/null 2>&1; then
      dnf install -y -q socat >/dev/null 2>&1 || true
    elif command -v yum >/dev/null 2>&1; then
      yum install -y -q socat >/dev/null 2>&1 || true
    fi
  fi
  info "Installing acme.sh for Let's Encrypt certificate issuance..."
  curl -fsSL https://get.acme.sh | sh -s -- --install-online >/dev/null 2>&1 || return 1
  if [ -x "${HOME}/.acme.sh/acme.sh" ]; then
    echo "${HOME}/.acme.sh/acme.sh"
    return 0
  fi
  return 1
}

issue_letsencrypt_cert() {
  local target="$1"
  local is_ip="$2"
  local cert_dir="${CONFIG_DIR}/certs"
  local cert_file="${cert_dir}/panel.crt"
  local key_file="${cert_dir}/panel.key"
  local acme_bin

  mkdir -p "$cert_dir"
  chmod 700 "$cert_dir"

  acme_bin="$(ensure_acme_sh || true)"
  if [ -z "$acme_bin" ]; then
    warn "Could not install acme.sh; continuing with HTTP."
    return 1
  fi

  "$acme_bin" --set-default-ca --server letsencrypt >/dev/null 2>&1 || true
  if [ "$is_ip" = "true" ]; then
    info "Requesting Let's Encrypt short-lived IP certificate for ${target} (port 80)..."
    if ! "$acme_bin" --issue --server letsencrypt --certificate-profile shortlived --standalone -d "$target" --keylength ec-256 --force; then
      warn "Let's Encrypt IP certificate issuance failed (ensure port 80 is reachable). Falling back to HTTP."
      return 1
    fi
  else
    info "Requesting Let's Encrypt certificate for domain ${target} (port 80)..."
    if ! "$acme_bin" --issue --server letsencrypt --standalone -d "$target" --keylength ec-256 --force; then
      warn "Let's Encrypt certificate issuance failed for ${target} (ensure DNS A/AAAA points here and port 80 is reachable). Falling back to HTTP."
      return 1
    fi
  fi

  if ! "$acme_bin" --install-cert -d "$target" --ecc \
    --fullchain-file "$cert_file" \
    --key-file "$key_file" \
    --reloadcmd "systemctl restart didvan.service 2>/dev/null || true"; then
    warn "Certificate install step failed; falling back to HTTP."
    return 1
  fi

  chmod 600 "$key_file"
  chmod 644 "$cert_file"
  set_env_var "DIDVAN_TLS_CERT" "$cert_file"
  set_env_var "DIDVAN_TLS_KEY" "$key_file"
  set_env_var "DIDVAN_SECURE_COOKIES" "true"
  set_env_var "DIDVAN_TLS_HOST" "$target"
  ok "Let's Encrypt HTTPS certificate installed for ${target}"
  return 0
}

SERVER_IP="$(curl -fsS --max-time 3 https://api.ipify.org 2>/dev/null || hostname -I 2>/dev/null | awk '{print $1}' || echo '127.0.0.1')"
PANEL_SCHEME="http"
PANEL_HOST="$SERVER_IP"

SSL_CHOICE="${DIDVAN_SSL_MODE:-}"
if [ -z "$SSL_CHOICE" ] && grep -qE '^DIDVAN_TLS_CERT=' "$ENV_FILE" 2>/dev/null; then
  EXISTING_CERT="$(grep -E '^DIDVAN_TLS_CERT=' "$ENV_FILE" | head -n 1 | cut -d'=' -f2-)"
  if [ -n "$EXISTING_CERT" ] && [ -f "$EXISTING_CERT" ]; then
    SSL_CHOICE="keep"
  fi
fi

if [ -z "$SSL_CHOICE" ] && [ -r /dev/tty ]; then
  printf "\n"
  printf "  %sPanel SSL / HTTPS Configuration%s\n" "$C_WHITE$C_BOLD" "$C_RESET"
  printf "  %s1)%s Continue without SSL (HTTP)\n" "$C_BLUE$C_BOLD" "$C_RESET"
  printf "  %s2)%s Issue Let's Encrypt HTTPS certificate for server IP (%s%s%s)\n" "$C_BLUE$C_BOLD" "$C_RESET" "$C_WHITE$C_BOLD" "$SERVER_IP" "$C_RESET"
  printf "  %s3)%s Enter a domain or subdomain and issue Let's Encrypt HTTPS certificate\n\n" "$C_BLUE$C_BOLD" "$C_RESET"
  printf "  %sSelect an option [1-3] (default 1):%s " "$C_WHITE$C_BOLD" "$C_RESET"
  read -r SSL_CHOICE < /dev/tty || SSL_CHOICE="1"
fi

case "${SSL_CHOICE:-1}" in
  keep)
    EXISTING_CERT="$(grep -E '^DIDVAN_TLS_CERT=' "$ENV_FILE" 2>/dev/null | head -n 1 | cut -d'=' -f2- || true)"
    if [ -n "$EXISTING_CERT" ] && [ -f "$EXISTING_CERT" ]; then
      PANEL_SCHEME="https"
      EXISTING_HOST="$(grep -E '^DIDVAN_TLS_HOST=' "$ENV_FILE" 2>/dev/null | head -n 1 | cut -d'=' -f2- || true)"
      PANEL_HOST="${EXISTING_HOST:-$SERVER_IP}"
      ok "Keeping existing HTTPS certificate (${EXISTING_CERT})"
    fi
    ;;
  2|ip)
    if issue_letsencrypt_cert "$SERVER_IP" "true"; then
      PANEL_SCHEME="https"
      PANEL_HOST="$SERVER_IP"
    else
      unset_env_var "DIDVAN_TLS_CERT"
      unset_env_var "DIDVAN_TLS_KEY"
      unset_env_var "DIDVAN_SECURE_COOKIES"
    fi
    ;;
  3|domain)
    TLS_DOMAIN="${DIDVAN_TLS_DOMAIN:-}"
    if [ -z "$TLS_DOMAIN" ] && [ -r /dev/tty ]; then
      printf "  %sEnter your domain or subdomain (e.g. panel.example.com):%s " "$C_WHITE$C_BOLD" "$C_RESET"
      read -r TLS_DOMAIN < /dev/tty || TLS_DOMAIN=""
    fi
    TLS_DOMAIN="$(printf '%s' "$TLS_DOMAIN" | tr -d '[:space:]')"
    if [ -n "$TLS_DOMAIN" ] && issue_letsencrypt_cert "$TLS_DOMAIN" "false"; then
      PANEL_SCHEME="https"
      PANEL_HOST="$TLS_DOMAIN"
    else
      if [ -z "$TLS_DOMAIN" ]; then
        warn "No domain entered; continuing with HTTP."
      fi
      unset_env_var "DIDVAN_TLS_CERT"
      unset_env_var "DIDVAN_TLS_KEY"
      unset_env_var "DIDVAN_SECURE_COOKIES"
    fi
    ;;
  *)
    if grep -qE '^DIDVAN_TLS_CERT=' "$ENV_FILE" 2>/dev/null && [ -z "${DIDVAN_SSL_MODE:-}" ]; then
      EXISTING_CERT="$(grep -E '^DIDVAN_TLS_CERT=' "$ENV_FILE" | head -n 1 | cut -d'=' -f2-)"
      if [ -n "$EXISTING_CERT" ] && [ -f "$EXISTING_CERT" ] && [ "${SSL_CHOICE:-}" != "1" ]; then
        PANEL_SCHEME="https"
        EXISTING_HOST="$(grep -E '^DIDVAN_TLS_HOST=' "$ENV_FILE" | head -n 1 | cut -d'=' -f2- || true)"
        PANEL_HOST="${EXISTING_HOST:-$SERVER_IP}"
      else
        unset_env_var "DIDVAN_TLS_CERT"
        unset_env_var "DIDVAN_TLS_KEY"
        unset_env_var "DIDVAN_SECURE_COOKIES"
      fi
    else
      unset_env_var "DIDVAN_TLS_CERT"
      unset_env_var "DIDVAN_TLS_KEY"
      unset_env_var "DIDVAN_SECURE_COOKIES"
    fi
    ;;
esac

if [ -d "/etc/systemd/system" ]; then
  if [ -f "${TMP_DIR}/didvan/didvan.service" ]; then
    install -m 644 "${TMP_DIR}/didvan/didvan.service" /etc/systemd/system/didvan.service
  else
    cat > /etc/systemd/system/didvan.service <<EOF
[Unit]
Description=Didvan Proxy Control Plane for Zurvan Core
After=network-online.target
Wants=network-online.target

[Service]
Type=simple
ExecStart=${INSTALL_DIR}/didvan-server
EnvironmentFile=-${ENV_FILE}
StateDirectory=didvan
Restart=always
RestartSec=3
NoNewPrivileges=true
PrivateTmp=true
ProtectSystem=strict
ReadWritePaths=${DATA_DIR} ${ZURVAN_DIR} ${CONFIG_DIR}

[Install]
WantedBy=multi-user.target
EOF
  fi
  systemctl daemon-reload
  systemctl enable --now didvan.service
fi

printf "\n"
printf "%s%s  ╔══════════════════════════════════════════════════════╗%s\n" "$C_BLUE" "$C_BOLD" "$C_RESET"
printf "%s%s  ║%s  %s✓ DIDVAN INSTALLED & RUNNING%s                       %s%s║%s\n" \
  "$C_BLUE" "$C_BOLD" "$C_RESET" "$C_WHITE$C_BOLD" "$C_RESET" "$C_BLUE" "$C_BOLD" "$C_RESET"
printf "%s%s  ╚══════════════════════════════════════════════════════╝%s\n\n" "$C_BLUE" "$C_BOLD" "$C_RESET"
printf "  %sPanel URL%s    %s%s://%s:%s%s%s\n" "$C_GREY" "$C_RESET" "$C_WHITE$C_BOLD" "$PANEL_SCHEME" "$PANEL_HOST" "$PANEL_PORT" "$PANEL_PATH" "$C_RESET"
if [ -n "$ADMIN_USER" ]; then
  printf "  %sUsername%s     %s%s%s\n" "$C_GREY" "$C_RESET" "$C_WHITE$C_BOLD" "$ADMIN_USER" "$C_RESET"
  printf "  %sPassword%s     %s%s%s\n" "$C_GREY" "$C_RESET" "$C_ORANGE$C_BOLD" "$ADMIN_PASS" "$C_RESET"
  printf "  %sNote%s         %sSave these credentials now — they are only shown once.%s\n" "$C_GREY" "$C_RESET" "$C_GREY" "$C_RESET"
fi
printf "\n  %sCLI Commands%s %sdidvan%s · %sdidvan status%s · %sdidvan restart%s · %sdidvan logs%s\n\n" \
  "$C_GREY" "$C_RESET" "$C_BLUE$C_BOLD" "$C_RESET" "$C_BLUE$C_BOLD" "$C_RESET" "$C_BLUE$C_BOLD" "$C_RESET" "$C_BLUE$C_BOLD" "$C_RESET"
