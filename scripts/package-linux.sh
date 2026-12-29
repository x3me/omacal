#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "${SCRIPT_DIR}/.." && pwd)"

CRATE_MANIFEST="${REPO_ROOT}/crates/omacal-app/Cargo.toml"
DESKTOP_FILE="${REPO_ROOT}/packaging/linux/omacal.desktop"
ICONS_DIR="${REPO_ROOT}/crates/omacal-app/icons"

TARGET_TRIPLE=""
SKIP_BUILD=0
DO_APPIMAGE=0
DO_DEB=0
DO_RPM=0
DO_MANIFEST=0
ASSETS_DIR=""
MANIFEST_OUT=""
MANIFEST_VERSION=""
ALLOW_UNSIGNED=0
GITHUB_REPO="${GITHUB_REPOSITORY:-x3me/omacal}"
APPLE_SIGNED="${APPLE_SIGNED:-false}"

usage() {
    cat <<'EOF'
Usage: scripts/package-linux.sh [OPTIONS]

Build the release `omacal` binary and assemble Linux distribution artifacts
and updater metadata (`latest.json`).

Options:
  --target <triple>      Rust target triple (e.g. x86_64-unknown-linux-gnu)
  --skip-build           Skip `cargo build --release` and reuse existing binary
  --appimage             Build AppDir, .AppImage, .AppImage.zsync (+ optional .sig)
  --deb                  Build .deb package via cargo-deb
  --rpm                  Build .rpm package via cargo-generate-rpm
  --all                  Build AppImage, .deb, and .rpm (default when no target flag is set)
  --manifest             Assemble updater latest.json from release assets
  --assets-dir <dir>     Directory containing release assets for --manifest
  --manifest-out <path>  Output path for latest.json (default: <assets-dir>/latest.json)
  --version <ver>        Override version string (without leading 'v')
  --repo <owner/name>    GitHub repository slug (default: x3me/omacal)
  --allow-unsigned       Omit AppImages lacking a .sig instead of failing
  -h, --help             Show this help message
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
        --appimage)
            DO_APPIMAGE=1
            shift
            ;;
        --deb)
            DO_DEB=1
            shift
            ;;
        --rpm)
            DO_RPM=1
            shift
            ;;
        --all)
            DO_APPIMAGE=1
            DO_DEB=1
            DO_RPM=1
            shift
            ;;
        --manifest)
            DO_MANIFEST=1
            shift
            ;;
        --assets-dir)
            [[ $# -ge 2 ]] || { echo "error: --assets-dir requires a value" >&2; exit 2; }
            ASSETS_DIR="$2"
            shift 2
            ;;
        --manifest-out)
            [[ $# -ge 2 ]] || { echo "error: --manifest-out requires a value" >&2; exit 2; }
            MANIFEST_OUT="$2"
            shift 2
            ;;
        --version)
            [[ $# -ge 2 ]] || { echo "error: --version requires a value" >&2; exit 2; }
            MANIFEST_VERSION="$2"
            shift 2
            ;;
        --repo)
            [[ $# -ge 2 ]] || { echo "error: --repo requires a value" >&2; exit 2; }
            GITHUB_REPO="$2"
            shift 2
            ;;
        --allow-unsigned)
            ALLOW_UNSIGNED=1
            shift
            ;;
        *)
            echo "error: unknown option '$1'" >&2
            usage >&2
            exit 2
            ;;
    esac
done

VERSION="${MANIFEST_VERSION:-$(awk -F'"' '/^version[[:space:]]*=/{print $2; exit}' "${CRATE_MANIFEST}")}"
if [[ -z "${VERSION}" ]]; then
    echo "error: failed to determine version" >&2
    exit 1
fi
VERSION="${VERSION#v}"

if [[ "${DO_APPIMAGE}" -eq 0 && "${DO_DEB}" -eq 0 && "${DO_RPM}" -eq 0 && "${DO_MANIFEST}" -eq 0 ]]; then
    DO_APPIMAGE=1
    DO_DEB=1
    DO_RPM=1
fi

assemble_manifest() {
    local assets_dir="$1"
    local out_file="$2"
    local tag="v${VERSION}"
    local pub_date
    pub_date="$(date -u +%Y-%m-%dT%H:%M:%SZ)"

    command -v jq >/dev/null 2>&1 || { echo "error: jq is required to assemble latest.json" >&2; exit 1; }

    local tmp_json
    tmp_json="$(mktemp)"
    jq -n \
        --arg version "${VERSION}" \
        --arg date "${pub_date}" \
        '{version: $version, pub_date: $date, platforms: {}}' > "${tmp_json}"

    local pair suffix key image sig
    for pair in amd64:linux-x86_64 aarch64:linux-aarch64; do
        suffix="${pair%%:*}"
        key="${pair#*:}"
        image="$(find "${assets_dir}" -maxdepth 2 -type f -name "omacal_*_${suffix}.AppImage" | head -1 || true)"
        if [[ -n "${image}" ]]; then
            if [[ ! -s "${image}.sig" ]]; then
                if [[ "${ALLOW_UNSIGNED}" -eq 1 ]]; then
                    echo "warning: skipping unsigned AppImage ${image} (--allow-unsigned)" >&2
                    continue
                fi
                echo "error: missing or empty signature file ${image}.sig (pass --allow-unsigned to omit unsigned AppImages)" >&2
                exit 1
            fi
            local base
            base="$(basename "${image}")"
            sig="$(cat "${image}.sig")"
            jq \
                --arg key "${key}" \
                --arg sig "${sig}" \
                --arg url "https://github.com/${GITHUB_REPO}/releases/download/${tag}/${base}" \
                '.platforms[$key] = {signature: $sig, url: $url}' \
                "${tmp_json}" > "${tmp_json}.next"
            mv "${tmp_json}.next" "${tmp_json}"
        fi
    done

    local mac
    mac="$(find "${assets_dir}" -maxdepth 2 -type f -name "*.app.tar.gz" | head -1 || true)"
    if [[ -n "${mac}" && -s "${mac}.sig" && "${APPLE_SIGNED}" == "true" ]]; then
        local mac_base mac_key
        mac_base="$(basename "${mac}")"
        if [[ "${mac_base}" == *x86_64* ]]; then
            mac_key="darwin-x86_64"
        else
            mac_key="darwin-aarch64"
        fi
        sig="$(cat "${mac}.sig")"
        jq \
            --arg key "${mac_key}" \
            --arg sig "${sig}" \
            --arg url "https://github.com/${GITHUB_REPO}/releases/download/${tag}/${mac_base}" \
            '.platforms[$key] = {signature: $sig, url: $url}' \
            "${tmp_json}" > "${tmp_json}.next"
        mv "${tmp_json}.next" "${tmp_json}"
    fi

    mkdir -p "$(dirname "${out_file}")"
    mv "${tmp_json}" "${out_file}"
    echo "Created ${out_file}"
}

if [[ "${DO_MANIFEST}" -eq 1 && "${DO_APPIMAGE}" -eq 0 && "${DO_DEB}" -eq 0 && "${DO_RPM}" -eq 0 ]]; then
    ASSETS_DIR="${ASSETS_DIR:-${REPO_ROOT}/target/release/bundle}"
    MANIFEST_OUT="${MANIFEST_OUT:-${ASSETS_DIR}/latest.json}"
    assemble_manifest "${ASSETS_DIR}" "${MANIFEST_OUT}"
    exit 0
fi

if [[ "$(uname -s)" != "Linux" ]]; then
    echo "error: Linux packaging requires Linux (use --manifest on other hosts to assemble latest.json)" >&2
    exit 1
fi

if [[ -n "${TARGET_TRIPLE}" ]]; then
    case "${TARGET_TRIPLE}" in
        x86_64-*) HOST_ARCH="x86_64" ;;
        aarch64-*) HOST_ARCH="aarch64" ;;
        *) HOST_ARCH="$(uname -m)" ;;
    esac
