// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original InputStreamReader / sun.nio.cs.StreamDecoder. The same conversion
//! state machine serves scoped FileReader/Files and KXml's actual named input.
//! No converter or Charset metadata cache is copied into its consumers.
#![allow(missing_docs)] // Only the actual original Reader/InputStream projections are public.

#[cfg(native_core_oj_image)]
use crate::native_core_oj as core_oj_root;
#[cfg(not(native_core_oj_image))]
use crate as core_oj_root;
#[cfg(native_core_oj_image)]
use core_oj_root::native_core_libart;
#[cfg(all(target_os = "android", not(native_core_oj_image)))]
use native_core_oj::native_core_libart;
use core_oj_root::native_buffered_input_stream::InputStream;
use crate::native_byte_array_storage::ByteArray;
use crate::native_char_array_storage::CharArray;
use crate::native_charset_decoder::{CoderResult, Decoder};
pub use native_core_libart::native_streams::Reader;
use native_handler_runtime::CallbackFailure;
use native_throwable_sdk as throwable;
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    sync::Arc,
};
type Result<T> = std::result::Result<T, CallbackFailure>;
fn text(value: &str) -> Vec<u16> {
    value.encode_utf16().collect()
}
fn decoder_failure(error: crate::native_charset_encoder::Error) -> CallbackFailure {
    let readout = error.readout();
    let original = error.into_original();
    unsafe {
        CallbackFailure::from_uncaught(native_thread_abi::UncaughtFailure {
            error: native_thread_abi::Failure {
                payload: original.payload,
                destroy: original.destroy,
                describe: original.describe,
            },
            thread_death: readout.operations.thread_death,
            print_stack: None,
            readout,
        })
    }
}
struct Fields {
    decoder: Decoder,
    position: i32,
    limit: i32,
    needs_flush: bool,
    leftover: Option<u16>,
}
/// One original StreamDecoder's state. Utf8ReadState retains the existing scoped
/// Rust name; named InputStreamReader uses this very same state and algorithm.
/// - fields.decoder / owned same shared ICU converter / pending coding and replacement state / state release.
/// - bytes / owned same fixed byte[] / original ByteBuffer backing, including input aliases / final array holder.
/// - fields / owned primitives / byte cursor, leftover and flush / state release.
/// Short primitive loans never span an input/ready callback or error construction.
pub struct Utf8ReadState {
    fields: RefCell<Fields>,
    bytes: ByteArray,
    report: bool,
}
trait Target {
    fn len(&self) -> i32;
    fn put(&mut self, index: i32, value: u16) -> Result<()>;
    fn convert(
        &mut self,
        decode: &mut Decoder,
        bytes: &ByteArray,
        limit: i32,
        position: i32,
        offset: i32,
        end: bool,
    ) -> CoderResult;
    fn flush(&mut self, decode: &mut Decoder, offset: i32) -> CoderResult;
}
struct Slice<'a>(&'a mut [u16]);
impl Target for Slice<'_> {
    fn len(&self) -> i32 {
        self.0.len() as i32
    }
    fn put(&mut self, index: i32, value: u16) -> Result<()> {
        self.0[index as usize] = value;
        Ok(())
    }
    fn convert(
        &mut self,
        decode: &mut Decoder,
        bytes: &ByteArray,
        limit: i32,
        position: i32,
        offset: i32,
        end: bool,
    ) -> CoderResult {
        bytes.with_bytes(|bytes| unsafe {
            decode.decode(
                bytes.as_ptr(),
                limit,
                position,
                self.0.as_mut_ptr(),
                self.0.len() as i32,
                offset,
                end,
            )
        })
    }
    fn flush(&mut self, decode: &mut Decoder, offset: i32) -> CoderResult {
        unsafe { decode.flush(self.0.as_mut_ptr(), self.0.len() as i32, offset) }
    }
}
struct Array<'a> {
    array: &'a CharArray,
    offset: i32,
    count: i32,
}
impl Target for Array<'_> {
    fn len(&self) -> i32 {
        self.count
    }
    fn put(&mut self, index: i32, value: u16) -> Result<()> {
        self.array.set(self.offset + index, value)
    }
    fn convert(
        &mut self,
        decode: &mut Decoder,
        bytes: &ByteArray,
        limit: i32,
        position: i32,
        offset: i32,
        end: bool,
    ) -> CoderResult {
        bytes.with_bytes(|bytes| {
            self.array.with_units_mut(|chars| unsafe {
                decode.decode(
                    bytes.as_ptr(),
                    limit,
                    position,
                    chars.as_mut_ptr().add(self.offset as usize),
                    self.count,
                    offset,
                    end,
                )
            })
        })
    }
    fn flush(&mut self, decode: &mut Decoder, offset: i32) -> CoderResult {
        self.array.with_units_mut(|chars| unsafe {
            decode.flush(
                chars.as_mut_ptr().add(self.offset as usize),
                self.count,
                offset,
            )
        })
    }
}
struct SubTarget<'a> {
    target: &'a mut dyn Target,
    start: i32,
}
impl Target for SubTarget<'_> {
    fn len(&self) -> i32 {
        self.target.len() - self.start
    }
    fn put(&mut self, index: i32, value: u16) -> Result<()> {
        self.target.put(self.start + index, value)
    }
    fn convert(
        &mut self,
        decode: &mut Decoder,
        bytes: &ByteArray,
        limit: i32,
        position: i32,
        offset: i32,
        end: bool,
    ) -> CoderResult {
        let mut result =
            self.target
                .convert(decode, bytes, limit, position, self.start + offset, end);
        result.output -= self.start;
        result
    }
    fn flush(&mut self, decode: &mut Decoder, offset: i32) -> CoderResult {
        let mut result = self.target.flush(decode, self.start + offset);
        result.output -= self.start;
        result
    }
}
impl Utf8ReadState {
    /// Original fixed UTF-8 REPORT (Files) or REPLACE (FileReader) constructor.
    pub fn new(report: bool) -> Result<Self> {
        let decoder = unsafe {
            if report {
                Decoder::new_report_typed(b"UTF-8\0".as_ptr().cast())
            } else {
                Decoder::new_replace_typed(b"UTF-8\0".as_ptr().cast())
            }
        }
        .map_err(decoder_failure)?;
        Self::from_decoder(decoder, report)
    }
    fn from_decoder(decoder: Decoder, report: bool) -> Result<Self> {
        Ok(Self {
            fields: RefCell::new(Fields {
                decoder,
                position: 0,
                limit: 0,
                needs_flush: false,
                leftover: None,
            }),
            bytes: ByteArray::new(8192).map_err(|_| throwable::out_of_memory_failure())?,
            report,
        })
    }
    fn in_ready(&self, ready: &mut dyn FnMut() -> Result<bool>) -> Result<bool> {
        match ready() {
            Ok(value) => Ok(value),
            Err(error)
                if throwable::has_catch_membership(
                    &error,
                    throwable::CatchMembership::IOException,
                ) =>
            {
                Ok(false)
            }
            Err(error) => Err(error),
        }
    }
    fn check(&self, result: &CoderResult, end: bool) -> Result<()> {
        // check_result can construct an original failure; no field/array loan is live.
        let kind = result.kind;
        if kind == 4 {
            return Err(decoder_failure(
                unsafe {
                    crate::native_charset_encoder::Error::icu(
                        native_core_icu4j::native_icu_charset_decoder_owner::decode_failure(
                            result.detail,
                        ),
                    )
                }
                .malfunction(),
            ));
        }
        if kind == 5 {
            return Err(decoder_failure(
                crate::native_charset_encoder::Error::illegal_state(
                    result.detail,
                    if end { 2 } else { 1 },
                ),
            ));
        }
        if self.report && (kind == 2 || kind == 3) {
            return Err(unsafe {
                throwable::constructor_failure(crate::native_throwable_sdk_owner::io_subclass_message(
                    if kind == 2 {
                        "java.nio.charset.MalformedInputException"
                    } else {
                        "java.nio.charset.UnmappableCharacterException"
                    },
                    Some(&text(&format!("Input length = {}", result.detail))),
                ))
            });
        }
        if kind > 1 {
            return Err(CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "REPLACE CharsetDecoder returned an unhandled coding result",
            )));
        }
        Ok(())
    }
    fn read_bytes(&self, read: &mut dyn FnMut(&ByteArray, i32) -> Result<i32>) -> Result<i32> {
        let remaining = {
            let f = self.fields.borrow();
            f.limit - f.position
        };
        let position = self.fields.borrow().position;
        self.bytes
            .copy_from(0, Some(&self.bytes), position, remaining)
            .map_err(|_| throwable::index_out_of_bounds_failure())?;
        // ByteBuffer.compact() publishes position=remaining, limit=capacity.
        {
            let mut f = self.fields.borrow_mut();
            f.position = remaining;
            f.limit = self.bytes.len();
        }
        let result = read(&self.bytes, remaining);
        let result = match result {
            Ok(count) if count >= 0 => {
                if count == 0 {
                    Err(throwable::io_message(Some(&text(
                        "Underlying input stream returned zero bytes",
                    ))))
                } else {
                    let next = remaining.wrapping_add(count);
                    if next < 0 || next > self.fields.borrow().limit {
                        Err(throwable::illegal_argument_message(Some(&text(&format!(
                            "Bad position {next}/{}",
                            self.fields.borrow().limit
                        )))))
                    } else {
                        self.fields.borrow_mut().position = next;
                        Ok(count)
                    }
                }
            }
            other => other,
        };
        // Original finally flip, also after an input/read or position failure.
        {
            let mut f = self.fields.borrow_mut();
            f.limit = f.position;
            f.position = 0;
        }
        result.map(|count| {
            if count < 0 {
                count
            } else {
                self.fields.borrow().limit
            }
        })
    }
    fn impl_read(
        &self,
        output: &mut dyn Target,
        read: &mut dyn FnMut(&ByteArray, i32) -> Result<i32>,
        ready: &mut dyn FnMut() -> Result<bool>,
    ) -> Result<i32> {
        if self.fields.borrow().needs_flush {
            let result = {
                let mut f = self.fields.borrow_mut();
                output.flush(&mut f.decoder, 0)
            };
            self.check(&result, true)?;
            return Ok(if result.kind == 0 && result.output == 0 {
                -1
            } else {
                result.output
            });
        }
        let mut eof = false;
        let mut count = 0;
        loop {
            let result = {
                let mut f = self.fields.borrow_mut();
                let (limit, position) = (f.limit, f.position);
                let result =
                    output.convert(&mut f.decoder, &self.bytes, limit, position, count, eof);
                f.position = result.input;
                result
            };
            count = result.output;
            self.check(&result, eof)?;
            if result.kind == 1 {
                break;
            }
            if eof || count == output.len() {
                break;
            }
            if count > 0 && !self.in_ready(ready)? {
                break;
            }
            if self.read_bytes(read)? < 0 {
                eof = true;
            }
        }
        if eof {
            let result = {
                let mut f = self.fields.borrow_mut();
                output.flush(&mut f.decoder, count)
            };
            count = result.output;
            if result.kind == 1 {
                self.fields.borrow_mut().needs_flush = true;
                return Ok(count);
            }
            self.fields.borrow_mut().decoder.reset();
            self.check(&result, true)?;
        }
        Ok(if count == 0 && eof { -1 } else { count })
    }
    fn read_one(
        &self,
        read: &mut dyn FnMut(&ByteArray, i32) -> Result<i32>,
        ready: &mut dyn FnMut() -> Result<bool>,
    ) -> Result<i32> {
        if let Some(c) = self.fields.borrow_mut().leftover.take() {
            return Ok(i32::from(c));
        }
        let mut pair = [0; 2];
        let count = self.read_target(&mut Slice(&mut pair), read, ready)?;
        if count == -1 {
            return Ok(-1);
        }
        if count == 2 {
            self.fields.borrow_mut().leftover = Some(pair[1]);
        }
        Ok(i32::from(pair[0]))
    }
    /// Original ready predicate, including its IOException-only availability catch.
    pub fn ready(&self, ready: &mut dyn FnMut() -> Result<bool>) -> Result<bool> {
        let immediate = {
            let f = self.fields.borrow();
            f.leftover.is_some() || f.position < f.limit
        };
        Ok(immediate || self.in_ready(ready)?)
    }
    fn has_bytes(&self) -> bool {
        let f = self.fields.borrow();
        f.position < f.limit
    }
    fn read_target(
        &self,
        output: &mut dyn Target,
        read: &mut dyn FnMut(&ByteArray, i32) -> Result<i32>,
        ready: &mut dyn FnMut() -> Result<bool>,
    ) -> Result<i32> {
        if output.len() == 0 {
            return Ok(0);
        }
        let mut count = 0;
        let leftover = { self.fields.borrow_mut().leftover.take() };
        if let Some(c) = leftover {
            output.put(0, c)?;
            count = 1;
            if output.len() == 1 || !(self.has_bytes() || self.in_ready(ready)?) {
                return Ok(1);
            }
        }
        if output.len() - count == 1 {
            let c = self.read_one(read, ready)?;
            if c < 0 {
                return Ok(if count == 0 { -1 } else { count });
            }
            output.put(count, c as u16)?;
            return Ok(count + 1);
        }
        Ok(count
            + self.impl_read(
                &mut SubTarget {
                    target: output,
                    start: count,
                },
                read,
                ready,
            )?)
    }
    /// Existing scoped FileReader/Files primitive reader. Its private byte[]
    /// never escapes, and its syscall closure cannot reenter this &mut state.
    pub fn read(
        &mut self,
        output: &mut [u16],
        read: &mut dyn FnMut(&mut [u8], usize) -> Result<i32>,
        ready: &mut dyn FnMut() -> Result<bool>,
    ) -> Result<i32> {
        if output.len() > i32::MAX as usize {
            return Err(throwable::index_out_of_bounds_failure());
        }
        self.read_target(
            &mut Slice(output),
            &mut |bytes, offset| bytes.with_bytes_mut(|bytes| read(bytes, offset as usize)),
            ready,
        )
    }
}
/// Existing scoped FileReader; original input remains a synchronous loan.
/// - input / external borrow / same original stream / explicit read/close scope.
/// - decode / owned same StreamDecoder / conversion state / reader release.
pub struct InputStreamReader<'a> {
    input: &'a dyn InputStream,
    decode: Utf8ReadState,
    open: bool,
}
impl<'a> InputStreamReader<'a> {
    /// # Safety
    /// Preserve the original input's Native mapping/alias conditions through IO.
    pub unsafe fn new(input: &'a dyn InputStream) -> Result<Self> {
        Ok(Self {
            input,
            decode: Utf8ReadState::new(false)?,
            open: true,
        })
    }
    fn ensure_open(&self) -> Result<()> {
        if self.open {
            Ok(())
        } else {
            Err(throwable::io_message(Some(&text("Stream closed"))))
        }
    }
}
impl Reader for InputStreamReader<'_> {
    fn read(&mut self, output: &mut [u16]) -> Result<i32> {
        self.ensure_open()?;
        let input = self.input;
        self.decode.read(
            output,
            &mut |bytes, offset| unsafe {
                input.read(
                    bytes.as_mut_ptr(),
                    bytes.len(),
                    offset as i32,
                    (bytes.len() - offset) as i32,
                )
            },
            &mut || input.available().map(|count| count > 0),
        )
    }
    fn close(&mut self) -> Result<()> {
        if !self.open {
            return Ok(());
        }
        self.input.close()?;
        self.open = false;
        Ok(())
    }
}
/// Named InputStreamReader folded into its original StreamDecoder. The same
/// input and original arrays escape through their actual virtual operations.
/// - input / owned original InputStream / read,available and explicit close / reader's final holder, without implicit close.
/// - decode / owned same shared StreamDecoder / buffering,EOF/replacement / reader release.
/// - lock / owned original private Reader.lock / reentrant operations / reader release.
pub struct NamedReader {
    input: Rc<dyn native_core_libart::native_kxml::parser::ByteInput>,
    decode: Utf8ReadState,
    open: Cell<bool>,
    lock: native_monitor_client::Monitor,
}
impl NamedReader {
    /// Same isSupported/forName/newDecoder factory; decode-only ICU charsets do
    /// not construct an encoder, and illegal/unsupported names retain the
    /// original UnsupportedEncodingException conversion and construction error.
    pub fn new(
        input: Rc<dyn native_core_libart::native_kxml::parser::ByteInput>,
        name: &[u16],
    ) -> Result<Self> {
        let canonical = match crate::native_charset_encoder::input_charset_name(name) {
            Ok(Some(name)) => name,
            Ok(None) => return Err(unsupported(name)),
            Err(crate::native_charset_encoder::NameError::IllegalName(error)) => {
                drop(error);
                return Err(unsupported(name));
            }
            Err(
                crate::native_charset_encoder::NameError::Unsupported(error)
                | crate::native_charset_encoder::NameError::Other(error),
            ) => return Err(decoder_failure(error)),
        };
        let decoder =
            unsafe { Decoder::new_replace_typed(canonical.as_ptr()) }.map_err(decoder_failure)?;
        Ok(Self {
            input,
            decode: Utf8ReadState::from_decoder(decoder, false)?,
            open: Cell::new(true),
            lock: native_monitor_client::Monitor::new(),
        })
    }
    fn ensure_open(&self) -> Result<()> {
        if self.open.get() {
            Ok(())
        } else {
            Err(throwable::io_message(Some(&text("Stream closed"))))
        }
    }
    /// # Safety
    /// The same actual stream and array aliases remain serialized through IO.
    pub unsafe fn read_chars(&self, output: Option<&CharArray>, off: i32, len: i32) -> Result<i32> {
        let _lock = self.lock.enter();
        self.ensure_open()?;
        // StreamDecoder's short-circuit off < 0 precedes cbuf.length.
        if off < 0 {
            return Err(throwable::index_out_of_bounds_failure());
        }
        let output = output.ok_or_else(throwable::null_pointer_failure)?;
        if off > output.len()
            || len < 0
            || off.wrapping_add(len) > output.len()
            || off.wrapping_add(len) < 0
        {
            return Err(throwable::index_out_of_bounds_failure());
        }
        self.decode.read_target(
            &mut Array {
                array: output,
                offset: off,
                count: len,
            },
            &mut |bytes, offset| self.input.read_array(bytes, offset, bytes.len() - offset),
            &mut || self.input.available().map(|count| count > 0),
        )
    }
    pub fn close(&self) -> Result<()> {
        let _lock = self.lock.enter();
        if !self.open.get() {
            return Ok(());
        }
        self.input.close()?;
        self.open.set(false);
        Ok(())
    }
}
fn unsupported(name: &[u16]) -> CallbackFailure {
    unsafe {
        throwable::constructor_failure(crate::native_throwable_sdk_owner::io_subclass_message(
            "java.io.UnsupportedEncodingException",
            Some(name),
        ))
    }
}
/// Same original Core Reader argument projected to KXml. This adapter owns no IO state.
/// - reader / owned same actual Reader / read/close dispatch / projection's final holder.
/// - describe / owned original receiver diagnostic callable / actual toString dispatch / projection's final holder; never captures its owning parser.
pub struct XmlReader {
    pub reader: Arc<dyn core_oj_root::native_print_writer::reader::Reader>,
    pub describe: Rc<dyn Fn() -> Result<Option<Arc<[u16]>>>>,
}
impl native_core_libart::native_kxml::parser::Reader for XmlReader {
    unsafe fn read(&self, array: &CharArray, offset: i32, count: i32) -> Result<i32> {
        self.reader.read_chars(Some(array), offset, count)
    }
    fn close(&self) -> Result<()> {
        self.reader.close()
    }
    fn description(&self) -> Result<Option<Arc<[u16]>>> {
        (self.describe)()
    }
}
impl native_core_libart::native_kxml::parser::Reader for NamedReader {
    unsafe fn read(&self, array: &CharArray, offset: i32, count: i32) -> Result<i32> {
        self.read_chars(Some(array), offset, count)
    }
    fn close(&self) -> Result<()> {
        NamedReader::close(self)
    }
    fn description(&self) -> Result<Option<Arc<[u16]>>> {
        Ok(Some(Arc::from(text("Native java.io.InputStreamReader"))))
    }
}
/// Actual InputStream argument for the one fixed InputStreamReader constructor.
/// input / owned same actual InputStream / original constructor and BOM sniff / final argument holder.
pub struct XmlByteInput(pub Arc<dyn InputStream>);
unsafe impl native_core_libart::native_kxml::parser::ByteInput for XmlByteInput {
    unsafe fn read_byte(&self) -> Result<i32> {
        self.0.read_one()
    }
    unsafe fn read_array(&self, array: &ByteArray, offset: i32, count: i32) -> Result<i32> {
        self.0.read_array(Some(array), offset, count)
    }
    fn available(&self) -> Result<i32> {
        self.0.available()
    }
    fn close(&self) -> Result<()> {
        self.0.close()
    }
    fn open_reader(
        &self,
        name: &[u16],
    ) -> Result<std::rc::Rc<dyn native_core_libart::native_kxml::parser::Reader>> {
        Ok(std::rc::Rc::new(NamedReader::new(
            Rc::new(XmlByteInput(self.0.clone())),
            name,
        )?))
    }
}
