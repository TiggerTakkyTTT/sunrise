#!/usr/bin/env python3
"""Audit built-in GUI sprite references in Sunrise against prepared vanilla resources.

Run from the repository root:
  python3 tools/audit_gui_sprites.py
  python3 tools/audit_gui_sprites.py --resources .local/sunrise-client/26.4

Exits 0 if every built-in GUI sprite literal found in non-test client Rust sources
resolves in the official vanilla GUI sprite inventory; exits 1 and prints every
unresolved reference otherwise.
"""
from __future__ import annotations

import argparse
import os
import pathlib
import re
import sys
import zipfile

ROOT = pathlib.Path(__file__).resolve().parent.parent

SCAN_DIRS = (
    ROOT / "crates/sunrise-client-render/src",
    ROOT / "crates/sunrise-client-gameplay/src",
    ROOT / "crates/sunrise-client/src",
    ROOT / "crates/sunrise-mod-vocab/src/client",
)

# Official top-level subdirectories under assets/minecraft/textures/gui/sprites/
SPRITE_PREFIXES = (
    "advancements",
    "boss_bar",
    "container",
    "dialog",
    "friends",
    "gamemode_switcher",
    "hud",
    "icon",
    "notification",
    "pause_menu",
    "pending_invite",
    "player_list",
    "popup",
    "realm_status",
    "recipe_book",
    "server_list",
    "social_interactions",
    "spectator",
    "statistics",
    "toast",
    "tooltip",
    "transferable_list",
    "widget",
    "world_list",
)

SPRITE_LITERAL_RE = re.compile(
    r'"((?:' + "|".join(SPRITE_PREFIXES) + r')/[a-z0-9_./-]+)"'
)
SKIP_LINE_RE = re.compile(
    r"textures/|\.mcmeta|\.png|\.rs\"|starts_with\(|strip_prefix\(|#\[path\s*=|ScreenInfo::new|//"
)
# Intentional vanilla sentinel sprites that do not exist as PNGs on disk.
ALLOWED_SENTINELS = {
    "hud/locator_bar_dot/missingno",  # WaypointStyleManager.MISSING
}
# Non-sprite UI identifiers that happen to share a GUI sprite prefix.
ALLOWED_NON_SPRITES = {
    "dialog/waiting",  # ScreenInfo screen name in dialogs.rs
    "dialog/warning",  # ScreenInfo screen name in dialogs.rs
}


def read_vanilla_version() -> str:
    version_rs = ROOT / "crates/sunrise-core/src/version.rs"
    text = version_rs.read_text(encoding="utf-8")
    m = re.search(r'pub const VERSION_ID:\s*&str\s*=\s*"([^"]+)"', text)
    if not m:
        raise RuntimeError(f"could not parse VERSION_ID from {version_rs}")
    return m.group(1)


def load_gui_sprites(resources: pathlib.Path) -> set[str]:
    sprites: set[str] = set()
    sprite_dir = resources / "assets/minecraft/textures/gui/sprites"
    if sprite_dir.is_dir():
        for png in sprite_dir.rglob("*.png"):
            rel = png.relative_to(sprite_dir).with_suffix("").as_posix()
            sprites.add(rel)
        return sprites
    if resources.is_file() and resources.suffix == ".jar":
        prefix = "assets/minecraft/textures/gui/sprites/"
        with zipfile.ZipFile(resources) as zf:
            for name in zf.namelist():
                if name.startswith(prefix) and name.endswith(".png"):
                    sprites.add(name[len(prefix) : -4])
        return sprites
    raise FileNotFoundError(
        f"GUI sprites not found under {sprite_dir} (or jar {resources})"
    )


def strip_cfg_test_tail(text: str) -> str:
    """Drop trailing #[cfg(test)] mod tests { ... } sections to avoid synthetic test names."""
    idx = text.find("#[cfg(test)]")
    return text if idx == -1 else text[:idx]


def scan_sprite_references() -> dict[str, list[str]]:
    refs: dict[str, list[str]] = {}
    for scan_dir in SCAN_DIRS:
        if not scan_dir.is_dir():
            continue
        for path in sorted(scan_dir.rglob("*.rs")):
            rel = path.relative_to(ROOT).as_posix()
            if "/tests/" in rel or rel.endswith("_tests.rs") or "_tests_" in path.name:
                continue
            text = strip_cfg_test_tail(path.read_text(encoding="utf-8", errors="ignore"))
            for lineno, line in enumerate(text.splitlines(), 1):
                if SKIP_LINE_RE.search(line):
                    continue
                for m in SPRITE_LITERAL_RE.finditer(line):
                    sprite = m.group(1)
                    if sprite.endswith("/") or "{" in sprite or "}" in sprite:
                        continue
                    refs.setdefault(sprite, []).append(f"{rel}:{lineno}")
    return refs


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--resources",
        type=pathlib.Path,
        default=None,
        help="Path to prepared resource root or vanilla client.jar (defaults to SUNRISE_TEST_RESOURCES or .local/sunrise-client/<VERSION_ID>)",
    )
    args = parser.parse_args()

    version = read_vanilla_version()
    if args.resources is not None:
        resources = args.resources
    elif os.environ.get("SUNRISE_TEST_RESOURCES"):
        resources = pathlib.Path(os.environ["SUNRISE_TEST_RESOURCES"])
    else:
        resources = ROOT / ".local/sunrise-client" / version

    available = load_gui_sprites(resources)
    refs = scan_sprite_references()
    missing = {
        s: locs
        for s, locs in sorted(refs.items())
        if s not in available and s not in ALLOWED_SENTINELS and s not in ALLOWED_NON_SPRITES
    }

    print(
        f"GUI sprite audit ({version}): {len(available)} vanilla sprites, "
        f"{len(refs)} referenced in production client code, {len(missing)} missing."
    )
    if missing:
        for sprite, locs in missing.items():
            print(f"  MISSING {sprite}: {', '.join(locs)}")
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
