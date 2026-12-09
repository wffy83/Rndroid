// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: GPL-2.0-only WITH Classpath-exception-2.0
//! Original java.io.Data{Input,Output}Stream modified UTF-8 codec, shared with
//! modules-utils.ModifiedUtf8. This is the existing Core algorithm extracted
//! from the two stream owners; allocation and stream side effects stay there.

#[cfg(not(native_framework_libcore))]
extern crate self as native_modified_utf8;

/// Malformed-sequence position, before either original producer renders its message.
#[derive(Clone, Copy, Debug)]
pub struct Malformed {
    at: usize,
    width: usize,
    partial: bool,
}
impl Malformed {
    /// DataInputStream's original UTFDataFormatException diagnostic.
    pub fn data_input_message(self) -> String {
        if self.partial {
            "malformed input: partial character at end".into()
        } else {
            format!(
                "malformed input around byte {}",
                self.at + if self.width > 1 { 2 } else { 0 }
            )
        }
    }
    /// modules-utils.ModifiedUtf8's original UTFDataFormatException diagnostic.
    pub fn modified_utf8_message(self) -> String {
        match (self.width, self.partial) {
            (2, true) => format!("bad second byte at {}", self.at + 1),
            (2, false) => format!("bad second byte at {}", self.at + 1),
            (3, true) => format!("bad third byte at {}", self.at + 2),
            (3, false) => format!("bad second or third byte at {}", self.at + 1),
            _ => format!("bad byte at {}", self.at),
        }
    }
}
impl std::fmt::Display for Malformed {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        output.write_str(&self.modified_utf8_message())
    }
}
impl std::error::Error for Malformed {}

/// Complete byte count, excluding any wire length and terminating NUL.
pub fn count_bytes(units: &[u16]) -> usize {
    units
        .iter()
        .map(|&unit| {
            if (1..=0x7f).contains(&unit) {
                1
            } else if unit > 0x7ff {
                3
            } else {
                2
            }
        })
        .sum()
}

/// Encodes to a destination covering count_bytes(units), preserving unpaired surrogates.
pub fn encode_into(units: &[u16], output: &mut [u8]) -> usize {
    let mut at = 0;
    for &unit in units {
        if (1..=0x7f).contains(&unit) {
            output[at] = unit as u8;
            at += 1;
        } else if unit > 0x7ff {
            output[at] = (0xe0 | ((unit >> 12) & 0x0f)) as u8;
            output[at + 1] = (0x80 | ((unit >> 6) & 0x3f)) as u8;
            output[at + 2] = (0x80 | (unit & 0x3f)) as u8;
            at += 3;
        } else {
            output[at] = (0xc0 | ((unit >> 6) & 0x1f)) as u8;
            output[at + 1] = (0x80 | (unit & 0x3f)) as u8;
            at += 2;
        }
    }
    at
}

/// Decodes to a destination covering bytes.len(). Permitted zero/overlong/surrogate
/// units follow the original Java codec; four-byte sequences remain malformed.
pub fn decode_into(bytes: &[u8], output: &mut [u16]) -> Result<usize, Malformed> {
    let mut at = 0;
    let mut chars = 0;
    while at < bytes.len() {
        let first = bytes[at];
        let (unit, width) = if first < 0x80 {
            (first as u16, 1)
        } else if first & 0xe0 == 0xc0 {
            if at + 2 > bytes.len() {
                return Err(Malformed {
                    at,
                    width: 2,
                    partial: true,
                });
            }
            let second = bytes[at + 1];
            if second & 0xc0 != 0x80 {
                return Err(Malformed {
                    at,
                    width: 2,
                    partial: false,
                });
            }
            ((((first & 0x1f) as u16) << 6) | (second & 0x3f) as u16, 2)
        } else if first & 0xf0 == 0xe0 {
            if at + 3 > bytes.len() {
                return Err(Malformed {
                    at,
                    width: 3,
                    partial: true,
                });
            }
            let second = bytes[at + 1];
            let third = bytes[at + 2];
            if second & 0xc0 != 0x80 || third & 0xc0 != 0x80 {
                return Err(Malformed {
                    at,
                    width: 3,
                    partial: false,
                });
            }
            (
                (((first & 0x0f) as u16) << 12)
                    | (((second & 0x3f) as u16) << 6)
                    | (third & 0x3f) as u16,
                3,
            )
        } else {
            return Err(Malformed {
                at,
                width: 1,
                partial: false,
            });
        };
        output[chars] = unit;
        chars += 1;
        at += width;
    }
    Ok(chars)
}
