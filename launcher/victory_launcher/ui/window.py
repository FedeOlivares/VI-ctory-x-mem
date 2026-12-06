"""Main application window coordinating all 5 launcher pages, background tasks, and timers."""

from __future__ import annotations

import logging
import threading
from pathlib import Path

import gi

gi.require_version("Gtk", "4.0")
gi.require_version("Adw", "1")

from gi.repository import Adw, Gdk, Gio, GLib, Gtk

from victory_launcher import config, host
from victory_launcher.core.cache_status import CacheReport, format_bytes, inspect_cache, prune_old_pipeline_caches
from victory_launcher.core.commands import (
    HostCommand,
    build_script_command,
    git_command,
    profile_dir_path,
    run_script_command,
    setup_script_command,
)
from victory_launcher.core.hardware import HardwareProfile
from victory_launcher.core.launcher_config import (
    LauncherConfig,
    detect_repo_candidates,
    validate_repo_dir,
)
from victory_launcher.core.readiness import ReadinessReport, inspect_readiness
from victory_launcher.core.recommendations import RecommendationPlan, generate_recommendations
from victory_launcher.core.run_conf import RunConfDocument
from victory_launcher.core.updates import UpdateState, UpdateStatus
from victory_launcher.ui import dialogs
from victory_launcher.ui.cache_page import CachePage
from victory_launcher.ui.dashboard_page import DashboardPage
from victory_launcher.ui.hardware_page import HardwarePage
from victory_launcher.ui.prepare_page import PreparePage
from victory_launcher.ui.settings_page import SettingsPage

log = logging.getLogger(__name__)

HOURLY_UPDATE_INTERVAL_SECS = 3600
SCOPE_POLL_INTERVAL_SECS = 3


