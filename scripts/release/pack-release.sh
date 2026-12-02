#!/usr/bin/env bash
set -euo pipefail

# Local Yunexal 2.0 Revision Packager
# Builds, packages, hashes, generates CycloneDX SBOM + manifest.json, and signs
# a complete release revision directly on your own build server.

export PATH="/root/.cargo/bin:$PATH"
ROOT_DIR="$(CDPATH= cd -- "$(dirname -- "$0")/../.." && pwd)"

TARGETS="musl,glibc,oci,lxc,iso-virt,sdk,android"
ARCHES="x86_64"
SIGN_METHOD="auto"
OCI_ENGINE="auto"
OCI_PUSH=""
BUMP_VER=""
SKIP_TESTS=0
PUBLISH_GH=0
OUT_BASE=""
ALPINE_MIRROR="${ALPINE_MIRROR:-https://dl-cdn.alpinelinux.org/alpine}"

usage() {
    cat <<'EOF'
Yunexal 2.0 Local Revision Packager

Usage:
  ./scripts/release/pack-release.sh [options]

Options:
  --targets <list>       Comma-separated artifact targets (default: musl,glibc,oci,lxc,iso-virt,sdk,android)
                         Valid: musl, glibc, oci, lxc, iso-virt, iso-standard, sdk, android, all
  --arch <list>          Comma-separated CPU architectures: x86_64, aarch64 (default: x86_64)
  --bump <version>       Bump project version across all manifests before building (e.g. 0.6.0-beta.2)
  --sign <method>        Signature tool: auto | minisign | cosign | openssl | none (default: auto)
  --oci-engine <eng>     Container builder for OCI images: auto | docker | podman (default: auto)
  --oci-push <registry>  Optional registry prefix to push OCI images (e.g. ghcr.io/nestorchurin)
  --alpine-mirror <url>  Alpine mirror for ISO & LXC base downloads
  --skip-tests           Skip cargo test before packaging
  --publish-gh           Publish built revision to GitHub Releases via 'gh' CLI
  --out <dir>            Custom output directory (default: out/releases/v<version>)
  -h, --help             Show this help

Examples:
  ./scripts/release/pack-release.sh
  ./scripts/release/pack-release.sh --targets musl,glibc,oci,lxc,iso-virt,sdk --arch x86_64,aarch64 --sign minisign
  ./scripts/release/pack-release.sh --bump 0.6.0-beta.2 --targets all --publish-gh
EOF
}

while [[ $# -gt 0 ]]; do
    case "$1" in
        --targets)       TARGETS="$2"; shift 2 ;;
        --arch)          ARCHES="$2"; shift 2 ;;
        --bump)          BUMP_VER="$2"; shift 2 ;;
        --sign)          SIGN_METHOD="$2"; shift 2 ;;
        --oci-engine)    OCI_ENGINE="$2"; shift 2 ;;
        --oci-push)      OCI_PUSH="$2"; shift 2 ;;
        --alpine-mirror) ALPINE_MIRROR="$2"; shift 2 ;;
        --skip-tests)    SKIP_TESTS=1; shift ;;
        --publish-gh)    PUBLISH_GH=1; shift ;;
        --out)           OUT_BASE="$2"; shift 2 ;;
        -h|--help)       usage; exit 0 ;;
        *)               echo "Unknown option: $1" >&2; usage; exit 1 ;;
    esac
done

if [[ "$TARGETS" == "all" ]]; then
    TARGETS="musl,glibc,oci,lxc,iso-virt,iso-standard,sdk,android"
fi

if [[ -n "$BUMP_VER" ]]; then
    "$ROOT_DIR/scripts/release/bump-version.sh" "$BUMP_VER"
fi

VERSION="$(grep -m1 '^version' "$ROOT_DIR/Cargo.toml" | sed -E 's/.*"([^"]+)".*/\1/')"
REL_DIR="${OUT_BASE:-$ROOT_DIR/out/releases/v${VERSION}}"
mkdir -p "$REL_DIR"

has_target() {
    case ",$TARGETS," in
        *",$1,"*) return 0 ;;
        *)        return 1 ;;
    esac
}

SKIPPED_NOTES=()
record_skip() {
    SKIPPED_NOTES+=("$1")
    echo "  [SKIP] $1"
}

echo "========================================================================"
echo "  Yunexal Revision Packager · v${VERSION}"
echo "  Targets : ${TARGETS}"
echo "  Arches  : ${ARCHES}"
echo "  Signer  : ${SIGN_METHOD}"
echo "  Output  : ${REL_DIR}"
echo "========================================================================"

