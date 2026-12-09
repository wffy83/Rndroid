#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
# SPDX-License-Identifier: Apache-2.0

"""Associate the real LatinIME APK with its build-produced Native image tuple."""
import argparse
import json
from pathlib import Path
import re
import subprocess

EXPECTED = {
    "package_name": "com.android.inputmethod.latin",
    "install_path": "/product/lib64/latinime/images/libnative_latinime_image.so",
    "package_code_path": "/product/app/LatinIME",
    "apk_install_path": "/product/app/LatinIME/LatinIME.apk",
    "launcher_runtime_path": "/system/lib64/libnative_app_process_image.so",
}
ATTRIBUTE = re.compile(r"(?:^|:)([A-Za-z0-9_]+)(?:\(0x[0-9a-fA-F]+\))?=(.*)$")


def manifest_version(aapt2, apk):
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
            attributes = {}
            tag = stripped[3:].split()[0]
            stack.append((indent, attributes, tag))
            nodes.append((tag, attributes))
        elif stripped.startswith("A: ") and stack:
            match = ATTRIBUTE.search(stripped[3:])
            if match:
                raw = match.group(2).strip()
                value = raw[1:raw.index('"', 1)] if raw.startswith('"') else raw.split()[0]
                stack[-1][1][match.group(1)] = value
                if stack[-1][2] == "action" and match.group(1) == "name":
                    for _, parent, tag in reversed(stack[:-1]):
                        if tag == "receiver":
                            parent.setdefault("_actions", []).append(value)
                            break
    roots = [attrs for tag, attrs in nodes if tag == "manifest"]
    applications = [attrs for tag, attrs in nodes if tag == "application"]
    if len(roots) != 1 or len(applications) != 1:
        raise ValueError("LatinIME APK must have exactly one manifest/application")
    package = EXPECTED["package_name"]
    if roots[0].get("package") != package:
        raise ValueError("built APK differs from the LatinIME image package")
    # This APK has the real framework default Application. No APP substitute
    # Application is introduced just to root a Service component.
    if applications[0].get("name", "android.app.Application") != "android.app.Application":
        raise ValueError("LatinIME Application changed from its framework default")
    if applications[0].get("appComponentFactory") != "androidx.core.app.CoreComponentFactory":
        raise ValueError("LatinIME merged APK changed its original component factory")
    def expanded(name):
        if name.startswith("."):
            return package + name
        return name if "." in name else package + "." + name
    receivers = [attrs for tag, attrs in nodes if tag == "receiver" and expanded(
        attrs.get("name", "")) == package + ".SystemBroadcastReceiver"]
    if len(receivers) != 1 or receivers[0].get("exported") != "true":
        raise ValueError("built APK lacks the original exported SystemBroadcastReceiver")
    if set(receivers[0].get("_actions", [])) != {
            "android.intent.action.MY_PACKAGE_REPLACED", "android.intent.action.BOOT_COMPLETED",
            "android.intent.action.USER_INITIALIZE", "android.intent.action.LOCALE_CHANGED"}:
        raise ValueError("SystemBroadcastReceiver original action declaration changed")
    services = [attrs for tag, attrs in nodes if tag == "service"
                and expanded(attrs.get("name", "")) == package + ".LatinIME"]
    if len(services) != 1 or services[0].get("exported") != "true" or (
            services[0].get("permission") != "android.permission.BIND_INPUT_METHOD"):
        raise ValueError("built APK lacks the original LatinIME Service declaration")
    providers = [attrs for tag, attrs in nodes if tag == "provider" and expanded(
        attrs.get("name", "")) == "com.android.inputmethod.dictionarypack.DictionaryProvider"]
    if len(providers) != 1 or providers[0].get("exported") != "false" or (
            providers[0].get("multiprocess") != "false") or (
            providers[0].get("grantUriPermissions") != "true"):
        raise ValueError("built APK lacks the original DictionaryProvider declaration")
    resources = subprocess.run(
        [str(aapt2), "dump", "resources", str(apk)], check=True,
        stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True,
    ).stdout
    authority = re.search(
        r'resource (0x[0-9a-fA-F]+) string/authority\n\s+\(\) "([^"\n]*)"', resources,
    )
    if authority is None or authority.group(2) != "com.android.inputmethod.dictionarypack.aosp" or (
            providers[0].get("authorities") != "@" + authority.group(1)):
        raise ValueError("DictionaryProvider authority differs from its same-APK resource")
    low = int(roots[0]["versionCode"], 0)
    major = int(roots[0].get("versionCodeMajor", "0"), 0)
    if not 0 <= low <= 0xffffffff or not 0 <= major <= 0x7fffffff:
        raise ValueError("LatinIME long version code out of range")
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
        raise ValueError("LatinIME image tuple differs from its actual install graph")
    image_id = bytes.fromhex(identity["image_id_hex"])
    if len(image_id) != 32 or not any(image_id):
        raise ValueError("LatinIME image must have a nonzero 32-byte build identity")
    version = manifest_version(args.aapt2, args.apk)
    fields = {
        "PACKAGE_NAME": "package_name", "PACKAGE_CODE_PATH": "package_code_path",
        "APK_INSTALL_PATH": "apk_install_path", "LAUNCHER_RUNTIME_PATH": "launcher_runtime_path",
        "CANONICAL_IMAGE_PATH": "install_path", "SELECTED_ISA": "selected_isa",
    }
    source = "// Generated actual LatinIME artifact association, not runtime acceptance.\n"
    descriptions = {
        "PACKAGE_NAME": "Package declared by the same built LatinIME APK.",
        "PACKAGE_CODE_PATH": "Installed package code directory for that APK.",
        "APK_INSTALL_PATH": "Installed path of the same manifest-bearing APK.",
        "LAUNCHER_RUNTIME_PATH": "Existing Native application-process image used to load the APP.",
        "CANONICAL_IMAGE_PATH": "Canonical installed path of the build-associated Native APP image.",
        "SELECTED_ISA": "Instruction set selected by this actual APP image tuple.",
    }
    for name, key in fields.items():
        source += f"/// {descriptions[name]}\n"
        source += f"pub const {name}: &str = {json.dumps(identity[key])};\n"
    source += "/// Long version code read from the same built APK manifest.\n"
    source += f"pub const MANIFEST_VERSION_CODE: i64 = {version};\n"
    source += "/// Build-produced identity of the associated Native APP image, not runtime readiness.\n"
    source += "pub const IMAGE_ID: [u8; 32] = [" + ", ".join(f"0x{b:02x}" for b in image_id) + "];\n"
    args.out.write_text(source, encoding="utf-8")


if __name__ == "__main__":
    main()
