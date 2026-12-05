"""Application constants and installation path helpers."""

from __future__ import annotations

import os
from pathlib import Path

APP_ID = "io.github.tim_van_oudheusden.VictoryLauncher"
APP_NAME = "VIctory Launcher"
PREFIX = "/io/github/tim_van_oudheusden/VictoryLauncher"
VERSION = "0.1.0"

# Installed layout puts package under <prefix>/share/victory-launcher/
_HERE = Path(__file__).resolve().parent
PKGDATADIR = Path(os.environ.get("LAUNCHER_DATA_DIR", str(_HERE.parent)))
GRESOURCE_PATH = PKGDATADIR / "victory-launcher.gresource"
SCHEMADIR = PKGDATADIR / "schemas"
