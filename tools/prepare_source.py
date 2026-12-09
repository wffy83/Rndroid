#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 wffy@hotmail.com
# SPDX-License-Identifier: Apache-2.0
"""Assemble the Rndroid build tree from the official AOSP source and this checkout."""

import argparse
import fcntl
import filecmp
import json
import os
from pathlib import Path, PurePosixPath
import shutil
import stat
import subprocess
import tempfile


SOURCE_ROOT = Path(__file__).resolve().parents[1]
AOSP_MANIFEST = "https://android.googlesource.com/platform/manifest"
AOSP_TAG = "android-14.0.0_r1"
RUST_UPSTREAM = "https://android.googlesource.com/platform/prebuilts/rust-toolchain/linux-x86"
RUST_TAG = "android-17.0.0_r1"
RUST_VERSION = "1.93.1"
ANDROID_TREES = (
    "art", "build", "cts", "device", "external", "frameworks", "hardware",
    "libcore", "libnativehelper", "packages", "prebuilts", "system",
)


def run(directory, *command, output=False):
    return subprocess.run(command, cwd=directory, check=True, capture_output=output).stdout


def source_path(name):
    path = PurePosixPath(name)
    if (len(path.parts) < 2 or path.as_posix() != name or path.parts[0] not in ANDROID_TREES
            or {"..", ".git", ".repo"} & set(path.parts)):
        raise ValueError(f"Invalid Android source path: {name}")
    return path


def destination(workspace, path):
    file = workspace / path
    if not file.parent.resolve().is_relative_to(workspace):
        raise ValueError(f"Android source path escapes the workspace: {path}")
    return file


def declared_sources():
    tracked = run(SOURCE_ROOT, "git", "ls-files", "-z", "--", *ANDROID_TREES, output=True)
    sources = {source_path(os.fsdecode(path)) for path in tracked.split(b"\0") if path}
    deletes = SOURCE_ROOT / "removed-paths.txt"
    removed = {source_path(line) for line in deletes.read_text().splitlines()
               if line and not line.startswith("#")} if deletes.is_file() else set()
    if sources & removed:
        raise ValueError(f"Paths listed both as source and removed: {sorted(sources & removed)}")
    for path in sources:
        file = SOURCE_ROOT / path
        if not (file.is_file() or file.is_symlink()):
            raise ValueError(f"Missing or unsupported tracked source file: {path}")
    return sources, removed


def write_state(metadata, state):
    pending = metadata / "workspace.json.tmp"
    pending.write_text(json.dumps(state, indent=2) + "\n")
    pending.replace(metadata / "workspace.json")


def restore(workspace, paths):
    if not paths:
        return
    projects = set((workspace / ".repo/project.list").read_text().splitlines())
    by_project = {}
    for path in paths:
        for parent in path.parents:
            if parent.as_posix() in projects:
                by_project.setdefault(parent, []).append(path.relative_to(parent).as_posix())
                break
        else:
            destination(workspace, path).unlink(missing_ok=True)
    for project, names in by_project.items():
        root = workspace / project
        tracked = run(root, "git", "ls-files", "-z", "--", *names, output=True)
        tracked = {os.fsdecode(name) for name in tracked.split(b"\0") if name}
        if tracked:
            run(root, "git", "restore", "--source=HEAD", "--worktree", "--", *sorted(tracked))
        for name in set(names) - tracked:
            destination(workspace, project / name).unlink(missing_ok=True)


def sync_aosp(workspace, reference, jobs):
    args = ["repo", "init", "--partial-clone", "--no-use-superproject", "-u", AOSP_MANIFEST, "-b", AOSP_TAG]
    if reference:
        args.extend(["--reference", str(reference)])
    run(workspace, *args)
    run(workspace, "repo", "sync", "-c", "-j", str(jobs))


