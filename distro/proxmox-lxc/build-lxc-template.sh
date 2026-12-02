#!/bin/sh
set -eu

# Builds a Proxmox-ready Alpine OpenRC LXC rootfs template tarball:
#   yunexal-lxc-alpine-<version>-<arch>.tar.xz
# Usage:
#   ./distro/proxmox-lxc/build-lxc-template.sh <version> <arch> <musl_release_dir> <out_dir>
ROOT_DIR="$(CDPATH= cd -- "$(dirname -- "$0")/../.." && pwd)"
VERSION="${1:-0.6.0-beta.1}"
ARCH="${2:-x86_64}"
RELEASE_DIR="${3:-$ROOT_DIR/target/${ARCH}-unknown-linux-musl/release}"
OUT_DIR="${4:-$ROOT_DIR/out}"
ALPINE_MIRROR="${ALPINE_MIRROR:-https://dl-cdn.alpinelinux.org/alpine}"
ALPINE_TRACK="${ALPINE_TRACK:-latest-stable}"
CACHE_DIR="${ROOT_DIR}/.build/lxc-base"

for bin in yunexal-panel yunexal-node yunexal-setup; do
    if [ ! -f "${RELEASE_DIR}/${bin}" ]; then
        echo "Missing musl binary for LXC template: ${RELEASE_DIR}/${bin}" >&2
        exit 1
    fi
done

mkdir -p "${CACHE_DIR}" "${OUT_DIR}"

BASE_URL="${ALPINE_MIRROR}/${ALPINE_TRACK}/releases/${ARCH}/"
MINIROOTFS="$(curl -fsSL "${BASE_URL}" | grep -Eo "alpine-minirootfs-[0-9]+\.[0-9]+\.[0-9]+-${ARCH}\.tar\.gz" | sort -Vu | tail -n1)"
if [ -z "${MINIROOTFS}" ]; then
    echo "Failed to resolve Alpine minirootfs for ${ARCH} from ${BASE_URL}" >&2
    exit 1
fi

if [ ! -f "${CACHE_DIR}/${MINIROOTFS}" ]; then
    echo "==> Fetching ${MINIROOTFS}"
    curl -fL "${BASE_URL}${MINIROOTFS}" -o "${CACHE_DIR}/${MINIROOTFS}"
    curl -fL "${BASE_URL}${MINIROOTFS}.sha256" -o "${CACHE_DIR}/${MINIROOTFS}.sha256"
    (cd "${CACHE_DIR}" && sha256sum -c "${MINIROOTFS}.sha256")
fi

WORK="$(mktemp -d)"
cleanup() { rm -rf "${WORK}"; }
trap cleanup EXIT

tar -xzf "${CACHE_DIR}/${MINIROOTFS}" -C "${WORK}"

# Inject Yunexal OS branding, static musl binaries, OpenRC init scripts, nginx config, and firstboot bootstrapper
mkdir -p \
    "${WORK}/opt/yunexal-panel" \
    "${WORK}/var/lib/yunexal/volumes" \
    "${WORK}/etc/init.d" \
    "${WORK}/etc/nginx/http.d" \
    "${WORK}/etc/local.d" \
    "${WORK}/etc/runlevels/default" \
    "${WORK}/usr/local/bin"

cp "${RELEASE_DIR}/yunexal-panel" "${WORK}/opt/yunexal-panel/yunexal-panel"
cp "${RELEASE_DIR}/yunexal-node"  "${WORK}/opt/yunexal-panel/yunexal-node"
cp "${RELEASE_DIR}/yunexal-setup" "${WORK}/opt/yunexal-panel/yunexal-setup"
cp "${ROOT_DIR}/distro/alpine/yunexal-ctl" "${WORK}/usr/local/bin/yunexal-ctl"
cp "${ROOT_DIR}/distro/alpine/yunexal-panel.initd"  "${WORK}/etc/init.d/yunexal-panel"
cp "${ROOT_DIR}/distro/alpine/yunexal-node.initd"   "${WORK}/etc/init.d/yunexal-node"
cp "${ROOT_DIR}/distro/alpine/yunexal-podman.initd" "${WORK}/etc/init.d/yunexal-podman"
cp "${ROOT_DIR}/distro/alpine/nginx-yunexal.conf"   "${WORK}/etc/nginx/http.d/yunexal-panel.conf"
cp "${ROOT_DIR}/distro/alpine/install-alpine.sh"    "${WORK}/opt/yunexal-panel/install-alpine.sh"

chmod 0755 \
    "${WORK}/opt/yunexal-panel/yunexal-panel" \
    "${WORK}/opt/yunexal-panel/yunexal-node" \
    "${WORK}/opt/yunexal-panel/yunexal-setup" \
    "${WORK}/opt/yunexal-panel/install-alpine.sh" \
    "${WORK}/usr/local/bin/yunexal-ctl" \
    "${WORK}/etc/init.d/yunexal-panel" \
    "${WORK}/etc/init.d/yunexal-node" \
    "${WORK}/etc/init.d/yunexal-podman"

cat > "${WORK}/etc/os-release" <<EOF
NAME="Yunexal OS LXC"
VERSION="${VERSION}"
VERSION_ID="${VERSION}"
ID=yunexal
ID_LIKE=alpine
PRETTY_NAME="Yunexal OS ${VERSION} LXC Template (Alpine OpenRC · ${ARCH})"
EOF

cat > "${WORK}/etc/motd" <<EOF
Yunexal OS ${VERSION} Proxmox LXC Template (${ARCH})
First-boot setup:
  YUNEXAL_PROFILE=lite YUNEXAL_ENGINE=docker sh /opt/yunexal-panel/install-alpine.sh
  # or choose YUNEXAL_PROFILE=panel|node|hybrid and YUNEXAL_ENGINE=docker|podman
EOF

cat > "${WORK}/etc/local.d/00-yunexal-firstboot.start" <<'EOF'
#!/bin/sh
# On first container boot, generate .env if missing and ensure runtime packages if online.
if [ ! -f /opt/yunexal-panel/.env ] && command -v openssl >/dev/null 2>&1; then
    COOKIE_SECRET="$(openssl rand -hex 64)"
    cat > /opt/yunexal-panel/.env <<ENV
PANEL_PORT=3000
PANEL_MODE=lite
CONTAINER_ENGINE=auto
COOKIE_SECRET=${COOKIE_SECRET}
ENV
    chmod 0600 /opt/yunexal-panel/.env
fi
EOF
chmod 0755 "${WORK}/etc/local.d/00-yunexal-firstboot.start"

OUT_FILE="${OUT_DIR}/yunexal-lxc-alpine-${VERSION}-${ARCH}.tar.xz"
tar -C "${WORK}" --numeric-owner -cJf "${OUT_FILE}" .
echo "==> Built Proxmox LXC template: ${OUT_FILE}"
