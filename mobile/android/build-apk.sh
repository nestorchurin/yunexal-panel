#!/bin/sh
set -eu

# Experimental Android APK builder for Yunexal Mobile (best-effort; no stability guarantees).
# Requires: JDK 17+, Android SDK (ANDROID_HOME), and `gradle` or `./gradlew`.
SCRIPT_DIR="$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)"
VERSION="${1:-0.6.0-beta.1}"
OUT_DIR="${2:-$SCRIPT_DIR/../../out}"

ANDROID_HOME="${ANDROID_HOME:-${ANDROID_SDK_ROOT:-}}"
if [ -z "${ANDROID_HOME}" ] || [ ! -d "${ANDROID_HOME}" ]; then
    echo "SKIPPED: ANDROID_HOME not set or SDK directory missing." >&2
    echo "To enable Android APK builds on this server, install Android cmdline-tools (platforms;android-35 build-tools;35.0.0) and export ANDROID_HOME." >&2
    exit 42
fi

GRADLE_CMD=""
if [ -x "${SCRIPT_DIR}/gradlew" ]; then
    GRADLE_CMD="${SCRIPT_DIR}/gradlew"
elif command -v gradle >/dev/null 2>&1; then
    GRADLE_CMD="gradle"
else
    echo "SKIPPED: neither ./gradlew nor system 'gradle' found." >&2
    exit 42
fi

mkdir -p "${OUT_DIR}"
touch "${SCRIPT_DIR}/app/proguard-rules.pro"
(
    cd "${SCRIPT_DIR}"
    "${GRADLE_CMD}" assembleRelease --no-daemon
)

APK_SRC="${SCRIPT_DIR}/app/build/outputs/apk/release/app-release.apk"
if [ ! -f "${APK_SRC}" ]; then
    APK_SRC="${SCRIPT_DIR}/app/build/outputs/apk/release/app-release-unsigned.apk"
fi

APK_DST="${OUT_DIR}/yunexal-mobile-${VERSION}-experimental.apk"
cp "${APK_SRC}" "${APK_DST}"
echo "==> Built experimental Android APK: ${APK_DST}"
