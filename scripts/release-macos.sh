#!/usr/bin/env bash
set -euo pipefail

# Build rsrar macOS CLI archives, checksums, Desktop .dmg, and optional signed Tauri updater
# artifacts locally on Apple Silicon (supports both aarch64-apple-darwin and x86_64-apple-darwin)
# and upload them to the GitHub Release (merging darwin entries into latest.json when signed).
#
# Usage:
#   ./scripts/release-macos.sh [vX.Y.Z] \
#     [--targets aarch64-apple-darwin,x86_64-apple-darwin] \
#     [--skip-cli] [--skip-gui] [--skip-upload] [--upload-only]
#
# Release order tip:
#   Wait for GitHub Actions (.github/workflows/release.yml) to finish before uploading so
#   latest.json already contains Linux/Windows entries, or build in parallel with --skip-upload
#   and then run `./scripts/release-macos.sh --upload-only [vX.Y.Z]` once CI completes.
#
# Optional env vars:
#   TAURI_SIGNING_PRIVATE_KEY          - Tauri updater minisign private key (or ~/.tauri/rsrar.key)
#   TAURI_SIGNING_PRIVATE_KEY_PASSWORD - Password for the Tauri signing key (if encrypted)
#   APPLE_SIGNING_IDENTITY             - Developer ID identity (defaults to "-" ad-hoc when unset)
#   APPLE_CERTIFICATE                  - If set, skips ad-hoc fallback
#   GITHUB_REPO                        - defaults to perlyer/rsrar

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT_DIR"

if [[ "$(uname -s)" != "Darwin" ]]; then
  echo "Error: scripts/release-macos.sh must be run on macOS." >&2
  exit 1
fi

export SOURCE_DATE_EPOCH="${SOURCE_DATE_EPOCH:-1766654000}"

TAG=""
TARGETS_CSV="aarch64-apple-darwin,x86_64-apple-darwin"
SKIP_CLI=0
SKIP_GUI=0
SKIP_UPLOAD=0
UPLOAD_ONLY=0
GITHUB_REPO="${GITHUB_REPO:-perlyer/rsrar}"

while [[ $# -gt 0 ]]; do
  case "$1" in
    --targets)
      TARGETS_CSV="${2:?missing value for --targets}"
      shift 2
      ;;
    --skip-cli)
      SKIP_CLI=1
      shift
      ;;
    --skip-gui)
      SKIP_GUI=1
      shift
      ;;
    --skip-upload)
      SKIP_UPLOAD=1
      shift
      ;;
    --upload-only)
      UPLOAD_ONLY=1
      shift
      ;;
    -h|--help)
      sed -n '4,23p' "$0"
      exit 0
      ;;
    v*)
      TAG="$1"
      shift
      ;;
    *)
      echo "Unknown argument: $1" >&2
      exit 2
      ;;
  esac
done

if [[ "$SKIP_UPLOAD" -eq 1 && "$UPLOAD_ONLY" -eq 1 ]]; then
  echo "Error: --skip-upload and --upload-only cannot be used together." >&2
  exit 2
fi

REQ_CMDS=(jq)
if [[ "$UPLOAD_ONLY" -eq 0 ]]; then
  REQ_CMDS+=(cargo rustup pnpm tar)
else
  REQ_CMDS+=(gh)
fi
for cmd in "${REQ_CMDS[@]}"; do
  if ! command -v "$cmd" >/dev/null 2>&1; then
    echo "Error: required tool '$cmd' not found in PATH." >&2
    exit 1
  fi
done

VERSION="$(jq -r '.version' gui/src-tauri/tauri.conf.json)"
if [[ -z "$VERSION" || "$VERSION" == "null" ]]; then
  echo "Error: could not read version from gui/src-tauri/tauri.conf.json" >&2
  exit 1
fi
TAG="${TAG:-v${VERSION}}"

if [[ "$TAG" != "v${VERSION}" ]]; then
  echo "Warning: requested tag '$TAG' differs from tauri.conf.json version 'v${VERSION}'." >&2
fi

OUT_DIR="${ROOT_DIR}/target/release-macos/${TAG}"
UPLOAD_FILES=()
UPDATER_JSON_PATCH="{}"

