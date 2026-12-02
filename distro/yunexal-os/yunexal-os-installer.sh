#!/bin/sh
# Yunexal OS Interactive Installer (Alpine musl + OpenRC)
# Runs on tty1 / ttyS0 from Live ISO, or standalone via SSH.
set -e

stty sane 2>/dev/null || true
export PATH="/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin"

VERSION="0.6.0-beta.1"
INSTALL_SRC="/opt/yunexal-os"

# ── ANSI Palette (Industrial Control Plane) ───────────────────────────────────
C_ACC='\033[1;34m'
C_WHT='\033[1;37m'
C_OK='\033[0;32m'
C_WRN='\033[1;33m'
C_ERR='\033[0;31m'
C_DIM='\033[2m'
C_RST='\033[0m'

# ── State defaults ────────────────────────────────────────────────────────────
LANG_CODE="en"
KEYMAP="us"
TIMEZONE="UTC"
PROFILE="lite"             # panel | node | hybrid | lite
ENGINE="docker"            # docker | podman | none
DATA_FS="ext4"             # ext4 | xfs | btrfs
TARGET_DISK=""
HOSTNAME_VAL="yunexal-os"
NET_IFACE=""
NET_MODE="dhcp"            # dhcp | static
NET_IP=""
NET_GW=""
NET_DNS="1.1.1.1 8.8.8.8"
ROOT_PASS=""
SSH_PUBKEY=""
PANEL_ADMIN_USER="admin"
PANEL_ADMIN_PASS=""
PANEL_PORT="3000"
NODE_PANEL_URL=""
NODE_UID_VAL=""
NODE_TOKEN_VAL=""
NODE_CONN_MODE="tunnel"    # tunnel | direct
NODE_LISTEN_PORT="8443"

_ESC="$(printf '\033')"

# ── i18n helper (English default, Ukrainian optional) ─────────────────────────
tr_msg() {
    _en="$1"
    _uk="${2:-$1}"
    if [ "$LANG_CODE" = "uk" ]; then
        printf "%s" "$_uk"
    else
        printf "%s" "$_en"
    fi
}

hr() { printf "${C_DIM}──────────────────────────────────────────────────────────────────${C_RST}\n"; }

header() {
    clear 2>/dev/null || true
    printf "\n"
    printf "${C_ACC}  YUNEXAL OS INSTALLER${C_RST}  ${C_DIM}v%s · Alpine musl · OpenRC · x86_64 · Ctrl+Alt+F2 shell${C_RST}\n" "$VERSION"
    hr
    printf "\n"
}

step_banner() {
    _num="$1"; _tot="$2"; _title="$3"
    printf "  ${C_DIM}[Step %s/%s]${C_RST} ${C_WHT}%s${C_RST}" "$_num" "$_tot" "$_title"
    [ "$_num" -gt 1 ] && printf "  ${C_DIM}(type 'b' for back)${C_RST}"
    printf "\n\n"
}

ask() {
    _prompt="$1"
    _default="$2"
    if [ -n "$_default" ]; then
        printf "  ${C_ACC}%s${C_RST} [${C_WHT}%s${C_RST}]: " "$_prompt" "$_default"
    else
        printf "  ${C_ACC}%s${C_RST}: " "$_prompt"
    fi
    IFS= read -r REPLY || REPLY=""
    [ -z "$REPLY" ] && REPLY="$_default"
}

ask_secret() {
    _prompt="$1"
    printf "  ${C_ACC}%s${C_RST}: " "$_prompt"
    stty -echo 2>/dev/null || true
    IFS= read -r REPLY || REPLY=""
    stty echo 2>/dev/null || true
    printf "\n"
}

is_back() {
    [ "$REPLY" = "b" ] || [ "$REPLY" = "B" ] || [ "$REPLY" = "$_ESC" ]
}

# ── Hardware & Disk inspection ────────────────────────────────────────────────
part_dev() {
    case "$1" in
        *[0-9]) printf "%sp%s" "$1" "$2" ;;
        *)      printf "%s%s" "$1" "$2" ;;
    esac
}

