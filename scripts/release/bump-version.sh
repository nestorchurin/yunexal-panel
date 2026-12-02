#!/usr/bin/env bash
set -euo pipefail

# Synchronously bumps version across Rust, React UI, TypeScript SDK, Alpine APKBUILD,
# Yunexal OS installer/overlay, and experimental Android APK Gradle config.
if [[ $# -ne 1 ]]; then
    echo "Usage: $0 <new-version>   (e.g. 0.6.0-beta.2 or 0.7.0)" >&2
    exit 1
fi

NEW_VER="$1"
if ! [[ "$NEW_VER" =~ ^[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z.-]+)?$ ]]; then
    echo "ERROR: Invalid semver version: '$NEW_VER'" >&2
    exit 1
fi

ROOT_DIR="$(CDPATH= cd -- "$(dirname -- "$0")/../.." && pwd)"
APK_VER="$(printf '%s' "$NEW_VER" | sed -E 's/-beta\.([0-9]+)/_beta\1/; s/-rc\.([0-9]+)/_rc\1/; s/-alpha\.([0-9]+)/_alpha\1/; s/-/_/g')"

python3 - "$ROOT_DIR" "$NEW_VER" "$APK_VER" <<'PY'
import json, pathlib, re, sys

root = pathlib.Path(sys.argv[1])
ver = sys.argv[2]
apk_ver = sys.argv[3]

def replace_regex(rel: str, pattern: str, repl: str):
    p = root / rel
    if not p.exists():
        return
    txt = p.read_text(encoding="utf-8")
    new_txt, count = re.subn(pattern, repl, txt, flags=re.MULTILINE)
    if count:
        p.write_text(new_txt, encoding="utf-8")
        print(f"  updated {rel} ({count} match)")

# 1. Cargo.toml (package version only)
replace_regex("Cargo.toml", r'^(version\s*=\s*)"[^"]+"', rf'\1"{ver}"')

# 2. frontend/package.json & sdk/ts/package.json
for rel in ("frontend/package.json", "sdk/ts/package.json"):
    p = root / rel
    if p.exists():
        data = json.loads(p.read_text(encoding="utf-8"))
        data["version"] = ver
        p.write_text(json.dumps(data, indent=2) + "\n", encoding="utf-8")
        print(f"  updated {rel}")

# 3. Alpine APKBUILD
replace_regex("distro/alpine/APKBUILD", r'^pkgver=.*$', f"pkgver={apk_ver}")
replace_regex("distro/alpine/APKBUILD", r'^_srcver=.*$', f"_srcver={ver}")

# 4. Yunexal OS installer & apkovl
replace_regex("distro/yunexal-os/yunexal-os-installer.sh", r'^VERSION="[^"]+"$', f'VERSION="{ver}"')
replace_regex("distro/yunexal-os/genapkovl-yunexal-os.sh", r'^VERSION="[^"]+"$', f'VERSION="{ver}"')
replace_regex("distro/yunexal-os/genapkovl-yunexal-os.sh", r'^VERSION_ID="[^"]+"$', f'VERSION_ID="{ver}"')
replace_regex(
    "distro/yunexal-os/genapkovl-yunexal-os.sh",
    r'^PRETTY_NAME="Yunexal OS [^"]+ Live Installer \(Alpine musl\)"$',
    f'PRETTY_NAME="Yunexal OS {ver} Live Installer (Alpine musl)"',
)
replace_regex(
    "distro/yunexal-os/genapkovl-yunexal-os.sh",
    r'^Yunexal OS [^ ]+ Live Installer',
    f'Yunexal OS {ver} Live Installer',
)
replace_regex(
    "distro/yunexal-os/genapkovl-yunexal-os.sh",
    r'^Yunexal OS [^ ]+ Live Environment',
    f'Yunexal OS {ver} Live Environment',
)

# 5. Compose default version tag
replace_regex(
    "distro/containers/compose.yaml",
    r'\$\{YUNEXAL_VERSION:-[^}]+\}',
    f'${{YUNEXAL_VERSION:-{ver}}}',
)

# 6. Experimental Android Gradle versionName
replace_regex(
    "mobile/android/app/build.gradle.kts",
    r'^(\s*versionName\s*=\s*)"[^"]+"',
    rf'\1"{ver}"',
)
PY

echo "==> Version bumped to ${NEW_VER}."
echo "    Remember to run 'cargo check' to refresh Cargo.lock if Cargo.toml version changed."