# ── Step 1: Embedded React + TS UI & SDK Typecheck ───────────────────────────
echo ""
echo "==> [1/7] Building embedded React + TypeScript UI and checking SDK"
(cd "$ROOT_DIR/frontend" && npm run build)
(cd "$ROOT_DIR/sdk/ts" && npx --prefix ../../frontend tsc -p tsconfig.json)

if [[ "$SKIP_TESTS" -eq 0 ]]; then
    echo "==> Running Rust unit & integration tests"
    (cd "$ROOT_DIR" && cargo test)
fi

# ── Helper: build Rust binaries for (arch, libc) ─────────────────────────────
build_rust_bins() {
    local arch="$1"
    local libc="$2" # musl | gnu
    local rust_target="${arch}-unknown-linux-${libc}"
    local linker_env=""

    if [[ "$arch" == "aarch64" ]]; then
        if [[ "$libc" == "musl" ]]; then
            if command -v aarch64-linux-musl-gcc >/dev/null 2>&1; then
                linker_env="CARGO_TARGET_AARCH64_UNKNOWN_LINUX_MUSL_LINKER=aarch64-linux-musl-gcc"
            elif command -v cargo-zigbuild >/dev/null 2>&1; then
                rustup target add "$rust_target" >/dev/null
                (cd "$ROOT_DIR" && cargo zigbuild --release --target "$rust_target" --bin yunexal-panel --bin yunexal-node --bin yunexal-setup)
                return 0
            else
                record_skip "${arch}/${libc}: install 'aarch64-linux-musl-gcc' or 'cargo-zigbuild' to cross-compile aarch64 musl"
                return 2
            fi
        else
            if command -v aarch64-linux-gnu-gcc >/dev/null 2>&1; then
                linker_env="CARGO_TARGET_AARCH64_UNKNOWN_LINUX_GNU_LINKER=aarch64-linux-gnu-gcc"
            else
                record_skip "${arch}/${libc}: install 'gcc-aarch64-linux-gnu' to cross-compile aarch64 glibc"
                return 2
            fi
        fi
    fi

    echo "==> Compiling Rust binaries for ${rust_target}"
    rustup target add "$rust_target" >/dev/null
    (
        cd "$ROOT_DIR"
        if [[ -n "$linker_env" ]]; then
            env "$linker_env" cargo build --release --target "$rust_target" \
                --bin yunexal-panel --bin yunexal-node --bin yunexal-setup
        else
            cargo build --release --target "$rust_target" \
                --bin yunexal-panel --bin yunexal-node --bin yunexal-setup
        fi
    )

    if [[ "$libc" == "musl" ]] && command -v readelf >/dev/null 2>&1; then
        for b in yunexal-panel yunexal-node yunexal-setup; do
            if readelf -l "$ROOT_DIR/target/${rust_target}/release/${b}" 2>/dev/null | grep -q "ld-linux"; then
                echo "ERROR: glibc loader leaked into musl binary ${b}" >&2
                return 1
            fi
        done
    fi
    return 0
}

IFS=',' read -r -a ARCH_ARR <<< "$ARCHES"

# ── Step 2: Binary archives (musl static + OpenRC, glibc + systemd) ──────────
echo ""
echo "==> [2/7] Packaging binary archives (musl / glibc)"
for arch in "${ARCH_ARR[@]}"; do
    if has_target "musl" || has_target "oci" || has_target "lxc" || has_target "iso-virt" || has_target "iso-standard"; then
        if build_rust_bins "$arch" "musl"; then
            if has_target "musl"; then
                stage="$(mktemp -d)"
                pkg="yunexal-${VERSION}-${arch}-linux-musl"
                mkdir -p "$stage/$pkg/openrc" "$stage/$pkg/nginx"
                cp "$ROOT_DIR/target/${arch}-unknown-linux-musl/release/yunexal-panel" "$stage/$pkg/"
                cp "$ROOT_DIR/target/${arch}-unknown-linux-musl/release/yunexal-node"  "$stage/$pkg/"
                cp "$ROOT_DIR/target/${arch}-unknown-linux-musl/release/yunexal-setup" "$stage/$pkg/"
                cp "$ROOT_DIR/distro/alpine/yunexal-panel.initd"  "$stage/$pkg/openrc/"
                cp "$ROOT_DIR/distro/alpine/yunexal-node.initd"   "$stage/$pkg/openrc/"
                cp "$ROOT_DIR/distro/alpine/yunexal-podman.initd" "$stage/$pkg/openrc/"
                cp "$ROOT_DIR/distro/alpine/yunexal-ctl"          "$stage/$pkg/"
                cp "$ROOT_DIR/distro/alpine/install-alpine.sh"    "$stage/$pkg/"
                cp "$ROOT_DIR/distro/alpine/nginx-yunexal.conf"   "$stage/$pkg/nginx/"
                tar -C "$stage" -czf "$REL_DIR/${pkg}.tar.gz" "$pkg"
                rm -rf "$stage"
                echo "  packed: ${pkg}.tar.gz"
            fi
        fi
    fi

    if has_target "glibc"; then
        if build_rust_bins "$arch" "gnu"; then
            stage="$(mktemp -d)"
            pkg="yunexal-${VERSION}-${arch}-linux-glibc"
            mkdir -p "$stage/$pkg/systemd" "$stage/$pkg/nginx"
            cp "$ROOT_DIR/target/${arch}-unknown-linux-gnu/release/yunexal-panel" "$stage/$pkg/"
            cp "$ROOT_DIR/target/${arch}-unknown-linux-gnu/release/yunexal-node"  "$stage/$pkg/"
            cp "$ROOT_DIR/target/${arch}-unknown-linux-gnu/release/yunexal-setup" "$stage/$pkg/"
            cp "$ROOT_DIR/distro/systemd/yunexal-panel.service" "$stage/$pkg/systemd/"
            cp "$ROOT_DIR/distro/systemd/yunexal-node.service"  "$stage/$pkg/systemd/"
            cp "$ROOT_DIR/distro/alpine/nginx-yunexal.conf"     "$stage/$pkg/nginx/"
            tar -C "$stage" -czf "$REL_DIR/${pkg}.tar.gz" "$pkg"
            rm -rf "$stage"
            echo "  packed: ${pkg}.tar.gz"
        fi
    fi
