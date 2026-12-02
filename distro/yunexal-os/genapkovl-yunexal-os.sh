#!/bin/sh
set -eu

# Generates `yunexal-os.apkovl.tar.gz` overlay for the Yunexal OS Live ISO.
HOSTNAME="${1:-yunexal-os}"
ROOT_DIR="$(CDPATH= cd -- "$(dirname -- "$0")/../.." && pwd)"
RELEASE_DIR="${YUNEXAL_RELEASE_DIR:-$ROOT_DIR/target/x86_64-unknown-linux-musl/release}"
OUT_DIR="${2:-$(pwd)}"

for b in yunexal-panel yunexal-node yunexal-setup; do
    if [ ! -f "${RELEASE_DIR}/${b}" ]; then
        echo "Missing musl binary: ${RELEASE_DIR}/${b}" >&2
        exit 1
    fi
done

tmp="$(mktemp -d)"
cleanup() { rm -rf "$tmp"; }
trap cleanup EXIT

rc_add() {
    mkdir -p "$tmp/etc/runlevels/$2"
    ln -sf "/etc/init.d/$1" "$tmp/etc/runlevels/$2/$1"
}

mkdir -p \
    "$tmp/etc/network" \
    "$tmp/etc/apk" \
    "$tmp/etc/local.d" \
    "$tmp/opt/yunexal-os/bin" \
    "$tmp/opt/yunexal-os/initd" \
    "$tmp/usr/local/sbin" \
    "$tmp/usr/local/bin"

echo "$HOSTNAME" > "$tmp/etc/hostname"
cat > "$tmp/etc/os-release" <<'EOF'
NAME="Yunexal OS Live Installer"
VERSION="0.6.0-beta.1"
VERSION_ID="0.6.0-beta.1"
ID=yunexal
ID_LIKE=alpine
PRETTY_NAME="Yunexal OS 0.6.0-beta.1 Live Installer (Alpine musl)"
EOF

: > "$tmp/etc/issue"

cat > "$tmp/etc/motd" <<'EOF'
Yunexal OS 0.6.0-beta.1 Live Environment
Run 'yunexal-os-installer' to start the interactive installer.
EOF

cat > "$tmp/etc/network/interfaces" <<'EOF'
auto lo
iface lo inet loopback
EOF

# Bring up Ethernet + DHCP asynchronously so live boot never blocks tty1 installer startup.
cat > "$tmp/etc/local.d/10-bg-net.start" <<'EOF'
#!/bin/sh
(
    ip link set lo up 2>/dev/null || true
    for _i in /sys/class/net/*; do
        _n="${_i##*/}"
        [ "$_n" = "lo" ] && continue
        ip link set "$_n" up 2>/dev/null || true
        udhcpc -b -q -i "$_n" >/dev/null 2>&1 || true
    done
) &
EOF
chmod 0755 "$tmp/etc/local.d/10-bg-net.start"

cat > "$tmp/etc/apk/repositories" <<'EOF'
https://dl-cdn.alpinelinux.org/alpine/latest-stable/main
https://dl-cdn.alpinelinux.org/alpine/latest-stable/community
EOF

# Embed all 3 static musl binaries + OpenRC init scripts + nginx config + yunexal-ctl
cp "${RELEASE_DIR}/yunexal-panel" "$tmp/opt/yunexal-os/bin/yunexal-panel"
cp "${RELEASE_DIR}/yunexal-node"  "$tmp/opt/yunexal-os/bin/yunexal-node"
cp "${RELEASE_DIR}/yunexal-setup" "$tmp/opt/yunexal-os/bin/yunexal-setup"
chmod 0755 "$tmp/opt/yunexal-os/bin/"*

cp "${ROOT_DIR}/distro/alpine/yunexal-panel.initd"  "$tmp/opt/yunexal-os/initd/yunexal-panel.initd"
cp "${ROOT_DIR}/distro/alpine/yunexal-node.initd"   "$tmp/opt/yunexal-os/initd/yunexal-node.initd"
cp "${ROOT_DIR}/distro/alpine/yunexal-podman.initd" "$tmp/opt/yunexal-os/initd/yunexal-podman.initd"
cp "${ROOT_DIR}/distro/alpine/nginx-yunexal.conf"   "$tmp/opt/yunexal-os/nginx-yunexal.conf"
cp "${ROOT_DIR}/distro/alpine/yunexal-ctl"          "$tmp/opt/yunexal-os/yunexal-ctl"
chmod 0755 "$tmp/opt/yunexal-os/initd/"* "$tmp/opt/yunexal-os/yunexal-ctl"

cp "${ROOT_DIR}/distro/yunexal-os/yunexal-os-installer.sh" "$tmp/usr/local/sbin/yunexal-os-installer"
chmod 0755 "$tmp/usr/local/sbin/yunexal-os-installer"

cat > "$tmp/etc/inittab" <<'EOF'
::sysinit:/sbin/openrc sysinit
::sysinit:/sbin/openrc boot
::wait:/sbin/openrc default

::ctrlaltdel:/sbin/reboot

tty1::respawn:/sbin/getty -n -l /usr/local/sbin/yunexal-os-installer 38400 tty1
tty2::respawn:/sbin/getty 38400 tty2
tty3::respawn:/sbin/getty 38400 tty3
ttyS0::respawn:/sbin/getty -n -l /usr/local/sbin/yunexal-os-installer 115200 ttyS0

::shutdown:/sbin/openrc shutdown
EOF

rc_add devfs sysinit
rc_add dmesg sysinit
rc_add mdev sysinit
rc_add hwdrivers sysinit
rc_add modloop sysinit

rc_add hwclock boot
rc_add modules boot
rc_add sysctl boot
rc_add hostname boot
rc_add bootmisc boot
rc_add syslog boot

rc_add local default

rc_add mount-ro shutdown
rc_add killprocs shutdown
rc_add savecache shutdown

mkdir -p "$OUT_DIR"
tar -C "$tmp" -czf "${OUT_DIR}/${HOSTNAME}.apkovl.tar.gz" etc opt usr
echo "Generated overlay: ${OUT_DIR}/${HOSTNAME}.apkovl.tar.gz"
