#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
# SPDX-License-Identifier: Apache-2.0

"""Generate Settings-owned API-34 policy constants from their AOSP authorities."""

import argparse
import ast
import pathlib
import re


VERSION_CODES = {
    "LOLLIPOP_MR1": 22, "M": 23, "N": 24, "N_MR1": 25, "O": 26,
    "O_MR1": 27, "P": 28, "Q": 29, "R": 30, "S": 31, "S_V2": 32,
    "TIRAMISU": 33, "UPSIDE_DOWN_CAKE": 34,
}


def strip_comments(text):
    return re.sub(r"/\*.*?\*/|//[^\n]*", "", text, flags=re.S)


def class_body(text, name):
    match = re.search(rf"\bclass\s+{name}\b[^{{]*{{", text)
    if not match:
        raise ValueError(f"missing Settings.{name}")
    depth = 1
    index = match.end()
    while depth:
        if text[index] == "{": depth += 1
        elif text[index] == "}": depth -= 1
        index += 1
    return text[match.end():index - 1]


def java_string(value):
    return ast.literal_eval(value)


def parse_fields(bodies):
    fields = {}
    readable = {}
    declaration = re.compile(
        r"(?P<annotations>(?:@[A-Za-z0-9_.]+(?:\([^)]*\))?\s*)*)"
        r"(?:public|private|protected)?\s*(?:static\s+)?(?:final\s+)?String\s+"
        r"(?P<name>[A-Z][A-Z0-9_]*)\s*=\s*(?P<expr>.*?);", re.S)
    for owner, body in bodies.items():
        for match in declaration.finditer(body):
            fields[(owner, match.group("name"))] = match.group("expr").strip()
            annotation = re.search(r"@Readable(?:\((.*?)\))?", match.group("annotations"), re.S)
            if annotation:
                max_sdk = 0
                args = annotation.group(1) or ""
                version = re.search(r"maxTargetSdk\s*=\s*([^,\s]+)", args)
                if version:
                    token = version.group(1).rsplit(".", 1)[-1]
                    max_sdk = int(token) if token.isdigit() else VERSION_CODES[token]
                readable[(owner, match.group("name"))] = max_sdk
    resolved = {}
    external = {
        "Telephony.SimInfo.COLUMN_ENHANCED_4G_MODE_ENABLED": "volte_vt_enabled",
        "Telephony.SimInfo.COLUMN_VT_IMS_ENABLED": "vt_ims_enabled",
        "Telephony.SimInfo.COLUMN_WFC_IMS_ENABLED": "wfc_ims_enabled",
        "Telephony.SimInfo.COLUMN_WFC_IMS_MODE": "wfc_ims_mode",
        "Telephony.SimInfo.COLUMN_WFC_IMS_ROAMING_MODE": "wfc_ims_roaming_mode",
        "Telephony.SimInfo.COLUMN_WFC_IMS_ROAMING_ENABLED": "wfc_ims_roaming_enabled",
    }
    literal = re.compile(r'^"(?:[^"\\]|\\.)*"$')
    reference = re.compile(r"^(?:(?:Settings\.)?(System|Secure|Global)\.)?([A-Z][A-Z0-9_]*)$")
    while len(resolved) < len(fields):
        progress = False
        for key, expr in fields.items():
            if key in resolved:
                continue
            parts = [part.strip() for part in expr.split("+")]
            values = []
            for part in parts:
                if part in external:
                    values.append(external[part])
                    continue
                if literal.match(part):
                    values.append(java_string(part))
                    continue
                match = reference.match(part)
                if not match:
                    break
                dependency = (match.group(1) or key[0], match.group(2))
                if dependency not in resolved:
                    break
                values.append(resolved[dependency])
            else:
                resolved[key] = "".join(values)
                progress = True
        if not progress:
            break
    missing_readable = sorted(set(readable) - set(resolved))
    if missing_readable:
        raise ValueError(f"unresolved @Readable fields: {missing_readable}")
    return resolved, readable


def set_values(body, set_name, owner, resolved):
    values = []
    for expression in re.findall(rf"\b{set_name}\.add\((.*?)\);", body, re.S):
        expression = expression.strip()
        match = re.fullmatch(r"(?:(?:Settings\.)?(System|Secure|Global)\.)?([A-Z][A-Z0-9_]*)", expression)
        if not match:
            raise ValueError(f"unsupported {set_name} expression: {expression}")
        key = (match.group(1) or owner, match.group(2))
        values.append(resolved[key])
    return sorted(set(values))


