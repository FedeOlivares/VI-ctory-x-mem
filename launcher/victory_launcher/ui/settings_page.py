"""Human-readable, searchable, non-destructive `run.conf` settings editor."""

from __future__ import annotations

from collections.abc import Callable

import gi

gi.require_version("Gtk", "4.0")
gi.require_version("Adw", "1")

from gi.repository import Adw, Gtk

from victory_launcher.core.run_conf import RunConfDocument
from victory_launcher.core.settings_catalog import (
    GROUP_DESCRIPTIONS,
    DisplaySetting,
    build_display_settings,
    group_display_settings,
)
from victory_launcher.ui.markup import esc, make_action_row, make_combo_row, make_entry_row


class SettingsPage(Gtk.Box):
    """Plain-English grouped editor over `run.conf.default` and `run.conf`."""

    def __init__(
        self,
        *,
        on_save: Callable[[dict[str, str | None]], None],
        on_reload: Callable[[], None],
    ) -> None:
        super().__init__(orientation=Gtk.Orientation.VERTICAL, vexpand=True, hexpand=True)
        self._on_save = on_save
        self._on_reload = on_reload

        self._doc: RunConfDocument | None = None
        self._display_settings: list[DisplaySetting] = []
        self._pending: dict[str, str | None] = {}
        self._rebuilding = False
        self._row_index: list[tuple[Adw.PreferencesGroup, Gtk.Widget, str]] = []

        # --- Search & Notices Header ---
        search_box = Gtk.Box(
            orientation=Gtk.Orientation.HORIZONTAL,
            spacing=8,
            margin_top=10,
            margin_bottom=6,
            margin_start=16,
            margin_end=16,
        )
        self._search_entry = Gtk.SearchEntry(
            placeholder_text="Search settings in plain English or by VICTORY_* name…",
            hexpand=True,
        )
        self._search_entry.connect("search-changed", self._on_search_changed)
        reload_btn = Gtk.Button(label="Reload from Disk", tooltip_text="Re-read run.conf without modifying it")
        reload_btn.connect("clicked", lambda _b: self._on_reload())
        search_box.append(self._search_entry)
        search_box.append(reload_btn)
        self.append(search_box)

        self._attention_banner = Adw.Banner(revealed=False)
        self.append(self._attention_banner)

        self._fg_banner = Adw.Banner(
            title="Frame Generation works best with Direct Frame Generation = On and Separate 4K HUD = 3840×2160.",
            button_label="Enable Companion Settings",
            revealed=False,
        )
        self._fg_banner.connect("button-clicked", self._on_apply_framegen_trio)
        self.append(self._fg_banner)

        # --- Scrollable Preferences Content ---
        self._scroll_container = Gtk.Box(orientation=Gtk.Orientation.VERTICAL, vexpand=True, hexpand=True)
        self._prefs_page: Adw.PreferencesPage | None = None
        self.append(self._scroll_container)

        # --- Sticky Unsaved Changes Bar ---
        self._unsaved_bar = Gtk.Box(orientation=Gtk.Orientation.HORIZONTAL, spacing=10)
        self._unsaved_bar.add_css_class("unsaved-bar")
        self._unsaved_bar.set_visible(False)

        self._unsaved_label = Gtk.Label(label="", xalign=0, hexpand=True)
        self._unsaved_label.add_css_class("heading")
        discard_btn = Gtk.Button(label="Discard")
        discard_btn.connect("clicked", lambda _b: self.discard_changes())
        save_btn = Gtk.Button(label="Save to run.conf")
        save_btn.add_css_class("suggested-action")
        save_btn.connect("clicked", lambda _b: self.commit_changes())
        self._unsaved_bar.append(self._unsaved_label)
        self._unsaved_bar.append(discard_btn)
        self._unsaved_bar.append(save_btn)
        self.append(self._unsaved_bar)

    @property
    def display_settings(self) -> list[DisplaySetting]:
        return list(self._display_settings)

    @property
    def has_unsaved_changes(self) -> bool:
        return bool(self._pending)

    def focus_search(self) -> None:
        self._search_entry.grab_focus()

    def load_document(self, doc: RunConfDocument) -> None:
        """Render `doc` freshly without modifying `run.conf`."""
        self._doc = doc
        self._pending.clear()
        self._display_settings = build_display_settings(doc.defaults)
        self._rebuild_ui()
        self._refresh_banners()
        self._refresh_unsaved_bar()

    def discard_changes(self) -> None:
        if self._doc is None:
            return
        self._pending.clear()
        self._rebuild_ui()
        self._refresh_banners()
        self._refresh_unsaved_bar()

    def commit_changes(self) -> None:
        if not self._pending:
            return
        edits = dict(self._pending)
        self._on_save(edits)

    def _current_explicit(self, key: str) -> str | None:
        if key in self._pending:
            return self._pending[key]
        if self._doc is None:
            return None
        return self._doc.explicit.get(key)

    def _record_edit(self, key: str, value: str | None) -> None:
        if self._doc is None:
            return
        disk_val = self._doc.explicit.get(key)
        normalized = None if (value is None or value == "") else value
        if normalized == disk_val:
            self._pending.pop(key, None)
        else:
            self._pending[key] = normalized
        self._refresh_banners()
        self._refresh_unsaved_bar()

    def _on_apply_framegen_trio(self, _banner: Adw.Banner) -> None:
        self._record_edit("VICTORY_FIDELITYFX_FRAMEGEN", "1")
        self._record_edit("VICTORY_FIDELITYFX_FRAMEGEN_DIRECT", "1")
        self._record_edit("VICTORY_UI_PLANE", "3840x2160")
        self._rebuild_ui()
        self._refresh_banners()
        self._refresh_unsaved_bar()

    def _refresh_banners(self) -> None:
        if self._doc is None:
            self._attention_banner.set_revealed(False)
            self._fg_banner.set_revealed(False)
            return

        if self._doc.attention:
            first_key, first_reason = next(iter(self._doc.attention.items()))
            extra = f" (+{len(self._doc.attention) - 1} more)" if len(self._doc.attention) > 1 else ""
            self._attention_banner.set_title(f"Last start turned off {first_key}: {first_reason}{extra}")
            self._attention_banner.set_revealed(True)
        else:
            self._attention_banner.set_revealed(False)

        fg_val, _ = self._doc.effective_value("VICTORY_FIDELITYFX_FRAMEGEN", pending=self._pending)
        fg_dir, _ = self._doc.effective_value("VICTORY_FIDELITYFX_FRAMEGEN_DIRECT", pending=self._pending)
        ui_plane, _ = self._doc.effective_value("VICTORY_UI_PLANE", pending=self._pending)
        need_fg_hint = fg_val == "1" and (fg_dir != "1" or ui_plane != "3840x2160")
        self._fg_banner.set_revealed(need_fg_hint)

    def _refresh_unsaved_bar(self) -> None:
        count = len(self._pending)
        if count > 0:
            noun = "setting" if count == 1 else "settings"
            self._unsaved_label.set_label(
                f"{count} unsaved {noun} — existing comments and other lines in run.conf stay intact"
            )
            self._unsaved_bar.set_visible(True)
        else:
            self._unsaved_bar.set_visible(False)

    def _rebuild_ui(self) -> None:
        self._rebuilding = True
        try:
            if self._prefs_page is not None:
                self._scroll_container.remove(self._prefs_page)
            self._row_index.clear()

            page = Adw.PreferencesPage()
            self._prefs_page = page
            self._scroll_container.append(page)

            if self._doc is None:
                empty = Adw.PreferencesGroup()
                empty.add(
                    Adw.StatusPage(
                        icon_name="preferences-system-symbolic",
                        title="No Repository Selected",
                        description="Select your VIctory-xmem repository folder to edit run.conf.",
                    )
                )
                page.add(empty)
                return

            grouped = group_display_settings(self._display_settings)
            known_keys = {item.key for item in self._display_settings}

            for group_name, items in grouped:
                group = Adw.PreferencesGroup(
                    title=esc(group_name),
                    description=esc(GROUP_DESCRIPTIONS.get(group_name, "")),
                )
                for item in items:
                    row = self._build_setting_row(item)
                    group.add(row)
                    haystack = f"{item.title} {item.summary} {item.upstream_help} {item.key} {group_name}".lower()
                    self._row_index.append((group, row, haystack))
                page.add(group)

            # Show any extra keys already present in user's run.conf (preserved verbatim on save).
            extra_keys = sorted(k for k in self._doc.explicit if k not in known_keys)
            if extra_keys:
                extra_group = Adw.PreferencesGroup(
                    title="Other Preserved run.conf Lines",
                    description="These extra variables in your run.conf are read and preserved untouched.",
                )
                for key in extra_keys:
                    val = self._doc.explicit[key]
                    row = make_action_row(key, val)
                    row.add_css_class("property")
                    row.set_subtitle_selectable(True)
                    extra_group.add(row)
                    self._row_index.append((extra_group, row, f"{key} {val} extra preserved".lower()))
                page.add(extra_group)
        finally:
            self._rebuilding = False
        self._apply_search_filter()

    def _build_setting_row(self, item: DisplaySetting) -> Gtk.Widget:
        assert self._doc is not None
        explicit_val = self._current_explicit(item.key)
        effective_val, source = self._doc.effective_value(item.key, pending=self._pending)

        subtitle_parts = [item.summary]
        if source.startswith("preset:") and explicit_val is None:
            preset_name = source.split(":", 1)[1]
            subtitle_parts.append(f"Inherited from '{preset_name}' preset: {item.label_for(effective_val)}")
        if item.rewarms_pipelines:
            subtitle_parts.append("Note: changing this alters the shader/pipeline cache key.")
        subtitle_text = " ".join(subtitle_parts)

        tooltip = f"run.conf variable: {item.key}"
        if item.default_value:
            tooltip += f"  (default: {item.default_value})"
        if item.impacts:
            tooltip += f"\nImpact: {', '.join(item.impacts)}"

        if item.kind == "text" or not item.choices:
            entry_row = make_entry_row(item.title)
            entry_row.set_tooltip_text(f"{subtitle_text}\n\n{tooltip}")
            entry_row.set_text(explicit_val or "")
            entry_row.set_show_apply_button(True)
            entry_row.connect(
                "apply",
                lambda er, key=item.key: (not self._rebuilding) and self._record_edit(key, er.get_text().strip()),
            )
            key_lbl = Gtk.Label(label=item.key, valign=Gtk.Align.CENTER)
            key_lbl.add_css_class("setting-key-tag")
            entry_row.add_suffix(key_lbl)
            return entry_row

        # Choice ComboRow: index 0 is always "Default (unset)"
        raw_values: list[str | None] = [None, *item.choices]
        labels: list[str] = [item.default_label, *(item.label_for(c) for c in item.choices)]

        # Preserve any custom value already present in the user's run.conf (e.g. 10 or 33)
        if explicit_val is not None and explicit_val not in item.choices:
            raw_values.append(explicit_val)
            custom_label = item.label_for(explicit_val)
            if custom_label == explicit_val:
                custom_label = f"Custom ({explicit_val})"
            labels.append(custom_label)

        selected_idx = 0
        if explicit_val is not None:
            try:
                selected_idx = raw_values.index(explicit_val)
            except ValueError:
                selected_idx = 0

        combo = make_combo_row(
            item.title,
            subtitle_text,
            model=Gtk.StringList.new(labels),
        )
        combo.set_selected(selected_idx)
        combo.set_tooltip_text(tooltip)

        # Subtle impact / rewarm badge as suffix before dropdown
        if item.rewarms_pipelines:
            chip = Gtk.Label(label="Re-warms", valign=Gtk.Align.CENTER)
            chip.add_css_class("impact-chip")
            chip.add_css_class("impact-chip-warn")
            combo.add_suffix(chip)

        def _on_selected(row: Adw.ComboRow, _pspec: object, key: str = item.key, vals: list[str | None] = raw_values) -> None:
            if self._rebuilding:
                return
            idx = row.get_selected()
            if 0 <= idx < len(vals):
                self._record_edit(key, vals[idx])
                if key == "VICTORY_PRESET":
                    # Refresh inherited subtitles when preset changes.
                    self._rebuild_ui()

        combo.connect("notify::selected", _on_selected)
        return combo

    def _on_search_changed(self, _entry: Gtk.SearchEntry) -> None:
        self._apply_search_filter()

    def _apply_search_filter(self) -> None:
        query = self._search_entry.get_text().strip().lower()
        terms = [t for t in query.split() if t]
        group_visible: dict[Adw.PreferencesGroup, bool] = {}
        for group, row, haystack in self._row_index:
            matched = all(term in haystack for term in terms) if terms else True
            row.set_visible(matched)
            if matched:
                group_visible[group] = True
            else:
                group_visible.setdefault(group, False)
        for group, vis in group_visible.items():
            group.set_visible(vis)
