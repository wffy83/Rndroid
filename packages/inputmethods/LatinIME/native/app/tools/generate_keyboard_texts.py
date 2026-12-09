#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
# SPDX-License-Identifier: Apache-2.0

"""Read the original LatinIME KeyboardTextsTable XML inputs into Rust data."""

import json
from pathlib import Path
import re
import sys
import xml.etree.ElementTree as ET


def decode_value(value):
    if value.startswith('"') and value.endswith('"'):
        value = value[1:-1]
    # The original desktop generator writes these values as Java literals.
    # Interpret their escapes once, leaving the runtime KeySpec escapes intact.
    escapes = {'\\': '\\', '"': '"', "'": "'", 't': '\t', 'n': '\n',
               'r': '\r', 'b': '\b', 'f': '\f'}

    def unescape(match):
        escaped = match.group(1)
        if escaped.startswith('u') and len(escaped) == 5:
            return chr(int(escaped[1:], 16))
        return escapes[escaped]

    return re.sub(r'\\(u[\da-fA-F]{4}|.)', unescape, value)


def literal(value):
    quoted = json.dumps(value, ensure_ascii=False)
    return re.sub(r'(?<!\\)(?:\\\\)*\\u([0-9a-f]{4})',
                  lambda match: match[0][:-6] + '\\u{' + match[1] + '}', quoted)


def main(output, inputs):
    tables = {}
    for path in map(Path, inputs):
        folder = path.parent.name
        locale = folder.removeprefix('values').removeprefix('-').replace('-r', '_')
        assert locale not in tables, locale
        table = {}
        for string in ET.parse(path).getroot().findall('string'):
            name = string.attrib['name']
            assert name not in table, (path, name)
            table[name] = decode_value(''.join(string.itertext()))
        tables[locale] = table
    assert '' in tables
    lines = ['pub(super) static TABLES: &[(&str, &[(&str, &str)])] = &[']
    for locale, entries in sorted(tables.items()):
        lines.append(f'    ({literal(locale)}, &[')
        lines.extend(f'        ({literal(name)}, {literal(value)}),'
                     for name, value in sorted(entries.items()))
        lines.append('    ]),')
    lines.append('];')
    Path(output).write_text('\n'.join(lines) + '\n', encoding='utf-8')


if __name__ == '__main__':
    main(sys.argv[1], sys.argv[2:])
