"""Native Libadwaita dialogs for VIctory Launcher (folder picker, prune confirm, hardware opt-in, updates)."""

from __future__ import annotations

from collections.abc import Callable
from pathlib import Path

import gi

gi.require_version("Gtk", "4.0")
gi.require_version("Adw", "1")

from gi.repository import Adw, Gio, GLib, Gtk

from victory_launcher.core.cache_status import PipelineCacheFolder, format_bytes
from victory_launcher.core.recommendations import RecommendationPlan
from victory_launcher.core.settings_catalog import DisplaySetting, lookup_setting
from victory_launcher.core.updates import UpdateState, UpdateStatus
from victory_launcher.ui.markup import esc, make_action_row
from victory_launcher.ui.responsive import ResponsivePage


def choose_folder(
    parent: Gtk.Window,
    *,
    title: str,
    initial_path: str = "",
    on_selected: Callable[[Path], None],
) -> None:
    """Open a native GTK4 folder chooser dialog."""
    dialog = Gtk.FileDialog(title=title)
    if initial_path:
        p = Path(initial_path).expanduser()
        if p.is_dir():
            dialog.set_initial_folder(Gio.File.new_for_path(str(p)))

    def _done(dlg: Gtk.FileDialog, res: Gio.AsyncResult) -> None:
        try:
            gfile = dlg.select_folder_finish(res)
        except GLib.Error:
            return
        if gfile is not None and (path := gfile.get_path()):
            on_selected(Path(path))

    dialog.select_folder(parent, None, _done)


def show_prune_confirmation_dialog(
    parent: Gtk.Window,
    *,
    prunable: list[PipelineCacheFolder],
    active: PipelineCacheFolder | None,
    on_confirm: Callable[[], None],
) -> None:
    """Ask explicit confirmation listing exact old cache folders and GB to be freed."""
    total_bytes = sum(f.size_bytes for f in prunable)
    lines = [
        f"Remove {len(prunable)} old pipeline cache folder(s) and free {format_bytes(total_bytes)}?",
        "",
        "Folders to delete:",
    ]
    for folder in prunable:
        lines.append(f"• {folder.name}  ({format_bytes(folder.size_bytes)}, {folder.pso_count:,} PSOs)")
    if active is not None:
        lines.append("")
        lines.append(f"Active cache kept untouched: {active.name}")

    dialog = Adw.AlertDialog(
        heading="Prune Old Pipeline Caches?",
        body="\n".join(lines),
    )
    dialog.add_response("cancel", "Cancel")
    dialog.add_response("prune", f"Delete & Free {format_bytes(total_bytes)}")
    dialog.set_response_appearance("prune", Adw.ResponseAppearance.DESTRUCTIVE)
    dialog.set_default_response("cancel")
    dialog.set_close_response("cancel")

    def _on_response(_dlg: Adw.AlertDialog, response: str) -> None:
        if response == "prune":
            on_confirm()

    dialog.connect("response", _on_response)
    dialog.present(parent)


