#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "${SCRIPT_DIR}/.." && pwd)"

CRATE_MANIFEST="${REPO_ROOT}/crates/omacal-app/Cargo.toml"
PLIST_TEMPLATE="${REPO_ROOT}/crates/omacal-app/Info.plist"
ICON_ICNS="${REPO_ROOT}/crates/omacal-app/icons/icon.icns"

TARGET_TRIPLE=""
SKIP_BUILD=0
BUILD_DMG=0
SIGN_MINISIGN=0

usage() {
    cat <<'EOF'
Usage: scripts/package-macos.sh [OPTIONS]

Build the release `omacal` binary and assemble:
  - target/release/bundle/macos/OmaCal.app
  - target/release/bundle/macos/OmaCal.app.tar.gz (+ optional .sig)
  - target/release/bundle/dmg/OmaCal_<version>_<arch>.dmg (with --dmg)

Options:
  --target <triple>   Rust target triple (e.g. aarch64-apple-darwin)
  --skip-build        Skip `cargo build --release` and reuse existing binary
  --dmg               Also create compressed .dmg via hdiutil
  --minisign          Require minisign signing of OmaCal.app.tar.gz
  -h, --help          Show this help message
EOF
}

while [[ $# -gt 0 ]]; do
    case "$1" in
        -h|--help)
            usage
            exit 0
            ;;
        --target)
            [[ $# -ge 2 ]] || { echo "error: --target requires a value" >&2; exit 2; }
            TARGET_TRIPLE="$2"
            shift 2
            ;;
        --skip-build)
            SKIP_BUILD=1
            shift
            ;;
        --dmg)
            BUILD_DMG=1
            shift
            ;;
        --minisign)
            SIGN_MINISIGN=1
            shift
            ;;
        *)
            echo "error: unknown option '$1'" >&2
            usage >&2
            exit 2
            ;;
    esac
done

if [[ "$(uname -s)" != "Darwin" ]]; then
    echo "error: scripts/package-macos.sh must run on macOS" >&2
    exit 1
fi

VERSION="$(awk -F'"' '/^version[[:space:]]*=/{print $2; exit}' "${CRATE_MANIFEST}")"
if [[ -z "${VERSION}" ]]; then
    echo "error: failed to read version from ${CRATE_MANIFEST}" >&2
    exit 1
fi

if [[ -n "${TARGET_TRIPLE}" ]]; then
    case "${TARGET_TRIPLE}" in
        aarch64-*) ARCH="aarch64" ;;
        x86_64-*) ARCH="x86_64" ;;
        *) ARCH="$(uname -m)" ;;
    esac
else
    ARCH="$(uname -m)"
fi
[[ "${ARCH}" == "arm64" ]] && ARCH="aarch64"

TARGET_DIR="${CARGO_TARGET_DIR:-${REPO_ROOT}/target}"
if [[ -n "${TARGET_TRIPLE}" ]]; then
    RELEASE_DIR="${TARGET_DIR}/${TARGET_TRIPLE}/release"
else
    RELEASE_DIR="${TARGET_DIR}/release"
fi
BIN_PATH="${RELEASE_DIR}/omacal"

BUNDLE_ROOT="${TARGET_DIR}/release/bundle"
MACOS_BUNDLE_DIR="${BUNDLE_ROOT}/macos"
DMG_BUNDLE_DIR="${BUNDLE_ROOT}/dmg"
APP_DIR="${MACOS_BUNDLE_DIR}/OmaCal.app"
TARBALL_PATH="${MACOS_BUNDLE_DIR}/OmaCal.app.tar.gz"
DMG_PATH="${DMG_BUNDLE_DIR}/OmaCal_${VERSION}_${ARCH}.dmg"