if [[ "$UPLOAD_ONLY" -eq 1 ]]; then
  if [[ ! -d "$OUT_DIR" ]]; then
    echo "Error: prepared artifact directory not found: ${OUT_DIR}" >&2
    echo "Run ./scripts/release-macos.sh --skip-upload ${TAG} first." >&2
    exit 1
  fi
  shopt -s nullglob
  for f in \
    "${OUT_DIR}"/rsrar-cli-*.tar.gz \
    "${OUT_DIR}"/SHA256SUMS-*.txt \
    "${OUT_DIR}"/BLAKE3SUMS-*.txt \
    "${OUT_DIR}"/*.dmg \
    "${OUT_DIR}"/rsrar_*.app.tar.gz \
    "${OUT_DIR}"/rsrar_*.app.tar.gz.sig; do
    UPLOAD_FILES+=("$f")
  done
  shopt -u nullglob
  if [[ ${#UPLOAD_FILES[@]} -eq 0 ]]; then
    echo "Error: no uploadable release artifacts found in ${OUT_DIR}." >&2
    exit 1
  fi
  if [[ -f "${OUT_DIR}/updater-darwin-patch.json" ]]; then
    UPDATER_JSON_PATCH="$(cat "${OUT_DIR}/updater-darwin-patch.json")"
  fi
else
  # Auto-load local Tauri updater signing key if not provided via env
  if [[ -z "${TAURI_SIGNING_PRIVATE_KEY:-}" && -f "${HOME}/.tauri/rsrar.key" ]]; then
    KEY_PERM="$(stat -f '%Lp' "${HOME}/.tauri/rsrar.key" 2>/dev/null || echo "")"
    if [[ -n "$KEY_PERM" && "$KEY_PERM" != "600" && "$KEY_PERM" != "400" ]]; then
      echo "Warning: ${HOME}/.tauri/rsrar.key has permissions ${KEY_PERM}; recommended: chmod 600 ~/.tauri/rsrar.key" >&2
    fi
    export TAURI_SIGNING_PRIVATE_KEY
    TAURI_SIGNING_PRIVATE_KEY="$(cat "${HOME}/.tauri/rsrar.key")"
    export TAURI_SIGNING_PRIVATE_KEY_PASSWORD="${TAURI_SIGNING_PRIVATE_KEY_PASSWORD:-}"
  fi

  if [[ -z "${APPLE_SIGNING_IDENTITY:-}" && -z "${APPLE_CERTIFICATE:-}" ]]; then
    export APPLE_SIGNING_IDENTITY="-"
  fi

  IFS=',' read -r -a TARGETS <<< "$TARGETS_CSV"

  for target in "${TARGETS[@]}"; do
    if ! rustup target list --installed | grep -qx "$target"; then
      echo "==> Installing Rust target ${target}..."
      rustup target add "$target"
    fi
  done

  rm -rf "$OUT_DIR"
  mkdir -p "$OUT_DIR"

  TAURI_CONF="${ROOT_DIR}/gui/src-tauri/tauri.conf.json"
  TAURI_CONF_BAK="$(mktemp)"
  cp "$TAURI_CONF" "$TAURI_CONF_BAK"
  TMP_STAGING="$(mktemp -d)"

  cleanup() {
    if [[ -n "${TAURI_CONF_BAK:-}" && -f "${TAURI_CONF_BAK}" ]]; then
      mv -f "$TAURI_CONF_BAK" "$TAURI_CONF"
    fi
    rm -rf "${ROOT_DIR}/gui/src-tauri/binaries" "${TMP_STAGING:-}"
  }
  trap cleanup EXIT

  # Build frontend once before GUI target loop
  if [[ "$SKIP_GUI" -eq 0 ]]; then
    echo "==> Building rsrar SolidJS frontend..."
    pnpm --dir gui/frontend install --frozen-lockfile
    pnpm --dir gui/frontend run build
  fi

  # Pick Tauri CLI runner (prefer cargo-tauri if installed, else pnpm dlx @tauri-apps/cli@2)
  run_tauri_build() {
    if cargo tauri --version >/dev/null 2>&1; then
      (cd "${ROOT_DIR}/gui/src-tauri" && cargo tauri build "$@")
    else
      (cd "${ROOT_DIR}/gui/src-tauri" && pnpm dlx @tauri-apps/cli@2 build "$@")
    fi
  }

  for target in "${TARGETS[@]}"; do
    case "$target" in
      aarch64-apple-darwin)
        ARCH_LABEL="aarch64"
        UPDATER_KEY="darwin-aarch64"
        ;;
      x86_64-apple-darwin)
        ARCH_LABEL="x64"
        UPDATER_KEY="darwin-x86_64"
        ;;
      *)
        echo "Error: unsupported macOS target '${target}'. Use aarch64-apple-darwin or x86_64-apple-darwin." >&2
        exit 2
        ;;
    esac

    echo "==> Building CLI & sandboxed worker for ${target}..."
    cargo build --locked --release --target "$target" -p rsrar-cli -p rsrar-worker-sandbox

    if [[ "$SKIP_CLI" -eq 0 ]]; then
      STAGE_DIR="${TMP_STAGING}/${target}"
      rm -rf "$STAGE_DIR"
      mkdir -p "$STAGE_DIR"
      cp "target/${target}/release/rsrar" "$STAGE_DIR/"
      cp "target/${target}/release/rr" "$STAGE_DIR/"
      cp "target/${target}/release/rsrar-worker" "$STAGE_DIR/"
      cp LICENSE-MIT LICENSE-APACHE README.md "$STAGE_DIR/"

      ASSET_NAME="rsrar-cli-${target}.tar.gz"
      ASSET_PATH="${OUT_DIR}/${ASSET_NAME}"
      tar -C "$STAGE_DIR" -czf "$ASSET_PATH" .

      (
        cd "$OUT_DIR"
        cargo run --locked --manifest-path "${ROOT_DIR}/Cargo.toml" -p xtask -- checksums "${ASSET_NAME}" "${target}"
      )

      UPLOAD_FILES+=(
        "${ASSET_PATH}"
        "${OUT_DIR}/SHA256SUMS-${target}.txt"
        "${OUT_DIR}/BLAKE3SUMS-${target}.txt"
      )
    fi

    if [[ "$SKIP_GUI" -eq 0 ]]; then
      echo "==> Packaging Desktop GUI for ${target}..."
      rm -rf "${ROOT_DIR}/gui/src-tauri/binaries"
      mkdir -p "${ROOT_DIR}/gui/src-tauri/binaries"
      cp "target/${target}/release/rsrar-worker" "${ROOT_DIR}/gui/src-tauri/binaries/rsrar-worker-${target}"
      cp "target/${target}/release/rsrar" "${ROOT_DIR}/gui/src-tauri/binaries/rsrar-${target}"

      jq '.bundle.externalBin = ["binaries/rsrar-worker", "binaries/rsrar"]' "$TAURI_CONF_BAK" > "$TAURI_CONF"

      TAURI_ARGS=(--target "$target" --config '{"build":{"beforeBuildCommand":""}}')
      if [[ -z "${TAURI_SIGNING_PRIVATE_KEY:-}" ]]; then
        echo "Note: TAURI_SIGNING_PRIVATE_KEY not set (and ~/.tauri/rsrar.key absent) — building .dmg only without updater .sig."
        TAURI_ARGS+=(--config '{"bundle":{"createUpdaterArtifacts":false}}')
      fi

      run_tauri_build "${TAURI_ARGS[@]}"

      shopt -s nullglob
      DMGS=(target/"${target}"/release/bundle/dmg/*.dmg)
      UPDATER_TARS=(target/"${target}"/release/bundle/macos/*.app.tar.gz)
      shopt -u nullglob

      if [[ ${#DMGS[@]} -eq 0 ]]; then
        echo "Error: no .dmg found under target/${target}/release/bundle/dmg/" >&2
        exit 1
      fi
      for dmg in "${DMGS[@]}"; do
        cp -f "$dmg" "$OUT_DIR/"
        UPLOAD_FILES+=("${OUT_DIR}/$(basename "$dmg")")
      done

      if [[ -n "${TAURI_SIGNING_PRIVATE_KEY:-}" && ${#UPDATER_TARS[@]} -gt 0 ]]; then
        TAR_SRC="${UPDATER_TARS[0]}"
        SIG_SRC="${TAR_SRC}.sig"
        UPDATER_TAR_NAME="rsrar_${ARCH_LABEL}.app.tar.gz"
        cp -f "$TAR_SRC" "${OUT_DIR}/${UPDATER_TAR_NAME}"
        UPLOAD_FILES+=("${OUT_DIR}/${UPDATER_TAR_NAME}")
        if [[ -f "$SIG_SRC" ]]; then
          cp -f "$SIG_SRC" "${OUT_DIR}/${UPDATER_TAR_NAME}.sig"
          UPLOAD_FILES+=("${OUT_DIR}/${UPDATER_TAR_NAME}.sig")
          SIG_CONTENT="$(cat "$SIG_SRC")"
          DOWNLOAD_URL="https://github.com/${GITHUB_REPO}/releases/download/${TAG}/${UPDATER_TAR_NAME}"
          UPDATER_JSON_PATCH="$(jq -n \
            --argjson cur "$UPDATER_JSON_PATCH" \
            --arg k1 "$UPDATER_KEY" \
            --arg k2 "${UPDATER_KEY}-app" \
            --arg sig "$SIG_CONTENT" \
            --arg url "$DOWNLOAD_URL" \
            '$cur + {($k1): {signature: $sig, url: $url}, ($k2): {signature: $sig, url: $url}}')"
        fi
      fi
    fi
  done

  if [[ "$UPDATER_JSON_PATCH" != "{}" ]]; then
    printf '%s\n' "$UPDATER_JSON_PATCH" > "${OUT_DIR}/updater-darwin-patch.json"
  fi
fi

echo "==> Prepared macOS release artifacts in ${OUT_DIR}:"
ls -lh "$OUT_DIR"

if [[ "$SKIP_UPLOAD" -eq 1 ]]; then
  echo "==> --skip-upload set. Upload prepared artifacts (and merge latest.json if signed) with:"
  echo "    ./scripts/release-macos.sh --upload-only ${TAG}"
  exit 0
fi

if ! command -v gh >/dev/null 2>&1; then
  echo "Error: 'gh' CLI not found. Install it or run with --skip-upload." >&2
  exit 1
fi

echo "==> Uploading artifacts to GitHub Release ${GITHUB_REPO}@${TAG}..."
if ! gh release view "$TAG" -R "$GITHUB_REPO" >/dev/null 2>&1; then
  echo "==> Release ${TAG} does not exist yet; creating it..."
  gh release create "$TAG" -R "$GITHUB_REPO" --title "rsrar ${TAG}" --generate-notes
fi

# Merge darwin updater entries into latest.json if signed updater bundles were built
if [[ "$UPDATER_JSON_PATCH" != "{}" ]]; then
  LATEST_JSON="${OUT_DIR}/latest.json"
  PUB_DATE="$(date -u +"%Y-%m-%dT%H:%M:%S.000Z")"
  if gh release download "$TAG" -R "$GITHUB_REPO" --pattern "latest.json" --dir "$OUT_DIR" --clobber >/dev/null 2>&1 && [[ -f "$LATEST_JSON" ]]; then
    jq --arg ver "$VERSION" --arg pub "$PUB_DATE" --argjson patch "$UPDATER_JSON_PATCH" \
      '.version = $ver | .pub_date = $pub | .platforms = ((.platforms // {}) + $patch)' \
      "$LATEST_JSON" > "${LATEST_JSON}.tmp"
    mv "${LATEST_JSON}.tmp" "$LATEST_JSON"
  else
    jq -n --arg ver "$VERSION" --arg pub "$PUB_DATE" --argjson patch "$UPDATER_JSON_PATCH" \
      '{version: $ver, notes: "", pub_date: $pub, platforms: $patch}' > "$LATEST_JSON"
  fi
  UPLOAD_FILES+=("$LATEST_JSON")
fi

gh release upload "$TAG" -R "$GITHUB_REPO" "${UPLOAD_FILES[@]}" --clobber
echo "==> Done! https://github.com/${GITHUB_REPO}/releases/tag/${TAG}"
