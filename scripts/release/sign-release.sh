#!/usr/bin/env bash
set -euo pipefail

# Signs SHA256SUMS.txt and manifest.json inside a release directory.
# Supported methods: auto | minisign | cosign | openssl | none
RELEASE_DIR="${1:?Usage: $0 <release_dir> [auto|minisign|cosign|openssl|none]}"
METHOD="${2:-auto}"
KEY_DIR="${YUNEXAL_SIGN_DIR:-$HOME/.yunexal-release}"

if [[ "$METHOD" == "none" ]]; then
    echo "==> Signing skipped (--sign none)"
    exit 0
fi

if [[ "$METHOD" == "auto" ]]; then
    if command -v minisign >/dev/null 2>&1; then
        METHOD="minisign"
    elif command -v cosign >/dev/null 2>&1; then
        METHOD="cosign"
    elif command -v openssl >/dev/null 2>&1; then
        METHOD="openssl"
    else
        echo "ERROR: No signing tool found (install minisign, cosign, or openssl)." >&2
        exit 1
    fi
fi

mkdir -p "$KEY_DIR"
chmod 700 "$KEY_DIR"

sign_minisign() {
    local sec="$KEY_DIR/minisign.key"
    local pub="$KEY_DIR/minisign.pub"
    if [[ ! -f "$sec" || ! -f "$pub" ]]; then
        echo "==> Generating local minisign keypair in $KEY_DIR (unencrypted for automated builds; protect file perms 0600)"
        minisign -GW -s "$sec" -p "$pub" >/dev/null
        chmod 600 "$sec"
        chmod 644 "$pub"
    fi
    cp "$pub" "$RELEASE_DIR/yunexal-release.pub"
    for target in SHA256SUMS.txt manifest.json; do
        if [[ -f "$RELEASE_DIR/$target" ]]; then
            minisign -Sm "$RELEASE_DIR/$target" -s "$sec" -t "Yunexal Release Signature" >/dev/null
            minisign -Vm "$RELEASE_DIR/$target" -p "$pub" >/dev/null
            echo "  signed & verified (minisign): $target.minisig"
        fi
    done
}

sign_cosign() {
    local sec="$KEY_DIR/cosign.key"
    local pub="$KEY_DIR/cosign.pub"
    export COSIGN_PASSWORD="${COSIGN_PASSWORD:-}"
    if [[ ! -f "$sec" || ! -f "$pub" ]]; then
        echo "==> Generating local cosign keypair in $KEY_DIR"
        (cd "$KEY_DIR" && cosign generate-key-pair)
        chmod 600 "$sec"
    fi
    cp "$pub" "$RELEASE_DIR/yunexal-release.pub"
    for target in SHA256SUMS.txt manifest.json; do
        if [[ -f "$RELEASE_DIR/$target" ]]; then
            cosign sign-blob --yes --key "$sec" \
                --output-signature "$RELEASE_DIR/$target.sig" \
                "$RELEASE_DIR/$target" >/dev/null
            cosign verify-blob --key "$pub" \
                --signature "$RELEASE_DIR/$target.sig" \
                "$RELEASE_DIR/$target" >/dev/null
            echo "  signed & verified (cosign): $target.sig"
        fi
    done
}

sign_openssl() {
    local sec="$KEY_DIR/ed25519.key"
    local pub="$KEY_DIR/ed25519.pub"
    if [[ ! -f "$sec" || ! -f "$pub" ]]; then
        echo "==> Generating local Ed25519 signing keypair in $KEY_DIR"
        openssl genpkey -algorithm ED25519 -out "$sec"
        openssl pkey -in "$sec" -pubout -out "$pub"
        chmod 600 "$sec"
        chmod 644 "$pub"
    fi
    cp "$pub" "$RELEASE_DIR/yunexal-release.pub"
    for target in SHA256SUMS.txt manifest.json; do
        if [[ -f "$RELEASE_DIR/$target" ]]; then
            openssl pkeyutl -sign -inkey "$sec" -rawin \
                -in "$RELEASE_DIR/$target" -out "$RELEASE_DIR/$target.sig"
            openssl pkeyutl -verify -pubin -inkey "$pub" -rawin \
                -in "$RELEASE_DIR/$target" -sigfile "$RELEASE_DIR/$target.sig" >/dev/null
            echo "  signed & verified (openssl ed25519): $target.sig"
        fi
    done
}

case "$METHOD" in
    minisign) sign_minisign ;;
    cosign)   sign_cosign ;;
    openssl)  sign_openssl ;;
    *)
        echo "ERROR: Unsupported signing method: $METHOD" >&2
        exit 1
        ;;
esac

# Record actual signer method into manifest.json
if [[ -f "$RELEASE_DIR/manifest.json" ]]; then
    python3 - "$RELEASE_DIR/manifest.json" "$METHOD" <<'PY'
import json, pathlib, sys
p = pathlib.Path(sys.argv[1])
m = sys.argv[2]
data = json.loads(p.read_text(encoding="utf-8"))
data["signing"] = {
    "method": m,
    "public_key": "yunexal-release.pub",
    "signature_ext": ".minisig" if m == "minisign" else ".sig",
}
p.write_text(json.dumps(data, indent=2) + "\n", encoding="utf-8")
PY
    # Re-sign manifest.json after stamping final signing metadata
    case "$METHOD" in
        minisign) minisign -Sm "$RELEASE_DIR/manifest.json" -s "$KEY_DIR/minisign.key" -t "Yunexal Release Signature" >/dev/null ;;
        cosign)   COSIGN_PASSWORD="${COSIGN_PASSWORD:-}" cosign sign-blob --yes --key "$KEY_DIR/cosign.key" --output-signature "$RELEASE_DIR/manifest.json.sig" "$RELEASE_DIR/manifest.json" >/dev/null ;;
        openssl)  openssl pkeyutl -sign -inkey "$KEY_DIR/ed25519.key" -rawin -in "$RELEASE_DIR/manifest.json" -out "$RELEASE_DIR/manifest.json.sig" ;;
    esac
fi