@Gtk.Template(resource_path=f"{config.PREFIX}/ui/window.ui")
class VictoryLauncherWindow(Adw.ApplicationWindow):
    """Primary native Libadwaita window for VIctory Launcher."""

    __gtype_name__ = "VictoryLauncherWindow"

    toast_overlay: Adw.ToastOverlay = Gtk.Template.Child()
    split_view: Adw.NavigationSplitView = Gtk.Template.Child()
    sidebar: Adw.Sidebar = Gtk.Template.Child()
    dashboard_item: Adw.SidebarItem = Gtk.Template.Child()
    settings_item: Adw.SidebarItem = Gtk.Template.Child()
    prepare_item: Adw.SidebarItem = Gtk.Template.Child()
    cache_item: Adw.SidebarItem = Gtk.Template.Child()
    hardware_item: Adw.SidebarItem = Gtk.Template.Child()
    content_page: Adw.NavigationPage = Gtk.Template.Child()
    content_stack: Gtk.Stack = Gtk.Template.Child()
    running_badge: Gtk.Label = Gtk.Template.Child()
    host_access_banner: Adw.Banner = Gtk.Template.Child()
    update_banner: Adw.Banner = Gtk.Template.Child()
    hardware_banner: Adw.Banner = Gtk.Template.Child()

    dashboard_slot: Gtk.Box = Gtk.Template.Child()
    settings_slot: Gtk.Box = Gtk.Template.Child()
    prepare_slot: Gtk.Box = Gtk.Template.Child()
    cache_slot: Gtk.Box = Gtk.Template.Child()
    hardware_slot: Gtk.Box = Gtk.Template.Child()

    def __init__(self, *, application: Adw.Application, state: Gio.Settings | None) -> None:
        super().__init__(application=application)
        self._state = state
        self._cfg = LauncherConfig.load()
        self._repo: Path | None = None
        self._doc: RunConfDocument | None = None
        self._cache_report: CacheReport | None = None
        self._readiness: ReadinessReport | None = None
        self._expected_source_id: str = ""
        self._hw_profile: HardwareProfile | None = None
        self._hw_plan: RecommendationPlan | None = None
        self._update_status: UpdateStatus | None = None
        self._distroboxes: list[str] = []

        self._active_task: host.StreamingTask | None = None
        self._queued_steps: list[str] = []
        self._external_scopes: list[str] = []
        self._timers: list[int] = []

        if self._state is not None:
            for key, prop in (("width", "default-width"), ("height", "default-height"), ("is-maximized", "maximized")):
                self._state.bind(key, self, prop, Gio.SettingsBindFlags.DEFAULT)

        self._items = {
            "dashboard": self.dashboard_item,
            "settings": self.settings_item,
            "prepare": self.prepare_item,
            "cache": self.cache_item,
            "hardware": self.hardware_item,
        }
        self._section_titles = {
            "dashboard": "Play & Status",
            "settings": "Game Settings",
            "prepare": "Prepare & Build",
            "cache": "Shader & Pipeline Cache",
            "hardware": "Hardware & Tuning",
        }
        self._ids = {item: key for key, item in self._items.items()}

        # Build pages
        self._dashboard = DashboardPage(
            on_play=self.start_game,
            on_stop=self.stop_active,
            on_choose_repo=self.prompt_choose_repo,
            on_choose_game_dir=self.prompt_choose_game_dir,
            on_open_profile_dir=self.open_profile_dir,
            on_check_updates=self.trigger_update_check,
            on_open_update_dialog=self._open_update_dialog,
            on_open_prepare=lambda: self.select_section("prepare"),
            on_quick_step=self._handle_quick_step,
            on_load_last_log=self._load_latest_play_log,
        )
        self._settings = SettingsPage(
            on_save=self._save_run_conf_edits,
            on_reload=self._reload_run_conf_from_disk,
        )
        self._prepare = PreparePage(
            on_run_step=self._run_prepare_step,
            on_run_missing=self._run_all_missing_steps,
            on_stop_task=self.stop_active,
            on_build_env_changed=self._on_build_env_changed,
        )
        self._cache = CachePage(
            on_prune_clicked=self._prompt_prune_caches,
            on_run_shaders=lambda: self._run_prepare_step("shaders"),
            on_run_warm=lambda: self._run_prepare_step("warm"),
            on_refresh=self.refresh_all,
        )
        self._hardware = HardwarePage(
            on_apply_recommendations=self._apply_hardware_recommendations,
            on_decline_recommendations=self._decline_hardware_recommendations,
            on_rescan=self.scan_hardware_async,
        )

        self.dashboard_slot.append(self._dashboard)
        self.settings_slot.append(self._settings)
        self.prepare_slot.append(self._prepare)
        self.cache_slot.append(self._cache)
        self.hardware_slot.append(self._hardware)

        self._add_window_actions()

        last_section = self._state.get_string("last-section") if self._state is not None else "dashboard"
        if last_section not in self._items:
            last_section = "dashboard"
        self.select_section(last_section)
        self.sidebar.connect("notify::selected-item", self._on_sidebar_selection_changed)
        self.connect("close-request", self._on_close_request)

        # Auto-resolve repo path without ever altering run.conf.
        self._resolve_initial_repo()

    def start_background_services(self) -> None:
        """Called once after window maps: probes host access, loads state, starts timers."""
        threading.Thread(target=self._probe_host_access_worker, daemon=True).start()
        self.refresh_all()
        self.scan_hardware_async()
        self.detect_build_env_async()
        self.trigger_update_check(silent_if_ok=True)

        # Hourly automatic update check + live scope poller.
        self._timers.append(
            GLib.timeout_add_seconds(HOURLY_UPDATE_INTERVAL_SECS, self._on_hourly_update_tick)
        )
        self._timers.append(
            GLib.timeout_add_seconds(SCOPE_POLL_INTERVAL_SECS, self._on_scope_poll_tick)
        )

    def _on_close_request(self, _win: Gtk.Window) -> bool:
        for src in self._timers:
            GLib.source_remove(src)
        self._timers.clear()
        return False

    def _add_window_actions(self) -> None:
        actions = [
            ("refresh", lambda: self.refresh_all()),
            ("choose-repo", self.prompt_choose_repo),
            ("open-profile-dir", self.open_profile_dir),
            ("check-updates", lambda: self.trigger_update_check(silent_if_ok=False)),
            ("reload-conf", self._reload_run_conf_from_disk),
            ("toggle-play", self._toggle_play_action),
            ("save-settings", self._save_settings_shortcut),
            ("search-settings", self._search_settings_shortcut),
        ]
        for name, cb in actions:
            act = Gio.SimpleAction(name=name)
            act.connect("activate", lambda _a, _p, fn=cb: fn())
            self.add_action(act)

    def _toggle_play_action(self) -> None:
        if self._is_anything_running():
            self.stop_active()
        elif self._readiness and self._readiness.can_play:
            self.start_game(False)

    def _save_settings_shortcut(self) -> None:
        if self._settings.has_unsaved_changes:
            self._settings.commit_changes()

    def _search_settings_shortcut(self) -> None:
        self.select_section("settings")
        self._settings.focus_search()

    def toast(self, message: str) -> None:
        self.toast_overlay.add_toast(Adw.Toast(title=message))

    # --- Sidebar Navigation ---

    def select_section(self, section: str) -> None:
        if section not in self._items:
            return
        idx = list(self._items.keys()).index(section)
        self.sidebar.set_selected(idx)
        self._show_section(section)

    @Gtk.Template.Callback()
    def on_sidebar_activated(self, _sidebar: Adw.Sidebar, _index: int) -> None:
        self.split_view.set_show_content(True)

    def _on_sidebar_selection_changed(self, sidebar: Adw.Sidebar, _pspec: object) -> None:
        item = sidebar.get_selected_item()
        section = self._ids.get(item)
        if section:
            self._show_section(section)

    def _show_section(self, section: str) -> None:
        self.content_stack.set_visible_child_name(section)
        self.content_page.set_title(self._section_titles.get(section, "Xmemlauncher"))
        if self._state is not None:
            self._state.set_string("last-section", section)

    # --- Host Access Probe ---

    def _probe_host_access_worker(self) -> None:
        granted = host.probe_host_access()
        GLib.idle_add(self._apply_host_access_result, granted)

    def _apply_host_access_result(self, granted: bool) -> bool:
        self.host_access_banner.set_revealed(not granted)
        return GLib.SOURCE_REMOVE

    # --- Repo Resolution & Loading ---

    def _resolve_initial_repo(self) -> None:
        if self._cfg.repo_path:
            ok, _ = validate_repo_dir(self._cfg.repo_path)
            if ok:
                self._repo = Path(self._cfg.repo_path).expanduser().resolve()
                return
        cands = detect_repo_candidates()
        if cands:
            self._repo = cands[0]
            self._cfg.repo_path = str(self._repo)
            self._cfg.save()

    def prompt_choose_repo(self) -> None:
        dialogs.choose_folder(
            self,
            title="Select VIctory-xmem Repository Folder",
            initial_path=str(self._repo) if self._repo else str(Path.home()),
            on_selected=self._set_repo_path,
        )

    def _set_repo_path(self, path: Path) -> None:
        ok, msg = validate_repo_dir(path)
        if not ok:
            self.toast(msg)
            return
        self._repo = path.resolve()
        self._cfg.repo_path = str(self._repo)
        self._cfg.save()
        self.toast(f"Repository set to {self._repo.name}")
        self.refresh_all()
        self.trigger_update_check(silent_if_ok=True)

    def prompt_choose_game_dir(self) -> None:
        if self._repo is None:
            self.toast("Select your VIctory-xmem repository first.")
            return
        initial = self._doc.explicit.get("GAME", "") if self._doc else ""
        dialogs.choose_folder(
            self,
            title="Select Game Dump Folder (containing game_scarlett_master.exe)",
            initial_path=initial or str(Path.home()),
            on_selected=self._set_game_dir,
        )

    def _set_game_dir(self, path: Path) -> None:
        if not (path / "game_scarlett_master.exe").is_file():
            self.toast("That folder does not contain game_scarlett_master.exe.")
            return
        self._save_run_conf_edits({"GAME": str(path.resolve())})

    def open_profile_dir(self) -> None:
        if self._repo is None:
            self.toast("Select your VIctory-xmem repository first.")
            return
        pdir = profile_dir_path(self._repo)
        ok, detail = host.open_directory(pdir, create=True)
        if ok:
            self.toast("Opened saves & profile folder.")
            self.refresh_all()
        else:
            self.toast(detail)

    # --- Refreshing Repository, run.conf, Readiness, and Cache ---

    def refresh_all(self) -> None:
        """Reload run.conf (read-only) and scan readiness & cache off the main thread."""
        if self._repo is None:
            self._dashboard.update_repo_and_readiness(None, None, None)
            self._prepare.update_readiness(None)
            self._cache.update_status(None, None)
            return

        repo = self._repo
        self._doc = RunConfDocument.load(repo)
        self._settings.load_document(self._doc)
        self._cache.set_scanning()

        def _worker() -> None:
            expected_id = host.query_expected_source_id(repo)
            cache = inspect_cache(repo)
            readiness = inspect_readiness(repo, self._doc, expected_source_id=expected_id, cache=cache)
            scopes = host.query_active_scopes()
            GLib.idle_add(self._apply_refresh_results, repo, expected_id, cache, readiness, scopes)

        threading.Thread(target=_worker, name="refresh-status", daemon=True).start()

    def _apply_refresh_results(
        self,
        repo: Path,
        expected_id: str,
        cache: CacheReport,
        readiness: ReadinessReport,
        scopes: list[str],
    ) -> bool:
        if self._repo != repo:
            return GLib.SOURCE_REMOVE
        self._expected_source_id = expected_id
        self._cache_report = cache
        self._readiness = readiness
        self._external_scopes = scopes

        self._dashboard.update_repo_and_readiness(repo, self._doc, readiness)
        self._prepare.update_readiness(readiness)
        self._cache.update_status(readiness.binary, cache)
        self._sync_running_ui()
        if self._hw_profile is not None:
            self._rebuild_hardware_plan()
        return GLib.SOURCE_REMOVE

    def _reload_run_conf_from_disk(self) -> None:
        if self._repo is None:
            return
        self._doc = RunConfDocument.load(self._repo)
        self._settings.load_document(self._doc)
        self.toast("Reloaded run.conf from disk (unchanged).")
        self.refresh_all()

    def _save_run_conf_edits(self, edits: dict[str, str | None]) -> None:
        if self._repo is None or self._doc is None:
            return
        try:
            wrote = self._doc.save_changes(edits)
        except OSError as exc:
            self.toast(f"Could not write run.conf: {exc}")
            return
        self._settings.load_document(self._doc)
        if wrote:
            self.toast("Saved changes to run.conf.")
        else:
            self.toast("run.conf already matched — no changes written.")
        self.refresh_all()

    # --- Build Environment (Host vs Distrobox) ---

    def detect_build_env_async(self) -> None:
        def _worker() -> None:
            containers = host.query_distroboxes()
            native_ok = host.host_has_native_build_tools()
            GLib.idle_add(self._apply_build_env, containers, native_ok)

        threading.Thread(target=_worker, name="detect-distrobox", daemon=True).start()

    def _apply_build_env(self, containers: list[str], native_ok: bool) -> bool:
        self._distroboxes = containers
        selected = self._cfg.distrobox_name
        use_db = self._cfg.use_distrobox_for_build
        if not selected and containers:
            selected = "development" if "development" in containers else containers[0]
            if not native_ok:
                use_db = True
                self._cfg.distrobox_name = selected
                self._cfg.use_distrobox_for_build = True
                self._cfg.save()
        self._prepare.set_distroboxes(containers, selected=selected, use_distrobox=use_db)
        return GLib.SOURCE_REMOVE

    def _on_build_env_changed(self, use_distrobox: bool, container_name: str) -> None:
        self._cfg.use_distrobox_for_build = use_distrobox
        self._cfg.distrobox_name = container_name
        self._cfg.save()

    # --- Start / Stop Game & Prepare Workflows ---

    def _is_anything_running(self) -> bool:
        return (self._active_task is not None and self._active_task.is_running) or bool(self._external_scopes)

    def _sync_running_ui(self) -> None:
        task_running = self._active_task is not None and self._active_task.is_running
        any_running = task_running or bool(self._external_scopes)
        label = (
            self._active_task.label
            if task_running and self._active_task is not None
            else ("Game running" if self._external_scopes else "")
        )

        self._dashboard.set_running_state(
            running=any_running,
            label=label,
            active_scopes=self._external_scopes,
        )
        self._prepare.set_running(any_running, label)
        self._cache.set_game_running(any_running)

        for cls in ("pill-running", "pill-neutral"):
            self.running_badge.remove_css_class(cls)
        if any_running:
            self.running_badge.set_label(f"Running · {label}" if label else "Running")
            self.running_badge.add_css_class("pill-running")
        else:
            self.running_badge.set_label("Stopped")
            self.running_badge.add_css_class("pill-neutral")

    def _on_scope_poll_tick(self) -> bool:
        def _worker() -> None:
            scopes = host.query_active_scopes()
            GLib.idle_add(self._apply_polled_scopes, scopes)

        threading.Thread(target=_worker, daemon=True).start()
        return GLib.SOURCE_CONTINUE

    def _apply_polled_scopes(self, scopes: list[str]) -> bool:
        if scopes != self._external_scopes:
            self._external_scopes = scopes
            self._sync_running_ui()
        return GLib.SOURCE_REMOVE

    def _start_streaming_task(self, label: str, cmd: HostCommand, *, on_finished: object = None) -> None:
        if self._is_anything_running():
            self.toast("A game or build task is already running.")
            return

        banner = f"\n=== Starting {label} ===\n"
        self._dashboard.append_log(banner)
        self._prepare.append_log(banner)

        def _on_line(line: str) -> None:
            GLib.idle_add(self._append_task_output, line)

        def _on_exit(code: int) -> None:
            GLib.idle_add(self._on_task_exited, label, code, on_finished)

        task = host.StreamingTask(label, cmd, on_line=_on_line, on_exit=_on_exit)
        self._active_task = task
        task.start()
        self._sync_running_ui()

    def _append_task_output(self, line: str) -> bool:
        self._dashboard.append_log(line)
        self._prepare.append_log(line)
        return GLib.SOURCE_REMOVE

    def _on_task_exited(self, label: str, code: int, on_finished: object) -> bool:
        footer = f"\n=== {label} exited with code {code} ===\n"
        self._dashboard.append_log(footer)
        self._prepare.append_log(footer)
        self._active_task = None
        self._sync_running_ui()

        if callable(on_finished):
            on_finished(code)
            return GLib.SOURCE_REMOVE

        if code == 0:
            self.toast(f"{label} finished cleanly.")
            if self._queued_steps:
                next_step = self._queued_steps.pop(0)
                self._run_prepare_step(next_step)
                return GLib.SOURCE_REMOVE
        else:
            self._queued_steps.clear()
            self.toast(f"{label} exited with code {code} — see log.")
        self.refresh_all()
        return GLib.SOURCE_REMOVE

    def start_game(self, run_stale: bool = False) -> None:
        if self._repo is None:
            self.toast("Select your VIctory-xmem repository first.")
            return
        cmd = run_script_command(self._repo, "play", run_stale=run_stale)
        self._start_streaming_task("VIctory Play", cmd)

    def stop_active(self) -> None:
        """Stop active game/warm via `systemctl --user stop um-*.scope` + child terminate fallback."""
        self._queued_steps.clear()
        task = self._active_task

        def _worker() -> None:
            scopes = host.query_active_scopes()
            msg = "Stopping active task…"
            if scopes:
                ok, stop_msg = host.stop_active_scopes(scopes)
                msg = stop_msg if ok else f"Stop warning: {stop_msg}"
            if task is not None:
                task.terminate()
            GLib.idle_add(self._after_stop_requested, msg)

        threading.Thread(target=_worker, name="stop-game", daemon=True).start()

    def _after_stop_requested(self, msg: str) -> bool:
        self.toast(msg)
        self._dashboard.append_log(f"[launcher] {msg}\n")
        return GLib.SOURCE_REMOVE

    def _handle_quick_step(self, step_id: str) -> None:
        if step_id == "game":
            self.prompt_choose_game_dir()
            return
        self.select_section("prepare")
        self._run_prepare_step(step_id)

    def _run_all_missing_steps(self) -> None:
        if self._readiness is None:
            return
        steps = list(self._readiness.missing_prepare_steps)
        if not steps:
            self.toast("Nothing missing — ready to play!")
            return
        first = steps.pop(0)
        self._queued_steps = steps
        self._run_prepare_step(first)

    def _run_prepare_step(self, step_id: str) -> None:
        if self._repo is None:
            self.toast("Select your VIctory-xmem repository first.")
            return
        use_db = self._cfg.use_distrobox_for_build
        db_name = self._cfg.distrobox_name

        if step_id == "setup":
            cmd = setup_script_command(self._repo, (), distrobox_name=db_name, use_distrobox=use_db)
            self._start_streaming_task("Full Setup (./setup.sh)", cmd)
        elif step_id in ("fsr4", "mesa", "vkd3d", "prefix"):
            cmd = setup_script_command(self._repo, [step_id], distrobox_name=db_name, use_distrobox=use_db)
            self._start_streaming_task(f"Setup {step_id}", cmd)
        elif step_id == "build":
            cmd = build_script_command(self._repo, distrobox_name=db_name, use_distrobox=use_db)
            self._start_streaming_task("Build VIctory", cmd)
        elif step_id == "shaders":
            cmd = run_script_command(self._repo, "shaders")
            self._start_streaming_task("Translate Shaders", cmd)
        elif step_id == "warm":
            cmd = run_script_command(self._repo, "warm")
            self._start_streaming_task("Warm Pipelines", cmd)

    def _load_latest_play_log(self) -> None:
        if self._repo is None:
            return
        last_log = self._repo / "local" / "run" / "last.log"
        if not last_log.is_file():
            self.toast("No local/run/last.log found yet.")
            return
        try:
            with last_log.open("rb") as fh:
                fh.seek(0, 2)
                size = fh.tell()
                start = max(0, size - 65536)
                fh.seek(start)
                tail = fh.read().decode("utf-8", errors="replace")
            header = f"--- Tail of {last_log.resolve()} ---\n"
            self._dashboard.set_log_text(header + tail)
        except OSError as exc:
            self.toast(f"Could not read last.log: {exc}")

    # --- Cache Pruning ---

    def _prompt_prune_caches(self) -> None:
        if self._repo is None or self._cache_report is None:
            return
        if self._is_anything_running():
            self.toast("Stop the running game or warm job before pruning caches.")
            return
        prunable = self._cache_report.prunable_folders
        if not prunable:
            self.toast("No old pipeline cache folders to prune.")
            return
        dialogs.show_prune_confirmation_dialog(
            self,
            prunable=prunable,
            active=self._cache_report.active_folder,
            on_confirm=self._execute_prune_caches,
        )

    def _execute_prune_caches(self) -> None:
        if self._repo is None:
            return
        repo = self._repo
        running = self._is_anything_running()

        def _worker() -> None:
            res = prune_old_pipeline_caches(repo, game_running=running)
            GLib.idle_add(self._after_prune_done, res)

        threading.Thread(target=_worker, name="prune-caches", daemon=True).start()

    def _after_prune_done(self, res: object) -> bool:
        from victory_launcher.core.cache_status import PruneResult

        assert isinstance(res, PruneResult)
        if res.removed:
            self.toast(f"Removed {len(res.removed)} old cache folder(s), freed {format_bytes(res.freed_bytes)}.")
        elif res.skipped:
            self.toast(res.skipped[0][1])
        self.refresh_all()
        return GLib.SOURCE_REMOVE

    # --- Hardware Detection & Opt-In Recommendations ---

    def scan_hardware_async(self) -> None:
        fallback_res = self._detect_gdk_resolution()

        def _worker() -> None:
            profile = host.detect_host_hardware(fallback_resolution=fallback_res)
            GLib.idle_add(self._apply_hardware_profile, profile)

        threading.Thread(target=_worker, name="scan-hardware", daemon=True).start()

    def _detect_gdk_resolution(self) -> str:
        display = Gdk.Display.get_default()
        if display is None:
            return ""
        monitors = display.get_monitors()
        if monitors.get_n_items() <= 0:
            return ""
        mon = monitors.get_item(0)
        if mon is None:
            return ""
        geo = mon.get_geometry()
        scale = mon.get_scale_factor() or 1
        return f"{geo.width * scale}x{geo.height * scale}"

    def _apply_hardware_profile(self, profile: HardwareProfile) -> bool:
        self._hw_profile = profile
        self._rebuild_hardware_plan()
        return GLib.SOURCE_REMOVE

    def _rebuild_hardware_plan(self) -> None:
        if self._hw_profile is None:
            return
        self._hw_plan = generate_recommendations(self._hw_profile, self._doc)
        sig = self._hw_profile.signature
        declined = self._cfg.declined_hardware_signature == sig
        self._hardware.update_plan(
            self._hw_plan,
            self._settings.display_settings,
            declined=declined,
        )
        show_banner = (
            self._repo is not None
            and not declined
            and bool(self._hw_plan.actionable_changes)
        )
        if show_banner:
            self.hardware_banner.set_title(
                f"Detected {self._hw_profile.gpu.model} ({self._hw_profile.gpu.vram_gb_label}) — "
                f"{len(self._hw_plan.actionable_changes)} optional recommended setting(s) available."
            )
        self.hardware_banner.set_revealed(show_banner)

    @Gtk.Template.Callback()
    def on_hardware_banner_clicked(self, _banner: Adw.Banner) -> None:
        if self._hw_plan is None:
            return
        dialogs.show_hardware_recommendations_dialog(
            self,
            plan=self._hw_plan,
            display_settings=self._settings.display_settings,
            on_apply=self._apply_hardware_recommendations,
            on_decline=self._decline_hardware_recommendations,
        )

    def _apply_hardware_recommendations(self, edits: dict[str, str]) -> None:
        self._save_run_conf_edits(dict(edits))
        self.hardware_banner.set_revealed(False)

    def _decline_hardware_recommendations(self) -> None:
        if self._hw_profile is not None:
            self._cfg.declined_hardware_signature = self._hw_profile.signature
            self._cfg.save()
        self.hardware_banner.set_revealed(False)
        self._rebuild_hardware_plan()
        self.toast("Kept your current run.conf settings untouched.")

    # --- Hourly & Startup Repository Update Checker ---

    def _on_hourly_update_tick(self) -> bool:
        self.trigger_update_check(silent_if_ok=True)
        return GLib.SOURCE_CONTINUE

    def trigger_update_check(self, *, silent_if_ok: bool = False) -> None:
        if self._repo is None:
            return
        repo = self._repo

        def _worker() -> None:
            status = host.check_repo_updates(repo)
            GLib.idle_add(self._apply_update_status, status, silent_if_ok)

        threading.Thread(target=_worker, name="check-updates", daemon=True).start()

    def _apply_update_status(self, status: UpdateStatus, silent_if_ok: bool) -> bool:
        self._update_status = status
        self._dashboard.update_version_status(status)
        if status.state is UpdateState.UPDATE_AVAILABLE:
            self.update_banner.set_title(status.message)
            self.update_banner.set_revealed(True)
        else:
            self.update_banner.set_revealed(False)
            if not silent_if_ok:
                self.toast(status.message)
        return GLib.SOURCE_REMOVE

    @Gtk.Template.Callback()
    def on_update_banner_clicked(self, _banner: Adw.Banner) -> None:
        self._open_update_dialog()

    def _open_update_dialog(self) -> None:
        if self._update_status is None:
            return
        dialogs.show_update_details_dialog(
            self,
            status=self._update_status,
            on_pull_and_check=self._safe_git_pull,
        )

    def _safe_git_pull(self) -> None:
        if self._repo is None:
            return
        repo = self._repo

        def _check_worker() -> None:
            clean, reason = host.check_clean_for_pull(repo)
            GLib.idle_add(self._start_git_pull_if_clean, repo, clean, reason)

        threading.Thread(target=_check_worker, name="check-pull-clean", daemon=True).start()

    def _start_git_pull_if_clean(self, repo: Path, clean: bool, reason: str) -> bool:
        if not clean:
            self.toast(reason)
            return GLib.SOURCE_REMOVE

        def _after_pull(code: int) -> None:
            if code == 0:
                self.toast("Pulled latest commits safely (run.conf preserved).")
                self.refresh_all()
                self.trigger_update_check(silent_if_ok=True)
            else:
                self.toast(f"git pull --ff-only exited with code {code} — see log.")

        self._start_streaming_task(
            "Git Pull (--ff-only)",
            git_command(repo, "pull", "--ff-only"),
            on_finished=_after_pull,
        )
        return GLib.SOURCE_REMOVE
