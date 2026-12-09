#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
# SPDX-License-Identifier: Apache-2.0

"""Generate the immutable ABI-v2 descriptor for the PermissionController image DSO.

The identity document is a build/install input owned by the product integration edge.  This tool
does not compute an image ID from a path or source hash: it copies the supplied nonzero 32 bytes
into the descriptor so Package and ActivityThread can compare the same product-provided tuple.
"""

import argparse
import json
from pathlib import Path
import sys


EXPECTED_PACKAGE = "com.android.permissioncontroller"
EXPECTED_INSTALL_PATH = (
    "/system_ext/lib64/permissioncontroller/images/"
    "libnative_permission_controller_image.so"
)


def fail(message: str) -> None:
    raise ValueError(f"native PermissionController image identity: {message}")


def read_identity(path: Path) -> tuple[str, str, bytes, str]:
    try:
        document = json.loads(path.read_text(encoding="utf-8"))
    except OSError as error:
        fail(f"cannot read {path}: {error}")
    except json.JSONDecodeError as error:
        fail(f"cannot parse {path}: {error}")

    if not isinstance(document, dict):
        fail("document must be an object")
    if document.get("schema_version") != 1:
        fail("unsupported schema_version")

    package_name = document.get("package_name")
    selected_isa = document.get("selected_isa")
    image_id_hex = document.get("image_id_hex")
    install_path = document.get("install_path")
    if not all(
        isinstance(value, str)
        for value in (package_name, selected_isa, image_id_hex, install_path)
    ):
        fail("package_name, selected_isa, image_id_hex, and install_path must be strings")
    if package_name != EXPECTED_PACKAGE:
        fail(f"package_name must be {EXPECTED_PACKAGE!r}")
    if selected_isa not in ("x86_64", "arm64"):
        fail("unsupported PermissionController instruction set")
    if install_path != EXPECTED_INSTALL_PATH:
        fail(f"install_path must be {EXPECTED_INSTALL_PATH!r}")
    if any("\x00" in value or not value.isascii() for value in (package_name, selected_isa, install_path)):
        fail("identity strings must be non-NUL ASCII")
    if len(image_id_hex) != 64:
        fail("image_id_hex must contain exactly 32 bytes")
    try:
        image_id = bytes.fromhex(image_id_hex)
    except ValueError:
        fail("image_id_hex is not hexadecimal")
    if len(image_id) != 32 or not any(image_id):
        fail("image_id_hex must be a nonzero 32-byte image identity")
    return package_name, selected_isa, image_id, install_path


def byte_initializer(value: bytes) -> str:
    return ", ".join(f"0x{byte:02x}" for byte in value)


def generate(package_name: str, selected_isa: str, image_id: bytes, install_path: str) -> str:
    # Identity stays a product/ELF input. There is no APP metadata operation or exported data.
    return f'''// Generated genuine component factory declarations. DO NOT EDIT.
// Exact product image ID (GNU NT_GNU_BUILD_ID): {image_id.hex()}
#include <native_activitythread/native_app_image.h>
extern "C" {{
NativeAndroidAppImageStatusV2 native_permission_controller_instantiate_application_v2(
        const NativeAndroidAppImageFactoryRequestV2*, NativeAndroidAppImageComponentV2*);
NativeAndroidAppImageStatusV2 native_permission_controller_instantiate_service_v2(
        const NativeAndroidAppImageFactoryRequestV2*, NativeAndroidAppImageComponentV2*);
NativeAndroidAppImageStatusV2 native_permission_controller_instantiate_receiver_v2(
        const NativeAndroidAppImageFactoryRequestV2*, NativeAndroidAppImageComponentV2*);
NativeAndroidAppImageStatusV2 native_permission_controller_instantiate_provider_v2(
        const NativeAndroidAppImageProviderRequestV1*, NativeAndroidAppImageComponentV2*);
NativeAndroidAppImageStatusV2 native_permission_controller_instantiate_backup_agent_v1(
        const NativeAndroidAppImageBackupAgentRequestV1*, NativeAndroidAppImageComponentV2*);
}}
'''


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--identity", required=True, type=Path)
    parser.add_argument("--out", required=True, type=Path)
    arguments = parser.parse_args()
    try:
        identity = read_identity(arguments.identity)
        arguments.out.write_text(generate(*identity), encoding="utf-8")
    except ValueError as error:
        print(error, file=sys.stderr)
        return 1
    except OSError as error:
        print(f"native PermissionController image descriptor output: {error}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
