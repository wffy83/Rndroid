#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
# SPDX-License-Identifier: Apache-2.0

"""Generate Telecom's exact Package NativeApplicationArtifact tuple."""

import argparse
import json
import re
import subprocess
from pathlib import Path

ANDROID_NAMESPACE = "http://schemas.android.com/apk/res/android"
ATTRIBUTE = re.compile(r"(?:^|:)([A-Za-z0-9_]+)(?:\(0x[0-9A-Fa-f]+\))?=(.*)$")
PACKAGE = "com.android.server.telecom"
IMAGE = "/system/lib64/telecom/images/libnative_telecom_image.so"
RUNTIME = "/system/lib64/libnative_app_process_image.so"
CODE_PATH = "/system/priv-app/Telecom"
APK_PATH = "/system/priv-app/Telecom/Telecom.apk"


def decode(value: str) -> str:
    value = value.strip()
    if value.startswith('"'):
        end = value.find('"', 1)
        if end > 0:
            return value[1:end]
    return value.split()[0]


def built_manifest(aapt2: Path, apk: Path):
    result = subprocess.run(
        [str(aapt2), "dump", "xmltree", str(apk), "--file", "AndroidManifest.xml"],
        check=True, text=True, stdout=subprocess.PIPE, stderr=subprocess.PIPE,
    )
    stack = []
    nodes = []
    for line in result.stdout.splitlines():
        stripped = line.lstrip(" ")
        indent = len(line) - len(stripped)
        if stripped.startswith("E: "):
            tag = stripped[3:].split()[0]
            while stack and stack[-1][0] >= indent:
                stack.pop()
            attrs = {}
            stack.append((indent, tag, attrs))
            nodes.append((tag, attrs))
        elif stripped.startswith("A: ") and stack:
            match = ATTRIBUTE.search(stripped[3:])
            if match:
                stack[-1][2][match.group(1)] = decode(match.group(2))
    manifests = [attrs for tag, attrs in nodes if tag == "manifest"]
    if len(manifests) != 1:
        raise ValueError("built Telecom APK must contain one manifest")
    manifest = manifests[0]
    if manifest.get("package") != PACKAGE:
        raise ValueError("built Telecom APK package does not match Native image identity")
    version = manifest.get("versionCode")
    if not version or not version.isdecimal():
        raise ValueError("built Telecom APK has no decimal versionCode")
    return int(version)


def identity(path: Path):
    document = json.loads(path.read_text(encoding="utf-8"))
    if document.get("schema_version") != 1 or document.get("package_name") != PACKAGE:
        raise ValueError("invalid Telecom image identity")
    isa = document.get("selected_isa")
    if isa not in ("x86_64", "arm64") or document.get("install_path") != IMAGE:
        raise ValueError("Telecom image identity does not match the frozen install graph")
    image_id = bytes.fromhex(document.get("image_id_hex", ""))
    if len(image_id) != 32 or not any(image_id):
        raise ValueError("Telecom image identity must contain a nonzero 32-byte ID")
    return isa, image_id


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--identity", required=True, type=Path)
    parser.add_argument("--apk", required=True, type=Path)
    parser.add_argument("--aapt2", required=True, type=Path)
    parser.add_argument("--out", required=True, type=Path)
    args = parser.parse_args()
    isa, image_id = identity(args.identity)
    version = built_manifest(args.aapt2, args.apk)
    bytes_text = ", ".join(f"0x{byte:02x}" for byte in image_id)
    args.out.write_text(f'''// Generated Telecom NativeApplicationArtifact metadata. DO NOT EDIT.
pub const PACKAGE_NAME: &str = "{PACKAGE}";
pub const PACKAGE_CODE_PATH: &str = "{CODE_PATH}";
pub const MANIFEST_VERSION_CODE: i64 = {version};
pub const LAUNCHER_RUNTIME_PATH: &str = "{RUNTIME}";
pub const CANONICAL_IMAGE_PATH: &str = "{IMAGE}";
pub const SELECTED_ISA: &str = "{isa}";
pub const IMAGE_ID: [u8; 32] = [{bytes_text}];
''', encoding="utf-8")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
