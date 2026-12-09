// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! KXml.readEntity's numeric value compatibility for resolvePullParser's file consumer.
//! Expat retains tokenization/namespaces. Only value code units are transported through
//! parser-local markers: they are decoded before any Attribute escapes, never persisted.

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use std::io;

const OPEN: char = '\u{e000}';
const CLOSE: char = '\u{e001}';

#[derive(Default)]
pub(super) struct Values {
    pending: Vec<u8>,
    values: Vec<Vec<u16>>,
}
impl Values {
    fn marker(&mut self, units: Vec<u16>, output: &mut Vec<u8>) {
        let index = self.values.len();
        self.values.push(units);
        output.extend_from_slice(format!("{OPEN}{index}{CLOSE}").as_bytes());
    }

    fn value(&mut self, input: &[u8], output: &mut Vec<u8>) -> io::Result<()> {
        let mut at = 0;
        while at < input.len() {
            if input[at..].starts_with(b"&#") {
                let end = input[at..].iter().position(|byte| *byte == b';')
                    .ok_or_else(|| super::xml_parser_exception("unterminated entity ref"))? + at;
                let code: Vec<u16> = String::from_utf8_lossy(&input[at + 1..end]).to_utf16_vec();
                // Same characters accepted by KXml.readEntity before parseInt is entered.
                if code.iter().any(|unit| *unit < 128 && !(*unit as u8).is_ascii_alphanumeric()
                    && !matches!(*unit as u8, b'_' | b'-' | b'#')) {
                    return Err(super::xml_parser_exception("unterminated entity ref"));
                }
                let hexadecimal = code.get(1) == Some(&u16::from(b'x'));
                let digits = &code[if hexadecimal { 2 } else { 1 }..];
                let number = native_decimal_parse::i32_radix_from_utf16(digits,
                    if hexadecimal { 16 } else { 10 });
                let point = number.filter(|point| (0..=0x10ffff).contains(point));
                let Some(point) = point else {
                    let mut message: Vec<u16> = "Invalid character reference: &".to_utf16_vec();
                    message.extend_from_slice(&code);
                    return Err(super::produced_utf16(super::FileException::XmlPullParser, message));
                };
                // StringBuilder.appendCodePoint deliberately accepts NUL and isolated
                // surrogate code points; Expat's XML character validity is not this check.
                let units = if point <= 0xffff { vec![point as u16] } else {
                    let point = point as u32 - 0x10000;
                    vec![0xd800 | (point >> 10) as u16, 0xdc00 | (point & 0x3ff) as u16]
                };
                self.marker(units, output);
                at = end + 1;
            } else if input[at..].starts_with(OPEN.to_string().as_bytes()) {
                self.marker(vec![OPEN as u16], output); at += OPEN.len_utf8();
            } else if input[at..].starts_with(CLOSE.to_string().as_bytes()) {
                self.marker(vec![CLOSE as u16], output); at += CLOSE.len_utf8();
            } else { output.push(input[at]); at += 1; }
        }
        Ok(())
    }

    fn literal(&mut self, input: &[u8], output: &mut Vec<u8>) {
        let mut at = 0;
        while at < input.len() {
            if input[at..].starts_with(OPEN.to_string().as_bytes()) {
                self.marker(vec![OPEN as u16], output); at += OPEN.len_utf8();
            } else if input[at..].starts_with(CLOSE.to_string().as_bytes()) {
                self.marker(vec![CLOSE as u16], output); at += CLOSE.len_utf8();
            } else { output.push(input[at]); at += 1; }
        }
    }

