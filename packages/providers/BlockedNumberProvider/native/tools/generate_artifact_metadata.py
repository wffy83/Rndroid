#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
# SPDX-License-Identifier: Apache-2.0

"""Associate the BlockedNumberProvider Native image with its actual built APK manifest."""

import argparse
import json
from pathlib import Path
import re
import subprocess

ATTRIBUTE = re.compile(r"(?:^|:)([A-Za-z0-9_]+)(?:\(0x[0-9a-fA-F]+\))?=(.*)$")
EXPECTED = {
    "package_name": "com.android.providers.blockednumber",
    "install_path": "/system/lib64/libnative_blocked_number_provider_image.so",
    "package_code_path": "/system/priv-app/BlockedNumberProvider",
    "apk_install_path": "/system/priv-app/BlockedNumberProvider/BlockedNumberProvider.apk",
    "launcher_runtime_path": "/system/lib64/libnative_app_process_image.so",
}


def manifest(aapt2, apk):
    output = subprocess.run(
        [str(aapt2), "dump", "xmltree", str(apk), "--file", "AndroidManifest.xml"],
        check=True, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True,
    ).stdout
    stack, nodes = [], []
    for line in output.splitlines():
        stripped = line.lstrip(" ")
        indent = len(line) - len(stripped)
        if stripped.startswith("E: "):
            while stack and stack[-1][0] >= indent:
                stack.pop()
            attrs = {}
            stack.append((indent, attrs))
            nodes.append((stripped[3:].split()[0], attrs))
        elif stripped.startswith("A: ") and stack:
            match = ATTRIBUTE.search(stripped[3:])
            if match:
                raw = match.group(2).strip()
                value = raw[1:raw.index('"', 1)] if raw.startswith('"') else raw.split()[0]
                stack[-1][1][match.group(1)] = value
    roots = [attrs for tag, attrs in nodes if tag == "manifest"]
    applications = [attrs for tag, attrs in nodes if tag == "application"]
    if len(roots) != 1 or len(applications) != 1:
        raise ValueError("BlockedNumberProvider APK must have exactly one manifest and application")
    root, application = roots[0], applications[0]
    if root.get("package") != EXPECTED["package_name"]:
        raise ValueError("built APK package differs from BlockedNumberProvider Native image")
    def expanded(name):
        if name.startswith("."):
            return EXPECTED["package_name"] + name
        return EXPECTED["package_name"] + "." + name if "." not in name else name
    if application.get("name", "android.app.Application") != "android.app.Application":
        raise ValueError("BlockedNumberProvider requires its original default Application")
    if root.get("sharedUserId") != "android.uid.shared":
        raise ValueError("BlockedNumberProvider must retain its original shared UID")
    if application.get("defaultToDeviceProtectedStorage") != "true" or application.get("directBootAware") != "true":
        raise ValueError("BlockedNumberProvider must retain its original direct-boot storage")
    if application.get("process") != "android.process.acore":
        raise ValueError("BlockedNumberProvider process differs from the actual manifest")
    providers = [attrs for tag, attrs in nodes if tag == "provider"
                 and expanded(attrs.get("name", "")) == EXPECTED["package_name"] + ".BlockedNumberProvider"]
    if len(providers) != 1 or providers[0].get("authorities") != "com.android.blockednumber" \
            or providers[0].get("exported") != "true":
        raise ValueError("built APK has no unique original exported com.android.blockednumber provider")
    low = int(root["versionCode"], 0)
    major = int(root.get("versionCodeMajor", "0"), 0)
    if not 0 <= low <= 0xffffffff or not 0 <= major <= 0x7fffffff:
        raise ValueError("BlockedNumberProvider long version code is out of range")
    return (major << 32) | low


def main():
    parser = argparse.ArgumentParser()
    for name in ("identity", "apk", "aapt2", "out"):
        parser.add_argument("--" + name, required=True, type=Path)
    args = parser.parse_args()
    identity = json.loads(args.identity.read_text(encoding="utf-8"))
    if identity.get("selected_isa") not in ("x86_64", "arm64"):
        raise ValueError("unsupported Native image instruction set")
    if identity.get("schema_version") != 1 or any(identity.get(k) != v for k, v in EXPECTED.items()):
        raise ValueError("BlockedNumberProvider image association differs from its product install graph")
    image_id = bytes.fromhex(identity["image_id_hex"])
    if len(image_id) != 32 or not any(image_id):
        raise ValueError("BlockedNumberProvider image identity must contain 32 nonzero-identity bytes")
    version = manifest(args.aapt2, args.apk)
    fields = {
        "PACKAGE_NAME": "package_name", "PACKAGE_CODE_PATH": "package_code_path",
        "APK_INSTALL_PATH": "apk_install_path", "LAUNCHER_RUNTIME_PATH": "launcher_runtime_path",
        "CANONICAL_IMAGE_PATH": "install_path", "SELECTED_ISA": "selected_isa",
    }
    source = "// Generated BlockedNumberProvider artifact association, not runtime acceptance.\n"
    for name, key in fields.items():
        source += f"pub const {name}: &str = {json.dumps(identity[key])};\n"
    source += f"pub const MANIFEST_VERSION_CODE: i64 = {version};\n"
    source += "pub const IMAGE_ID: [u8; 32] = [" + ", ".join(f"0x{b:02x}" for b in image_id) + "];\n"
    args.out.write_text(source, encoding="utf-8")


if __name__ == "__main__":
    main()

