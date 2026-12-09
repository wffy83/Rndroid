#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
# SPDX-License-Identifier: Apache-2.0

"""Generate the stateless SettingsProvider image tuple consumed by product Integration."""

import argparse
import json
from pathlib import Path
import re
import subprocess
import sys

try:
    from tools.generate_image_descriptor import read_identity
except ImportError:
    from generate_image_descriptor import read_identity


EXPECTED_PACKAGE_CODE_PATH = "/system/priv-app/SettingsProvider"
EXPECTED_APK_INSTALL_PATH = "/system/priv-app/SettingsProvider/SettingsProvider.apk"
# SettingsProvider stays in the original system process/ActivityThread.systemMain host.
EXPECTED_LAUNCHER_RUNTIME_PATH = "/system/lib64/libnative_system_server_image.so"
EXPECTED_PROCESS = "system"
EXPECTED_PROVIDER_CLASS = "com.android.providers.settings.SettingsProvider"
EXPECTED_AUTHORITY = "settings"
EXPECTED_SHARED_USER = "android.uid.system"
ATTRIBUTE = re.compile(r"(?:^|:)([A-Za-z0-9_]+)(?:\(0x[0-9a-fA-F]+\))?=(.*)$")


def fail(message: str) -> None:
    raise ValueError(f"native SettingsProvider artifact metadata: {message}")


def canonical_absolute(value: str) -> bool:
    path = Path(value)
    return path.is_absolute() and all(part not in ("", ".", "..") for part in path.parts[1:])


def read_association(path: Path) -> tuple[str, str, str]:
    try:
        document = json.loads(path.read_text(encoding="utf-8"))
    except OSError as error:
        fail(f"cannot read {path}: {error}")
    except json.JSONDecodeError as error:
        fail(f"cannot parse {path}: {error}")
    package_code_path = document.get("package_code_path")
    apk_install_path = document.get("apk_install_path")
    launcher_runtime_path = document.get("launcher_runtime_path")
    if not all(
        isinstance(value, str)
        for value in (package_code_path, apk_install_path, launcher_runtime_path)
    ):
        fail("package_code_path, apk_install_path, and launcher_runtime_path must be strings")
    if (
        package_code_path != EXPECTED_PACKAGE_CODE_PATH
        or apk_install_path != EXPECTED_APK_INSTALL_PATH
        or launcher_runtime_path != EXPECTED_LAUNCHER_RUNTIME_PATH
    ):
        fail("build association does not match SettingsProvider's frozen Soong install graph")
    if not all(
        canonical_absolute(value)
        and value.isascii()
        and "\x00" not in value
        for value in (package_code_path, apk_install_path, launcher_runtime_path)
    ):
        fail("build-association paths must be canonical non-NUL ASCII absolute paths")
    if Path(apk_install_path).parent.as_posix() != package_code_path:
        fail("APK install path is not inside PackageSetting.codePath")
    return package_code_path, apk_install_path, launcher_runtime_path


def decode_value(raw: str) -> str:
    raw = raw.strip()
    if raw.startswith('"'):
        end = raw.find('"', 1)
        if end < 0:
            fail(f"malformed quoted aapt2 value {raw!r}")
        return raw[1:end]
    return raw.split()[0]


def rust_string_literal(value: str) -> str:
    return json.dumps(value)