list_disks() {
    for _d in /sys/block/*/; do
        _name="${_d%/}"; _name="${_name##*/}"
        case "$_name" in loop*|ram*|sr*|fd*|md*|dm*|zram*) continue ;; esac
        [ -b "/dev/$_name" ] || continue
        _sec="$(cat "$_d/size" 2>/dev/null || echo 0)"
        [ "$_sec" -gt 0 ] 2>/dev/null || continue
        _gib=$(( (_sec * 512) / 1073741824 ))
        _model="$(cat "$_d/device/model" 2>/dev/null | tr -s ' ' | sed 's/^ //;s/ $//' || echo "Disk")"
        printf "/dev/%s|%s GiB|%s\n" "$_name" "$_gib" "${_model:-Block device}"
    done
}

first_net_iface() {
    for _i in /sys/class/net/*; do
        _n="${_i##*/}"
        [ "$_n" = "lo" ] && continue
        case "$_n" in docker*|podman*|veth*|br-*|cni-*) continue ;; esac
        printf "%s" "$_n"
        return 0
    done
    printf "eth0"
}

# ── Step 1: Language, Keyboard, Timezone ──────────────────────────────────────
step_locale() {
    header
    step_banner 1 7 "Language, Keyboard & Timezone"
    printf "  1) English (default)\n"
    printf "  2) Українська\n\n"
    ask "Select language [1-2]" "1"
    case "$REPLY" in
        2|uk|ua) LANG_CODE="uk" ;;
        *)       LANG_CODE="en" ;;
    esac

    printf "\n"
    ask "$(tr_msg 'Keyboard layout (us, ua, de, gb)' 'Розкладка клавіатури (us, ua, de, gb)')" "$KEYMAP"
    KEYMAP="$REPLY"
    ask "$(tr_msg 'Timezone (e.g. UTC, Europe/Kyiv)' 'Часовий пояс (напр. UTC, Europe/Kyiv)')" "$TIMEZONE"
    TIMEZONE="$REPLY"
    return 0
}

# ── Step 2: Deployment Profile ────────────────────────────────────────────────
step_profile() {
    while true; do
        header
        step_banner 2 7 "$(tr_msg 'Installation Profile' 'Профіль встановлення')"
        printf "  ${C_WHT}1) Panel only${C_RST}\n"
        printf "     ${C_DIM}%s${C_RST}\n\n" \
            "$(tr_msg 'Control Plane web UI + API + SDK. Connects remote Yunexal Nodes; no local container runtime.' 'Лише панель керування (UI + API + SDK). Підключає зовнішні ноди; локальний контейнерний рушій не потрібен.')"

        printf "  ${C_WHT}2) Node only${C_RST}\n"
        printf "     ${C_DIM}%s${C_RST}\n\n" \
            "$(tr_msg 'Headless yunexal-node daemon (Direct API :8443 or NAT-friendly Outbound Reverse Tunnel).' 'Лише демон ноди yunexal-node (Direct API :8443 або зворотний тунель для роботи за NAT).')"

        printf "  ${C_WHT}3) Panel + Node${C_RST}\n"
        printf "     ${C_DIM}%s${C_RST}\n\n" \
            "$(tr_msg 'Full distributed stack on one machine (Control Plane + local yunexal-node + multi-node ready).' 'Повний розподілений стек на одному хості (панель + локальна нода + підключення інших нод).')"

        printf "  ${C_WHT}4) Lite (All-in-One)${C_RST}\n"
        printf "     ${C_DIM}%s${C_RST}\n\n" \
            "$(tr_msg 'Single monolithic panel talking directly to local Docker or Podman. Lowest RAM footprint.' 'Полегшена версія: панель напряму керує локальним Docker або Podman без окремого демона ноди.')"

        ask "$(tr_msg 'Choose profile [1-4]' 'Оберіть профіль [1-4]')" "4"
        is_back && return 2
        case "$REPLY" in
            1) PROFILE="panel";  ENGINE="none";   HOSTNAME_VAL="yunexal-panel"; return 0 ;;
            2) PROFILE="node";   ENGINE="docker"; HOSTNAME_VAL="yunexal-node";  return 0 ;;
            3) PROFILE="hybrid"; ENGINE="docker"; HOSTNAME_VAL="yunexal-host";  return 0 ;;
            4) PROFILE="lite";   ENGINE="docker"; HOSTNAME_VAL="yunexal-lite";  return 0 ;;
        esac
    done
}