    /// A complete source token is staged so an incomplete numeric reference or UTF-8
    /// marker cannot be split across feeds. The same stream is read, never reopened/seeked.
    pub(super) fn feed(&mut self, bytes: &[u8], end: bool) -> (Vec<u8>, Option<io::Error>) {
        self.pending.extend_from_slice(bytes);
        let input = std::mem::take(&mut self.pending);
        let mut output = Vec::new();
        let mut at = 0;
        while at < input.len() {
            if input[at] != b'<' {
                let next = input[at..].iter().position(|byte| *byte == b'<').map(|next| at + next);
                let Some(next) = next.or_else(|| end.then_some(input.len())) else { break; };
                if let Err(error) = self.value(&input[at..next], &mut output) { return (output, Some(error)); }
                at = next;
                continue;
            }
            let rest = &input[at..];
            // Comments/CDATA/PI retain their original literal value rules. Doctype handling
            // remains in Expat; full KXml DTD compatibility is an existing unpaired boundary.
            let delimiter = if rest.starts_with(b"<!--") { Some(&b"-->"[..]) }
                else if rest.starts_with(b"<![CDATA[") { Some(&b"]]>"[..]) }
                else if rest.starts_with(b"<?") { Some(&b"?>"[..]) } else { None };
            if let Some(delimiter) = delimiter {
                let Some(last) = rest.windows(delimiter.len()).position(|window| window == delimiter) else { break; };
                let length = last + delimiter.len();
                if rest.starts_with(b"<![CDATA[") {
                    output.extend_from_slice(b"<![CDATA[");
                    self.literal(&rest[9..last], &mut output);
                    output.extend_from_slice(b"]]>");
                } else { output.extend_from_slice(&rest[..length]); }
                at += length; continue;
            }
            let mut quote = None;
            let mut brackets = 0usize;
            let mut token_end = None;
            for (index, byte) in rest.iter().copied().enumerate().skip(1) {
                if let Some(delimiter) = quote {
                    if byte == delimiter { quote = None; }
                } else {
                    match byte {
                        b'\'' | b'"' => quote = Some(byte),
                        b'[' => brackets += 1,
                        b']' => brackets = brackets.saturating_sub(1),
                        b'>' if brackets == 0 => { token_end = Some(index + 1); break; },
                        _ => {},
                    }
                }
            }
            let Some(length) = token_end else { break; };
            let token = &rest[..length];
            if token.starts_with(b"<!") || token.starts_with(b"</") {
                output.extend_from_slice(token);
            } else {
                let mut copied = 0;
                let mut cursor = 0;
                while cursor < token.len() {
                    let byte = token[cursor];
                    if byte == b'\'' || byte == b'"' {
                        let last = token[cursor + 1..].iter().position(|candidate| *candidate == byte)
                            .expect("complete quoted start token") + cursor + 1;
                        output.extend_from_slice(&token[copied..=cursor]);
                        if let Err(error) = self.value(&token[cursor + 1..last], &mut output) {
                            return (output, Some(error));
                        }
                        output.push(byte); cursor = last + 1; copied = cursor;
                    } else { cursor += 1; }
                }
                output.extend_from_slice(&token[copied..]);
            }
            at += length;
        }
        // On EOF, unfinished syntax still goes to Expat's original incomplete-token error.
        if end { output.extend_from_slice(&input[at..]); }
        else { self.pending.extend_from_slice(&input[at..]); }
        (output, None)
    }

    /// Returns code units and the consumed UTF-8 prefix. Character callbacks can split a
    /// parser-local marker; those bytes remain with this same Cursor until the next callback.
    pub(super) fn decode(&self, input: &str, complete: bool) -> (Vec<u16>, usize) {
        let mut output = Vec::new();
        let mut at = 0;
        while at < input.len() {
            if input[at..].starts_with(OPEN) {
                let rest = &input[at + OPEN.len_utf8()..];
                let Some(last) = rest.find(CLOSE) else {
                    if !complete { break; }
                    output.extend(input[at..].encode_utf16()); return (output, input.len());
                };
                if let Some(value) = rest[..last].parse::<usize>().ok().and_then(|index| self.values.get(index)) {
                    output.extend_from_slice(value);
                    at += OPEN.len_utf8() + last + CLOSE.len_utf8();
                    continue;
                }
            }
            let character = input[at..].chars().next().expect("UTF-8 character boundary");
            output.extend(character.encode_utf16(&mut [0; 2]).iter().copied());
            at += character.len_utf8();
        }
        (output, at)
    }
}
