#!/bin/sh
set -eu

# Android APK builder for Yunexal Mobile (standalone companion app).
# Requires: JDK 17 or 21, Android SDK (ANDROID_HOME), and `gradle` or `./gradlew`.
SCRIPT_DIR="$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)"
VERSION="${1:-0.6.0-beta.1}"
OUT_DIR="${2:-$SCRIPT_DIR/../../out}"

# Prefer JDK 21 if installed (Gradle 8.10 + AGP 8.7 do not support JDK 25+).
if [ -z "${JAVA_HOME:-}" ] || [ ! -x "${JAVA_HOME}/bin/java" ]; then
    if [ -x /usr/lib/jvm/java-21-openjdk-amd64/bin/java ]; then
        export JAVA_HOME=/usr/lib/jvm/java-21-openjdk-amd64
    elif [ -x /usr/lib/jvm/java-17-openjdk-amd64/bin/java ]; then
        export JAVA_HOME=/usr/lib/jvm/java-17-openjdk-amd64
    fi
fi
if [ -n "${JAVA_HOME:-}" ]; then
    export PATH="${JAVA_HOME}/bin:${PATH}"
fi

ANDROID_HOME="${ANDROID_HOME:-${ANDROID_SDK_ROOT:-}}"
if [ -z "${ANDROID_HOME}" ] && [ -d /opt/android-sdk ]; then
    ANDROID_HOME=/opt/android-sdk
fi
export ANDROID_HOME
export ANDROID_SDK_ROOT="${ANDROID_HOME}"

if [ -z "${ANDROID_HOME}" ] || [ ! -d "${ANDROID_HOME}" ]; then
    echo "SKIPPED: ANDROID_HOME not set or SDK directory missing." >&2
    echo "Install Android cmdline-tools (platforms;android-35 build-tools;35.0.0) into /opt/android-sdk or export ANDROID_HOME." >&2
    exit 42
fi

GRADLE_CMD=""
if [ -x "${SCRIPT_DIR}/gradlew" ]; then
    GRADLE_CMD="${SCRIPT_DIR}/gradlew"
elif command -v gradle >/dev/null 2>&1; then
    GRADLE_CMD="gradle"
elif [ -x /opt/gradle/gradle-8.10.2/bin/gradle ]; then
    GRADLE_CMD="/opt/gradle/gradle-8.10.2/bin/gradle"
else
    echo "SKIPPED: neither ./gradlew nor gradle found." >&2
    exit 42
fi

# Generate or reuse a persistent release signing keystore so Android installs/upgrades cleanly.
KEYSTORE_DIR="${HOME}/.yunexal-release"
KEYSTORE_PATH="${YUNEXAL_KEYSTORE:-${KEYSTORE_DIR}/android-release.jks}"
KEYSTORE_PASS="${YUNEXAL_KEYSTORE_PASS:-yunexal-release-keystore}"
KEY_ALIAS="${YUNEXAL_KEY_ALIAS:-yunexal}"
KEY_PASS="${YUNEXAL_KEY_PASS:-yunexal-release-keystore}"

if [ ! -f "${KEYSTORE_PATH}" ]; then
    mkdir -p "$(dirname "${KEYSTORE_PATH}")"
    keytool -genkeypair -v \
        -keystore "${KEYSTORE_PATH}" \
        -storetype PKCS12 \
        -storepass "${KEYSTORE_PASS}" \
        -keypass "${KEY_PASS}" \
        -alias "${KEY_ALIAS}" \
        -keyalg RSA \
        -keysize 2048 \
        -validity 10000 \
        -dname "CN=Yunexal Mobile, OU=Control Plane, O=Yunexal, C=UA" >/dev/null 2>&1
    chmod 600 "${KEYSTORE_PATH}"
fi

export YUNEXAL_VERSION="${VERSION}"
export YUNEXAL_KEYSTORE="${KEYSTORE_PATH}"
export YUNEXAL_KEYSTORE_PASS="${KEYSTORE_PASS}"
export YUNEXAL_KEY_ALIAS="${KEY_ALIAS}"
export YUNEXAL_KEY_PASS="${KEY_PASS}"

mkdir -p "${OUT_DIR}"
(
    cd "${SCRIPT_DIR}"
    "${GRADLE_CMD}" assembleRelease --no-daemon
)

APK_SRC="${SCRIPT_DIR}/app/build/outputs/apk/release/app-release.apk"
if [ ! -f "${APK_SRC}" ]; then
    echo "ERROR: signed release APK not found at ${APK_SRC}" >&2
    exit 1
fi

APK_DST="${OUT_DIR}/yunexal-mobile-${VERSION}-experimental.apk"
cp "${APK_SRC}" "${APK_DST}"

APKSIGNER="${ANDROID_HOME}/build-tools/35.0.0/apksigner"
if [ -x "${APKSIGNER}" ]; then
    "${APKSIGNER}" verify "${APK_DST}"
fi

echo "==> Built & signed Android APK: ${APK_DST}"
ls -lh "${APK_DST}"
sha256sum "${APK_DST}"