def install_rust(workspace, metadata):
    output = destination(workspace, PurePosixPath("prebuilts/rust/linux-x86") / RUST_VERSION)
    if output.is_symlink() or (output.exists() and not output.is_dir()):
        raise ValueError(f"Toolchain path is not a regular directory: {output}")
    checkout = metadata / f"rust-{RUST_TAG}"
    if not checkout.is_dir():
        with tempfile.TemporaryDirectory(prefix="rust-fetch-", dir=metadata) as temp:
            staging = Path(temp) / "upstream"
            run(Path(temp), "git", "-c", "http.version=HTTP/1.1", "clone", "--depth=1",
                "--filter=blob:none", "--no-checkout", "--branch", RUST_TAG, RUST_UPSTREAM, str(staging))
            run(staging, "git", "-c", "http.version=HTTP/1.1", "sparse-checkout", "set", "--cone", RUST_VERSION)
            run(staging, "git", "-c", "http.version=HTTP/1.1", "checkout", "--detach", "HEAD")
            version = run(staging, str(staging / RUST_VERSION / "bin/rustc"), "--version", output=True).decode()
            if not version.startswith(f"rustc {RUST_VERSION}-dev"):
                raise ValueError(f"Unexpected Rust toolchain from {RUST_TAG}: {version.strip()}")
            staging.rename(checkout)
    with tempfile.TemporaryDirectory(prefix="rust-install-", dir=metadata) as temp:
        staging = Path(temp) / "toolchain"
        original = Path(temp) / "previous"
        shutil.copytree(checkout / RUST_VERSION, staging, symlinks=True)
        if output.exists():
            output.rename(original)
        try:
            staging.rename(output)
        except OSError:
            if original.is_dir():
                original.rename(output)
            raise


def apply_source(workspace, path):
    src = SOURCE_ROOT / path
    dst = destination(workspace, path)
    dst.parent.mkdir(parents=True, exist_ok=True)
    if src.is_symlink():
        link = os.readlink(src)
        if not (dst.parent / link).resolve().is_relative_to(workspace):
            raise ValueError(f"Source link escapes the workspace: {path}")
        if dst.is_symlink() and os.readlink(dst) == link:
            return
        with tempfile.TemporaryDirectory(prefix=".rndroid-copy-", dir=dst.parent) as temp:
            copied = Path(temp) / "file"
            copied.symlink_to(link)
            copied.replace(dst)
    else:
        if (dst.is_file() and not dst.is_symlink() and filecmp.cmp(src, dst, shallow=False)
                and stat.S_IMODE(src.stat().st_mode) == stat.S_IMODE(dst.stat().st_mode)):
            return
        with tempfile.TemporaryDirectory(prefix=".rndroid-copy-", dir=dst.parent) as temp:
            copied = Path(temp) / "file"
            shutil.copy2(src, copied)
            copied.replace(dst)


def prepare(workspace, reference, jobs):
    if workspace.is_relative_to(SOURCE_ROOT) or SOURCE_ROOT.is_relative_to(workspace):
        raise ValueError("Choose a build workspace separate from the Rndroid Git checkout.")
    sources, removed = declared_sources()
    metadata = workspace / ".rndroid"
    workspace.mkdir(parents=True, exist_ok=True)
    if not metadata.is_dir() and any(workspace.iterdir()):
        raise ValueError("Use an empty directory or a workspace previously prepared by Rndroid.")
    metadata.mkdir(exist_ok=True)
    (metadata / ".find-ignore").touch(exist_ok=True)
    with (metadata / "lock").open("a") as lock:
        fcntl.flock(lock, fcntl.LOCK_EX)
        record = metadata / "workspace.json"
        state = json.loads(record.read_text()) if record.is_file() else {}
        previous = {source_path(name) for name in state.get("paths", [])}
        if state.get("aosp") != AOSP_TAG:
            restore(workspace, previous)
            write_state(metadata, {})
            sync_aosp(workspace, reference, jobs)
            state = {"aosp": AOSP_TAG}
            write_state(metadata, state)
            previous = set()
        compiler = workspace / "prebuilts/rust/linux-x86" / RUST_VERSION / "bin/rustc"
        if state.get("rust") != RUST_TAG or not compiler.is_file():
            install_rust(workspace, metadata)
            state["rust"] = RUST_TAG
            write_state(metadata, state)
        current = sources | removed
        restore(workspace, previous - current)
        state["paths"] = sorted(path.as_posix() for path in previous | current)
        write_state(metadata, state)
        for path in sorted(removed):
            destination(workspace, path).unlink(missing_ok=True)
        for path in sorted(sources):
            apply_source(workspace, path)
        state["paths"] = sorted(path.as_posix() for path in current)
        write_state(metadata, state)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--workspace", required=True, type=Path, help="Separate Android build directory")
    parser.add_argument("--reference", type=Path, help="Optional existing AOSP checkout or mirror for Repo objects")
    parser.add_argument("--jobs", type=int, default=8, help="Parallel Repo sync jobs")
    args = parser.parse_args()
    if args.jobs < 1:
        parser.error("--jobs must be positive")
    workspace = args.workspace.resolve()
    reference = args.reference.resolve() if args.reference else None
    try:
        prepare(workspace, reference, args.jobs)
    except (OSError, ValueError, subprocess.CalledProcessError) as error:
        parser.exit(1, f"prepare_source: {error}\n")
    print(f"Rndroid sources are ready in {workspace}")


if __name__ == "__main__":
    main()
