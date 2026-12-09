// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The original KXml setInput(InputStream, null) selection and its InputStreamReader.
//! No resolvePullParser sniff, reopen, close, or second input cursor is introduced.
use super::FileInput;
use std::{collections::VecDeque, ffi::CString, io::{self, Read}};

/// - stream / same original shared stream / decoder's cursor input / parser drop;
///   the enclosing caller retains the original close/finally obligation.
pub(super) struct Input {
    stream: Box<dyn FileInput>,
    decoder: crate::native_charset_decoder::Decoder,
    bytes: [u8; 8192],
    position: usize,
    limit: usize,
    eof: bool,
    flushed: bool,
    output: VecDeque<u8>,
    pending_lead: Option<u16>,
}

#[derive(Debug)]
struct UnpairedConversion(i32);
impl std::fmt::Display for UnpairedConversion {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(out, "InputStreamReader original charset failure is not paired: {}", self.0)
    }
}
impl std::error::Error for UnpairedConversion {}
fn unpaired(code: i32) -> io::Error { io::Error::new(io::ErrorKind::Unsupported, UnpairedConversion(code)) }

fn read_byte(input: &dyn FileInput) -> io::Result<Option<u8>> {
    let mut byte = [0];
    input.read_bytes(&mut byte).map(|count| (count >= 0).then_some(byte[0]))
        .map_err(super::file_stream::Error::into_io)
}

fn unsupported(name: &str) -> io::Error {
    let mut failure = super::produced_class(super::FileException::Io,
        "java.io.UnsupportedEncodingException", name.to_owned(), None);
    // KXml concatenates e.toString, while the actual Throwable message is only the name.
    failure.get_mut().unwrap().downcast_mut::<super::ProducedException>().unwrap()
        .diagnostic = Some(format!("java.io.UnsupportedEncodingException: {name}"));
    failure
}

impl Input {
    pub(super) fn new(stream: Box<dyn FileInput>) -> io::Result<Self> {
        // KXml reads four single bytes, then only the ASCII declaration through '>'.
        // Unlike the explicit-UTF8 entry, it does not fill the Reader buffer in setInput.
        let mut prefix = Vec::<u16>::new();
        let mut first = 0u32;
        while prefix.len() < 4 {
            let Some(byte) = read_byte(stream.as_ref())? else { break; };
            first = (first << 8) | u32::from(byte);
            prefix.push(u16::from(byte));
        }
        let mut encoding = None;
        if prefix.len() == 4 {
            match first {
                0x0000feff => { encoding = Some("UTF-32BE".to_owned()); prefix.clear(); },
                0xfffe0000 => { encoding = Some("UTF-32LE".to_owned()); prefix.clear(); },
                0x0000003c => { encoding = Some("UTF-32BE".to_owned()); prefix = vec![60]; },
                0x3c000000 => { encoding = Some("UTF-32LE".to_owned()); prefix = vec![60]; },
                0x003c003f => { encoding = Some("UTF-16BE".to_owned()); prefix = vec![60, 63]; },
                0x3c003f00 => { encoding = Some("UTF-16LE".to_owned()); prefix = vec![60, 63]; },
                0x3c3f786d => {
                    while let Some(byte) = read_byte(stream.as_ref())? {
                        // KXml's fixed char buffer overrun is not converted to an encoding
                        // failure; the generic overlong-declaration branch remains unpaired.
                        if prefix.len() == 8192 { return Err(unpaired(-1)); }
                        prefix.push(u16::from(byte));
                        if byte != b'>' { continue; }
                        let declaration = String::from_utf16(&prefix).unwrap();
                        if let Some(at) = declaration.find("encoding") {
                            let rest = &declaration[at..];
                            let Some(open) = rest.find(['\'', '"']) else { return Err(unpaired(-2)); };
                            let delimiter = rest.as_bytes()[open];
                            let Some(end) = rest[open + 1..].find(delimiter as char) else { return Err(unpaired(-3)); };
                            encoding = Some(rest[open + 1..open + 1 + end].to_owned());
                        }
                        break;
                    }
                },
                _ if first & 0xffff0000 == 0xfeff0000 => {
                    encoding = Some("UTF-16BE".to_owned());
                    prefix = vec![(prefix[2] << 8) | prefix[3]];
                },
                _ if first & 0xffff0000 == 0xfffe0000 => {
                    encoding = Some("UTF-16LE".to_owned());
                    prefix = vec![(prefix[3] << 8) | prefix[2]];
                },
                _ if first & 0xffffff00 == 0xefbbbf00 => {
                    encoding = Some("UTF-8".to_owned()); prefix = vec![prefix[3]];
                },
                _ => {},
            }
        }
        let encoding = encoding.unwrap_or_else(|| "UTF-8".to_owned());
        let name = CString::new(encoding.as_bytes()).map_err(|_| unsupported(&encoding))?;
        let metadata = match native_icu_charset_factory::lookup(&name) {
            Ok(Some(metadata)) => metadata,
            Ok(None) => return Err(unsupported(&encoding)),
            // Original factory's exceptional enumeration/allocation path remains explicit;
            // it must not be fabricated into the checked unsupported-encoding catch.
            Err(native_icu_charset_factory::LookupError::Icu(failure)) => return Err(unpaired(failure.code)),
            Err(native_icu_charset_factory::LookupError::Allocation(error)) =>
                return Err(io::Error::new(io::ErrorKind::OutOfMemory, error)),
        };
        let canonical = CString::new(metadata.icu_name).expect("ICU canonical name has no NUL");
        let decoder = unsafe { native_charset_decoder::Decoder::new_replace(canonical.as_ptr()) }
            .map_err(unpaired)?;
        let mut input = Self { stream, decoder, bytes: [0; 8192], position: 0, limit: 0,
            eof: false, flushed: false, output: VecDeque::new(), pending_lead: None };
        input.append_units(&prefix, false);
        Ok(input)
    }

