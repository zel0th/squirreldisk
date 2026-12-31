#!/usr/bin/env python3
"""Guard the runtime call graph and user-facing settings against resurrection."""
import pathlib, re
ROOT = pathlib.Path(__file__).resolve().parents[1]
files = list((ROOT / "src").rglob("*.rs"))
# These modules had all network callbacks, tracking, update/install code and banners.
for path in ("src/update.rs", "src/sponsor", "src/ui/ads.rs"):
    p = ROOT / path
    assert not p.is_file() and not any(p.rglob("*.rs")), path
runtime = "\n".join(p.read_text() for p in files if p.name != "settings.rs")
for pattern in (
    r"\bmod\s+(?:sponsor|update|ads)\s*;",
    r"crate::(?:update|sponsor)::",
    r"\bself\.(?:updater|sponsors|sponsor_art|auto_update|update_pill|sponsor_banner)\b",
    r"\b(?:record_view|learn_from_scan|pending_views|forget_interests)\s*\(",
    r"SQD_UPDATE|Modal::Update|releases/latest|/impressions",
    r"tr\(\"(?:Check for updates|Install updates automatically|Personalized sponsors|Anonymous sponsor stats)\"\)",
):
    assert not re.search(pattern, runtime), pattern
settings = (ROOT / "src/settings.rs").read_text().split("#[cfg(test)]", 1)[0]
for field in ("auto_update", "auto_install", "personalized_sponsors", "sponsor_measurement", "skipped_version"):
    assert not re.search(r"\b" + field + r"\b", settings), field
# Unrelated user-driven disk/cleanup operations are not removed.
for name in ("src/scan/local.rs", "src/dupes/engine.rs", "src/cleanup/mod.rs", "src/safety.rs", "src/delete.rs"):
    assert (ROOT / name).is_file(), name
print("No runtime sponsor/updater entry points or legacy flags; local disk-analysis modules intact.")
