#!/usr/bin/env python3
"""Generate Sunrise's command-argument wire ID table from prepared vanilla data."""

from __future__ import annotations

import argparse
import json
from pathlib import Path
import sys

ROOT = Path(__file__).resolve().parents[1]
REGISTRIES = ROOT / ".local/sunrise-client/26.4/registries.json"
OUTPUT = ROOT / "crates/sunrise-protocol/data/command_argument_types.txt"


def generated() -> str:
    try:
        registry = json.loads(REGISTRIES.read_text())["minecraft:command_argument_type"]
        entries = sorted(
            ((entry["protocol_id"], name) for name, entry in registry["entries"].items()),
            key=lambda row: row[0],
        )
    except (OSError, KeyError, TypeError, ValueError) as error:
        raise ValueError(f"cannot read 26.4 command_argument_type registry: {error}") from error
    if [protocol_id for protocol_id, _ in entries] != list(range(len(entries))):
        raise ValueError("26.4 command_argument_type protocol IDs must be contiguous from zero")
    return "".join(f"{name}\n" for _, name in entries)


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--check", action="store_true", help="fail if the checked-in table is stale")
    args = parser.parse_args()
    try:
        content = generated()
    except ValueError as error:
        print(error, file=sys.stderr)
        return 1
    if args.check:
        if not OUTPUT.exists() or OUTPUT.read_text() != content:
            print(f"{OUTPUT.relative_to(ROOT)} is stale; run {Path(__file__).name}", file=sys.stderr)
            return 1
        return 0
    OUTPUT.parent.mkdir(parents=True, exist_ok=True)
    OUTPUT.write_text(content)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