# ── Step 3: Container Engine (Docker vs Podman) ───────────────────────────────
step_engine() {
    if [ "$PROFILE" = "panel" ]; then
        ENGINE="none"
        return 0
    fi
    while true; do
        header
        step_banner 3 7 "$(tr_msg 'Container Runtime Engine' 'Контейнерний рушій')"

        printf "  ${C_WHT}1) Docker${C_RST} ${C_OK}(Recommended for widest compatibility)${C_RST}\n"
        printf "     ${C_DIM}%s${C_RST}\n" \
            "$(tr_msg 'Best for: Docker Compose stacks, third-party game server images expecting /var/run/docker.sock,' 'Підходить для: Docker Compose стеків, ігрових образів що очікують /var/run/docker.sock,')"
        printf "     ${C_DIM}%s${C_RST}\n\n" \
            "$(tr_msg 'native Buildx Dockerfile builds, and maximum ecosystem compatibility.' 'нативного Buildx та максимальної сумісності з готовими шаблонами.')"

        printf "  ${C_WHT}2) Podman${C_RST} ${C_ACC}(Daemonless OCI · rootful podman.socket)${C_RST}\n"
        printf "     ${C_DIM}%s${C_RST}\n" \
            "$(tr_msg 'Best for: Minimal footprint without a persistent root monolith daemon, fork-exec isolation,' 'Підходить для: мінімального навантаження без монолітного демона, ізоляції fork-exec,')"
        printf "     ${C_DIM}%s${C_RST}\n\n" \
            "$(tr_msg 'and OCI-native hosts with full Docker API compatibility via /run/podman/podman.sock.' 'OCI-сумісних хостів із повною підтримкою Docker API через /run/podman/podman.sock.')"

        ask "$(tr_msg 'Select container engine [1-2]' 'Оберіть рушій [1-2]')" "1"
        is_back && return 2
        case "$REPLY" in
            1|docker) ENGINE="docker"; return 0 ;;
            2|podman) ENGINE="podman"; return 0 ;;
        esac
    done
}

