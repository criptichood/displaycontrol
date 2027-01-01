#!/usr/bin/env python3
"""Verify all DisplayControl manifests share one version and optionally match a tag."""

import json
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent


def read(path: str) -> str:
    return (ROOT / path).read_text(encoding="utf-8")


def json_version(path: str) -> str:
    return json.loads(read(path))["version"]


def cargo_package_version(path: str, section: str) -> str:
    text = read(path)
    section_re = re.escape(section)
    match = re.search(
        rf"^\[{section_re}\][^\[]*?^version\s*=\s*\"([^\"]+)\"",
        text,
        re.MULTILINE | re.DOTALL,
    )
    if not match:
        raise SystemExit(f"Could not find {section} version in {path}")
    return match.group(1)


def cargo_lock_version(path: str, package: str) -> str:
    text = read(path)
    for block in text.split("[[package]]")[1:]:
        name = re.search(r'^name\s*=\s*"([^"]+)"', block, re.MULTILINE)
        if not name or name.group(1) != package:
            continue
        version = re.search(r'^version\s*=\s*"([^"]+)"', block, re.MULTILINE)
        if version:
            return version.group(1)
    raise SystemExit(f"Could not find package {package} in {path}")


def main() -> None:
    expected = ""
    if len(sys.argv) > 1:
        expected = sys.argv[1].strip()
        if expected.startswith("v"):
            expected = expected[1:]

    versions = {
        "Cargo.toml workspace": cargo_package_version("Cargo.toml", "workspace.package"),
        "apps/desktop/src-tauri/Cargo.toml": cargo_package_version(
            "apps/desktop/src-tauri/Cargo.toml", "package"
        ),
        "apps/desktop/package.json": json_version("apps/desktop/package.json"),
        "apps/desktop/src-tauri/tauri.conf.json": json_version(
            "apps/desktop/src-tauri/tauri.conf.json"
        ),
        "Cargo.lock displaycontrol-core": cargo_lock_version("Cargo.lock", "displaycontrol-core"),
        "Cargo.lock displaycontrol-display": cargo_lock_version(
            "Cargo.lock", "displaycontrol-display"
        ),
        "Cargo.lock displayctl": cargo_lock_version("Cargo.lock", "displayctl"),
        "src-tauri/Cargo.lock displaycontrol-app": cargo_lock_version(
            "apps/desktop/src-tauri/Cargo.lock", "displaycontrol-app"
        ),
        "src-tauri/Cargo.lock displaycontrol-core": cargo_lock_version(
            "apps/desktop/src-tauri/Cargo.lock", "displaycontrol-core"
        ),
        "src-tauri/Cargo.lock displaycontrol-display": cargo_lock_version(
            "apps/desktop/src-tauri/Cargo.lock", "displaycontrol-display"
        ),
    }

    unique = set(versions.values())
    for label, version in versions.items():
        print(f"{label}: {version}")

    if len(unique) != 1:
        raise SystemExit(f"Version mismatch: {sorted(unique)}")

    version = next(iter(unique))
    if expected and version != expected:
        raise SystemExit(f"Tag/version mismatch: manifests are {version}, expected {expected}")
    print(f"Version OK: {version}")


if __name__ == "__main__":
    main()
