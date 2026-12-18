#!/usr/bin/env python3
"""Preserve Cargo source mtimes across Docker COPYs using content hashes."""

from __future__ import annotations

import hashlib
import json
import os
import subprocess
import sys
from pathlib import Path

ROOT_FILES = ("Cargo.toml", "Cargo.lock", "build.rs", "askama.toml")
SOURCE_DIRS = ("src", "templates", "static", "pwa")
COLD_TOUCH_ROOTS = ("build.rs", "askama.toml")
MIN_BINARY_BYTES = 1_000_000


def tracked_paths() -> tuple[list[str], list[str]]:
    files: list[str] = [path for path in ROOT_FILES if Path(path).is_file()]
    directories: list[str] = []
    for root in SOURCE_DIRS:
        root_path = Path(root)
        if not root_path.is_dir():
            continue
        for current, subdirectories, filenames in os.walk(root_path):
            subdirectories.sort()
            directories.append(Path(current).as_posix())
            for name in sorted(filenames):
                files.append((Path(current) / name).as_posix())
    return files, directories


def sha256_file(path: str) -> str:
    digest = hashlib.sha256()
    with open(path, "rb") as handle:
        for chunk in iter(lambda: handle.read(65536), b""):
            digest.update(chunk)
    return digest.hexdigest()


def rustc_version() -> str:
    return subprocess.check_output(["rustc", "--version"], text=True).strip()


def load_state(state_path: Path) -> dict | None:
    try:
        return json.loads(state_path.read_text(encoding="utf-8"))
    except (OSError, json.JSONDecodeError):
        return None


def touch_now(paths: list[str]) -> None:
    for path in paths:
        if os.path.exists(path):
            os.utime(path, None)


def sync(state_path: Path, binary_path: Path) -> None:
    files, directories = tracked_paths()
    state = load_state(state_path)
    binary_ready = binary_path.is_file() and binary_path.stat().st_size > MIN_BINARY_BYTES

    if not state or not binary_ready or state.get("rustc") != rustc_version():
        cold_files = [path for path in files if path in COLD_TOUCH_ROOTS or "/" in path]
        touch_now(cold_files)
        return

    previous_files: dict[str, list] = state.get("files", {})
    previous_directories: dict[str, int] = state.get("dirs", {})
    current_hashes = {path: sha256_file(path) for path in files}

    changed = False
    deleted = any(path not in current_hashes for path in previous_files)
    if deleted:
        changed = True

    for path, digest in current_hashes.items():
        saved = previous_files.get(path)
        if saved and saved[0] == digest:
            mtime_nanoseconds = int(saved[1])
            os.utime(path, ns=(mtime_nanoseconds, mtime_nanoseconds))
        else:
            os.utime(path, None)
            if saved and os.stat(path).st_mtime_ns == int(saved[1]):
                bumped = int(saved[1]) + 1_000_000
                os.utime(path, ns=(bumped, bumped))
            changed = True

    if changed:
        touch_now(["build.rs"])
        if deleted:
            touch_now(["src/lib.rs"])
        return

    for directory in reversed(directories):
        saved_nanoseconds = previous_directories.get(directory)
        if saved_nanoseconds is not None:
            os.utime(directory, ns=(int(saved_nanoseconds), int(saved_nanoseconds)))


def record(state_path: Path) -> None:
    files, directories = tracked_paths()
    payload = {
        "rustc": rustc_version(),
        "files": {path: [sha256_file(path), os.stat(path).st_mtime_ns] for path in files},
        "dirs": {directory: os.stat(directory).st_mtime_ns for directory in directories},
    }
    state_path.parent.mkdir(parents=True, exist_ok=True)
    temporary_path = state_path.with_suffix(".tmp")
    temporary_path.write_text(json.dumps(payload, separators=(",", ":")), encoding="utf-8")
    os.replace(temporary_path, state_path)


def main() -> None:
    command = sys.argv[1]
    if command == "sync":
        sync(Path(sys.argv[2]), Path(sys.argv[3]))
    elif command == "record":
        record(Path(sys.argv[2]))
    else:
        raise SystemExit(f"Unknown command: {command}")


if __name__ == "__main__":
    main()
