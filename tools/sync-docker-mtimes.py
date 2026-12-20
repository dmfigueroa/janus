#!/usr/bin/env python3
"""Skip unchanged Cargo builds and preserve source mtimes across Docker COPYs."""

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
TRACKED_ENV_PREFIXES = (
    "CARGO_INCREMENTAL",
    "CARGO_PROFILE",
    "CARGO_BUILD_",
    "RUSTFLAGS",
    "CARGO_ENCODED_RUSTFLAGS",
)


def tracked_paths() -> list[str]:
    files: list[str] = [path for path in ROOT_FILES if Path(path).is_file()]
    for root in SOURCE_DIRS:
        root_path = Path(root)
        if not root_path.is_dir():
            continue
        for current, subdirectories, filenames in os.walk(root_path):
            subdirectories.sort()
            for name in sorted(filenames):
                files.append((Path(current) / name).as_posix())
    return files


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
        return json.loads(state_path.read_text(encoding="utf-8"))
    except (OSError, json.JSONDecodeError):
        return None


def touch_now(paths: list[str]) -> None:
    for path in paths:
        if os.path.exists(path):
            os.utime(path, None)


def write_state(state_path: Path, fingerprint: dict, hashes: dict[str, str]) -> None:
    payload = {
        "fingerprint": fingerprint,
        "files": {path: [digest, os.stat(path).st_mtime_ns] for path, digest in hashes.items()},
    }
    state_path.parent.mkdir(parents=True, exist_ok=True)
    temporary_path = state_path.with_suffix(".tmp")
    temporary_path.write_text(json.dumps(payload, separators=(",", ":")), encoding="utf-8")
    os.replace(temporary_path, state_path)


def verify_binary(binary_path: Path) -> None:
    if not binary_path.is_file() or binary_path.stat().st_size <= MIN_BINARY_BYTES:
        raise SystemExit(f"Expected built binary larger than {MIN_BINARY_BYTES} bytes at {binary_path}")


def run_build(state_path: Path, binary_path: Path, command: list[str]) -> None:
    files = tracked_paths()
    current_hashes = {path: sha256_file(path) for path in files}
    current_fingerprint = build_fingerprint()
    state = load_state(state_path)
    binary_ready = binary_path.is_file() and binary_path.stat().st_size > MIN_BINARY_BYTES

    if not state or not binary_ready or state.get("fingerprint") != current_fingerprint:
        cold_files = [path for path in files if path in COLD_TOUCH_ROOTS or "/" in path]
        touch_now(cold_files)
        subprocess.run(command, check=True)
        verify_binary(binary_path)
        write_state(state_path, current_fingerprint, current_hashes)
        return

    previous_files: dict[str, list] = state.get("files", {})
    deleted = any(path not in current_hashes for path in previous_files)
    changed = deleted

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

    if not changed:
        print(f"sync-docker-mtimes: sources unchanged, reusing {binary_path}", flush=True)
        return

    added = any(path not in previous_files for path in current_hashes)
    if deleted or added:
        touch_now(list(SOURCE_DIRS))
    if deleted:
        touch_now(["src/lib.rs"])

    subprocess.run(command, check=True)
    verify_binary(binary_path)
    write_state(state_path, current_fingerprint, current_hashes)


def main() -> None:
    if len(sys.argv) < 5 or sys.argv[1] != "build" or "--" not in sys.argv:
        raise SystemExit("Usage: sync-docker-mtimes.py build <state> <binary> -- <command...>")
    separator = sys.argv.index("--")
    run_build(Path(sys.argv[2]), Path(sys.argv[3]), sys.argv[separator + 1 :])


if __name__ == "__main__":
    main()
