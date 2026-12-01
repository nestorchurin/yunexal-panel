#!/bin/sh
set -eu

ROOT_DIR="$(CDPATH= cd -- "$(dirname -- "$0")/../.." && pwd)"
TARGET="${TARGET:-x86_64-unknown-linux-musl}"
OUT_DIR="${ROOT_DIR}/out"
STAGE_DIR="${OUT_DIR}/yunexal-panel-alpine-openrc"
ARCHIVE="${OUT_DIR}/yunexal-panel-alpine-openrc-x86_64.tar.gz"

echo "==> Building React + TypeScript SPA"
(cd "${ROOT_DIR}/frontend" && npm run build)

echo "==> Typechecking @yunexal/panel-sdk"
(cd "${ROOT_DIR}/sdk/ts" && npx --prefix ../../frontend tsc -p tsconfig.json)

echo "==> Building static musl binaries (${TARGET})"
TARGETS="${TARGET}" "${ROOT_DIR}/scripts/release/build-musl.sh"

echo "==> Packaging Alpine + OpenRC bundle"
rm -rf "${STAGE_DIR}"
mkdir -p "${STAGE_DIR}"
cp "${ROOT_DIR}/target/${TARGET}/release/yunexal-panel" "${STAGE_DIR}/yunexal-panel"
cp "${ROOT_DIR}/target/${TARGET}/release/yunexal-node" "${STAGE_DIR}/yunexal-node"
cp "${ROOT_DIR}/target/${TARGET}/release/yunexal-setup" "${STAGE_DIR}/yunexal-setup"
cp "${ROOT_DIR}/distro/alpine/yunexal-panel.initd" "${STAGE_DIR}/yunexal-panel.initd"
cp "${ROOT_DIR}/distro/alpine/yunexal-node.initd" "${STAGE_DIR}/yunexal-node.initd"
cp "${ROOT_DIR}/distro/alpine/yunexal-podman.initd" "${STAGE_DIR}/yunexal-podman.initd"
cp "${ROOT_DIR}/distro/alpine/yunexal-ctl" "${STAGE_DIR}/yunexal-ctl"
cp "${ROOT_DIR}/distro/alpine/nginx-yunexal.conf" "${STAGE_DIR}/nginx-yunexal.conf"
cp "${ROOT_DIR}/distro/alpine/install-alpine.sh" "${STAGE_DIR}/install-alpine.sh"
chmod +x "${STAGE_DIR}/yunexal-panel" "${STAGE_DIR}/yunexal-node" "${STAGE_DIR}/yunexal-setup" \
         "${STAGE_DIR}/yunexal-panel.initd" "${STAGE_DIR}/yunexal-node.initd" \
         "${STAGE_DIR}/yunexal-podman.initd" "${STAGE_DIR}/yunexal-ctl" \
         "${STAGE_DIR}/install-alpine.sh"

tar -C "${OUT_DIR}" -czf "${ARCHIVE}" "$(basename "${STAGE_DIR}")"
(cd "${OUT_DIR}" && sha256sum "$(basename "${ARCHIVE}")" > SHA256SUMS.txt)

echo "==> Built: ${ARCHIVE}"
cat "${OUT_DIR}/SHA256SUMS.txt"