done

# ── Step 3: OCI Images (Docker & Podman compatible) ──────────────────────────
if has_target "oci"; then
    echo ""
    echo "==> [3/7] Building OCI images (yunexal-panel + yunexal-node)"
    BUILDER=""
    if [[ "$OCI_ENGINE" == "auto" ]]; then
        if command -v docker >/dev/null 2>&1 && docker info >/dev/null 2>&1; then
            BUILDER="docker"
        elif command -v podman >/dev/null 2>&1; then
            BUILDER="podman"
        fi
    else
        BUILDER="$OCI_ENGINE"
    fi

    if [[ -z "$BUILDER" ]]; then
        record_skip "oci: neither Docker nor Podman is reachable on this build host"
    else
        cp "$ROOT_DIR/distro/containers/compose.yaml" "$REL_DIR/compose.yaml"
        for arch in "${ARCH_ARR[@]}"; do
            musl_dir="$ROOT_DIR/target/${arch}-unknown-linux-musl/release"
            if [[ ! -f "$musl_dir/yunexal-panel" || ! -f "$musl_dir/yunexal-node" ]]; then
                record_skip "oci/${arch}: musl binaries not built"
                continue
            fi
            oci_arch="amd64"
            [[ "$arch" == "aarch64" ]] && oci_arch="arm64"
            ctx="$(mktemp -d)"
            cp "$musl_dir/yunexal-panel" "$musl_dir/yunexal-node" "$musl_dir/yunexal-setup" "$ctx/"
            cp "$ROOT_DIR/distro/containers/Containerfile.panel" "$ROOT_DIR/distro/containers/Containerfile.node" "$ctx/"

            panel_tag="${OCI_PUSH:+${OCI_PUSH}/}yunexal-panel:${VERSION}-${oci_arch}"
            node_tag="${OCI_PUSH:+${OCI_PUSH}/}yunexal-node:${VERSION}-${oci_arch}"

            "$BUILDER" build --platform "linux/${oci_arch}" -f "$ctx/Containerfile.panel" -t "$panel_tag" "$ctx" >/dev/null
            "$BUILDER" build --platform "linux/${oci_arch}" -f "$ctx/Containerfile.node"  -t "$node_tag"  "$ctx" >/dev/null

            "$BUILDER" save "$panel_tag" | gzip -6 > "$REL_DIR/yunexal-oci-panel-${VERSION}-${arch}.tar.gz"
            "$BUILDER" save "$node_tag"  | gzip -6 > "$REL_DIR/yunexal-oci-node-${VERSION}-${arch}.tar.gz"
            echo "  packed OCI ($BUILDER): yunexal-oci-panel-${VERSION}-${arch}.tar.gz & yunexal-oci-node-${VERSION}-${arch}.tar.gz"

            if [[ -n "$OCI_PUSH" ]]; then
                "$BUILDER" push "$panel_tag"
                "$BUILDER" push "$node_tag"
            fi
            rm -rf "$ctx"
        done
    fi
fi

