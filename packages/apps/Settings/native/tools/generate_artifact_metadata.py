#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
# SPDX-License-Identifier: Apache-2.0

"""Associate the selected original Settings or Launcher image with its built APK."""

import argparse
import json
from pathlib import Path
import re
import subprocess

ATTRIBUTE = re.compile(r"(?:^|:)([A-Za-z0-9_]+)(?:\(0x[0-9a-fA-F]+\))?=(.*)$")
EXPECTED = {
    "package_name": "com.android.settings",
    "install_path": "/system_ext/lib64/settings/images/libnative_settings_image.so",
    "package_code_path": "/system_ext/priv-app/Settings",
    "apk_install_path": "/system_ext/priv-app/Settings/Settings.apk",
    "launcher_runtime_path": "/system/lib64/libnative_app_process_image.so",
}
LAUNCHER_EXPECTED = {
    "package_name": "com.android.launcher3",
    "install_path": "/system_ext/lib64/launcher3/images/libnative_launcher3_image.so",
    "package_code_path": "/system_ext/priv-app/Launcher3QuickStep",
    "apk_install_path": "/system_ext/priv-app/Launcher3QuickStep/Launcher3QuickStep.apk",
    "launcher_runtime_path": "/system/lib64/libnative_app_process_image.so",
}


def manifest(aapt2, apk, profile="settings"):
    expected = EXPECTED if profile == "settings" else LAUNCHER_EXPECTED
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
        raise ValueError("APK must have exactly one manifest and application")
    root, application = roots[0], applications[0]
    if root.get("package") != expected["package_name"]:
        raise ValueError("built APK package differs from its selected Native image")
    def expanded(name):
        return expected["package_name"] + name if name.startswith(".") else name
    if profile == "settings":
        if expanded(application.get("name", "")) != "com.android.settings.SettingsApplication":
            raise ValueError("Settings Application differs from the admitted Native consumer")
        home_name = "com.android.settings.FallbackHome"
    else:
        if application.get("name", "android.app.Application") != "android.app.Application":
            raise ValueError("Launcher must retain its original default Application")
        if application.get("appComponentFactory") != "androidx.core.app.CoreComponentFactory":
            raise ValueError("Launcher CoreComponentFactory differs from its actual image")
        home_name = "com.android.launcher3.uioverrides.QuickstepLauncher"
    homes = [attrs for tag, attrs in nodes if tag == "activity"
             and expanded(attrs.get("name", "")) == home_name]
    if len(homes) != 1 or homes[0].get("exported") != "true":
        raise ValueError("built APK has no unique exported selected Home Activity")
    low = int(root["versionCode"], 0)
    major = int(root.get("versionCodeMajor", "0"), 0)
    if not 0 <= low <= 0xffffffff or not 0 <= major <= 0x7fffffff:
        raise ValueError("APK long version code is out of range")
    return (major << 32) | low


def main():
    parser = argparse.ArgumentParser()
    for name in ("identity", "apk", "aapt2", "out"):
        parser.add_argument("--" + name, required=True, type=Path)
    parser.add_argument("--profile", choices=("settings", "launcher3"), default="settings")
    args = parser.parse_args()
    expected = EXPECTED if args.profile == "settings" else LAUNCHER_EXPECTED
    identity = json.loads(args.identity.read_text(encoding="utf-8"))
    if identity.get("selected_isa") not in ("x86_64", "arm64"):
        raise ValueError("unsupported Native image instruction set")
    if identity.get("schema_version") != 1 or any(identity.get(k) != v for k, v in expected.items()):
        raise ValueError("Native image association differs from its selected product install graph")
    image_id = bytes.fromhex(identity["image_id_hex"])
    if len(image_id) != 32 or not any(image_id):
        raise ValueError("Native image identity must contain 32 nonzero-identity bytes")
    version = manifest(args.aapt2, args.apk, args.profile)
    fields = {
        "PACKAGE_NAME": "package_name", "PACKAGE_CODE_PATH": "package_code_path",
        "APK_INSTALL_PATH": "apk_install_path", "LAUNCHER_RUNTIME_PATH": "launcher_runtime_path",
        "CANONICAL_IMAGE_PATH": "install_path", "SELECTED_ISA": "selected_isa",
    }
    source = "// Generated original APK artifact association, not runtime acceptance.\n"
    for name, key in fields.items():
        source += f"pub const {name}: &str = {json.dumps(identity[key])};\n"
    source += f"pub const MANIFEST_VERSION_CODE: i64 = {version};\n"
    source += "pub const IMAGE_ID: [u8; 32] = [" + ", ".join(f"0x{b:02x}" for b in image_id) + "];\n"
    args.out.write_text(source, encoding="utf-8")


if __name__ == "__main__":
    main()
