// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original Properties.load0, byte LineReader and loadConvert. Input is Latin-1, not UTF-8.
use crate::native_properties_abi::{Read, Failure};
use std::ffi::c_void;

pub(super) enum Error { Read(Failure), Malformed, Bounds, Allocation, ReaderContract }
fn zeroed<T: Default + Clone>(length: usize) -> Result<Vec<T>, Error> {
    let mut result = Vec::new();
    result.try_reserve_exact(length).map_err(|_| Error::Allocation)?;
    result.resize(length, T::default());
    Ok(result)
}
// This path receives only unsigned InputStream bytes before loadConvert. Character's
// original <0x1000 fast path therefore completely determines whitespace here.
fn whitespace(c: u16) -> bool { (9..=13).contains(&c) || (28..=32).contains(&c) }

struct LineReader {
    line: Vec<u16>, bytes: Vec<u8>, offset: usize, limit: usize,
    context: *mut c_void, read: Read,
}
impl LineReader {
    fn new(context: *mut c_void, read: Read) -> Result<Self, Error> {
        // Original field initializer precedes constructor's input-buffer allocation.
        let line = zeroed(1024)?;
        let bytes = zeroed(8192)?;
        Ok(Self { line, bytes, offset: 0, limit: 0, context, read })
    }
    fn refill(&mut self) -> Result<bool, Error> {
        let result = unsafe { (self.read)(self.context, self.bytes.as_mut_ptr(), self.bytes.len()) };
        if !result.failure.payload.is_null() { return Err(Error::Read(result.failure)); }
        self.offset = 0;
        if result.count < -1 || result.count > self.bytes.len() as i32 {
            return Err(Error::ReaderContract);
        }
        self.limit = result.count.max(0) as usize;
        Ok(result.count > 0)
    }
    fn line(&mut self) -> Result<Option<usize>, Error> {
        let mut len = 0;
        let (mut skip_white, mut comment, mut new_line) = (true, false, true);
        let (mut appended_begin, mut backslash, mut skip_lf) = (false, false, false);
        loop {
            if self.offset >= self.limit && !self.refill()? {
                if len == 0 || comment { return Ok(None); }
                return Ok(Some(len - usize::from(backslash)));
            }
            let c = self.bytes[self.offset] as u16;
            self.offset += 1;
            if skip_lf {
                skip_lf = false;
                if c == 10 { continue; }
            }
            if skip_white {
                if whitespace(c) { continue; }
                if !appended_begin && (c == 13 || c == 10) { continue; }
                skip_white = false;
                appended_begin = false;
            }
            if new_line {
                new_line = false;
                if c == 35 || c == 33 { comment = true; continue; }
            }
            if c != 10 && c != 13 {
                *self.line.get_mut(len).ok_or(Error::Bounds)? = c;
                len += 1;
                // Original grows immediately on filling the last slot, not on the next write.
                if len == self.line.len() {
                    let new_len = self.line.len().saturating_mul(2).min(i32::MAX as usize);
                    self.line.try_reserve_exact(new_len - len).map_err(|_| Error::Allocation)?;
                    self.line.resize(new_len, 0);
                }
                backslash = if c == 92 { !backslash } else { false };
            } else {
                if comment || len == 0 {
                    comment = false; new_line = true; skip_white = true; len = 0;
                    continue;
                }
                // Even a noncontinued line performs this refill BEFORE load0 parses/puts it.
                if self.offset >= self.limit && !self.refill()? {
                    return Ok(Some(len - usize::from(backslash)));
                }
                if backslash {
                    len -= 1; skip_white = true; appended_begin = true; backslash = false;
                    if c == 13 { skip_lf = true; }
                } else { return Ok(Some(len)); }
            }
        }
    }
}

fn convert(input: &[u16], mut off: usize, len: usize, scratch: &mut [u16])
    -> Result<Vec<u16>, Error> {
    let mut expanded;
    let output = if scratch.len() < len {
        expanded = zeroed(len.saturating_mul(2).min(i32::MAX as usize))?;
        &mut expanded[..]
    } else { scratch };
    let end = off + len;
    let mut used = 0;
    while off < end {
        let mut c = *input.get(off).ok_or(Error::Bounds)?;
        off += 1;
        if c == 92 {
            c = *input.get(off).ok_or(Error::Bounds)?;
            off += 1;
            if c == 117 {
                c = 0;
                for _ in 0..4 {
                    // AOSP indexes the full reusable lineBuf, not the logical-line subspan.
                    let digit = *input.get(off).ok_or(Error::Bounds)?;
                    off += 1;
                    let digit = match digit {
                        48..=57 => digit - 48,
                        97..=102 => digit - 97 + 10,
                        65..=70 => digit - 65 + 10,
                        _ => return Err(Error::Malformed),
                    };
                    c = (c << 4) + digit;
                }
            } else {
                c = match c { 116 => 9, 114 => 13, 110 => 10, 102 => 12, _ => c };
            }
        }
        output[used] = c;
        used += 1;
    }
    let mut value = Vec::new();
    value.try_reserve_exact(used).map_err(|_| Error::Allocation)?;
    value.extend_from_slice(&output[..used]);
    Ok(value)
}

pub(super) fn load(context: *mut c_void, read: Read,
    mut put: impl FnMut(Vec<u16>, Vec<u16>) -> Result<(), Error>) -> Result<(), Error> {
    let mut reader = LineReader::new(context, read)?;
    let mut scratch = zeroed(1024)?;
    while let Some(limit) = reader.line()? {
        let (mut key_len, mut value_start, mut has_sep, mut backslash) = (0, limit, false, false);
        while key_len < limit {
            let c = reader.line[key_len];
            if (c == 61 || c == 58) && !backslash {
                value_start = key_len + 1; has_sep = true; break;
            } else if whitespace(c) && !backslash {
                value_start = key_len + 1; break;
            }
            backslash = if c == 92 { !backslash } else { false };
            key_len += 1;
        }
        while value_start < limit {
            let c = reader.line[value_start];
            if !whitespace(c) {
                if !has_sep && (c == 61 || c == 58) { has_sep = true; }
                else { break; }
            }
            value_start += 1;
        }
        let key = convert(&reader.line, 0, key_len, &mut scratch)?;
        let value = convert(&reader.line, value_start, limit - value_start, &mut scratch)?;
        put(key, value)?;
    }
    Ok(())
}