else
    HOST_ARCH="$(uname -m)"
fi

case "${HOST_ARCH}" in
    x86_64)
        APPIMAGE_ARCH="amd64"
        TOOL_ARCH="x86_64"
        DEB_ARCH="amd64"
        RPM_ARCH="x86_64"
        ;;
    aarch64|arm64)
        APPIMAGE_ARCH="aarch64"
        TOOL_ARCH="aarch64"
        DEB_ARCH="arm64"
        RPM_ARCH="aarch64"
        ;;
    *)
        echo "error: unsupported Linux architecture: ${HOST_ARCH}" >&2
        exit 1
        ;;
esac

TARGET_DIR="${CARGO_TARGET_DIR:-${REPO_ROOT}/target}"
if [[ -n "${TARGET_TRIPLE}" ]]; then
    RELEASE_DIR="${TARGET_DIR}/${TARGET_TRIPLE}/release"
else
    RELEASE_DIR="${TARGET_DIR}/release"
fi
BIN_PATH="${RELEASE_DIR}/omacal"

BUNDLE_ROOT="${TARGET_DIR}/release/bundle"
APPIMAGE_DIR="${BUNDLE_ROOT}/appimage"
DEB_DIR="${BUNDLE_ROOT}/deb"
RPM_DIR="${BUNDLE_ROOT}/rpm"