# ── Step 4: Target Disk & Filesystem ──────────────────────────────────────────
step_disk() {
    while true; do
        header
        step_banner 4 7 "$(tr_msg 'Target Disk & Container Filesystem' 'Цільовий диск і файлова система')"
        _disks="$(list_disks)"
        if [ -z "$_disks" ]; then
            printf "  ${C_ERR}%s${C_RST}\n" \
                "$(tr_msg 'No installable block disks found under /sys/block.' 'Не знайдено жодного доступного диска у /sys/block.')"
            ask "$(tr_msg 'Enter device path manually (or b to go back)' 'Вкажіть диск вручну (або b назад)')" ""
            is_back && return 2
            [ -b "$REPLY" ] && TARGET_DISK="$REPLY" || continue
        else
            printf "  ${C_DIM}%s${C_RST}\n\n" "$(tr_msg 'Detected storage devices:' 'Виявлені диски:')"
            _idx=1
            printf "%s\n" "$_disks" | while IFS='|' read -r _dev _sz _mod; do
                printf "  ${C_WHT}%s)${C_RST} %-14s %-10s %s\n" "$_idx" "$_dev" "$_sz" "$_mod"
                _idx=$((_idx + 1))
            done
            printf "\n"
            ask "$(tr_msg 'Select disk number or /dev/path' 'Оберіть номер диска або /dev/шлях')" "1"
            is_back && return 2
            case "$REPLY" in
                /dev/*) TARGET_DISK="$REPLY" ;;
                *)      TARGET_DISK="$(printf "%s\n" "$_disks" | sed -n "${REPLY}p" | cut -d'|' -f1)" ;;
            esac
            [ -b "$TARGET_DISK" ] || continue
        fi

        printf "\n  ${C_WHT}%s${C_RST}\n\n" \
            "$(tr_msg 'Filesystem for container volumes & system storage:' 'Файлова система для томів контейнерів і сховища:')"
        printf "  ${C_WHT}1) ext4 + prjquota${C_RST} ${C_OK}(Recommended default)${C_RST}\n"
        printf "     ${C_DIM}%s${C_RST}\n\n" \
            "$(tr_msg 'Best for Docker/Podman overlayfs, SQLite & game worlds, native Yunexal disk quotas, lowest RAM.' 'Найкраще для overlayfs, SQLite та ігрових світів, нативних дискових квот Yunexal і мінімуму RAM.')"

        printf "  ${C_WHT}2) xfs + pquota (ftype=1)${C_RST}\n"
        printf "     ${C_DIM}%s${C_RST}\n\n" \
            "$(tr_msg 'Best for multi-TB NVMe/RAID disks with millions of small files (cannot shrink later).' 'Оптимально для великих NVMe/RAID масивів >2 ТБ і мільйонів дрібних файлів (без стискання розділу).')"

        printf "  ${C_WHT}3) btrfs (compress=zstd)${C_RST}\n"
        printf "     ${C_DIM}%s${C_RST}\n\n" \
            "$(tr_msg 'Native snapshots & transparent zstd compression; avoid heavy DB writes without nodatacow.' 'Вбудовані снепшоти та стиснення zstd; для важких БД потребує nodatacow.')"

        ask "$(tr_msg 'Choose filesystem [1-3]' 'Оберіть ФС [1-3]')" "1"
        is_back && return 2
        case "$REPLY" in
            1|ext4)  DATA_FS="ext4";  return 0 ;;
            2|xfs)   DATA_FS="xfs";   return 0 ;;
            3|btrfs) DATA_FS="btrfs"; return 0 ;;
        esac
    done
}

# ── Step 5: Hostname & Network ────────────────────────────────────────────────
step_network() {
    while true; do
        header
        step_banner 5 7 "$(tr_msg 'Hostname & Network' 'Імʼя хоста та мережа')"
        ask "$(tr_msg 'Hostname' 'Імʼя хоста')" "$HOSTNAME_VAL"
        is_back && return 2
        HOSTNAME_VAL="$REPLY"

        [ -z "$NET_IFACE" ] && NET_IFACE="$(first_net_iface)"
        ask "$(tr_msg 'Network interface' 'Мережевий інтерфейс')" "$NET_IFACE"
        is_back && return 2
        NET_IFACE="$REPLY"

        printf "\n  1) DHCP (automatic)\n  2) Static IPv4\n\n"
        ask "$(tr_msg 'IP configuration [1-2]' 'Конфігурація IP [1-2]')" "1"
        is_back && return 2
        if [ "$REPLY" = "2" ]; then
            NET_MODE="static"
            ask "IPv4/CIDR (e.g. 10.20.0.135/24)" "${NET_IP:-10.20.0.135/24}"
            is_back && continue
            NET_IP="$REPLY"
            ask "Gateway (e.g. 10.20.0.1)" "${NET_GW:-10.20.0.1}"
            is_back && continue
            NET_GW="$REPLY"
            ask "DNS servers" "$NET_DNS"
            is_back && continue
            NET_DNS="$REPLY"
        else
            NET_MODE="dhcp"
        fi
        return 0
    done
}

# ── Step 6: Credentials & Role Wiring ─────────────────────────────────────────
step_credentials() {
    while true; do
        header
        step_banner 6 7 "$(tr_msg 'Credentials & Role Setup' 'Облікові дані та налаштування ролі')"

        while true; do
            ask_secret "$(tr_msg 'OS root password (min 8 chars)' 'Пароль root ОС (мін. 8 символів)')"
            [ "${#REPLY}" -ge 8 ] && { ROOT_PASS="$REPLY"; break; }
            printf "  ${C_ERR}%s${C_RST}\n" "$(tr_msg 'Password must be at least 8 characters.' 'Пароль має містити щонайменше 8 символів.')"
        done

        ask "$(tr_msg 'Optional SSH public key (Enter to skip)' 'Опціонально: SSH публічний ключ (Enter щоб пропустити)')" ""
        SSH_PUBKEY="$REPLY"

        if [ "$PROFILE" != "node" ]; then
            printf "\n"
            ask "$(tr_msg 'Panel root username' 'Логін root-адміна панелі')" "$PANEL_ADMIN_USER"
            is_back && return 2
            PANEL_ADMIN_USER="$REPLY"
            while true; do
                ask_secret "$(tr_msg 'Panel root password (min 8 chars)' 'Пароль адміна панелі (мін. 8 символів)')"
                [ "${#REPLY}" -ge 8 ] && { PANEL_ADMIN_PASS="$REPLY"; break; }
                printf "  ${C_ERR}%s${C_RST}\n" "$(tr_msg 'Password must be at least 8 characters.' 'Пароль має містити щонайменше 8 символів.')"
            done
        fi

        if [ "$PROFILE" = "node" ]; then
            printf "\n  ${C_DIM}%s${C_RST}\n\n" \
                "$(tr_msg 'Copy NODE_UID and NODE_TOKEN from Yunexal Panel -> Admin -> Nodes:' 'Скопіюйте NODE_UID та NODE_TOKEN з Yunexal Panel -> Admin -> Nodes:')"
            ask "Panel URL (e.g. https://panel.example.com)" "${NODE_PANEL_URL:-http://10.20.0.130}"
            is_back && return 2
            NODE_PANEL_URL="$REPLY"
            ask "NODE_UID" "$NODE_UID_VAL"
            is_back && return 2
            NODE_UID_VAL="$REPLY"
            ask_secret "NODE_TOKEN"
            NODE_TOKEN_VAL="$REPLY"

            printf "\n  1) Outbound Reverse Tunnel (works behind NAT, no open node port)\n"
            printf "  2) Direct API (Panel connects to Node on port 8443)\n\n"
            ask "$(tr_msg 'Node transport [1-2]' 'Транспорт ноди [1-2]')" "1"
            if [ "$REPLY" = "2" ]; then
                NODE_CONN_MODE="direct"
            else
                NODE_CONN_MODE="tunnel"
            fi
        fi

        return 0
    done
}

# ── Step 7: Review & Install ──────────────────────────────────────────────────
step_summary() {
    header
    step_banner 7 7 "$(tr_msg 'Review & Confirm Installation' 'Перевірка та підтвердження')"
    printf "  %-20s %s\n" "Language / Keymap:"  "${LANG_CODE} / ${KEYMAP} (${TIMEZONE})"
    printf "  %-20s ${C_WHT}%s${C_RST}\n" "Profile:" "$PROFILE"
    printf "  %-20s ${C_ACC}%s${C_RST}\n" "Container Engine:" "$ENGINE"
    printf "  %-20s ${C_WRN}%s${C_RST} (${DATA_FS})\n" "Target Disk:" "$TARGET_DISK"
    printf "  %-20s %s (%s / %s)\n" "Host / Network:" "$HOSTNAME_VAL" "$NET_IFACE" "$NET_MODE"
    [ "$NET_MODE" = "static" ] && printf "  %-20s %s gw %s\n" "Static IPv4:" "$NET_IP" "$NET_GW"
    [ "$PROFILE" != "node" ] && printf "  %-20s %s\n" "Panel Root User:" "$PANEL_ADMIN_USER"
    [ "$PROFILE" = "node" ] && printf "  %-20s %s (%s)\n" "Node Panel / Mode:" "$NODE_PANEL_URL" "$NODE_CONN_MODE"
    printf "\n"
    printf "  ${C_ERR}%s %s!${C_RST}\n\n" \
        "$(tr_msg 'WARNING: ALL DATA WILL BE ERASED ON' 'УВАГА: УСІ ДАНІ БУДЕ СТЕРТО НА')" "$TARGET_DISK"
    ask "$(tr_msg 'Type YES to erase disk and install (or b to go back)' 'Введіть YES для встановлення (або b назад)')" "no"
    is_back && return 2
    [ "$REPLY" = "YES" ] && return 0
    return 2
}

# ── Actual Disk Installation Engine ───────────────────────────────────────────
perform_install() {
    header
    printf "  ${C_WHT}Installing Yunexal OS to %s...${C_RST}\n\n" "$TARGET_DISK"

    # 1. Bring up network in live environment if needed
    if [ "$NET_MODE" = "static" ]; then
        ip link set "$NET_IFACE" up || true
        ip addr flush dev "$NET_IFACE" || true
        ip addr add "$NET_IP" dev "$NET_IFACE"
        ip route replace default via "$NET_GW" dev "$NET_IFACE"
        : > /etc/resolv.conf
        for _dns in $NET_DNS; do echo "nameserver $_dns" >> /etc/resolv.conf; done
    else
        ip link set "$NET_IFACE" up || true
        udhcpc -i "$NET_IFACE" -q -n 2>/dev/null || true
    fi

    # 1b. Ensure partitioning & filesystem tools are present in live RAM
    echo "==> Preparing disk & filesystem tools in live environment"
    LIVE_PKGS="gptfdisk dosfstools e2fsprogs util-linux grub grub-efi efibootmgr"
    [ "$DATA_FS" = "xfs" ]   && LIVE_PKGS="$LIVE_PKGS xfsprogs"
    [ "$DATA_FS" = "btrfs" ] && LIVE_PKGS="$LIVE_PKGS btrfs-progs"
    apk update >/dev/null
    apk add --no-cache $LIVE_PKGS >/dev/null

    # 2. Partition disk (GPT: BIOS boot 2M + EFI 512M + Root/Data remainder)
    echo "==> Partitioning ${TARGET_DISK} (GPT hybrid UEFI+BIOS)"
    wipefs -af "$TARGET_DISK" 2>/dev/null || true
    sgdisk -Z "$TARGET_DISK"
    sgdisk -n 1:0:+2M   -t 1:ef02 -c 1:BIOSBOOT "$TARGET_DISK"
    sgdisk -n 2:0:+512M -t 2:ef00 -c 2:EFI      "$TARGET_DISK"
    sgdisk -n 3:0:0     -t 3:8300 -c 3:YUNEXAL  "$TARGET_DISK"
    partprobe "$TARGET_DISK" 2>/dev/null || mdev -s
    sleep 1

    EFI_PART="$(part_dev "$TARGET_DISK" 2)"
    ROOT_PART="$(part_dev "$TARGET_DISK" 3)"

    echo "==> Formatting ${EFI_PART} (FAT32) and ${ROOT_PART} (${DATA_FS})"
    mkfs.vfat -F32 "$EFI_PART" >/dev/null
    MOUNT_OPTS="defaults,noatime"
    case "$DATA_FS" in
        ext4)
            mkfs.ext4 -F -O project,quota -L YUNEXAL "$ROOT_PART" >/dev/null
            MOUNT_OPTS="defaults,noatime,prjquota"
            ;;
        xfs)
            mkfs.xfs -f -n ftype=1 -L YUNEXAL "$ROOT_PART" >/dev/null
            MOUNT_OPTS="defaults,noatime,pquota"
            ;;
        btrfs)
            mkfs.btrfs -f -L YUNEXAL "$ROOT_PART" >/dev/null
            MOUNT_OPTS="defaults,noatime,compress=zstd"
            ;;
    esac

    mkdir -p /mnt/target
    mount -o "$MOUNT_OPTS" "$ROOT_PART" /mnt/target
    mkdir -p /mnt/target/boot/efi
    mount "$EFI_PART" /mnt/target/boot/efi

    # 3. Install Alpine base OS onto /mnt/target
    echo "==> Installing Alpine musl base system"
    BOOTLOADER=grub setup-disk -m sys -s 0 /mnt/target

    # 4. Write fstab mount options, hostname, locale, network, root password
    echo "==> Configuring Yunexal OS identity, network, and packages"
    echo "$HOSTNAME_VAL" > /mnt/target/etc/hostname
    cat > /mnt/target/etc/os-release <<EOF
NAME="Yunexal OS"
VERSION="${VERSION}"
VERSION_ID="${VERSION}"
ID=yunexal
ID_LIKE=alpine
PRETTY_NAME="Yunexal OS ${VERSION} (Alpine musl · ${PROFILE}/${ENGINE})"
HOME_URL="https://github.com/nestorchurin/yunexal-panel"
EOF
    cat > /mnt/target/etc/issue <<EOF
Yunexal OS ${VERSION} (\l) · Profile: ${PROFILE} · Engine: ${ENGINE} · FS: ${DATA_FS}
EOF

    if [ "$NET_MODE" = "static" ]; then
        _ip_only="${NET_IP%/*}"
        _cidr="${NET_IP#*/}"
        cat > /mnt/target/etc/network/interfaces <<EOF
