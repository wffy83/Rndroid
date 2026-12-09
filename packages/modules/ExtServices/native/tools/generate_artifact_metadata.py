#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
# SPDX-License-Identifier: Apache-2.0

"""Generate the original ExtServices Native image artifact identity from one manifest."""

import argparse
import json
from pathlib import Path
import xml.etree.ElementTree as ET


PACKAGE = "android.ext.services"
IMAGE = "/system_ext/lib64/extservices/images/libnative_extservices_image.so"
RUNTIME = "/system/lib64/libnative_app_process_image.so"
APEX_ROOT = "/apex/com.android.extservices"
INSTALL_APK_NAME = "ExtServices"
ANDROID = "{http://schemas.android.com/apk/res/android}"


def read_identity(path: Path) -> tuple[str, bytes]:
    value = json.loads(path.read_text(encoding="utf-8"))
    if (value.get("schema_version"), value.get("package_name"),
            value.get("install_path")) != (1, PACKAGE, IMAGE):
        raise ValueError("ExtServices identity does not match the installed image tuple")
    isa = value.get("selected_isa")
    if isa not in ("x86_64", "arm64"):
        raise ValueError("unsupported ExtServices instruction set")
    image_id = bytes.fromhex(value["image_id_hex"])
    if len(image_id) != 32 or not any(image_id):
        raise ValueError("ExtServices image ID must be 32 nonzero-capable bytes")
    return isa, image_id


def read_manifest(path: Path) -> int:
    root = ET.parse(path).getroot()
    if root.tag != "manifest" or root.attrib.get("package") != PACKAGE:
        raise ValueError("ExtServices source manifest package differs from image identity")
    version = root.attrib.get(ANDROID + "versionCode")
    if version is None or not version.isdecimal():
        raise ValueError("ExtServices manifest needs a decimal versionCode")
    application = root.find("application")
    if application is None or application.attrib.get(ANDROID + "name") != ".ExtServicesApplication":
        raise ValueError("ExtServices Application component changed")
    service = application.find("service[@" + ANDROID + "name='.storage.CacheQuotaServiceImpl']")
    if service is None or service.attrib.get(ANDROID + "permission") != (
            "android.permission.BIND_CACHE_QUOTA_SERVICE"):
        raise ValueError("ExtServices CacheQuotaService component changed")
    return int(version)


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--identity", required=True, type=Path)
    parser.add_argument("--manifest", required=True, type=Path)
    parser.add_argument("--out", required=True, type=Path)
    args = parser.parse_args()
    isa, image_id = read_identity(args.identity)
    version = read_manifest(args.manifest)
    image_bytes = ", ".join(f"0x{value:02x}" for value in image_id)
    args.out.write_text(f'''// Generated ExtServices NativeApplicationArtifact identity. DO NOT EDIT.
pub const PACKAGE_NAME: &str = "{PACKAGE}";
pub const MANIFEST_VERSION_CODE: i64 = {version};
pub const LAUNCHER_RUNTIME_PATH: &str = "{RUNTIME}";
pub const CANONICAL_IMAGE_PATH: &str = "{IMAGE}";
pub const SELECTED_ISA: &str = "{isa}";
pub const IMAGE_ID: [u8; 32] = [{image_bytes}];

/// Invalid Soong APK-in-APEX directory suffix from the selected product BuildId.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BuildIdError {{
    /// The product BuildId was empty.
    Empty,
    /// The product BuildId cannot be one canonical path component.
    InvalidCharacter,
}}

/// Returns the original PackageSetting.codePath directory, not the APK leaf.
/// Soong installs `ExtServices.apk` below `ExtServices@<BuildId>` in this APEX.
pub fn package_code_path_for_build_id(build_id: &str) -> Result<String, BuildIdError> {{
    if build_id.is_empty() {{ return Err(BuildIdError::Empty); }}
    if !build_id.bytes().all(|byte| byte.is_ascii_alphanumeric()
        || matches!(byte, b'_' | b'.' | b'-')) {{
        return Err(BuildIdError::InvalidCharacter);
    }}
    Ok(format!("{APEX_ROOT}/priv-app/{INSTALL_APK_NAME}@{{build_id}}"))
}}
''', encoding="utf-8")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
