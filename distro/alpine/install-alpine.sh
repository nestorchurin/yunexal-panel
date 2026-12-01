#!/bin/sh
set -eu

# Alpine Linux + OpenRC installer for Yunexal Panel (static musl binaries)
BUNDLE_DIR="$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)"
INSTALL_DIR="${YUNEXAL_HOME:-/opt/yunexal-panel}"
PANEL_PORT="${PANEL_PORT:-3000}"

if [ "$(id -u)" -ne 0 ]; then
    echo "Run as root." >&2
    exit 1
fi

echo "==> Installing Alpine runtime dependencies"
apk update
apk add --no-cache docker docker-cli nginx iptables iproute2 util-linux coreutils curl ca-certificates openssl

echo "==> Enabling base OpenRC services (docker, nginx)"
rc-update add docker default >/dev/null 2>&1 || true
rc-update add nginx default >/dev/null 2>&1 || true
rc-service docker start || true

echo "==> Installing binaries into ${INSTALL_DIR}"
mkdir -p "${INSTALL_DIR}"
install -m 0755 "${BUNDLE_DIR}/yunexal-panel" "${INSTALL_DIR}/yunexal-panel"
install -m 0755 "${BUNDLE_DIR}/yunexal-setup" "${INSTALL_DIR}/yunexal-setup"

if [ ! -f "${INSTALL_DIR}/.env" ]; then
    COOKIE_SECRET="$(openssl rand -hex 64)"
    cat > "${INSTALL_DIR}/.env" <<EOF
PANEL_PORT=${PANEL_PORT}
COOKIE_SECRET=${COOKIE_SECRET}
EOF
    chmod 0600 "${INSTALL_DIR}/.env"
    echo "==> Generated ${INSTALL_DIR}/.env (mode 0600)"
fi

echo "==> Configuring OpenRC service and nginx"
install -m 0755 "${BUNDLE_DIR}/yunexal-panel.initd" /etc/init.d/yunexal-panel
rc-update add yunexal-panel default >/dev/null 2>&1 || true

rm -f /etc/nginx/http.d/default.conf
install -m 0644 "${BUNDLE_DIR}/nginx-yunexal.conf" /etc/nginx/http.d/yunexal-panel.conf
nginx -t
rc-service nginx restart || rc-service nginx start
rc-service yunexal-panel restart || rc-service yunexal-panel start

echo "==> Done. Yunexal Panel is active via OpenRC (yunexal-panel + nginx + docker)."
