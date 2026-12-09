#!/usr/bin/env python3
"""Generate Telecom's immutable Native application image descriptor."""

import argparse
import json
from pathlib import Path

PACKAGE = "com.android.server.telecom"


def read_identity(path: Path):
    document = json.loads(path.read_text(encoding="utf-8"))
    if document.get("schema_version") != 1:
        raise ValueError("unsupported schema_version")
    package, isa, image_hex, install_path = (
        document.get("package_name"),
        document.get("selected_isa"),
        document.get("image_id_hex"),
        document.get("install_path"),
    )
    if package != PACKAGE or isa not in ("x86_64", "arm64") or not isinstance(install_path, str):
        raise ValueError("identity does not match the frozen Telecom image tuple")
    if not isinstance(image_hex, str) or len(image_hex) != 64:
        raise ValueError("image_id_hex must contain exactly 32 bytes")
    image_id = bytes.fromhex(image_hex)
    if not any(image_id):
        raise ValueError("image_id_hex must be nonzero")
    return package, isa, image_id, install_path


def init_bytes(value: bytes) -> str:
    return ", ".join(f"0x{byte:02x}" for byte in value)


def generate(package: str, isa: str, image_id: bytes, install_path: str) -> str:
    # Identity stays a product/ELF input. There is no APP metadata operation or exported data.
    return f'''// Generated genuine component factory declarations. DO NOT EDIT.
// Exact product image ID (GNU NT_GNU_BUILD_ID): {image_id.hex()}
#include <native_activitythread/native_app_image.h>
extern "C" {{
NativeAndroidAppImageStatusV2 native_telecom_instantiate_application_v2(
        const NativeAndroidAppImageFactoryRequestV2*, NativeAndroidAppImageComponentV2*);
NativeAndroidAppImageStatusV2 native_telecom_instantiate_service_v2(
        const NativeAndroidAppImageFactoryRequestV2*, NativeAndroidAppImageComponentV2*);
NativeAndroidAppImageStatusV2 native_telecom_instantiate_receiver_v2(
        const NativeAndroidAppImageFactoryRequestV2*, NativeAndroidAppImageComponentV2*);
NativeAndroidAppImageStatusV2 native_telecom_instantiate_provider_v1(
        const NativeAndroidAppImageProviderRequestV1*, NativeAndroidAppImageComponentV2*);
NativeAndroidAppImageStatusV2 native_telecom_instantiate_backup_agent_v1(
        const NativeAndroidAppImageBackupAgentRequestV1*, NativeAndroidAppImageComponentV2*);
}}
'''


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--identity", required=True, type=Path)
    parser.add_argument("--out", required=True, type=Path)
    args = parser.parse_args()
    args.out.write_text(generate(*read_identity(args.identity)), encoding="utf-8")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
