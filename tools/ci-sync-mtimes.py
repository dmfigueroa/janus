#!/usr/bin/env python3
"""Restore unchanged source and directory mtimes for incremental Cargo CI caches."""

from __future__ import annotations

import hashlib
import json
import os
import subprocess
import sys
import time
from pathlib import Path

ROOT_FILES = ("Cargo.toml", "Cargo.lock", "build.rs", "askama.toml")
SOURCE_DIRS = ("src", "templates", "static", "pwa", "tests")
TRACKED_ENV_PREFIXES = (
    "CARGO_INCREMENTAL",
    "CARGO_PROFILE",
    "CARGO_BUILD_",
    "RUSTFLAGS",
    "CARGO_ENCODED_RUSTFLAGS",
)
CLOCK_SKEW_BUFFER_NS = 1_000_000_000


def tracked_entries() -> tuple[list[str], list[str]]:
    files: list[str] = [path for path in ROOT_FILES if Path(path).is_file()]
    dirs: list[str] = []
    for root in SOURCE_DIRS:
        root_path = Path(root)
        if not root_path.is_dir():
            continue
        dirs.append(root_path.as_posix())
        for current, subdirectories, filenames in os.walk(root_path):
            subdirectories.sort()
            current_path = Path(current)
            for subdir in subdirectories:
                dirs.append((current_path / subdir).as_posix())
            for name in sorted(filenames):
                files.append((current_path / name).as_posix())
    return files, dirs


def sha256_file(path: str) -> str:
    digest = hashlib.sha256()
    with open(path, "rb") as handle:
        for chunk in iter(lambda: handle.read(65536), b""):
            digest.update(chunk)
    return digest.hexdigest()


def build_fingerprint() -> dict:
    rustc = subprocess.check_output(["rustc", "--version"], text=True).strip()
    env_values = {
        key: value
        for key, value in sorted(os.environ.items())
        if any(key == prefix or key.startswith(prefix) for prefix in TRACKED_ENV_PREFIXES)
    }
    return {"rustc": rustc, "env": env_values}


def load_state(state_path: Path) -> dict | None:
    try:
        data = json.loads(state_path.read_text(encoding="utf-8"))
        return data if isinstance(data, dict) else None
    except (OSError, json.JSONDecodeError):
        return None


def mark_ancestors(path_str: str, dirty_dirs: set[str], tracked_dir_set: set[str]) -> None:
    parent = Path(path_str).parent
    while str(parent) not in ("", "."):
        parent_str = parent.as_posix()
        if parent_str in tracked_dir_set:
            dirty_dirs.add(parent_str)
        parent = parent.parent


def path_depth(path_str: str) -> int:
    return path_str.count("/")


def restore_mtimes(state: dict, files: list[str], dirs: list[str], current_hashes: dict[str, str]) -> None:
    previous_files: dict[str, list] = state.get("files", {})
    previous_dirs: dict[str, int] = state.get("dirs", {})
    built_at_ns = int(state.get("built_at_ns", 0))
    dirty_mtime_ns = max(time.time_ns(), built_at_ns + CLOCK_SKEW_BUFFER_NS)

    tracked_dir_set = set(dirs)
    dirty_dirs: set[str] = set()
    restored_count = 0
    changed_count = 0

    for path in files:
        saved = previous_files.get(path)
        if saved and saved[0] == current_hashes[path]:
            saved_ns = int(saved[1])
            os.utime(path, ns=(saved_ns, saved_ns))
            restored_count += 1
        else:
            os.utime(path, ns=(dirty_mtime_ns, dirty_mtime_ns))
            mark_ancestors(path, dirty_dirs, tracked_dir_set)
            changed_count += 1

    deleted_paths = [path for path in previous_files if path not in current_hashes]
    for path in deleted_paths:
        mark_ancestors(path, dirty_dirs, tracked_dir_set)

    touch_targets = [
        ("src/", "src/lib.rs"),
        ("tests/integration/", "tests/integration/main.rs"),
        ("tests/browser/", "tests/browser/main.rs"),
    ]
    for prefix, entrypoint in touch_targets:
        if any(path.startswith(prefix) for path in deleted_paths) and Path(entrypoint).is_file():
            os.utime(entrypoint, ns=(dirty_mtime_ns, dirty_mtime_ns))
            mark_ancestors(entrypoint, dirty_dirs, tracked_dir_set)

    for dir_path in sorted(dirs, key=path_depth, reverse=True):
        if dir_path not in dirty_dirs and dir_path in previous_dirs:
            saved_dir_ns = int(previous_dirs[dir_path])
            os.utime(dir_path, ns=(saved_dir_ns, saved_dir_ns))

    print(
        f"ci-sync-mtimes: restored {restored_count} unchanged files "
        f"({changed_count} changed, {len(deleted_paths)} deleted)",
        flush=True,
    )


def write_state(
    state_path: Path,
    fingerprint: dict,
    files: list[str],
    dirs: list[str],
    current_hashes: dict[str, str],
) -> None:
    payload = {
        "fingerprint": fingerprint,
        "built_at_ns": time.time_ns(),
        "files": {path: [current_hashes[path], os.stat(path).st_mtime_ns] for path in files},
        "dirs": {dir_path: os.stat(dir_path).st_mtime_ns for dir_path in dirs},
    }
    state_path.parent.mkdir(parents=True, exist_ok=True)
    temporary_path = state_path.with_suffix(".tmp")
    temporary_path.write_text(json.dumps(payload, separators=(",", ":")), encoding="utf-8")
    os.replace(temporary_path, state_path)


def run_build(state_path: Path, command: list[str]) -> None:
    files, dirs = tracked_entries()
    current_hashes = {path: sha256_file(path) for path in files}
    current_fingerprint = build_fingerprint()
    state = load_state(state_path)

    if state and state.get("fingerprint") == current_fingerprint:
        restore_mtimes(state, files, dirs, current_hashes)
    else:
        print("ci-sync-mtimes: cold state, running full build", flush=True)

    subprocess.run(command, check=True)
    write_state(state_path, current_fingerprint, files, dirs, current_hashes)


def main() -> None:
    if len(sys.argv) < 4 or "--" not in sys.argv:
        raise SystemExit("Usage: ci-sync-mtimes.py <state-file> -- <command...>")
    separator = sys.argv.index("--")
    if separator != 2 or separator + 1 >= len(sys.argv):
        raise SystemExit("Usage: ci-sync-mtimes.py <state-file> -- <command...>")
    run_build(Path(sys.argv[1]), sys.argv[separator + 1 :])


if __name__ == "__main__":
    main()