TMP_DIR="$(mktemp -d "${TMPDIR:-/tmp}/omacal_pkg_macos.XXXXXX")"
KEYCHAIN_NAME=""
cleanup() {
    if [[ -n "${KEYCHAIN_NAME}" ]]; then
        security delete-keychain "${KEYCHAIN_NAME}" >/dev/null 2>&1 || true
    fi
    rm -rf "${TMP_DIR}"
}
trap cleanup EXIT

if [[ "${SKIP_BUILD}" -eq 0 ]]; then
    build_args=(build --release --locked -p omacal)
    if [[ -n "${TARGET_TRIPLE}" ]]; then
        build_args+=(--target "${TARGET_TRIPLE}")
    fi
    (cd "${REPO_ROOT}" && cargo "${build_args[@]}")
fi

if [[ ! -x "${BIN_PATH}" ]]; then
    echo "error: release binary not found at ${BIN_PATH}" >&2
    exit 1
fi

if [[ ! -f "${ICON_ICNS}" ]]; then
    echo "error: macOS icon not found at ${ICON_ICNS}" >&2
    exit 1
fi

rm -rf "${APP_DIR}"
mkdir -p "${APP_DIR}/Contents/MacOS" "${APP_DIR}/Contents/Resources"

cp "${BIN_PATH}" "${APP_DIR}/Contents/MacOS/omacal"
chmod 0755 "${APP_DIR}/Contents/MacOS/omacal"
cp "${ICON_ICNS}" "${APP_DIR}/Contents/Resources/icon.icns"
printf 'APPL????' > "${APP_DIR}/Contents/PkgInfo"

ALERT_STYLE="alert"
if [[ -f "${PLIST_TEMPLATE}" ]]; then
    parsed_style="$(awk -F'[<>]' '/NSUserNotificationAlertStyle/{getline; print $3; exit}' "${PLIST_TEMPLATE}")"
    if [[ -n "${parsed_style}" ]]; then
        ALERT_STYLE="${parsed_style}"
    fi
fi

cat > "${APP_DIR}/Contents/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleDevelopmentRegion</key>
  <string>en</string>
  <key>CFBundleDisplayName</key>
  <string>OmaCal</string>
  <key>CFBundleDocumentTypes</key>
  <array>
    <dict>
      <key>CFBundleTypeExtensions</key>
      <array>
        <string>ics</string>
      </array>
      <key>CFBundleTypeMIMETypes</key>
      <array>
        <string>text/calendar</string>
      </array>
      <key>CFBundleTypeName</key>
      <string>iCalendar Event</string>
      <key>CFBundleTypeRole</key>
      <string>Viewer</string>
    </dict>
  </array>
  <key>CFBundleExecutable</key>
  <string>omacal</string>
  <key>CFBundleIconFile</key>
  <string>icon.icns</string>
  <key>CFBundleIdentifier</key>
  <string>com.omacal.app</string>
  <key>CFBundleInfoDictionaryVersion</key>
  <string>6.0</string>
  <key>CFBundleName</key>
  <string>OmaCal</string>
  <key>CFBundlePackageType</key>
  <string>APPL</string>
  <key>CFBundleShortVersionString</key>
  <string>${VERSION}</string>
  <key>CFBundleVersion</key>
  <string>${VERSION}</string>
  <key>LSApplicationCategoryType</key>
  <string>public.app-category.productivity</string>
  <key>LSMinimumSystemVersion</key>
  <string>11.0</string>
  <key>NSHighResolutionCapable</key>
  <true/>
  <key>NSUserNotificationAlertStyle</key>
  <string>${ALERT_STYLE}</string>
</dict>
</plist>
EOF

if command -v plutil >/dev/null 2>&1; then
    plutil -lint "${APP_DIR}/Contents/Info.plist" >/dev/null
fi

