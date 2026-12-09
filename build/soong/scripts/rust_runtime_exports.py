#!/usr/bin/env python3
# Copyright 2026 The Android Open Source Project
# SPDX-License-Identifier: Apache-2.0

"""Localize a platform dylib's implementation-only Rust exports at final link.

Rust consumers still compile and link against rustc's complete dylib/metadata.
Only the installed link view is reduced. Rust imports and relocation references
preserve weak references and symbol preemption. C exports remain public unless
C trimming is requested, in which case C imports root the C ABI. Rust metadata
stays available in both link views.
"""

import argparse
import pathlib
import re
import shlex
import subprocess


def imported_symbols(nm, consumers):
    imports = set()
    if consumers:
        result = subprocess.run(
            [nm, "--dynamic", "--undefined-only", "--format=posix", *consumers],
            check=True, text=True, stdout=subprocess.PIPE)
        for line in result.stdout.splitlines():
            fields = line.split()
            if len(fields) >= 2 and fields[1] in ("U", "w", "v"):
                imports.add(fields[0].split("@", 1)[0])
    return imports


def rust_references(readelf, consumers, imports):
    references = {name for name in imports if name.startswith("_R")}
    if consumers:
        # Section relocation output includes Android packed relocations.
        # A relocation against a consumer's own definition can still bind to
        # the provider. Keep it along with undefined imports.
        pattern = re.compile(r"\b_R[A-Za-z0-9_.$]+")
        with subprocess.Popen(
                [readelf, "--relocations", *consumers],
                text=True, stdout=subprocess.PIPE) as output:
            for line in output.stdout:
                references.update(pattern.findall(line))
            if output.wait():
                raise subprocess.CalledProcessError(output.returncode, output.args)
    return references


def write_if_changed(path, content):
    path = pathlib.Path(path)
    if not path.exists() or path.read_text() != content:
        path.write_text(content)


def export_names(script):
    # This is rustc's generated anonymous export script, not an arbitrary
    # platform version script. Reject unfamiliar syntax rather than hide it.
    match = re.fullmatch(
        r"\s*\{\s*global:\s*(.*?)\s*local:\s*\*;\s*\};\s*", script,
        re.DOTALL)
    if not match:
        raise ValueError("expected rustc's anonymous global/local export script")
    return symbol_names(match[1])


def symbol_names(symbols):
    names = []
    for item in symbols.split(";"):
        name = item.strip()
        if not name:
            continue
        if not re.fullmatch(r"[A-Za-z_.$][A-Za-z0-9_.$]*", name):
            raise ValueError("unsupported export: " + name)
        names.append(name)
    return names


def c_export_versions(path):
    script = re.sub(r"#[^\n]*", "", pathlib.Path(path).read_text()).strip()
    block = re.compile(r"VERSION\s*\{\s*([A-Za-z_][A-Za-z0-9_]*)?\s*\{\s*global:\s*([^{}]*?)\};\s*\}\s*")
    versions = {}
    while script:
        match = block.match(script)
        if not match:
            raise ValueError("expected an explicit C export version block: " + str(path))
        versions.setdefault(match[1], set()).update(symbol_names(match[2]))
        script = script[match.end():]
    return versions


def runtime_rsp(source_rsp, output_rsp, needed, c_imports=None, extra_map=None):
    lines = pathlib.Path(source_rsp).read_text().splitlines()
    scripts = [(i, shlex.split(line)[0]) for i, line in enumerate(lines)
               if line.startswith("-Wl,--version-script=")]
    if len(scripts) != 1:
        raise ValueError("expected exactly one rustc export script in rsp")
    index, argument = scripts[0]
    original = set(export_names(pathlib.Path(argument.split("=", 1)[1]).read_text()))
    versions = c_export_versions(extra_map) if extra_map else {}
    original.update(versions.pop(None, ()))
    versioned = set().union(*versions.values())
    original.difference_update(versioned)
    retained = set()
    for name in original:
        if name.startswith("_R"):
            keep = name in needed
        else:
            keep = c_imports is None or name in c_imports or name.startswith("rust_metadata_")
        if keep:
            retained.add(name)
    version_script = str(output_rsp) + ".version_script"
    write_if_changed(version_script,
        "{\n  global:\n" + "".join("    " + name + ";\n" for name in sorted(retained))
        + "  local:\n    *;\n};\n")
    lines[index] = shlex.quote("-Wl,--version-script=" + version_script)
    versioned_kept = 0
    if extra_map:
        version_file = str(output_rsp) + ".c_versions"
        blocks = []
        for version, names in versions.items():
            names = names if c_imports is None else names & c_imports
            if names:
                versioned_kept += len(names)
                blocks.append("VERSION { " + version + " { global:\n"
                              + "".join("    " + name + ";\n" for name in sorted(names))
                              + "}; }\n")
        write_if_changed(version_file, "/* Product C symbol versions. */\n" + "".join(blocks))
        lines.append(shlex.quote("-Wl,-T," + version_file))
    write_if_changed(output_rsp, "\n".join(lines) + "\n")
    return len(original) + len(versioned), len(retained) + versioned_kept


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--nm", required=True)
    parser.add_argument("--readelf", required=True)
    parser.add_argument("--rsp", required=True)
    parser.add_argument("--out", required=True)
    parser.add_argument("--consumers", required=True,
                        help="response file of product-graph ELF paths")
    parser.add_argument("--trim-c", action="store_true",
                        help="retain C exports imported by the product ELFs")
    parser.add_argument("--extra-map", help="supplementary C exports and named version blocks")
    args = parser.parse_args()
    consumers = shlex.split(pathlib.Path(args.consumers).read_text())
    imports = imported_symbols(args.nm, consumers)
    needed = rust_references(args.readelf, consumers, imports)
    before, after = runtime_rsp(args.rsp, args.out, needed, imports if args.trim_c else None,
                                args.extra_map)
    print("Rust runtime export roots: %d -> %d (%d product ELF inputs)"
          % (before, after, len(consumers)))


if __name__ == "__main__":
    main()