auto lo
iface lo inet loopback

auto ${NET_IFACE}
iface ${NET_IFACE} inet static
    address ${_ip_only}/${_cidr}
    gateway ${NET_GW}
EOF
        : > /mnt/target/etc/resolv.conf
        for _dns in $NET_DNS; do echo "nameserver $_dns" >> /mnt/target/etc/resolv.conf; done
    else
        cat > /mnt/target/etc/network/interfaces <<EOF
auto lo
iface lo inet loopback

auto ${NET_IFACE}
iface ${NET_IFACE} inet dhcp
EOF
    fi

    echo "root:${ROOT_PASS}" | chroot /mnt/target chpasswd
    if [ -n "$SSH_PUBKEY" ]; then
        mkdir -p /mnt/target/root/.ssh
        chmod 700 /mnt/target/root/.ssh
        echo "$SSH_PUBKEY" > /mnt/target/root/.ssh/authorized_keys
        chmod 600 /mnt/target/root/.ssh/authorized_keys
    fi

    # 5. Copy static musl binaries & OpenRC unit files
    mkdir -p /mnt/target/opt/yunexal-panel /mnt/target/var/lib/yunexal/volumes /mnt/target/usr/local/bin
    cp "${INSTALL_SRC}/bin/yunexal-panel" /mnt/target/opt/yunexal-panel/yunexal-panel
    cp "${INSTALL_SRC}/bin/yunexal-node"  /mnt/target/opt/yunexal-panel/yunexal-node
    cp "${INSTALL_SRC}/bin/yunexal-setup" /mnt/target/opt/yunexal-panel/yunexal-setup
    cp "${INSTALL_SRC}/yunexal-ctl"       /mnt/target/usr/local/bin/yunexal-ctl
    chmod 0755 /mnt/target/opt/yunexal-panel/yunexal-* /mnt/target/usr/local/bin/yunexal-ctl

    # 6. Install runtime packages inside chroot
    mount --bind /dev  /mnt/target/dev
    mount --bind /proc /mnt/target/proc
    mount --bind /sys  /mnt/target/sys

    PKGS="openssh chrony iproute2 iptables util-linux coreutils curl ca-certificates openssl sqlite"
    [ "$DATA_FS" = "ext4" ]  && PKGS="$PKGS e2fsprogs e2fsprogs-extra"
    [ "$DATA_FS" = "xfs" ]   && PKGS="$PKGS xfsprogs"
    [ "$DATA_FS" = "btrfs" ] && PKGS="$PKGS btrfs-progs"
    [ "$PROFILE" != "node" ] && PKGS="$PKGS nginx"
    if [ "$ENGINE" = "docker" ]; then
        PKGS="$PKGS docker docker-cli docker-cli-compose"
    elif [ "$ENGINE" = "podman" ]; then
        PKGS="$PKGS podman crun slirp4netns fuse-overlayfs"
    fi

    chroot /mnt/target /bin/sh -eu -c "
        apk update
        apk add --no-cache ${PKGS}
        sed -i 's/^#PermitRootLogin.*/PermitRootLogin prohibit-password/' /etc/ssh/sshd_config
        rc-update add sshd default
        rc-update add chronyd default
        ln -sf /usr/share/zoneinfo/${TIMEZONE} /etc/localtime 2>/dev/null || true
    "

    # 7. Configure OpenRC services per profile & engine
    if [ "$ENGINE" = "docker" ]; then
        chroot /mnt/target rc-update add docker default
    elif [ "$ENGINE" = "podman" ]; then
        cp "${INSTALL_SRC}/initd/yunexal-podman.initd" /mnt/target/etc/init.d/yunexal-podman
        chmod 0755 /mnt/target/etc/init.d/yunexal-podman
        chroot /mnt/target rc-update add yunexal-podman default
    fi

    if [ "$PROFILE" != "node" ]; then
        COOKIE_SECRET="$(openssl rand -hex 64)"
        cat > /mnt/target/opt/yunexal-panel/.env <<EOF