def show_hardware_recommendations_dialog(
    parent: Gtk.Window,
    *,
    plan: RecommendationPlan,
    display_settings: list[DisplaySetting],
    on_apply: Callable[[dict[str, str]], None],
    on_decline: Callable[[], None],
) -> None:
    """Show side-by-side hardware recommendations with explicit Apply or Decline choices."""
    dialog = Adw.Dialog(
        title="Recommended Settings for Your Hardware",
        content_width=760,
        content_height=600,
    )

    toolbar = Adw.ToolbarView()
    header = Adw.HeaderBar()
    toolbar.add_top_bar(header)

    page = ResponsivePage()
    hw = plan.profile
    intro_group = Adw.PreferencesGroup(
        title=esc(plan.tier_label),
        description=esc(
            f"Detected {hw.gpu.model} ({hw.gpu.arch.value}, {hw.gpu.vram_gb_label}), "
            f"{hw.cpu.model}, {hw.ram_gb_label} RAM"
            + (f", {hw.display_resolution}" if hw.display_resolution else "")
            + ". Nothing is written to run.conf unless you click Apply."
        ),
    )
    page.add(intro_group)

    if plan.advisories:
        adv_group = Adw.PreferencesGroup(title="Hardware Notes")
        for adv in plan.advisories:
            row = make_action_row(adv.title, adv.detail)
            icon_name = (
                "dialog-error-symbolic"
                if adv.severity == "error"
                else ("dialog-warning-symbolic" if adv.severity == "warning" else "dialog-information-symbolic")
            )
            row.add_prefix(Gtk.Image.new_from_icon_name(icon_name))
            adv_group.add(row)
        page.add(adv_group)

    rec_group = Adw.PreferencesGroup(
        title="Side-by-Side Comparison",
        description="Uncheck any row you prefer to leave untouched.",
    )
    checks: dict[str, Gtk.CheckButton] = {}
    for rec in plan.recommendations:
        meta = lookup_setting(display_settings, rec.key)
        title = meta.title if meta else rec.key
        cur_txt = meta.label_for(rec.current) if meta else (rec.current or "Default")
        rec_txt = meta.label_for(rec.recommended) if meta else rec.recommended
        status_line = (
            f"Already matches ({rec_txt})"
            if rec.already_matches
            else f"Current: {cur_txt}  →  Recommended: {rec_txt}"
        )
        row = make_action_row(
            title,
            f"{status_line}\n{rec.reason}",
        )
        row.set_tooltip_text(f"{rec.key}={rec.recommended}")
        check = Gtk.CheckButton(active=(not rec.already_matches), valign=Gtk.Align.CENTER)
        if rec.already_matches:
            check.set_sensitive(False)
        row.add_prefix(check)
        checks[rec.key] = check
        rec_group.add(row)
    page.add(rec_group)

    toolbar.set_content(page)

    footer = Gtk.Box(
        orientation=Gtk.Orientation.HORIZONTAL,
        spacing=12,
        margin_top=10,
        margin_bottom=10,
        margin_start=16,
        margin_end=16,
    )
    decline_btn = Gtk.Button(label="Decline & Keep Current Settings")
    spacer = Gtk.Box(hexpand=True)
    apply_btn = Gtk.Button(label="Apply Selected to run.conf")
    apply_btn.add_css_class("suggested-action")
    if not plan.actionable_changes:
        apply_btn.set_sensitive(False)
        apply_btn.set_label("Already Matches Recommendations")

    def _on_decline(_btn: Gtk.Button) -> None:
        on_decline()
        dialog.close()

    def _on_apply(_btn: Gtk.Button) -> None:
        selected = {k for k, cb in checks.items() if cb.get_active()}
        edits = plan.to_edits(selected)
        if edits:
            on_apply(edits)
        dialog.close()

    decline_btn.connect("clicked", _on_decline)
    apply_btn.connect("clicked", _on_apply)
    footer.append(decline_btn)
    footer.append(spacer)
    footer.append(apply_btn)
    toolbar.add_bottom_bar(footer)

    dialog.set_child(toolbar)
    dialog.present(parent)


def show_update_details_dialog(
    parent: Gtk.Window,
    *,
    status: UpdateStatus,
    on_pull_and_check: Callable[[], None],
) -> None:
    """Show commit comparison and offer a safe fast-forward pull (preserving run.conf)."""
    lines = [status.message]
    if status.local_short and status.remote_short:
        lines.append("")
        lines.append(f"Local commit:  {status.local_short} ({status.local_branch or 'detached'})")
        lines.append(f"Remote commit: {status.remote_short} ({status.tracking_ref})")
    if status.checked_at_utc:
        lines.append(f"Last checked:  {status.checked_at_utc}")
    lines.append("")
    lines.append(
        "Pulling runs `git pull --ff-only` (only when your working tree is clean) and never alters "
        "your existing run.conf. If code changed, rebuild VIctory afterwards."
    )

    dialog = Adw.AlertDialog(
        heading="Repository Update Status",
        body="\n".join(lines),
    )
    dialog.add_response("close", "Close")
    if status.state is UpdateState.UPDATE_AVAILABLE:
        dialog.add_response("pull", "Pull Safely (ff-only)")
        dialog.set_response_appearance("pull", Adw.ResponseAppearance.SUGGESTED)
    dialog.set_default_response("close")
    dialog.set_close_response("close")

    def _on_resp(_dlg: Adw.AlertDialog, resp: str) -> None:
        if resp == "pull":
            on_pull_and_check()

    dialog.connect("response", _on_resp)
    dialog.present(parent)
