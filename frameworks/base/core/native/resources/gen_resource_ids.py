#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
# SPDX-License-Identifier: Apache-2.0

"""Extract a Native consumer's named constants from Soong's actual R source."""
import re
import sys
import zipfile

names = sys.argv[3:]
source_name = "com/android/internal/R.java"
if names[:1] == ["--r-source"]:
    if len(names) < 3:
        raise SystemExit("--r-source requires a source entry and resource names")
    source_name, names = names[1], names[2:]
with zipfile.ZipFile(sys.argv[1]) as archive:
    source = archive.read(source_name).decode("utf-8")
if not names:
    raise SystemExit("resource names are required")
rows = []
scoped_classes = {}
for name in names:
    if name.startswith("--resource="):
        entry, separator, constant = name[len("--resource="):].partition("=")
        kind, slash, field = entry.partition("/")
        # AAPT exposes style resource dots as underscores in the Java R field.
        field = field.replace(".", "_")
        if (not separator or not slash
                or not re.fullmatch(r"[A-Za-z_][A-Za-z0-9_]*", kind)
                or not re.fullmatch(r"[A-Za-z_][A-Za-z0-9_]*", field)
                or not re.fullmatch(r"[A-Z_][A-Z0-9_]*", constant)):
            raise SystemExit(f"invalid scoped R field: {name}")
        if kind not in scoped_classes:
            without_comments = re.sub(r"/\*.*?\*/|//[^\n]*", "", source, flags=re.DOTALL)
            matches = list(re.finditer(r"public\s+static\s+final\s+class\s+"
                                      + re.escape(kind) + r"\s*\{", without_comments))
            if len(matches) != 1:
                raise SystemExit(f"expected exactly one R.{kind} class in {source_name}")
            start = matches[0].end()
            depth, end = 1, start
            while end < len(without_comments) and depth:
                depth += (without_comments[end] == "{") - (without_comments[end] == "}")
                end += 1
            if depth:
                raise SystemExit(f"unclosed R.{kind} class in {source_name}")
            scoped_classes[kind] = without_comments[start:end - 1]
        body = scoped_classes[kind]
        fields = re.findall(r"public\s+static\s+final\s+(int(?:\[\])?)\s+"
                            + re.escape(field) + r"\s*=\s*([^;]+);", body)
        if len(fields) != 1:
            raise SystemExit(f"expected exactly one R.{kind}.{field} in {source_name}")
        value_type, value = fields[0]
        value = value.strip()
        if value_type == "int[]":
            if not value.startswith("{") or not value.endswith("}"):
                raise SystemExit(f"invalid R.{kind}.{field} array")
            values = re.findall(r"0x[0-9a-fA-F]+|\d+", value[1:-1])
            if re.sub(r"0x[0-9a-fA-F]+|\d+|[\s,]", "", value[1:-1]):
                raise SystemExit(f"invalid R.{kind}.{field} array values")
            declaration = f"[u32; {len(values)}] = [" + ", ".join(values) + "]"
        else:
            if not re.fullmatch(r"0x[0-9a-fA-F]+|\d+", value):
                raise SystemExit(f"invalid R.{kind}.{field} integer")
            declaration = ("usize" if kind == "styleable" else "u32") + f" = {value}"
        rows.append(f"/// Generated R.{kind}.{field}.\n"
                    f"pub const {constant}: {declaration};\n")
        continue
    if name.startswith(("--style=", "--layout=", "--transition=")):
        kind = name[2:].split("=", 1)[0]
        field, separator, constant = name[len(f"--{kind}="):].partition("=")
        if not separator or not re.fullmatch(r"[A-Za-z_][A-Za-z0-9_]*", field) or not re.fullmatch(
                r"[A-Z_][A-Z0-9_]*", constant):
            raise SystemExit(f"invalid scoped R.{kind} input: {name}")
        without_comments = re.sub(r"/\*.*?\*/|//[^\n]*", "", source, flags=re.DOTALL)
        classes = re.findall(r"public\s+static\s+final\s+class\s+" + kind + r"\s*\{([^{}]*)\}",
                             without_comments, re.DOTALL)
        if len(classes) != 1:
            raise SystemExit(f"expected exactly one R.{kind} class in {source_name}")
        values = re.findall(r"public\s+static\s+final\s+int\s+" + re.escape(field)
                            + r"\s*=\s*(0x[0-9a-fA-F]+)\s*;", classes[0])
        if len(values) != 1:
            raise SystemExit(f"expected exactly one R.{kind}.{field} in {source_name}")
        rows.append(f"/// Generated R.{kind}.{field}.\n"
                    f"pub const {constant}: u32 = {values[0]};\n")
        continue
    if name.startswith("--id="):
        # These original View/Drawable IDs also have same-named attr fields.
        # Read R.id, never select an arbitrary value from the full R source.
        field, separator, constant = name[len("--id="):].partition("=")
        if not separator:
            constant = field.upper() + "_ID"
        if not re.fullmatch(r"[A-Za-z_][A-Za-z0-9_]*", field) or not re.fullmatch(
                r"[A-Z_][A-Z0-9_]*", constant):
            raise SystemExit(f"invalid scoped R.id input: {name}")
        without_comments = re.sub(r"/\*.*?\*/|//[^\n]*", "", source, flags=re.DOTALL)
        classes = re.findall(r"public\s+static\s+final\s+class\s+id\s*\{([^{}]*)\}",
                             without_comments, re.DOTALL)
        if len(classes) != 1:
            raise SystemExit(f"expected exactly one R.id class in {source_name}")
        values = re.findall(r"public\s+static\s+final\s+int\s+" + re.escape(field)
                            + r"\s*=\s*(0x[0-9a-fA-F]+)\s*;", classes[0])
        if len(values) != 1:
            raise SystemExit(f"expected exactly one R.id.{field} in {source_name}")
        rows.append(f"/// Generated R.id.{field}.\n"
                    f"pub const {constant}: u32 = {values[0]};\n")
        continue
    if name.startswith("--array="):
        array_name = name[len("--array="):]
        arrays = re.findall(r"public\s+static\s+final\s+int\[\]\s+"
                            + re.escape(array_name) + r"\s*=\s*\{([^}]*)\}\s*;",
                            source, re.DOTALL)
        if len(arrays) != 1:
            raise SystemExit(f"expected exactly one R array for {array_name} in {source_name}")
        values = re.findall(r"0x[0-9a-fA-F]+|\d+", arrays[0])
        if not values or re.sub(r"0x[0-9a-fA-F]+|\d+|[\s,]", "", arrays[0]):
            raise SystemExit(f"invalid R array for {array_name} in {source_name}")
        rows.append(f"/// Generated R.styleable.{array_name} in the original aapt2 order.\n"
                    f"pub const {array_name.upper()}: [u32; {len(values)}] = ["
                    + ", ".join(values) + "];\n")
        continue
    if name.startswith("--index="):
        index_name = name[len("--index="):]
        values = re.findall(r"public\s+static\s+final\s+int\s+"
                            + re.escape(index_name) + r"\s*=\s*(0x[0-9a-fA-F]+|\d+)\s*;",
                            source)
        if len(values) != 1:
            raise SystemExit(f"expected exactly one R index for {index_name} in {source_name}")
        rows.append(f"/// Generated R.styleable.{index_name} index.\n"
                    f"pub const {index_name.upper()}: usize = {values[0]};\n")
        continue
    values = re.findall(r"public\s+static\s+final\s+int\s+" + re.escape(name)
                        + r"\s*=\s*(0x[0-9a-fA-F]+)\s*;", source)
    if len(values) != 1:
        raise SystemExit(f"expected exactly one R constant for {name} in {source_name}")
    rows.append(f"pub const {name.upper()}: u32 = {values[0]};\n")
with open(sys.argv[2], "w", encoding="utf-8") as output:
    output.writelines(rows)