PANEL_PORT=${PANEL_PORT}
PANEL_MODE=${PROFILE}
CONTAINER_ENGINE=${ENGINE}
COOKIE_SECRET=${COOKIE_SECRET}
EOF
        chmod 0600 /mnt/target/opt/yunexal-panel/.env
        cp "${INSTALL_SRC}/initd/yunexal-panel.initd" /mnt/target/etc/init.d/yunexal-panel
        chmod 0755 /mnt/target/etc/init.d/yunexal-panel
        rm -f /mnt/target/etc/nginx/http.d/default.conf
        cp "${INSTALL_SRC}/nginx-yunexal.conf" /mnt/target/etc/nginx/http.d/yunexal-panel.conf

        chroot /mnt/target /bin/sh -eu -c "
            cd /opt/yunexal-panel
            PANEL_USERNAME='${PANEL_ADMIN_USER}' PANEL_PASSWORD='${PANEL_ADMIN_PASS}' PANEL_ROLE=root ./yunexal-panel --seed
            rc-update add nginx default
            rc-update add yunexal-panel default
        "
    fi

    if [ "$PROFILE" = "node" ] || [ "$PROFILE" = "hybrid" ]; then
        cp "${INSTALL_SRC}/initd/yunexal-node.initd" /mnt/target/etc/init.d/yunexal-node
        chmod 0755 /mnt/target/etc/init.d/yunexal-node
        if [ "$PROFILE" = "node" ]; then
            cat > /mnt/target/opt/yunexal-panel/node.env <<EOF