def read_built_manifest(aapt2: Path, apk: Path) -> tuple[str, int]:
    try:
        result = subprocess.run(
            [str(aapt2), "dump", "xmltree", str(apk), "--file", "AndroidManifest.xml"],
            check=True,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            text=True,
        )
    except OSError as error:
        fail(f"cannot execute aapt2: {error}")
    except subprocess.CalledProcessError as error:
        fail(f"aapt2 rejected built APK: {error.stderr.strip()}")

    stack: list[tuple[int, str, dict[str, str]]] = []
    nodes: list[tuple[str, dict[str, str]]] = []
    for line in result.stdout.splitlines():
        stripped = line.lstrip(" ")
        indent = len(line) - len(stripped)
        if stripped.startswith("E: "):
            tag = stripped[3:].split()[0]
            while stack and stack[-1][0] >= indent:
                stack.pop()
            attributes: dict[str, str] = {}
            stack.append((indent, tag, attributes))
            nodes.append((tag, attributes))
        elif stripped.startswith("A: ") and stack:
            match = ATTRIBUTE.search(stripped[3:])
            if match:
                stack[-1][2][match.group(1)] = decode_value(match.group(2))

    manifests = [attributes for tag, attributes in nodes if tag == "manifest"]
    applications = [attributes for tag, attributes in nodes if tag == "application"]
    providers = [attributes for tag, attributes in nodes if tag == "provider"]
    if len(manifests) != 1 or len(applications) != 1:
        fail("built APK must contain exactly one manifest and application")
    manifest = manifests[0]
    application = applications[0]
    matching_providers = [
        provider
        for provider in providers
        if provider.get("name") == EXPECTED_PROVIDER_CLASS
        and provider.get("authorities") == EXPECTED_AUTHORITY
    ]
    if (
        manifest.get("package") != "com.android.providers.settings"
        or manifest.get("sharedUserId") != EXPECTED_SHARED_USER
        or application.get("process") != EXPECTED_PROCESS
        or len(matching_providers) != 1
    ):
        fail("built APK manifest does not match the SettingsProvider package/process/provider tuple")
    provider = matching_providers[0]
    if (
        provider.get("exported") != "true"
        or provider.get("multiprocess") != "false"
        or provider.get("singleUser") != "true"
    ):
        fail("built SettingsProvider manifest changed its exported/multiprocess/singleUser facts")
    version_code = manifest.get("versionCode")
    version_code_major = manifest.get("versionCodeMajor", "0")
    try:
        low = int(version_code, 0) if version_code is not None else -1
        major = int(version_code_major, 0)
    except ValueError:
        fail("built APK manifest version code is not an integer")
    if not 0 <= low <= 0xFFFFFFFF or not 0 <= major <= 0x7FFFFFFF:
        fail("built APK manifest version code is outside Android's signed long-version range")
    return manifest["package"], (major << 32) | low


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--identity", required=True, type=Path)
    parser.add_argument("--apk", required=True, type=Path)
    parser.add_argument("--aapt2", required=True, type=Path)
    parser.add_argument("--out", required=True, type=Path)
    arguments = parser.parse_args()
    try:
        package, isa, image_id, install_path = read_identity(arguments.identity)
        package_code_path, apk_install_path, launcher_runtime_path = read_association(
            arguments.identity
        )
        manifest_package, manifest_version_code = read_built_manifest(
            arguments.aapt2, arguments.apk
        )
        if manifest_package != package:
            fail("built APK manifest package differs from image identity")
        # The same app module's compiled resource package supplies the manifest before
        # dex/signing. Its intermediate filename is not the installed APK filename.
        # read_association above still validates the exact installed package paths.
        image_rows = ",\n    ".join(
            ", ".join(f"0x{byte:02x}" for byte in image_id[offset:offset + 16])
            for offset in range(0, len(image_id), 16)
        )
        source = f'''// Generated SettingsProvider native-image artifact metadata. DO NOT EDIT.
/// Manifest package whose independently loadable Native image carries this artifact tuple.
pub const PACKAGE_NAME: &str = {rust_string_literal(package)};
/// Exact PackageSetting code path from SettingsProvider's system/priv-app install association.
pub const PACKAGE_CODE_PATH: &str = {rust_string_literal(package_code_path)};
/// Exact installed APK path whose parent is PackageSetting.codePath.
pub const APK_INSTALL_PATH: &str = {rust_string_literal(apk_install_path)};
/// Long version code read from the built APK's binary AndroidManifest.xml.
pub const MANIFEST_VERSION_CODE: i64 = {manifest_version_code};
/// Existing system-process executable hosting this provider; it is independent from the image DSO.
pub const LAUNCHER_RUNTIME_PATH: &str = {rust_string_literal(launcher_runtime_path)};
/// Manifest process hosting SettingsProvider inside the API-34 system process.
pub const PROCESS_NAME: &str = "system";
/// Fully expanded manifest class name of the Settings ContentProvider component.
pub const PROVIDER_CLASS_NAME: &str = "com.android.providers.settings.SettingsProvider";
/// Single manifest authority published by the Settings ContentProvider.
pub const AUTHORITY: &str = "settings";
/// Instruction set selected for this frozen image artifact.
pub const SELECTED_ISA: &str = {rust_string_literal(isa)};
/// Canonical read-only-system path at which product Integration installs the image DSO.
pub const INSTALL_PATH: &str =
    {rust_string_literal(install_path)};
/// Canonical image path passed to Package's NativeApplicationArtifact contract.
pub const CANONICAL_IMAGE_PATH: &str = INSTALL_PATH;
/// Build-provided nonzero identity compared byte-for-byte with the image descriptor.
pub const IMAGE_ID: [u8; 32] = [
    {image_rows},
];
'''
        arguments.out.write_text(source, encoding="utf-8")
    except (OSError, ValueError) as error:
        print(f"native SettingsProvider artifact metadata: {error}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
