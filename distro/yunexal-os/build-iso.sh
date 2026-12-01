#!/bin/sh
set -eu

# Builds bootable hybrid BIOS+UEFI Yunexal OS ISO (`out/yunexal-os-0.6.0-beta.1-x86_64.iso`).
ROOT_DIR="$(CDPATH= cd -- "$(dirname -- "$0")/../.." && pwd)"
VERSION="${YUNEXAL_VERSION:-0.6.0-beta.1}"
ARCH="${ARCH:-x86_64}"
TRACK="${TRACK:-latest-stable}"
FLAVOR="${FLAVOR:-virt}"   # virt (~70 MB, KVM/Proxmox/VPS) | standard (~350 MB, bare-metal)
TARGET="${TARGET:-x86_64-unknown-linux-musl}"
SKIP_BUILD="${SKIP_BUILD:-0}"
ALPINE_MIRROR="${ALPINE_MIRROR:-https://dl-cdn.alpinelinux.org/alpine}"

WORK_DIR="${ROOT_DIR}/.build/yunexal-os"
OUT_DIR="${ROOT_DIR}/out"
ISO_NAME="yunexal-os-${VERSION}-${ARCH}.iso"
OUTPUT_ISO="${OUT_DIR}/${ISO_NAME}"
RELEASE_DIR="${ROOT_DIR}/target/${TARGET}/release"

require_cmd() {
    command -v "$1" >/dev/null 2>&1 || {
        echo "Missing required tool: $1" >&2
        exit 1
    }
}

require_cmd curl
require_cmd xorriso
require_cmd sha256sum
require_cmd tar

if [ "$SKIP_BUILD" != "1" ]; then
    echo "==> Step 1: Build embedded React + TypeScript UI and check SDK"
    (cd "${ROOT_DIR}/frontend" && npm run build)
    (cd "${ROOT_DIR}/sdk/ts" && npx --prefix ../../frontend tsc -p tsconfig.json)

    echo "==> Step 2: Build static musl binaries (yunexal-panel, yunexal-node, yunexal-setup)"
    TARGETS="${TARGET}" BINS="yunexal-panel yunexal-node yunexal-setup" \
        "${ROOT_DIR}/scripts/release/build-musl.sh"
fi

echo "==> Step 3: Fetch & verify base Alpine ${FLAVOR} ISO (${TRACK}/${ARCH})"
mkdir -p "${WORK_DIR}/base" "${WORK_DIR}/tree" "${OUT_DIR}"
BASE_URL="${ALPINE_MIRROR}/${TRACK}/releases/${ARCH}/"
BASE_ISO="$(curl -fsSL "${BASE_URL}" | grep -Eo "alpine-${FLAVOR}-[0-9]+\.[0-9]+\.[0-9]+-${ARCH}\.iso" | sort -Vu | tail -n1)"
if [ -z "$BASE_ISO" ]; then
    echo "Failed to resolve Alpine ${FLAVOR} ISO from ${BASE_URL}" >&2
    exit 1
fi
if [ ! -f "${WORK_DIR}/base/${BASE_ISO}" ]; then
    curl -fL "${BASE_URL}${BASE_ISO}" -o "${WORK_DIR}/base/${BASE_ISO}"
    curl -fL "${BASE_URL}${BASE_ISO}.sha256" -o "${WORK_DIR}/base/${BASE_ISO}.sha256"
    (cd "${WORK_DIR}/base" && sha256sum -c "${BASE_ISO}.sha256")
fi

echo "==> Step 4: Extract base ISO and inject Yunexal OS overlay"
rm -rf "${WORK_DIR}/tree"
mkdir -p "${WORK_DIR}/tree"
xorriso -osirrox on -indev "${WORK_DIR}/base/${BASE_ISO}" -extract / "${WORK_DIR}/tree" >/dev/null
chmod -R u+w "${WORK_DIR}/tree"

KERNEL_FLAVOR="lts"
[ -f "${WORK_DIR}/tree/boot/vmlinuz-virt" ] && KERNEL_FLAVOR="virt"

YUNEXAL_RELEASE_DIR="${RELEASE_DIR}" \
    sh "${ROOT_DIR}/distro/yunexal-os/genapkovl-yunexal-os.sh" "yunexal-os" "${WORK_DIR}/tree"

echo "==> Step 5: Configure GRUB (UEFI) & syslinux (BIOS) boot menus (kernel=${KERNEL_FLAVOR})"
cat > "${WORK_DIR}/tree/boot/grub/grub.cfg" <<EOF
set timeout=3
set default=0

menuentry "Yunexal OS ${VERSION} Installer (VGA)" {
    linux /boot/vmlinuz-${KERNEL_FLAVOR} modules=loop,squashfs,sd-mod,usb-storage quiet console=tty1
    initrd /boot/initramfs-${KERNEL_FLAVOR}
}

menuentry "Yunexal OS ${VERSION} Installer (Serial ttyS0)" {
    linux /boot/vmlinuz-${KERNEL_FLAVOR} modules=loop,squashfs,sd-mod,usb-storage console=tty0 console=ttyS0,115200n8
    initrd /boot/initramfs-${KERNEL_FLAVOR}
}
EOF

cat > "${WORK_DIR}/tree/boot/syslinux/syslinux.cfg" <<EOF
TIMEOUT 30
PROMPT 1
DEFAULT yunexal

LABEL yunexal
MENU LABEL Yunexal OS ${VERSION} Installer (VGA)
KERNEL /boot/vmlinuz-${KERNEL_FLAVOR}
INITRD /boot/initramfs-${KERNEL_FLAVOR}
FDTDIR /boot/dtbs-${KERNEL_FLAVOR}
APPEND modules=loop,squashfs,sd-mod,usb-storage quiet console=tty1

LABEL serial
MENU LABEL Yunexal OS ${VERSION} Installer (Serial ttyS0)
KERNEL /boot/vmlinuz-${KERNEL_FLAVOR}
INITRD /boot/initramfs-${KERNEL_FLAVOR}
FDTDIR /boot/dtbs-${KERNEL_FLAVOR}
APPEND modules=loop,squashfs,sd-mod,usb-storage console=tty0 console=ttyS0,115200n8
EOF

echo "==> Step 6: Repack hybrid BIOS + UEFI ISO via xorriso"
rm -f "${OUTPUT_ISO}"
xorriso -as mkisofs \
    -iso-level 3 \
    -full-iso9660-filenames \
    -volid "YUNEXAL_OS" \
    -output "${OUTPUT_ISO}" \
    -isohybrid-mbr "${WORK_DIR}/tree/boot/syslinux/isohdpfx.bin" \
    -c boot/syslinux/boot.cat \
    -b boot/syslinux/isolinux.bin \
        -no-emul-boot -boot-load-size 4 -boot-info-table \
    -eltorito-alt-boot \
    -e boot/grub/efi.img \
        -no-emul-boot \
    -isohybrid-gpt-basdat \
    -J -R \
    "${WORK_DIR}/tree"

(cd "${OUT_DIR}" && sha256sum "${ISO_NAME}" > "${ISO_NAME}.sha256")
ls -lh "${OUTPUT_ISO}" "${OUTPUT_ISO}.sha256"
cat "${OUTPUT_ISO}.sha256"
