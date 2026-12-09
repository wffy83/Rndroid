#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 wffy@hotmail.com
# SPDX-License-Identifier: Apache-2.0

"""Generate the manifests for the independently installed ToDo demo instances."""

import re
import sys
from pathlib import Path
from xml.etree import ElementTree as ET

ANDROID = "http://schemas.android.com/apk/res/android"
ET.register_namespace("android", ANDROID)


def main(source, *outputs):
    for output in map(Path, outputs):
        instance = int(re.fullmatch(r"TodoMvp(\d+)\.xml", output.name)[1])
        manifest = ET.parse(source)
        root = manifest.getroot()
        root.set("package", f"{root.get('package')}.stress{instance}")
        root.find("application").set(f"{{{ANDROID}}}label", f"todo-mvp{instance}")
        manifest.write(output, encoding="utf-8", xml_declaration=True)


if __name__ == "__main__":
    main(*sys.argv[1:])
