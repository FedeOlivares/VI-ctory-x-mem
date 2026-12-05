#!/usr/bin/env bash
# Build and install Xmemlauncher (native GNOME/Libadwaita Flatpak) for the current user.
#
# Safe for both fresh clones and existing checkouts after `git pull`:
#   - NEVER overwrites, edits, or creates `run.conf`.
#   - Automatically removes any previous `io.github.tim_van_oudheusden.VictoryLauncher`
#     user Flatpak so there are no duplicate app-menu entries.
#   - Records this repository path in `~/.config/xmemlauncher/launcher.json`
#     (migrating any prior `~/.config/victory-launcher/launcher.json` settings).
#   - Keeps all build artifacts under `${XDG_CACHE_HOME:-$HOME/.cache}/xmemlauncher-flatpak/`
#     (avoids deep path lengths that trip flatpak-validate-icon).
#
# Usage:
#   ./install-launcher.sh                   Build and install the Flatpak + desktop entry
#   ./install-launcher.sh --repo <path>     Record a specific VIctory-xmem checkout path
#   ./install-launcher.sh --check           Verify prerequisites without installing
#   ./install-launcher.sh --build-only      Build into a local staging directory (no user install)
#   ./install-launcher.sh --uninstall       Remove the installed user Flatpak
set -euo pipefail

readonly APP_ID="io.github.tim_van_oudheusden.Xmemlauncher"
readonly LEGACY_APP_ID="io.github.tim_van_oudheusden.VictoryLauncher"
readonly RUNTIME_REF="org.gnome.Platform/x86_64/51"
readonly SDK_REF="org.gnome.Sdk/x86_64/51"
readonly FLATHUB_REPO="https://dl.flathub.org/repo/flathub.flatpakrepo"

REPO_ROOT="$(cd "$(dirname "$(readlink -f "${BASH_SOURCE[0]}")")" && pwd)"
RECORD_REPO="$REPO_ROOT"
readonly MANIFEST="$REPO_ROOT/launcher/flatpak/${APP_ID}.json"
readonly CACHE_ROOT="${XDG_CACHE_HOME:-$HOME/.cache}/xmemlauncher-flatpak"
readonly BUILD_DIR="$CACHE_ROOT/build"
readonly STATE_DIR="$CACHE_ROOT/state"
readonly LAUNCHER_CONFIG_DIR="${HOME}/.config/xmemlauncher"
readonly LAUNCHER_CONFIG_FILE="${LAUNCHER_CONFIG_DIR}/launcher.json"
readonly LEGACY_CONFIG_FILE="${HOME}/.config/victory-launcher/launcher.json"

MODE="install"
while (($# > 0)); do
  case "$1" in
    --check) MODE="check" ;;
    --build-only) MODE="build-only" ;;
    --uninstall) MODE="uninstall" ;;
    --repo)
      shift
      if (($# == 0)); then
        echo "--repo requires a directory path" >&2
        exit 2
      fi
      RECORD_REPO="$(cd "$1" && pwd)"
      ;;
    -h|--help)
      sed -n '2,18s/^# \{0,1\}//p' "${BASH_SOURCE[0]}"
      exit 0
      ;;
    *)
      echo "Unknown option: $1 (try --help)" >&2
      exit 2
      ;;
  esac
  shift
done

if (( EUID == 0 )); then
  echo "Run ./install-launcher.sh as your normal user, not with sudo." >&2
  exit 1
fi

if [[ ! -f "$MANIFEST" ]] || [[ ! -f "$REPO_ROOT/run.sh" ]] || [[ ! -f "$REPO_ROOT/run.conf.default" ]]; then
  echo "Expected a valid VIctory-xmem repository at $REPO_ROOT." >&2
  exit 1
fi

if ! command -v flatpak >/dev/null 2>&1; then
  echo "Missing dependency: flatpak" >&2
  echo "  Fedora/Bazzite:  flatpak is pre-installed (or: sudo dnf install flatpak)" >&2
  echo "  Ubuntu/Debian:   sudo apt install flatpak flatpak-builder" >&2
  echo "  Arch/CachyOS:    sudo pacman -S flatpak flatpak-builder" >&2
  exit 1
fi

if [[ "$MODE" == "uninstall" ]]; then
  echo "Uninstalling $APP_ID (user installation)…"
  flatpak uninstall --user -y "$APP_ID" || true
  if flatpak info --user "$LEGACY_APP_ID" >/dev/null 2>&1; then
    echo "Removing previous $LEGACY_APP_ID installation…"
    flatpak uninstall --user -y "$LEGACY_APP_ID" || true
  fi
  echo "Done. Your repository and run.conf were not touched."
  exit 0
fi

# Locate flatpak-builder (native package or org.flatpak.Builder Flatpak).
BUILDER_CMD=()
if command -v flatpak-builder >/dev/null 2>&1; then
  BUILDER_CMD=(flatpak-builder)
elif flatpak info org.flatpak.Builder >/dev/null 2>&1; then
  BUILDER_CMD=(flatpak run org.flatpak.Builder)