SIGN_IDENTITY=""
if [[ -n "${APPLE_CERTIFICATE:-}" && -n "${APPLE_CERTIFICATE_PASSWORD:-}" ]]; then
    CERT_PATH="${TMP_DIR}/cert.p12"
    KEYCHAIN_PATH="${TMP_DIR}/omacal-signing.keychain-db"
    KEYCHAIN_PW="$(LC_ALL=C tr -dc 'A-Za-z0-9' </dev/urandom | head -c 24 || echo 'omacal-signing-pass')"
    printf '%s' "${APPLE_CERTIFICATE}" | base64 --decode > "${CERT_PATH}"
    security create-keychain -p "${KEYCHAIN_PW}" "${KEYCHAIN_PATH}"
    security set-keychain-settings -lut 21600 "${KEYCHAIN_PATH}"
    security unlock-keychain -p "${KEYCHAIN_PW}" "${KEYCHAIN_PATH}"
    security import "${CERT_PATH}" -P "${APPLE_CERTIFICATE_PASSWORD}" -A -t cert -f pkcs12 -k "${KEYCHAIN_PATH}"
    security set-key-partition-list -S apple-tool:,apple:,codesign: -s -k "${KEYCHAIN_PW}" "${KEYCHAIN_PATH}"
    security list-keychains -d user -s "${KEYCHAIN_PATH}" $(security list-keychains -d user | tr -d '"' | tr '\n' ' ')
    KEYCHAIN_NAME="${KEYCHAIN_PATH}"
    SIGN_IDENTITY="${APPLE_SIGNING_IDENTITY:-}"
    if [[ -z "${SIGN_IDENTITY}" ]]; then
        SIGN_IDENTITY="$(security find-identity -v -p codesigning "${KEYCHAIN_PATH}" | sed -n 's/.*"\(Developer ID Application:[^"]*\)".*/\1/p' | head -1)"
    fi
elif [[ -n "${APPLE_SIGNING_IDENTITY:-}" ]]; then
    SIGN_IDENTITY="${APPLE_SIGNING_IDENTITY}"
fi

NOTARY_KEY_PATH=""
if [[ -n "${APPLE_API_KEY_PATH:-}" && -f "${APPLE_API_KEY_PATH}" ]]; then
    NOTARY_KEY_PATH="${APPLE_API_KEY_PATH}"
elif [[ -n "${APPLE_API_KEY_CONTENT:-}" ]]; then
    NOTARY_KEY_PATH="${TMP_DIR}/apple-api-key.p8"
    printf '%s\n' "${APPLE_API_KEY_CONTENT}" > "${NOTARY_KEY_PATH}"
    chmod 0600 "${NOTARY_KEY_PATH}"
fi

if [[ -n "${SIGN_IDENTITY}" ]]; then
    echo "Signing ${APP_DIR} with identity: ${SIGN_IDENTITY}"
    codesign --force --deep --options runtime --timestamp --sign "${SIGN_IDENTITY}" "${APP_DIR}"
    codesign --verify --deep --strict "${APP_DIR}"
    if [[ -n "${APPLE_API_ISSUER:-}" && -n "${APPLE_API_KEY:-}" && -n "${NOTARY_KEY_PATH}" ]]; then
        NOTARY_ZIP="${TMP_DIR}/OmaCal-notary.zip"
        ditto -c -k --keepParent "${APP_DIR}" "${NOTARY_ZIP}"
        xcrun notarytool submit "${NOTARY_ZIP}" \
            --key "${NOTARY_KEY_PATH}" \
            --key-id "${APPLE_API_KEY}" \
            --issuer "${APPLE_API_ISSUER}" \
            --wait
        xcrun stapler staple "${APP_DIR}"
    fi
else
    echo "Ad-hoc signing ${APP_DIR} (no Apple Developer signing identity configured)"
    codesign --force --deep --sign - "${APP_DIR}"
    codesign --verify --deep --strict "${APP_DIR}"
fi

rm -f "${TARBALL_PATH}" "${TARBALL_PATH}.sig"
COPYFILE_DISABLE=1 tar -cf - -C "${MACOS_BUNDLE_DIR}" "OmaCal.app" | gzip -9 -n > "${TARBALL_PATH}"

MINISIGN_SECRET_FILE=""
if [[ -n "${MINISIGN_KEY_FILE:-}" && -f "${MINISIGN_KEY_FILE}" ]]; then
    MINISIGN_SECRET_FILE="${MINISIGN_KEY_FILE}"
elif [[ -n "${MINISIGN_KEY:-}" ]]; then
    MINISIGN_SECRET_FILE="${TMP_DIR}/minisign.key"
    printf '%s\n' "${MINISIGN_KEY}" > "${MINISIGN_SECRET_FILE}"
    chmod 0600 "${MINISIGN_SECRET_FILE}"
elif [[ -n "${TAURI_SIGNING_PRIVATE_KEY:-}" ]]; then
    MINISIGN_SECRET_FILE="${TMP_DIR}/minisign.key"
    if printf '%s' "${TAURI_SIGNING_PRIVATE_KEY}" | grep -q "untrusted comment:"; then
        printf '%s\n' "${TAURI_SIGNING_PRIVATE_KEY}" > "${MINISIGN_SECRET_FILE}"
    else
        printf '%s' "${TAURI_SIGNING_PRIVATE_KEY}" | base64 --decode > "${MINISIGN_SECRET_FILE}"
    fi
    chmod 0600 "${MINISIGN_SECRET_FILE}"
fi

if [[ -n "${MINISIGN_SECRET_FILE}" ]]; then
    if ! command -v minisign >/dev/null 2>&1; then
        echo "error: minisign key provided, but 'minisign' binary was not found in PATH" >&2
        exit 1
    fi
    MINISIGN_PW="${MINISIGN_KEY_PASSWORD:-${TAURI_SIGNING_PRIVATE_KEY_PASSWORD:-}}"
    if [[ -n "${MINISIGN_PW}" ]]; then
        printf '%s\n' "${MINISIGN_PW}" | minisign -Sm "${TARBALL_PATH}" -s "${MINISIGN_SECRET_FILE}" -x "${TARBALL_PATH}.sig"
    else
        minisign -Sm "${TARBALL_PATH}" -s "${MINISIGN_SECRET_FILE}" -x "${TARBALL_PATH}.sig" </dev/null
    fi
elif [[ "${SIGN_MINISIGN}" -eq 1 ]]; then
    echo "error: --minisign requested, but no MINISIGN_KEY_FILE/MINISIGN_KEY provided" >&2
    exit 1
fi

if [[ "${BUILD_DMG}" -eq 1 ]]; then
    mkdir -p "${DMG_BUNDLE_DIR}"
    rm -f "${DMG_PATH}"
    DMG_STAGE="${TMP_DIR}/dmg-stage"
    mkdir -p "${DMG_STAGE}"
    cp -R "${APP_DIR}" "${DMG_STAGE}/OmaCal.app"
    ln -s /Applications "${DMG_STAGE}/Applications"
    hdiutil create \
        -volname "OmaCal" \
        -srcfolder "${DMG_STAGE}" \
        -ov \
        -format UDZO \
        "${DMG_PATH}"
    if [[ -n "${SIGN_IDENTITY}" ]]; then
        codesign --force --timestamp --sign "${SIGN_IDENTITY}" "${DMG_PATH}"
        if [[ -n "${APPLE_API_ISSUER:-}" && -n "${APPLE_API_KEY:-}" && -n "${NOTARY_KEY_PATH}" ]]; then
            xcrun notarytool submit "${DMG_PATH}" \
                --key "${NOTARY_KEY_PATH}" \
                --key-id "${APPLE_API_KEY}" \
                --issuer "${APPLE_API_ISSUER}" \
                --wait
            xcrun stapler staple "${DMG_PATH}"
        fi
    fi
    echo "Created ${DMG_PATH}"
fi

echo "Created ${APP_DIR}"
echo "Created ${TARBALL_PATH}"