# ── Step 4: Proxmox LXC Rootfs Template (Alpine OpenRC) ──────────────────────
if has_target "lxc"; then
    echo ""
    echo "==> [4/7] Building Proxmox LXC rootfs templates (Alpine OpenRC)"
    for arch in "${ARCH_ARR[@]}"; do
        musl_dir="$ROOT_DIR/target/${arch}-unknown-linux-musl/release"
        if [[ ! -f "$musl_dir/yunexal-panel" ]]; then
            record_skip "lxc/${arch}: musl binaries not built"
            continue
        fi
        ALPINE_MIRROR="$ALPINE_MIRROR" \
            "$ROOT_DIR/distro/proxmox-lxc/build-lxc-template.sh" "$VERSION" "$arch" "$musl_dir" "$REL_DIR"
    done
fi

# ── Step 5: Yunexal OS Bootable ISOs (virt / standard) ───────────────────────
if has_target "iso-virt" || has_target "iso-standard"; then
    echo ""
    echo "==> [5/7] Building Yunexal OS Bootable ISO(s)"
    if ! command -v xorriso >/dev/null 2>&1; then
        record_skip "iso: 'xorriso' not installed"
    else
        for arch in "${ARCH_ARR[@]}"; do
            if [[ "$arch" != "x86_64" ]]; then
                record_skip "iso/${arch}: hybrid syslinux+GRUB ISO builder currently targets x86_64"
                continue
            fi
            for flavor in virt standard; do
                if has_target "iso-${flavor}"; then
                    YUNEXAL_VERSION="$VERSION" SKIP_BUILD=1 FLAVOR="$flavor" ALPINE_MIRROR="$ALPINE_MIRROR" \
                        "$ROOT_DIR/distro/yunexal-os/build-iso.sh"
                    iso_src="$ROOT_DIR/out/yunexal-os-${VERSION}-${arch}.iso"
                    iso_dst="$REL_DIR/yunexal-os-${flavor}-${VERSION}-${arch}.iso"
                    cp "$iso_src" "$iso_dst"
                    echo "  packed ISO: $(basename "$iso_dst")"
                fi
            done
        done
    fi
fi

# ── Step 6: Official TypeScript SDK & Experimental Android APK ───────────────
if has_target "sdk"; then
    echo ""
    echo "==> [6/7] Packing @yunexal/panel-sdk tarball"
    (
        cd "$ROOT_DIR/sdk/ts"
        npx --prefix ../../frontend tsc -p tsconfig.json
        tgz="$(npm pack --silent --pack-destination "$REL_DIR" | tail -n1)"
        dst="yunexal-panel-sdk-${VERSION}.tgz"
        if [[ "$tgz" != "$dst" ]]; then
            mv "$REL_DIR/$tgz" "$REL_DIR/$dst"
        fi
        echo "  packed SDK: ${dst}"
    )
fi

if has_target "android"; then
    echo ""
    echo "==> [6b/7] Building experimental Android APK (best-effort)"
    rc=0
    "$ROOT_DIR/mobile/android/build-apk.sh" "$VERSION" "$REL_DIR" || rc=$?
    if [[ "$rc" -eq 42 ]]; then
        record_skip "android: ANDROID_HOME / Gradle missing (experimental best-effort target)"
    elif [[ "$rc" -ne 0 ]]; then
        record_skip "android: Gradle build failed with exit code $rc (experimental target; release continues)"
    fi
fi

# ── Step 7: CycloneDX SBOM, SHA256SUMS.txt, manifest.json & Signing ──────────
echo ""
echo "==> [7/7] Generating SBOM, SHA256SUMS.txt, manifest.json, and cryptographic signatures"
python3 "$ROOT_DIR/scripts/release/generate-metadata.py" "$ROOT_DIR" "$REL_DIR" "$VERSION" "$SIGN_METHOD"
"$ROOT_DIR/scripts/release/sign-release.sh" "$REL_DIR" "$SIGN_METHOD"

echo ""
echo "========================================================================"
echo "  Revision v${VERSION} ready in: ${REL_DIR}"
echo "========================================================================"
ls -lh "$REL_DIR"
if [[ "${#SKIPPED_NOTES[@]}" -gt 0 ]]; then
    echo ""
    echo "Skipped targets:"
    for note in "${SKIPPED_NOTES[@]}"; do
        echo "  - $note"
    done
fi

if [[ "$PUBLISH_GH" -eq 1 ]]; then
    echo ""
    echo "==> Publishing v${VERSION} to GitHub Releases via gh CLI"
    PRERELEASE_FLAG=""
    [[ "$VERSION" == *-* ]] && PRERELEASE_FLAG="--prerelease"
    gh release create "v${VERSION}" "$REL_DIR"/* \
        --title "Yunexal v${VERSION}" \
        --generate-notes \
        $PRERELEASE_FLAG
fi