    fn append_units(&mut self, units: &[u16], end: bool) {
        let mut continuous = Vec::with_capacity(units.len() + 1);
        if let Some(lead) = self.pending_lead.take() { continuous.push(lead); }
        continuous.extend_from_slice(units);
        // ICU may emit a lead at the end of one CharBuffer and the trail on the next
        // read. KXml retains those adjacent units; a transport fill is not a decoder EOF.
        if !end && continuous.last().map_or(false, |unit| (0xd800..=0xdbff).contains(unit)) {
            self.pending_lead = continuous.pop();
        }
        self.output.extend(String::from_utf16_lossy(&continuous).into_bytes());
    }

    fn ready(&self) -> io::Result<bool> {
        match self.stream.available() {
            Ok(count) => Ok(count > 0),
            // StreamDecoder.inReady catches only the original IOException.
            Err(error) if error.is_io() => Ok(false),
            Err(error) => Err(error.into_io()),
        }
    }

    fn fill(&mut self) -> io::Result<()> {
        let mut chars = [0u16; 2048];
        let mut count = 0;
        loop {
            let result = unsafe { self.decoder.decode(self.bytes.as_ptr(), self.limit as i32,
                self.position as i32, chars.as_mut_ptr(), chars.len() as i32, count, self.eof) };
            self.position = result.input as usize;
            count = result.output;
            match result.kind {
                1 => break,
                0 if self.eof => {
                    let result = unsafe { self.decoder.flush(chars.as_mut_ptr(), chars.len() as i32, count) };
                    count = result.output;
                    if result.kind == 0 { self.flushed = true; }
                    else if result.kind != 1 { return Err(unpaired(result.detail)); }
                    break;
                },
                0 => {
                    if count != 0 && !self.ready()? { break; }
                    let remaining = self.limit - self.position;
                    self.bytes.copy_within(self.position..self.limit, 0);
                    self.position = 0;
                    self.limit = remaining;
                    let read = self.stream.read_bytes(&mut self.bytes[remaining..])
                        .map_err(super::file_stream::Error::into_io)?;
                    match read.cmp(&0) {
                        std::cmp::Ordering::Less => self.eof = true,
                        std::cmp::Ordering::Equal => {
                            return Err(super::produced(super::FileException::Io,
                                "Underlying input stream returned zero bytes".to_owned(), None));
                        },
                        std::cmp::Ordering::Greater => self.limit += read as usize,
                    }
                },
                _ => return Err(unpaired(result.detail)),
            }
        }
        self.append_units(&chars[..count as usize], self.flushed);
        Ok(())
    }
}

impl Read for Input {
    fn read(&mut self, output: &mut [u8]) -> io::Result<usize> {
        if output.is_empty() { return Ok(0); }
        while self.output.is_empty() && !self.flushed { self.fill()?; }
        let count = output.len().min(self.output.len());
        for byte in &mut output[..count] { *byte = self.output.pop_front().unwrap(); }
        Ok(count)
    }
}