def map_values(body, map_name, owner, resolved):
    values = []
    pattern = rf"\b{map_name}\.put\((.*?),(.*?)\);"
    for left, right in re.findall(pattern, body, re.S):
        pair = []
        for expression in (left.strip(), right.strip()):
            match = re.fullmatch(r"(?:(?:Settings\.)?(System|Secure|Global)\.)?([A-Z][A-Z0-9_]*)", expression)
            if not match:
                raise ValueError(f"unsupported {map_name} expression: {expression}")
            pair.append(resolved[(match.group(1) or owner, match.group(2))])
        values.append(tuple(pair))
    return sorted(set(values))


def quoted(value):
    return '"' + value.replace('\\', '\\\\').replace('"', '\\"') + '"'


def rust_array(name, values):
    lines = [f"pub(super) const {name}: &[&str] = &["]
    lines.extend(f"    {quoted(value)}," for value in values)
    lines.append("];\n")
    return "\n".join(lines)


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--settings", required=True)
    parser.add_argument("--prefixes", required=True)
    parser.add_argument("--flags", required=True)
    parser.add_argument("--out", required=True)
    args = parser.parse_args()
    settings = strip_comments(pathlib.Path(args.settings).read_text())
    bodies = {name: class_body(settings, name) for name in ("System", "Secure", "Global")}
    resolved, annotations = parse_fields(bodies)

    output = ["// Generated from API-34 Settings.java and DeviceConfig allowlist authorities.",
              "// Do not hand edit; run tools/generate_settings_api_policy.py.\n"]
    for owner in ("System", "Secure", "Global"):
        all_values = sorted({value for (kind, _), value in resolved.items() if kind == owner})
        readable = sorted({resolved[key] for key in annotations if key[0] == owner})
        max_sdk = sorted((resolved[key], sdk) for key, sdk in annotations.items()
                         if key[0] == owner and sdk)
        output.append(rust_array(f"{owner.upper()}_ALL", all_values))
        output.append(rust_array(f"{owner.upper()}_READABLE", readable))
        output.append(f"pub(super) const {owner.upper()}_READABLE_MAX_SDK: &[(&str, u32)] = &[\n" +
                      "\n".join(f"    ({quoted(value)}, {sdk})," for value, sdk in max_sdk) +
                      "\n];\n")

    moved = {
        "SYSTEM_MOVED_TO_GLOBAL": set_values(bodies["System"], "MOVED_TO_GLOBAL", "System", resolved)
            + set_values(bodies["System"], "MOVED_TO_SECURE_THEN_GLOBAL", "System", resolved),
        "SYSTEM_MOVED_TO_SECURE": set_values(bodies["System"], "MOVED_TO_SECURE", "System", resolved),
        "SECURE_MOVED_TO_GLOBAL": set_values(bodies["Secure"], "MOVED_TO_GLOBAL", "Secure", resolved),
        "GLOBAL_MOVED_TO_SECURE": set_values(bodies["Global"], "MOVED_TO_SECURE", "Global", resolved),
        "GLOBAL_MOVED_TO_SYSTEM": set_values(bodies["Global"], "MOVED_TO_SYSTEM", "Global", resolved),
        "SYSTEM_PUBLIC": set_values(bodies["System"], "PUBLIC_SETTINGS", "System", resolved),
        "SYSTEM_PRIVATE": set_values(bodies["System"], "PRIVATE_SETTINGS", "System", resolved),
        "SYSTEM_CLONE_TO_MANAGED": set_values(bodies["System"], "CLONE_TO_MANAGED_PROFILE", "System", resolved),
        "SECURE_CLONE_TO_MANAGED": set_values(bodies["Secure"], "CLONE_TO_MANAGED_PROFILE", "Secure", resolved),
    }
    for name, values in moved.items():
        output.append(rust_array(name, sorted(set(values))))
    clone_dependencies = map_values(bodies["System"], "CLONE_FROM_PARENT_ON_VALUE", "System", resolved)
    output.append("pub(super) const SYSTEM_CLONE_FROM_PARENT_ON_VALUE: &[(&str, &str)] = &[\n" +
                  "\n".join(f"    ({quoted(left)}, {quoted(right)})," for left, right in clone_dependencies) +
                  "\n];\n")

    prefixes = sorted(set(re.findall(r'"([^"\\]+)"', strip_comments(pathlib.Path(args.prefixes).read_text()))))
    flags = sorted(set(re.findall(r'"([^"\\]+/[^"\\]+)"', strip_comments(pathlib.Path(args.flags).read_text()))))
    output.append(rust_array("DEVICE_CONFIG_WRITABLE_PREFIXES", prefixes))
    output.append(rust_array("DEVICE_CONFIG_ADB_WRITABLE_FLAGS", flags))
    pathlib.Path(args.out).write_text("\n".join(output))


if __name__ == "__main__":
    main()
