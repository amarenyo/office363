#!/usr/bin/env python3
"""Central version management with Cargo.toml as the single source of truth."""
import os
from pathlib import Path
import re
import sys

SEMVER_RE = re.compile(r"^(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)$")
CARGO_TOML_RE = re.compile(r'(\[package\][\s\S]*?\nversion = ")([^"]+)("\n)')
CARGO_LOCK_RE = re.compile(r'(\[\[package\]\]\nname = "office363"\nversion = ")([^"]+)("\n)')


def read_cargo_version(root: Path) -> str:
    contents = (root / "Cargo.toml").read_text(encoding="utf-8")
    match = CARGO_TOML_RE.search(contents)
    if not match:
        raise ValueError("Cannot find application version in Cargo.toml.")
    return match.group(2)


def sync_version(root: Path, *, check: bool = False, version: str | None = None, tag: str | None = None) -> str:
    current = read_cargo_version(root)
    target = current if version is None else version
    if not isinstance(target, str) or target != target.strip() or not SEMVER_RE.match(target):
        raise ValueError("Use a stable MAJOR.MINOR.PATCH version without a v prefix.")
    if tag is not None and tag != f"v{target}":
        raise ValueError(f"Tag {tag} does not match Cargo.toml (v{target}).")

    updates: dict[str, str] = {}
    for rel_path, pattern in (("Cargo.toml", CARGO_TOML_RE), ("Cargo.lock", CARGO_LOCK_RE)):
        path = root / rel_path
        contents = path.read_text(encoding="utf-8")
        if not pattern.search(contents):
            raise ValueError(f"Cannot find application version in {rel_path}.")
        updated = pattern.sub(lambda m: f"{m.group(1)}{target}{m.group(3)}", contents, count=1)
        if updated != contents:
            updates[rel_path] = updated

    if check and updates:
        changed = ", ".join(updates)
        raise ValueError(f"Version mismatch: {changed}. Run python3 scripts/version.py --sync.")

    for rel_path, contents in updates.items():
        (root / rel_path).write_text(contents, encoding="utf-8")

    return target


def main(argv: list[str]) -> int:
    root = Path(__file__).resolve().parents[1]
    if len(argv) > 1:
        print("Usage: python3 scripts/version.py [--check | --sync | MAJOR.MINOR.PATCH]", file=sys.stderr)
        return 1

    arg = argv[0] if argv else "--sync"
    if arg == "--check":
        check, version = True, None
    elif arg == "--sync":
        check, version = False, None
    elif arg.startswith("-"):
        print("Usage: python3 scripts/version.py [--check | --sync | MAJOR.MINOR.PATCH]", file=sys.stderr)
        return 1
    else:
        check, version = False, arg

    tag = os.environ.get("GITHUB_REF_NAME") if os.environ.get("GITHUB_REF_TYPE") == "tag" else None
    try:
        resolved = sync_version(root, check=check, version=version, tag=tag)
    except ValueError as err:
        print(str(err), file=sys.stderr)
        return 1
    print(resolved)
    return 0


if __name__ == "__main__":
    raise SystemExit(main(sys.argv[1:]))
