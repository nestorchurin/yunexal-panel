#!/bin/sh
set -eu

# Alpine Linux + OpenRC installer for Yunexal 2.0 (Panel / Node / Hybrid / Lite; Docker or Podman)
BUNDLE_DIR="$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)"
INSTALL_DIR="${YUNEXAL_HOME:-/opt/yunexal-panel}"
PROFILE="${YUNEXAL_PROFILE:-lite}"       # panel | node | hybrid | lite
ENGINE="${YUNEXAL_ENGINE:-docker}"       # docker | podman
PANEL_PORT="${PANEL_PORT:-3000}"

if [ "$(id -u)" -ne 0 ]; then
    echo "Run as root." >&2
    exit 1
fi

echo "==> Installing Yunexal base packages (profile=${PROFILE}, engine=${ENGINE})"
apk update
apk add --no-cache iptables iproute2 util-linux coreutils curl ca-certificates openssl sqlite

if [ "${PROFILE}" != "node" ]; then
    apk add --no-cache nginx
    rc-update add nginx default >/dev/null 2>&1 || true
fi

if [ "${PROFILE}" != "panel" ]; then
    if [ "${ENGINE}" = "podman" ]; then
        apk add --no-cache podman crun slirp4netns fuse-overlayfs
        install -m 0755 "${BUNDLE_DIR}/yunexal-podman.initd" /etc/init.d/yunexal-podman
        rc-update add yunexal-podman default >/dev/null 2>&1 || true
        rc-service yunexal-podman restart || rc-service yunexal-podman start
    else
        apk add --no-cache docker docker-cli docker-cli-compose
        rc-update add docker default >/dev/null 2>&1 || true
        rc-service docker start || true
    fi
fi

echo "==> Installing musl binaries into ${INSTALL_DIR}"
mkdir -p "${INSTALL_DIR}" /var/lib/yunexal/volumes
install -m 0755 "${BUNDLE_DIR}/yunexal-panel" "${INSTALL_DIR}/yunexal-panel"
install -m 0755 "${BUNDLE_DIR}/yunexal-node" "${INSTALL_DIR}/yunexal-node"
install -m 0755 "${BUNDLE_DIR}/yunexal-setup" "${INSTALL_DIR}/yunexal-setup"
install -m 0755 "${BUNDLE_DIR}/yunexal-ctl" /usr/local/bin/yunexal-ctl

if [ "${PROFILE}" != "node" ]; then
    if [ ! -f "${INSTALL_DIR}/.env" ]; then
        COOKIE_SECRET="$(openssl rand -hex 64)"
        cat > "${INSTALL_DIR}/.env" <<EOF
PANEL_PORT=${PANEL_PORT}
PANEL_MODE=${PROFILE}
CONTAINER_ENGINE=${ENGINE}
COOKIE_SECRET=${COOKIE_SECRET}
EOF
        chmod 0600 "${INSTALL_DIR}/.env"
        echo "==> Generated ${INSTALL_DIR}/.env (mode 0600)"
    fi

    install -m 0755 "${BUNDLE_DIR}/yunexal-panel.initd" /etc/init.d/yunexal-panel
    rc-update add yunexal-panel default >/dev/null 2>&1 || true

    rm -f /etc/nginx/http.d/default.conf
    install -m 0644 "${BUNDLE_DIR}/nginx-yunexal.conf" /etc/nginx/http.d/yunexal-panel.conf
    nginx -t
    rc-service nginx restart || rc-service nginx start
    rc-service yunexal-panel restart || rc-service yunexal-panel start
fi

if [ "${PROFILE}" = "node" ] || [ "${PROFILE}" = "hybrid" ]; then
    install -m 0755 "${BUNDLE_DIR}/yunexal-node.initd" /etc/init.d/yunexal-node
    rc-update add yunexal-node default >/dev/null 2>&1 || true
    if [ -f "${INSTALL_DIR}/node.env" ]; then
        rc-service yunexal-node restart || rc-service yunexal-node start
    else
        echo "==> Note: place node config in ${INSTALL_DIR}/node.env and run: rc-service yunexal-node start"
    fi
fi

echo "==> Done. Run 'yunexal-ctl status' to inspect active services."
