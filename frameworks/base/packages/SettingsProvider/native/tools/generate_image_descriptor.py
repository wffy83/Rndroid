#!/usr/bin/env python3
"""Generate SettingsProvider's immutable ActivityThread image descriptor."""

import argparse
import json
from pathlib import Path
import sys

PACKAGE = "com.android.providers.settings"
INSTALL_PATH = "/system_ext/lib64/settingsprovider/images/libnative_settings_provider_image.so"


def read_identity(path: Path):
    document = json.loads(path.read_text(encoding="utf-8"))
    if document.get("schema_version") != 1:
        raise ValueError("unsupported schema_version")
    values = (document.get("package_name"), document.get("selected_isa"),
              document.get("image_id_hex"), document.get("install_path"))
    if not all(isinstance(value, str) for value in values):
        raise ValueError("identity fields must be strings")
    package, isa, image_hex, install_path = values
    if (package, install_path) != (PACKAGE, INSTALL_PATH) or isa not in ("x86_64", "arm64"):
        raise ValueError("identity does not match the frozen SettingsProvider artifact tuple")
    if any("\0" in value or not value.isascii() for value in (package, isa, install_path)):
        raise ValueError("identity strings must be non-NUL ASCII")
    if len(image_hex) != 64:
        raise ValueError("image_id_hex must contain exactly 32 bytes")
    image_id = bytes.fromhex(image_hex)
    if not any(image_id):
        raise ValueError("image_id_hex must be nonzero")
    return package, isa, image_id, install_path


def initializer(value: bytes) -> str:
    return ", ".join(f"0x{byte:02x}" for byte in value)


def generate(package: str, isa: str, image_id: bytes, install_path: str) -> str:
    # Identity stays a product/ELF input. There is no APP metadata operation or exported data.
    return f'''// Generated genuine component factory declarations. DO NOT EDIT.
// Exact product image ID (GNU NT_GNU_BUILD_ID): {image_id.hex()}
#include <native_activitythread/native_app_image.h>
extern "C" {{
NativeAndroidAppImageStatusV2 native_settings_provider_instantiate_application_v2(
        const NativeAndroidAppImageFactoryRequestV2*, NativeAndroidAppImageComponentV2*);
NativeAndroidAppImageStatusV2 native_settings_provider_instantiate_service_v2(
        const NativeAndroidAppImageFactoryRequestV2*, NativeAndroidAppImageComponentV2*);
NativeAndroidAppImageStatusV2 native_settings_provider_instantiate_receiver_v2(
        const NativeAndroidAppImageFactoryRequestV2*, NativeAndroidAppImageComponentV2*);
NativeAndroidAppImageStatusV2 native_settings_provider_instantiate_provider_v1(
        const NativeAndroidAppImageProviderRequestV1*, NativeAndroidAppImageComponentV2*);
NativeAndroidAppImageStatusV2 native_settings_provider_instantiate_backup_agent_v1(
        const NativeAndroidAppImageBackupAgentRequestV1*, NativeAndroidAppImageComponentV2*);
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
        print(f"native SettingsProvider image descriptor: {error}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
