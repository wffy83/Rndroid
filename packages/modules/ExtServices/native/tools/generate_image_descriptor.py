#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
# SPDX-License-Identifier: Apache-2.0

"""Generate the ExtServices application image descriptor from its artifact identity."""

import argparse
import json
from pathlib import Path


PACKAGE = "android.ext.services"
IMAGE = "/system_ext/lib64/extservices/images/libnative_extservices_image.so"


def read_identity(path: Path):
    value = json.loads(path.read_text(encoding="utf-8"))
    if (value.get("schema_version"), value.get("package_name"),
            value.get("install_path")) != (1, PACKAGE, IMAGE):
        raise ValueError("ExtServices descriptor and installed image tuple differ")
    isa = value.get("selected_isa")
    if isa not in ("x86_64", "arm64"):
        raise ValueError("unsupported ExtServices instruction set")
    image_id = bytes.fromhex(value["image_id_hex"])
    if len(image_id) != 32 or not any(image_id):
        raise ValueError("ExtServices image ID must have 32 bytes and not be all zero")
    return image_id


def bytes_literal(data: bytes) -> str:
    return ", ".join(f"0x{value:02x}" for value in data)


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--identity", required=True, type=Path)
    parser.add_argument("--out", required=True, type=Path)
    args = parser.parse_args()
    image_id = read_identity(args.identity)
    args.out.write_text(f'''// Generated genuine ExtServices factory declarations.
// Exact product image ID (GNU NT_GNU_BUILD_ID): {image_id.hex()}
#include <native_activitythread/native_app_image.h>
extern "C" {{
NativeAndroidAppImageStatusV2 native_extservices_instantiate_application_v2(
        const NativeAndroidAppImageFactoryRequestV2*, NativeAndroidAppImageComponentV2*);
NativeAndroidAppImageStatusV2 native_extservices_instantiate_service_v2(
        const NativeAndroidAppImageFactoryRequestV2*, NativeAndroidAppImageComponentV2*);
NativeAndroidAppImageStatusV2 native_extservices_instantiate_receiver_v2(
        const NativeAndroidAppImageFactoryRequestV2*, NativeAndroidAppImageComponentV2*);
NativeAndroidAppImageStatusV2 native_extservices_instantiate_provider_v1(
        const NativeAndroidAppImageProviderRequestV1*, NativeAndroidAppImageComponentV2*);
NativeAndroidAppImageStatusV2 native_extservices_instantiate_backup_agent_v1(
        const NativeAndroidAppImageBackupAgentRequestV1*, NativeAndroidAppImageComponentV2*);
}}
''', encoding="utf-8")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
