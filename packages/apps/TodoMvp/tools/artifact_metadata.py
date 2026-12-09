#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 wffy@hotmail.com
# SPDX-License-Identifier: Apache-2.0

"""Verify the ToDo MVP resource APK's Package identity and emit its image association."""

import argparse
import pathlib
import re
import subprocess

PACKAGE = "com.example.android.architecture.blueprints.todomvp"
IMAGE_IDS = {
    "x86_64": "75b110ba10c14f479f5161d834ead4a6b27dc624406e4bbda619093d0523567a",
    "arm64": "d7d9dd19b625adc3ba3086dfa218b624ad46154241895aee5e3e1dfaa0dc2176",
}
IMAGE_PATH = "/system_ext/lib64/todo_mvp/images/libnative_todo_mvp_image.so"


def identity(aapt2, apk, package):
    badging = subprocess.check_output([aapt2, "dump", "badging", apk], text=True)
    match = re.search(r"^package: name='([^']+)' versionCode='(\d+)'", badging, re.MULTILINE)
    if not match or match[1] != package:
        raise ValueError(f"{apk}: missing ToDo MVP package declaration")
    if f"launchable-activity: name='{PACKAGE.removesuffix('todomvp')}todoapp.tasks.TasksActivity'" not in badging:
        raise ValueError(f"{apk}: missing ToDo MVP launcher Activity")
    return int(match[2])


def resources(aapt2, apk):
    dump = subprocess.check_output([aapt2, "dump", "resources", apk], text=True)
    return dict(re.findall(r"resource (0x[0-9a-f]+) (\w+/\S+)", dump))


def generate(aapt2, apk, output, clones, isa):
    version = identity(aapt2, apk, PACKAGE)
    image = ", ".join(str(byte) for byte in bytes.fromhex(IMAGE_IDS[isa]))
    if clones:
        if len(clones) != 16:
            raise ValueError("ToDo stress product requires all 16 instances")
        resource_ids = resources(aapt2, apk)
        if not resource_ids:
            raise ValueError(f"{apk}: missing resource IDs")
        rows = []
        for instance, clone in enumerate(clones, 1):
            package = f"{PACKAGE}.stress{instance}"
            version = identity(aapt2, clone, package)
            if resources(aapt2, clone) != resource_ids:
                raise ValueError(f"{clone}: resource IDs differ from the shared image")
            rows.append(f'    ("{package}", "/system_ext/app/TodoMvp{instance}", {version}),\n')
        pathlib.Path(output).write_text(
            "pub const APPS: &[(&str, &str, i64)] = &[\n" + "".join(rows) + "];\n",
            encoding="utf-8",
        )
        return
    pathlib.Path(output).write_text(
        f'pub const PACKAGE_NAME: &str = "{PACKAGE}";\n'
        'pub const PACKAGE_CODE_PATH: &str = "/system_ext/app/TodoMvp";\n'
        f'pub const SELECTED_ISA: &str = "{isa}";\n'
        f'pub const IMAGE_PATH: &str = "{IMAGE_PATH}";\n'
        f"pub const MANIFEST_VERSION_CODE: i64 = {version};\n"
        f"pub const IMAGE_ID: [u8; 32] = [{image}];\n",
        encoding="utf-8",
    )


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("--isa", choices=IMAGE_IDS, default="x86_64")
    parser.add_argument("aapt2")
    parser.add_argument("apk")
    parser.add_argument("output")
    parser.add_argument("clones", nargs="*")
    args = parser.parse_args()
    generate(args.aapt2, args.apk, args.output, args.clones, args.isa)