else
  echo "Missing dependency: flatpak-builder" >&2
  echo "Install it via your package manager or Flathub:" >&2
  echo "  Flatpak (any distro): flatpak install --user flathub org.flatpak.Builder" >&2
  echo "  Fedora:               sudo dnf install flatpak-builder" >&2
  echo "  Ubuntu/Debian:        sudo apt install flatpak-builder" >&2
  echo "  Arch/CachyOS:         sudo pacman -S flatpak-builder" >&2
  exit 1
fi

have_ref() {
  local ref="$1"
  flatpak info --user "$ref" >/dev/null 2>&1 || flatpak info --system "$ref" >/dev/null 2>&1
}

NEED_DEPS=0
if ! have_ref "$RUNTIME_REF" || ! have_ref "$SDK_REF"; then
  NEED_DEPS=1
fi

if [[ "$MODE" == "check" ]]; then
  echo "App:             Xmemlauncher ($APP_ID)"
  echo "Repository:      $RECORD_REPO"
  echo "Manifest:        $MANIFEST"
  echo "Builder:         ${BUILDER_CMD[*]}"
  echo "Runtime 51:      $(have_ref "$RUNTIME_REF" && echo "installed" || echo "missing (will install from Flathub)")"
  echo "SDK 51:          $(have_ref "$SDK_REF" && echo "installed" || echo "missing (will install from Flathub)")"
  echo "Existing run.conf: $([[ -f "$RECORD_REPO/run.conf" ]] && echo "present (will be preserved untouched)" || echo "not created yet")"
  exit 0
fi

if [[ -f "$RECORD_REPO/run.conf" ]]; then
  echo "Preserving existing run.conf untouched."
fi

mkdir -p "$CACHE_ROOT"

BUILDER_ARGS=(
  --force-clean
  --disable-rofiles-fuse
  --state-dir="$STATE_DIR"
)

if (( NEED_DEPS )); then
  echo "Ensuring Flathub remote and GNOME 51 runtime/SDK are installed…"
  flatpak remote-add --user --if-not-exists flathub "$FLATHUB_REPO"
  BUILDER_ARGS+=(--install-deps-from=flathub)
fi

if [[ "$MODE" == "build-only" ]]; then
  echo "Building Xmemlauncher Flatpak (staging only, not installing)…"
  "${BUILDER_CMD[@]}" "${BUILDER_ARGS[@]}" "$BUILD_DIR" "$MANIFEST"
  echo "Build succeeded cleanly in $BUILD_DIR."
  exit 0
fi

echo "Building and installing $APP_ID for user…"
"${BUILDER_CMD[@]}" --user --install -y "${BUILDER_ARGS[@]}" "$BUILD_DIR" "$MANIFEST"

# Clean up any previous VictoryLauncher Flatpak ID so the app menu has only Xmemlauncher.
if flatpak info --user "$LEGACY_APP_ID" >/dev/null 2>&1; then
  echo "Removing previous $LEGACY_APP_ID user Flatpak…"
  flatpak uninstall --user -y "$LEGACY_APP_ID" || true
fi

# Record this repository checkout in ~/.config/xmemlauncher/launcher.json,
# migrating any prior settings from ~/.config/victory-launcher/launcher.json cleanly.
mkdir -p "$LAUNCHER_CONFIG_DIR"
python3 - "$LAUNCHER_CONFIG_FILE" "$LEGACY_CONFIG_FILE" "$RECORD_REPO" <<'PY'
import json
import os
import sys
from pathlib import Path

cfg_path = Path(sys.argv[1])
legacy_path = Path(sys.argv[2])
repo_root = sys.argv[3]

data = {}
source = cfg_path if cfg_path.is_file() else (legacy_path if legacy_path.is_file() else None)
if source is not None:
    try:
        loaded = json.loads(source.read_text(encoding="utf-8"))
        if isinstance(loaded, dict):
            data = loaded
    except (OSError, json.JSONDecodeError):
        data = {}

data["repo_path"] = repo_root
tmp = cfg_path.with_suffix(".json.tmp")
tmp.write_text(json.dumps(data, indent=2, sort_keys=True) + "\n", encoding="utf-8")
os.replace(tmp, cfg_path)
PY

# Refresh desktop database & icon cache if tools are installed.
EXPORT_SHARE="${XDG_DATA_HOME:-$HOME/.local/share}/flatpak/exports/share"
if command -v update-desktop-database >/dev/null 2>&1 && [[ -d "$EXPORT_SHARE/applications" ]]; then
  update-desktop-database "$EXPORT_SHARE/applications" >/dev/null 2>&1 || true
fi
if command -v gtk-update-icon-cache >/dev/null 2>&1 && [[ -d "$EXPORT_SHARE/icons/hicolor" ]]; then
  gtk-update-icon-cache -q -t -f "$EXPORT_SHARE/icons/hicolor" >/dev/null 2>&1 || true
fi

echo
echo "Xmemlauncher installed successfully!"
echo "  Repository recorded: $RECORD_REPO"
echo "  Run from app menu:   Xmemlauncher"
echo "  Or from terminal:    flatpak run --user $APP_ID"