TMP_DIR="$(mktemp -d "${TMPDIR:-/tmp}/omacal_pkg_linux.XXXXXX")"
cleanup() {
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

install_icons_into_prefix() {
    local prefix="$1"
    install -Dm644 "${ICONS_DIR}/32x32.png" "${prefix}/share/icons/hicolor/32x32/apps/omacal.png"
    install -Dm644 "${ICONS_DIR}/64x64.png" "${prefix}/share/icons/hicolor/64x64/apps/omacal.png"
    install -Dm644 "${ICONS_DIR}/128x128.png" "${prefix}/share/icons/hicolor/128x128/apps/omacal.png"
    install -Dm644 "${ICONS_DIR}/128x128@2x.png" "${prefix}/share/icons/hicolor/256x256/apps/omacal.png"
    install -Dm644 "${ICONS_DIR}/icon.png" "${prefix}/share/icons/hicolor/512x512/apps/omacal.png"
    install -Dm644 "${ICONS_DIR}/icon.svg" "${prefix}/share/icons/hicolor/scalable/apps/omacal.svg"
}

sign_with_minisign() {
    local target_file="$1"
    local key_file=""
    if [[ -n "${MINISIGN_KEY_FILE:-}" && -f "${MINISIGN_KEY_FILE}" ]]; then
        key_file="${MINISIGN_KEY_FILE}"
    elif [[ -n "${MINISIGN_KEY:-}" ]]; then
        key_file="${TMP_DIR}/minisign.key"
        printf '%s\n' "${MINISIGN_KEY}" > "${key_file}"
        chmod 0600 "${key_file}"
    elif [[ -n "${TAURI_SIGNING_PRIVATE_KEY:-}" ]]; then
        key_file="${TMP_DIR}/minisign.key"
        if printf '%s' "${TAURI_SIGNING_PRIVATE_KEY}" | grep -q "untrusted comment:"; then
            printf '%s\n' "${TAURI_SIGNING_PRIVATE_KEY}" > "${key_file}"
        else
            printf '%s' "${TAURI_SIGNING_PRIVATE_KEY}" | base64 --decode > "${key_file}"
        fi
        chmod 0600 "${key_file}"
    fi

    if [[ -n "${key_file}" ]]; then
        command -v minisign >/dev/null 2>&1 || {
            echo "error: minisign key configured, but 'minisign' binary not found" >&2
            exit 1
        }
        local pw="${MINISIGN_KEY_PASSWORD:-${TAURI_SIGNING_PRIVATE_KEY_PASSWORD:-}}"
        if [[ -n "${pw}" ]]; then
            printf '%s\n' "${pw}" | minisign -Sm "${target_file}" -s "${key_file}" -x "${target_file}.sig"
        else
            minisign -Sm "${target_file}" -s "${key_file}" -x "${target_file}.sig" </dev/null
        fi
    fi
}

if [[ "${DO_APPIMAGE}" -eq 1 ]]; then
    mkdir -p "${APPIMAGE_DIR}"
    APPDIR="${APPIMAGE_DIR}/OmaCal.AppDir"
    IMAGE_PATH="${APPIMAGE_DIR}/omacal_${VERSION}_${APPIMAGE_ARCH}.AppImage"
    rm -rf "${APPDIR}" "${IMAGE_PATH}" "${IMAGE_PATH}.zsync" "${IMAGE_PATH}.sig"

    mkdir -p "${APPDIR}/usr/bin" "${APPDIR}/usr/share/applications"
    install -Dm755 "${BIN_PATH}" "${APPDIR}/usr/bin/omacal"
    install_icons_into_prefix "${APPDIR}/usr"
    cp "${ICONS_DIR}/icon.png" "${APPDIR}/omacal.png"
    ln -sf "omacal.png" "${APPDIR}/.DirIcon"

    cp "${DESKTOP_FILE}" "${APPDIR}/usr/share/applications/omacal.desktop"
    {
        printf 'X-AppImage-Name=omacal\n'
        printf 'X-AppImage-Version=%s\n' "${VERSION}"
        printf 'X-AppImage-Arch=%s\n' "${TOOL_ARCH}"
        printf 'X-AppImage-Homepage=https://github.com/%s\n' "${GITHUB_REPO}"
        printf 'X-AppImage-UpdateURL=https://github.com/%s\n' "${GITHUB_REPO}"
    } >> "${APPDIR}/usr/share/applications/omacal.desktop"
    ln -sf "usr/share/applications/omacal.desktop" "${APPDIR}/omacal.desktop"

    if command -v linuxdeploy >/dev/null 2>&1; then
        APPIMAGE_EXTRACT_AND_RUN=1 linuxdeploy \
            --appdir "${APPDIR}" \
            --executable "${APPDIR}/usr/bin/omacal" \
            --desktop-file "${APPDIR}/usr/share/applications/omacal.desktop" \
            --icon-file "${ICONS_DIR}/icon.png"
    fi

    # Never bundle host-sensitive Wayland/Mesa libs or shadow the host's xdg-open.
    rm -f "${APPDIR}"/usr/lib/libwayland-* "${APPDIR}"/usr/bin/xdg-open

    cat > "${APPDIR}/AppRun" <<'EOF'
#!/bin/sh
set -eu
HERE="$(dirname "$(readlink -f "$0")")"
export PATH="${HERE}/usr/bin:${PATH}"
if [ -d "${HERE}/usr/lib" ]; then
    export LD_LIBRARY_PATH="${HERE}/usr/lib${LD_LIBRARY_PATH:+:${LD_LIBRARY_PATH}}"
fi
exec "${HERE}/usr/bin/omacal" "$@"
EOF
    chmod 0755 "${APPDIR}/AppRun"
    chmod -R a+rX "${APPDIR}"

    APPIMAGE_TOOL="$(command -v appimagetool || true)"
    if [[ -n "${APPIMAGE_TOOL}" ]]; then
        APPIMAGE_EXTRACT_AND_RUN=1 ARCH="${TOOL_ARCH}" "${APPIMAGE_TOOL}" \
            -u "gh-releases-zsync|${GITHUB_REPO%%/*}|${GITHUB_REPO#*/}|latest|omacal_*_${APPIMAGE_ARCH}.AppImage.zsync" \
            "${APPDIR}" "${IMAGE_PATH}"
        test -s "${IMAGE_PATH}.zsync" || {
            echo "error: appimagetool did not produce ${IMAGE_PATH}.zsync" >&2
            exit 1
        }
        sign_with_minisign "${IMAGE_PATH}"
        echo "Created ${IMAGE_PATH}"
        echo "Created ${IMAGE_PATH}.zsync"
    else
        echo "warning: appimagetool not found; prepared AppDir at ${APPDIR} only" >&2
    fi
fi

if [[ "${DO_DEB}" -eq 1 ]]; then
    mkdir -p "${DEB_DIR}"
    DEB_OUT="${DEB_DIR}/omacal_${VERSION}_${DEB_ARCH}.deb"
    rm -f "${DEB_OUT}"

    if command -v cargo-deb >/dev/null 2>&1 || cargo deb --version >/dev/null 2>&1; then
        deb_args=(deb -p omacal --no-build --output "${DEB_OUT}")
        if [[ -n "${TARGET_TRIPLE}" ]]; then
            deb_args+=(--target "${TARGET_TRIPLE}")
        fi
        (cd "${REPO_ROOT}" && cargo "${deb_args[@]}")

        # Merge desktop entry and hicolor icons into the generated .deb so the
        # desktop launcher and file associations match packaging/linux/omacal.desktop.
        if command -v dpkg-deb >/dev/null 2>&1; then
            DEB_STAGE="${TMP_DIR}/deb-stage"
            dpkg-deb -R "${DEB_OUT}" "${DEB_STAGE}"
            install -Dm644 "${DESKTOP_FILE}" "${DEB_STAGE}/usr/share/applications/omacal.desktop"
            install_icons_into_prefix "${DEB_STAGE}/usr"
            (cd "${DEB_STAGE}" && find usr -type f -exec md5sum {} + > DEBIAN/md5sums)
            dpkg-deb --root-owner-group -b "${DEB_STAGE}" "${DEB_OUT}" >/dev/null
        fi
        echo "Created ${DEB_OUT}"
    else
        echo "error: cargo-deb is required to build .deb packages" >&2
        exit 1
    fi
fi

if [[ "${DO_RPM}" -eq 1 ]]; then
    mkdir -p "${RPM_DIR}"
    RPM_OUT="${RPM_DIR}/omacal-${VERSION}-1.${RPM_ARCH}.rpm"
    rm -f "${RPM_OUT}"

    if command -v cargo-generate-rpm >/dev/null 2>&1 || cargo generate-rpm --version >/dev/null 2>&1; then
        rpm_args=(generate-rpm -p "${REPO_ROOT}/crates/omacal-app" -o "${RPM_OUT}")
        if [[ -n "${TARGET_TRIPLE}" ]]; then
            rpm_args+=(--target "${TARGET_TRIPLE}")
        fi
        (cd "${REPO_ROOT}" && cargo "${rpm_args[@]}")
        echo "Created ${RPM_OUT}"
    else
        echo "error: cargo-generate-rpm is required to build .rpm packages" >&2
        exit 1
    fi
fi

if [[ "${DO_MANIFEST}" -eq 1 ]]; then
    ASSETS_DIR="${ASSETS_DIR:-${BUNDLE_ROOT}}"
    MANIFEST_OUT="${MANIFEST_OUT:-${ASSETS_DIR}/latest.json}"
    assemble_manifest "${ASSETS_DIR}" "${MANIFEST_OUT}"
fi
