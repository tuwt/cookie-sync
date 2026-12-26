#!/usr/bin/env sh
set -eu

# Installer for cookie-sync from GitHub Releases.
#
# Usage:
#   curl -fsSL https://raw.githubusercontent.com/<owner>/<repo>/main/install.sh | sh
#
# Optional environment variables:
#   COOKIE_SYNC_REPO=owner/repo   (override GitHub repo)
#   COOKIE_SYNC_VERSION=v0.1.0    (install a specific release tag; default: latest)
#   INSTALL_DIR=/usr/local/bin    (override install directory; default: ~/.local/bin)

REPO="${COOKIE_SYNC_REPO:-tuwt/cookie-sync}"
BIN_NAME="cookie-sync"
INSTALL_DIR="${INSTALL_DIR:-${HOME}/.local/bin}"

OS="$(uname -s)"
ARCH="$(uname -m)"

case "${OS}" in
  Darwin)
    case "${ARCH}" in
      arm64)  TARGET="aarch64-apple-darwin" ;;
      x86_64) TARGET="x86_64-apple-darwin" ;;
      *) echo "error: unsupported macOS architecture: ${ARCH}" >&2; exit 1 ;;
    esac
    ;;
  Linux)
    case "${ARCH}" in
      x86_64 | amd64) TARGET="x86_64-unknown-linux-gnu" ;;
      *) echo "error: unsupported Linux architecture: ${ARCH}" >&2; exit 1 ;;
    esac
    ;;
  *)
    echo "error: unsupported OS: ${OS}" >&2
    exit 1
    ;;
esac

ARCHIVE="${BIN_NAME}-${TARGET}.tar.gz"
if [ -n "${COOKIE_SYNC_VERSION:-}" ]; then
  BASE_URL="https://github.com/${REPO}/releases/download/${COOKIE_SYNC_VERSION}"
else
  BASE_URL="https://github.com/${REPO}/releases/latest/download"
fi

TMP_DIR="$(mktemp -d "${TMPDIR:-/tmp}/${BIN_NAME}-install.XXXXXX")"
trap 'rm -rf "${TMP_DIR}"' EXIT

echo "Downloading ${ARCHIVE} from ${BASE_URL} ..."
curl -fsSL "${BASE_URL}/${ARCHIVE}" -o "${TMP_DIR}/${ARCHIVE}"
curl -fsSL "${BASE_URL}/SHA256SUMS.txt" -o "${TMP_DIR}/SHA256SUMS.txt"

EXPECTED_SHA="$(awk -v f="${ARCHIVE}" '$2 == f { print $1 }' "${TMP_DIR}/SHA256SUMS.txt")"
if [ -z "${EXPECTED_SHA}" ]; then
  echo "error: checksum entry for ${ARCHIVE} not found in SHA256SUMS.txt" >&2
  exit 1
fi

if command -v sha256sum >/dev/null 2>&1; then
  ACTUAL_SHA="$(sha256sum "${TMP_DIR}/${ARCHIVE}" | awk '{ print $1 }')"
elif command -v shasum >/dev/null 2>&1; then
  ACTUAL_SHA="$(shasum -a 256 "${TMP_DIR}/${ARCHIVE}" | awk '{ print $1 }')"
else
  echo "warning: neither sha256sum nor shasum found; skipping checksum verification" >&2
  ACTUAL_SHA="${EXPECTED_SHA}"
fi

if [ "${ACTUAL_SHA}" != "${EXPECTED_SHA}" ]; then
  echo "error: SHA256 mismatch for ${ARCHIVE}" >&2
  echo "  expected: ${EXPECTED_SHA}" >&2
  echo "  actual:   ${ACTUAL_SHA}" >&2
  exit 1
fi

tar -xzf "${TMP_DIR}/${ARCHIVE}" -C "${TMP_DIR}"
mkdir -p "${INSTALL_DIR}"
install -m 0755 "${TMP_DIR}/${BIN_NAME}" "${INSTALL_DIR}/${BIN_NAME}"

# Clear macOS quarantine attribute defensively if present.
if [ "${OS}" = "Darwin" ] && command -v xattr >/dev/null 2>&1; then
  xattr -d com.apple.quarantine "${INSTALL_DIR}/${BIN_NAME}" 2>/dev/null || true
fi

echo "Installed ${BIN_NAME} to ${INSTALL_DIR}/${BIN_NAME}"
case ":${PATH}:" in
  *":${INSTALL_DIR}:"*) ;;
  *)
    echo ""
    echo "Note: ${INSTALL_DIR} is not in your PATH. Add it with:"
    echo "  export PATH=\"${INSTALL_DIR}:\$PATH\""
    ;;
esac
