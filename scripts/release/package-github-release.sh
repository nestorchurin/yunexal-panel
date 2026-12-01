#!/bin/sh
set -eu

ROOT_DIR="$(CDPATH= cd -- "$(dirname -- "$0")/../.." && pwd)"
PKG_VERSION="$(sed -n 's/^version = "\(.*\)"/\1/p' "$ROOT_DIR/Cargo.toml" | head -n1)"
RELEASE_TAG="${RELEASE_TAG:-v$PKG_VERSION}"
RELEASE_COMMIT="${RELEASE_COMMIT:-$(git -C "$ROOT_DIR" rev-parse --short HEAD)}"

if [ -n "${INPUT_DIR:-}" ]; then
    BIN_DIR="$INPUT_DIR"
elif [ -f "$ROOT_DIR/target/x86_64-unknown-linux-musl/release/yunexal-panel" ]; then
    BIN_DIR="$ROOT_DIR/target/x86_64-unknown-linux-musl/release"
else
    BIN_DIR="$ROOT_DIR/yunex-release"
fi

OUT_DIR="${OUT_DIR:-$ROOT_DIR/out/github-release/$RELEASE_TAG}"

require_cmd() {
    command -v "$1" >/dev/null 2>&1 || {
        echo "Missing required command: $1" >&2
        exit 1
    }
}

require_cmd git
require_cmd tar
require_cmd cp
require_cmd chmod
require_cmd sha256sum

panel_bin="$BIN_DIR/yunexal-panel"
setup_bin="$BIN_DIR/yunexal-setup"

if [ ! -f "$panel_bin" ] || [ ! -f "$setup_bin" ]; then
    echo "Missing release binaries in $BIN_DIR" >&2
    echo "Expected: $panel_bin and $setup_bin" >&2
    echo "Build them first with: ./scripts/release/build-musl.sh" >&2
    exit 1
fi

STAGE_DIR="$(mktemp -d)"
trap 'rm -rf "$STAGE_DIR"' EXIT INT TERM

mkdir -p "$STAGE_DIR/yunex-release" "$OUT_DIR"
cp "$panel_bin" "$STAGE_DIR/yunex-release/yunexal-panel"
cp "$setup_bin" "$STAGE_DIR/yunex-release/yunexal-setup"
chmod 0755 "$STAGE_DIR/yunex-release/yunexal-panel" "$STAGE_DIR/yunex-release/yunexal-setup"

ARCHIVE_NAME="yunexal-panel-linux-x86_64.tar.gz"
SOURCE_ARCHIVE="yunexal-panel-${RELEASE_TAG#v}-source.tar.gz"

tar -C "$STAGE_DIR" -czf "$OUT_DIR/$ARCHIVE_NAME" yunex-release

git -C "$ROOT_DIR" archive \
    --format=tar.gz \
    --prefix="yunexal-panel-${RELEASE_TAG#v}-source/" \
    "$RELEASE_COMMIT" \
    > "$OUT_DIR/$SOURCE_ARCHIVE"

(
    cd "$OUT_DIR"
    sha256sum "$ARCHIVE_NAME" "$SOURCE_ARCHIVE" > SHA256SUMS.txt
)

cat > "$OUT_DIR/README.txt" <<EOF
Yunexal Panel GitHub Release bundle

Release tag: $RELEASE_TAG
Source commit: $RELEASE_COMMIT

Assets:
- $ARCHIVE_NAME (contains yunex-release/yunexal-panel & yunex-release/yunexal-setup)
- $SOURCE_ARCHIVE
- SHA256SUMS.txt

Upload these files to the GitHub Release page for $RELEASE_TAG.
EOF

echo "Prepared GitHub release bundle in: $OUT_DIR"
