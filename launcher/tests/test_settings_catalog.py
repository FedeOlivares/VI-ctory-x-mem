"""Verify curated plain-English settings catalog covers the real repo `run.conf.default`."""

from __future__ import annotations

import unittest
from pathlib import Path

from victory_launcher.core.run_conf import SettingDef, parse_defaults
from victory_launcher.core.settings_catalog import (
    GROUP_ORDER,
    build_display_settings,
    group_display_settings,
)

REPO_ROOT = Path(__file__).resolve().parents[2]


class SettingsCatalogTests(unittest.TestCase):
    def test_all_repo_defaults_have_plain_english_metadata(self) -> None:
        defs = parse_defaults((REPO_ROOT / "run.conf.default").read_text(encoding="utf-8"))
        display = build_display_settings(defs)
        self.assertEqual(len(display), len(defs))
        for item in display:
            self.assertIn(item.group, GROUP_ORDER)
            self.assertTrue(item.title, f"Empty title for {item.key}")
            self.assertNotEqual(
                item.title,
                item.key,
                f"Expected human-readable title rather than raw env var for {item.key}",
            )
            self.assertGreater(len(item.summary), 15, f"Summary too short for {item.key}")

        grouped = group_display_settings(display)
        self.assertEqual(sum(len(items) for _, items in grouped), len(display))

    def test_unknown_future_setting_falls_back_gracefully(self) -> None:
        future = SettingDef(
            name="VICTORY_BRAND_NEW_SWITCH",
            label="Brand new switch",
            group="Performance",
            help_text="Speeds up something new. Changes the shader cache key.",
            choices=("0", "1"),
            default="0",
        )
        display = build_display_settings([future])
        self.assertEqual(len(display), 1)
        self.assertEqual(display[0].title, "Brand new switch")
        self.assertEqual(display[0].group, "Performance & Memory")
        self.assertTrue(display[0].rewarms_pipelines)
        self.assertEqual(display[0].label_for("1"), "On (1)")


if __name__ == "__main__":
    unittest.main()