NODE_UID=${NODE_UID_VAL}
NODE_TOKEN=${NODE_TOKEN_VAL}
PANEL_URL=${NODE_PANEL_URL}
NODE_CONNECTION_MODE=${NODE_CONN_MODE}
NODE_LISTEN=0.0.0.0:${NODE_LISTEN_PORT}
CONTAINER_ENGINE=${ENGINE}
NODE_DATA_DIR=/var/lib/yunexal/volumes
EOF
            chmod 0600 /mnt/target/opt/yunexal-panel/node.env
            chroot /mnt/target rc-update add yunexal-node default
        fi
    fi

    umount /mnt/target/sys /mnt/target/proc /mnt/target/dev /mnt/target/boot/efi /mnt/target 2>/dev/null || true

    printf "\n  ${C_OK}%s${C_RST}\n\n" \
        "$(tr_msg 'Yunexal OS installation complete. Remove installation media and reboot.' 'Встановлення Yunexal OS завершено. Вийміть носій та перезавантажте систему.')"
    printf "  1) Reboot now\n  2) Drop to rescue shell\n\n"
    ask "Choice [1-2]" "1"
    if [ "$REPLY" = "2" ]; then
        exec /bin/sh
    else
        reboot
    fi
}

# ── Main Wizard State Machine ─────────────────────────────────────────────────
STEP=1
while true; do
    rc=0
    case "$STEP" in
        1) step_locale      || rc=$? ;;
        2) step_profile     || rc=$? ;;
        3) step_engine      || rc=$? ;;
        4) step_disk        || rc=$? ;;
        5) step_network     || rc=$? ;;
        6) step_credentials || rc=$? ;;
        7) step_summary     || rc=$? ;;
        8) perform_install; exit 0 ;;
    esac

    if [ "$rc" -eq 2 ]; then
        STEP=$((STEP - 1))
        [ "$STEP" -lt 1 ] && STEP=1
        # Skip engine step backwards when profile=panel
        [ "$STEP" -eq 3 ] && [ "$PROFILE" = "panel" ] && STEP=2
    else
        STEP=$((STEP + 1))
    fi
done
