#!/usr/bin/env python3
"""Generate the Settings image descriptor from Package's build-produced identity."""

import argparse
import json
from pathlib import Path
import sys


PACKAGE = "com.android.settings"
INSTALL_PATH = "/system_ext/lib64/settings/images/libnative_settings_image.so"


def read_identity(path: Path):
    document = json.loads(path.read_text(encoding="utf-8"))
    if document.get("schema_version") != 1:
        raise ValueError("unsupported schema_version")
    fields = (document.get("package_name"), document.get("selected_isa"),
              document.get("image_id_hex"), document.get("install_path"))
    if not all(isinstance(value, str) for value in fields):
        raise ValueError("identity fields must be strings")
    package, isa, image_hex, install_path = fields
    if (package, install_path) != (PACKAGE, INSTALL_PATH) or isa not in ("x86_64", "arm64"):
        raise ValueError("identity does not match the Settings artifact tuple")
    if len(image_hex) != 64:
        raise ValueError("image_id_hex must contain exactly 32 bytes")
    image_id = bytes.fromhex(image_hex)
    if not any(image_id):
        raise ValueError("image_id_hex must be nonzero")
    return package, isa, image_id


def bytes_literal(value: bytes) -> str:
    return ", ".join(f"0x{byte:02x}" for byte in value)


def generate(package: str, isa: str, image_id: bytes) -> str:
    # Identity stays a product/ELF input. There is no APP metadata operation or exported data.
    return f'''// Generated genuine component factory declarations. DO NOT EDIT.
// Exact product image ID (GNU NT_GNU_BUILD_ID): {image_id.hex()}
#include <native_activitythread/native_app_image.h>
extern "C" {{
NativeAndroidAppImageStatusV2 native_settings_instantiate_application_v2(
        const NativeAndroidAppImageFactoryRequestV2*, NativeAndroidAppImageComponentV2*);
NativeAndroidAppImageStatusV2 native_settings_instantiate_receiver_v2(
        const NativeAndroidAppImageFactoryRequestV2*, NativeAndroidAppImageComponentV2*);
NativeAndroidAppImageStatusV2 native_settings_instantiate_provider_v2(
        const NativeAndroidAppImageProviderRequestV1*, NativeAndroidAppImageComponentV2*);
}}
'''


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--identity", required=True, type=Path)
    parser.add_argument("--out", required=True, type=Path)
    arguments = parser.parse_args()
    try:
        arguments.out.write_text(generate(*read_identity(arguments.identity)), encoding="utf-8")
    except (OSError, ValueError, json.JSONDecodeError) as error:
        print(f"native Settings image descriptor: {error}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
