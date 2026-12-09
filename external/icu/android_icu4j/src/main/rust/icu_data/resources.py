#!/usr/bin/env python3
# Copyright (C) 2026 The Android Open Source Project
# SPDX-License-Identifier: Apache-2.0
"""Carry the original ICU module resource names/bytes in one Native owner.

This is resource packaging only, not a Java source/class/VM translator. Soong's
resource filegroup determines the inputs, including newly added files.
"""
import pathlib
import sys


def array(values):
    return "&[" + ",".join(map(str, values)) + "]"


def main():
    root, output = map(pathlib.Path, sys.argv[1:3])
    root = root.resolve()
    resources = {}
    for source in map(pathlib.Path, sys.argv[3:]):
        name = source.resolve().relative_to(root).as_posix()
        if name in resources:
            raise ValueError("duplicate ICU resource: " + name)
        data = source.read_bytes()
        if len(data) > 0x7fffffff:
            raise ValueError("ICU resource exceeds ByteBuffer capacity: " + name)
        resources[name] = data
    with output.open("w", encoding="utf-8") as generated:
        generated.write("// Generated from the original ICU module resources.\n")
        generated.write("pub static RESOURCES: &[(&[u16], &[u8])] = &[\n")
        for name, data in sorted(resources.items()):
            encoded = name.encode("utf-16-le")
            units = [int.from_bytes(encoded[i:i + 2], "little") for i in range(0, len(encoded), 2)]
            generated.write("(" + array(units) + "," + array(data) + "),\n")
        generated.write("];\n")


if __name__ == "__main__":
    main()
