# Xmemlauncher

Native GNOME / Libadwaita desktop launcher for your local VIctory-xmem checkout, packaged as a Flatpak (`io.github.tim_van_oudheusden.Xmemlauncher` on `org.gnome.Platform//51`).

Rather than bundling Mesa, vkd3d-proton, Proton, or the Rust toolchain inside the Flatpak, Xmemlauncher delegates directly to the scripts inside your VIctory-xmem repository (`./run.sh`, `./build.sh`, `./setup.sh`, `git`, and `systemctl --user`) via `flatpak-spawn --host` while reading and editing `run.conf` safely in place.

## Install or Update

From your VIctory-xmem repository root (works both on a fresh clone and after `git pull`):

```sh
./install-launcher.sh
```

- Installs `io.github.tim_van_oudheusden.Xmemlauncher` into your user Flatpak installation along with its desktop entry and SVG icon (and cleans up any prior `VictoryLauncher` Flatpak install automatically).
- Records your repository folder in `~/.config/xmemlauncher/launcher.json` (preserving/migrating any prior launcher preferences).
- **Never overwrites, creates, or alters an existing `run.conf`.**

Useful flags:

- `./install-launcher.sh --repo /path/to/VIctory-xmem` — record a specific repository checkout path.
- `./install-launcher.sh --check` — verify `flatpak`, `flatpak-builder`, and GNOME 51 runtime/SDK availability without modifying anything.
- `./install-launcher.sh --build-only` — test-build into `${XDG_CACHE_HOME:-$HOME/.cache}/xmemlauncher-flatpak/` without installing.
- `./install-launcher.sh --uninstall` — remove the user Flatpak (leaving your repo and `run.conf` untouched).

Launch from your desktop application menu as **Xmemlauncher**, or from a terminal:

```sh
flatpak run --user io.github.tim_van_oudheusden.Xmemlauncher
```

## Features

1. **Play, Stop & Live Logs (`Play & Status`)**
   - Starts the game with `./run.sh play` (with an optional **Run Stale Build** fallback if `victory.exe` predates `HEAD`).
   - Stops running sessions cleanly via `systemctl --user stop um-*.scope` with child termination fallback.
   - Detects sessions started outside Xmemlauncher (polling `um-*.scope`) and streams live output or tails `local/run/last.log`.
2. **Prepare & Build Workflow (`Prepare & Build`)**
   - Checks every prerequisite: `GAME=` dump folder, `deps/` drivers & prefix, `deps/fsr4/` DLLs, `victory.exe` freshness (`victory.source` vs `HEAD`), shader translations, and warmed pipelines.
   - Runs `./setup.sh`, `./setup.sh fsr4`, `./build.sh build`, `./run.sh shaders`, and `./run.sh warm` individually or in sequence with live progress output.
   - Supports running `./setup.sh` and `./build.sh` natively on the host or inside a selected `distrobox` container (for immutable distributions such as Bazzite, Silverblue, and SteamOS).
3. **Plain-English Settings Editor (`Game Settings`)**
   - Parses `run.conf.default`, `presets/*.conf`, and your existing `run.conf`.
   - Scales setting cards proportionally with the window size (small, windowed, or maximized) and keeps selected values on the right side concise and un-truncated while showing full plain-English tradeoff details inside each dropdown popover.
   - Preserves all comments, blank lines, ordering, custom values, and unknown variables verbatim; never touches `run.conf` until you explicitly click **Save to run.conf**.
4. **Shader & Pipeline Cache Status + Safe Pruning (`Shader & Pipeline Cache`)**
   - Shows binary build freshness, translated shader counts, `known-shaders.bin` / `known-pipelines.bin` / `native-id.bin` status, and every `native-*` pipeline cache directory with `.pso` count and disk usage.
   - Always marks and protects the active pipeline cache folder from deletion, refuses pruning while the game or warming is active, and shows an explicit confirmation listing exact folders and GiB to be freed.
5. **Hardware Detection & Strictly Opt-In Tuning (`Hardware & Tuning`)**
   - Detects GPU model/architecture (AMD RDNA 2 / RDNA 3 / RDNA 4, NVIDIA, Intel), VRAM size, Resizable BAR status, CPU model/cores (including Ryzen X3D and 5800X3D detection), total system RAM, and display resolution.
   - Offers side-by-side hardware-tailored recommendations with plain-English explanations and explicit **Apply Selected** or **Decline & Keep Current** buttons (declining persists per hardware profile so it never nags or overrides your settings).
6. **Non-Destructive Update Checker (Startup + Hourly)**
   - Checks at startup and automatically once every hour (plus a manual **Check Now** button) using read-only `git ls-remote` against your remote tracking branch.
   - Never mutates your working tree or `run.conf`. When behind, offers an optional clean fast-forward pull (`git pull --ff-only`).

## Flatpak Permissions

Because Xmemlauncher executes your local repository's build and run scripts on the host rather than bundling the graphics/build stack, its Flatpak manifest requests:

- `--talk-name=org.freedesktop.Flatpak` — runs `./run.sh`, `./build.sh`, `./setup.sh`, `git`, `systemctl --user`, `distrobox`, `vulkaninfo`, and `lspci` on the host via `flatpak-spawn --host` (always using argument lists, never `--watch-bus`).
- `--filesystem=host` — reads/edits `run.conf`, inspects `local/cache/` and `target/`, reads Linux `/sys/class/drm` and `/proc`, and stores launcher-only preferences in `~/.config/xmemlauncher/launcher.json`.
- `--share=network`, `--socket=wayland`, `--socket=fallback-x11`, `--share=ipc`, `--device=dri` — standard desktop UI and `git ls-remote` update check.

## Running Unit Tests

All core logic lives in `launcher/victory_launcher/core/` with zero GTK dependencies and runs headlessly with the Python standard library:

```sh
PYTHONPATH=launcher python3 -m unittest discover -s launcher/tests -v
```
