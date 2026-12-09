// Copyright (C) 2006 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Complete original FastXmlSerializer instance. The exclusive Native value-output
//! facade below shares this same state/algorithm; it never represents a Java array receiver.
#[cfg(native_core_oj_image)]
use crate::native_core_oj;
#[cfg(all(target_os = "android", not(native_core_oj_image)))]
use native_framework::native_core_oj;
use native_core_oj::{
    native_buffered_output_stream::{ByteArray, OutputStream},
    native_charset_encoder::{Encoder, NameError},
    native_print_writer::writer::{CharArray, Writer},
};
use native_core_oj::{native_handler_runtime::CallbackFailure, native_throwable_sdk};
use std::{
    cell::RefCell,
    io::{self, Write},
    rc::Rc,
    sync::{Arc, Mutex},
};
const CAPACITY: i32 = 32 * 1024;
const SPACE: [u16; 62] = [32; 62];
const fn ascii<const N: usize>(s: &str) -> [u16; N] {
    let mut out = [0; N];
    let mut i = 0;
    while i < N {
        out[i] = s.as_bytes()[i] as u16;
        i += 1;
    }
    out
}
macro_rules! lit {
    ($s:literal) => {{
        const UNITS: [u16; $s.len()] = ascii::<{ $s.len() }>($s);
        &UNITS
    }};
}
const ESCAPE: [Option<&[u16]>; 64] = [
    Some(lit!("&#0;")),
    Some(lit!("&#1;")),
    Some(lit!("&#2;")),
    Some(lit!("&#3;")),
    Some(lit!("&#4;")),
    Some(lit!("&#5;")),
    Some(lit!("&#6;")),
    Some(lit!("&#7;")),
    Some(lit!("&#8;")),
    Some(lit!("&#9;")),
    Some(lit!("&#10;")),
    Some(lit!("&#11;")),
    Some(lit!("&#12;")),
    Some(lit!("&#13;")),
    Some(lit!("&#14;")),
    Some(lit!("&#15;")),
    Some(lit!("&#16;")),
    Some(lit!("&#17;")),
    Some(lit!("&#18;")),
    Some(lit!("&#19;")),
    Some(lit!("&#20;")),
    Some(lit!("&#21;")),
    Some(lit!("&#22;")),
    Some(lit!("&#23;")),
    Some(lit!("&#24;")),
    Some(lit!("&#25;")),
    Some(lit!("&#26;")),
    Some(lit!("&#27;")),
    Some(lit!("&#28;")),
    Some(lit!("&#29;")),
    Some(lit!("&#30;")),
    Some(lit!("&#31;")),
    None,
    None,
    Some(lit!("&quot;")),
    None,
    None,
    None,
    Some(lit!("&amp;")),
    None,
    None,
    None,
    None,
    None,
    None,
    None,
    None,
    None,
    None,
    None,
    None,
    None,
    None,
    None,
    None,
    None,
    None,
    None,
    None,
    None,
    Some(lit!("&lt;")),
    None,
    Some(lit!("&gt;")),
    None,
];
/// Actual original Throwable, or an existing Native value-output failure.
#[derive(Debug)]
pub enum Error {
    /// Same original Throwable/completion from this serializer or its receiver.
    Original(CallbackFailure),
    /// Existing Native std::Write value-output error, with its actual owner intact.
    Io(io::Error),
}
impl From<CallbackFailure> for Error {
    fn from(error: CallbackFailure) -> Self {
        Self::Original(error)
    }
}
impl From<io::Error> for Error {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}
impl std::fmt::Display for Error {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Original(error) => error.fmt(out),
            Self::Io(error) => error.fmt(out),
        }
    }
}
impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(match self {
            Self::Original(error) => error,
            Self::Io(error) => error,
        })
    }
}
type Result<T> = std::result::Result<T, Error>;
#[derive(Clone)]
enum Stream<'a> {
    Core(Arc<dyn OutputStream>),
    Native(Rc<RefCell<&'a mut dyn Write>>),
}
impl Stream<'_> {
    unsafe fn write(&self, array: &ByteArray, count: i32) -> Result<()> {
        match self {
            Self::Core(stream) => stream
                .write_array(Some(array), 0, count)
                .map_err(Error::Original),
            Self::Native(stream) => {
                // Existing exclusive std::Write consumers accept a language value-buffer,
                // never an original array capability. The private facade cannot expose or
                // alias the serializer; no array/instance guard spans the virtual write.
                let bytes = array
                    .with_bytes(|bytes| {
                        let mut copy = Vec::new();
                        copy.try_reserve_exact(count as usize).map_err(|_| ())?;
                        copy.extend_from_slice(&bytes[..count as usize]);
                        Ok::<_, ()>(copy)
                    })
                    .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
                stream.borrow_mut().write_all(&bytes)?;
                Ok(())
            }
        }
    }
    unsafe fn flush(&self) -> Result<()> {
        match self {
            Self::Core(stream) => stream.flush().map_err(Error::Original),
            Self::Native(stream) => stream.borrow_mut().flush().map_err(Error::Io),
        }
    }
}
struct Fields<'a> {
    pos: i32,
    writer: Option<Arc<dyn Writer>>,
    output: Option<Stream<'a>>,
    charset: Option<Encoder>,
    byte_pos: i32,
    byte_limit: i32,
    indent: bool,
    in_tag: bool,
    nesting: i32,
    line_start: bool,
}
/// Original unsynchronized instance; short field/primitive loans end before all
/// virtual IO and Throwable construction. Reentrant calls observe the same fields.
/// - text / owned fixed char[] / original append and Writer argument / final instance or escaped array holder.
/// - bytes / owned fixed byte[] and private position/limit / original encode and Output argument / final holder.
/// - writer / owned nullable same Writer / original virtual write/flush / replacement or instance drop.
/// - output / owned nullable same OutputStream / original virtual write/flush / replacement or instance drop.
/// - charset / same private CharsetEncoder / original converter state / successful replacement or instance drop.
/// Native IO calls retain the actual receiver/mapping and array-alias serialization
/// conditions through every implicit flush; aliases must not gate IO completion.
pub struct FastXmlSerializer<'a> {
    buffer_len: i32,
    text: CharArray,
    bytes: ByteArray,
    fields: Mutex<Fields<'a>>,
}
impl<'a> FastXmlSerializer<'a> {
    /// Original default constructor, allocating text before the heap byte buffer.
    pub fn new() -> Result<Arc<Self>> {
        Self::with_capacity(0)
    }
    /// Original buffer-size constructor; nonpositive size selects the default.
    pub fn with_capacity(buffer_size: i32) -> Result<Arc<Self>> {
        Ok(Arc::new(Self::allocate(buffer_size)?))
    }
    fn allocate(buffer_size: i32) -> Result<Self> {
        let buffer_len = if buffer_size > 0 {
            buffer_size
        } else {
            CAPACITY
        };
        let text = CharArray::new(buffer_len)?;
        let bytes = ByteArray::new(buffer_len)
            .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        Ok(Self {
            buffer_len,
            text,
            bytes,
            fields: Mutex::new(Fields {
                pos: 0,
                writer: None,
                output: None,
                charset: None,
                byte_pos: 0,
                byte_limit: buffer_len,
                indent: false,
                in_tag: false,
                nesting: 0,
                line_start: true,
            }),
        })
    }
    fn fields(&self) -> std::sync::MutexGuard<'_, Fields<'a>> {
        self.fields
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
    fn unsupported<T>(&self) -> Result<T> {
        Err(native_throwable_sdk::unsupported_operation_message(None).into())
    }
    /// Original method always throws UnsupportedOperationException.
    pub fn cdsect(&self, _text: Option<&[u16]>) -> Result<()> {
        self.unsupported()
    }
    /// Original method always throws UnsupportedOperationException.
    pub fn comment(&self, _text: Option<&[u16]>) -> Result<()> {
        self.unsupported()
    }
    /// Original method always throws UnsupportedOperationException.
    pub fn docdecl(&self, _text: Option<&[u16]>) -> Result<()> {
        self.unsupported()
    }
    /// Original method always throws UnsupportedOperationException.
    pub fn entity_ref(&self, _text: Option<&[u16]>) -> Result<()> {
        self.unsupported()
    }
    /// Original method always throws UnsupportedOperationException.
    pub fn get_depth(&self) -> Result<i32> {
        self.unsupported()
    }
    /// Original method always throws UnsupportedOperationException.
    pub fn get_feature(&self, _name: Option<&[u16]>) -> Result<bool> {
        self.unsupported()
    }
    /// Original method always throws UnsupportedOperationException.
    pub fn get_name(
        &self,
    ) -> Result<Option<native_core_oj::native_java_lang_string::value::SharedUtf16>> {
        self.unsupported()
    }
    /// Original method always throws UnsupportedOperationException.
    pub fn get_namespace(
        &self,
    ) -> Result<Option<native_core_oj::native_java_lang_string::value::SharedUtf16>> {
        self.unsupported()
    }
    /// Original method always throws UnsupportedOperationException.
    pub fn get_prefix(
        &self,
        _namespace: Option<&[u16]>,
        _generate: bool,
    ) -> Result<Option<native_core_oj::native_java_lang_string::value::SharedUtf16>> {
        self.unsupported()
    }
    /// Original method always throws UnsupportedOperationException.
    pub fn get_property<T>(&self, _name: Option<&[u16]>) -> Result<Option<T>> {
        self.unsupported()
    }
    /// Original method always throws UnsupportedOperationException.
    pub fn ignorable_whitespace(&self, _text: Option<&[u16]>) -> Result<()> {
        self.unsupported()
    }
    /// Original method always throws UnsupportedOperationException.
    pub fn processing_instruction(&self, _text: Option<&[u16]>) -> Result<()> {
        self.unsupported()
    }
    /// Original method always throws UnsupportedOperationException.
    pub fn set_prefix(&self, _prefix: Option<&[u16]>, _namespace: Option<&[u16]>) -> Result<()> {
        self.unsupported()
    }
    /// Original method always throws UnsupportedOperationException.
    pub fn set_property<T>(&self, _name: Option<&[u16]>, _value: Option<&T>) -> Result<()> {
        self.unsupported()
    }
    /// Original recognized feature enables indent regardless of its state argument.
    pub fn set_feature(&self, name: Option<&[u16]>, _state: bool) -> Result<()> {
        let name = name.ok_or_else(|| null("boolean java.lang.String.equals(java.lang.Object)"))?;
        if name == lit!("http://xmlpull.org/v1/doc/features.html#indent-output") {
            self.fields().indent = true;
            Ok(())
        } else {
            self.unsupported()
        }
    }
    /// Original nullable Writer assignment; it does not clear the output stream.
    pub fn set_output_writer(&self, writer: Option<Arc<dyn Writer>>) -> Result<()> {
        let retired = std::mem::replace(&mut self.fields().writer, writer);
        drop(retired);
        Ok(())
    }
    /// Original nonnull stream, complete charset selection, then stream assignment.
    pub fn set_output_stream(
        &self,
        stream: Option<Arc<dyn OutputStream>>,
        encoding: Option<&[u16]>,
    ) -> Result<()> {
        let stream = stream.ok_or_else(|| native_throwable_sdk::illegal_argument_message(None))?;
        self.select_encoder(encoding)?;
        let retired = self.fields().output.replace(Stream::Core(stream));
        drop(retired);
        Ok(())
    }
    fn select_encoder(&self, encoding: Option<&[u16]>) -> Result<()> {
        let encoder = Encoder::for_name(encoding).map_err(|failure| match failure {
            NameError::Other(error) => Error::Original(charset_failure(error)),
            NameError::IllegalName(error) | NameError::Unsupported(error) => {
                let original = charset_failure(error);
                let cause = native_throwable_sdk::retained_cause(&original)
                    .expect("actual Charset Throwable");
                let result = unsafe {
                    native_core_oj::native_throwable_sdk_owner::io_subclass_message_cause(
                        "java.io.UnsupportedEncodingException",
                        encoding,
                        cause,
                    )
                };
                drop(original);
                Error::Original(unsafe { native_throwable_sdk::constructor_failure(result) })
            }
        })?;
        let retired = self.fields().charset.replace(encoder);
        drop(retired);
        Ok(())
    }
    /// # Safety
    /// Preserve configured receiver/mapping and same-array IO conditions through implicit flushes.
    pub unsafe fn start_document(
        &self,
        _encoding: Option<&[u16]>,
        standalone: Option<bool>,
    ) -> Result<()> {
        self.append_string(Some(lit!("<?xml version='1.0' encoding='utf-8'")))?;
        if let Some(standalone) = standalone {
            self.append_string(Some(if standalone {
                lit!(" standalone='yes'")
            } else {
                lit!(" standalone='no'")
            }))?;
        }
        self.append_string(Some(lit!(" ?>\n")))?;
        self.fields().line_start = true;
        Ok(())
    }
    /// # Safety
    /// Same configured receiver and primitive IO conditions as start_document.
    pub unsafe fn start_tag(
        &self,
        namespace: Option<&[u16]>,
        name: Option<&[u16]>,
    ) -> Result<&Self> {
        if self.fields().in_tag {
            self.append_string(Some(lit!(">\n")))?;
        }
        if self.fields().indent {
            let nesting = self.fields().nesting;
            self.append_indent(nesting)?;
        }
        {
            let mut fields = self.fields();
            fields.nesting = fields.nesting.wrapping_add(1);
        }
        self.append_char(60)?;
        if let Some(namespace) = namespace {
            self.append_string(Some(namespace))?;
            self.append_char(58)?;
        }
        self.append_string(name)?;
        let mut fields = self.fields();
        fields.in_tag = true;
        fields.line_start = false;
        Ok(self)
    }
    /// # Safety
    /// Same configured receiver and primitive IO conditions as start_document.
    pub unsafe fn attribute(
        &self,
        namespace: Option<&[u16]>,
        name: Option<&[u16]>,
        value: Option<&[u16]>,
    ) -> Result<&Self> {
        self.append_char(32)?;
        if let Some(namespace) = namespace {
            self.append_string(Some(namespace))?;
            self.append_char(58)?;
        }
        self.append_string(name)?;
        self.append_string(Some(lit!("=\"")))?;
        self.escape_string(value)?;
        self.append_char(34)?;
        self.fields().line_start = false;
        Ok(self)
    }
    /// # Safety
    /// Same configured receiver and primitive IO conditions as start_document.
    pub unsafe fn end_tag(&self, namespace: Option<&[u16]>, name: Option<&[u16]>) -> Result<&Self> {
        {
            let mut fields = self.fields();
            fields.nesting = fields.nesting.wrapping_sub(1);
        }
        if self.fields().in_tag {
            self.append_string(Some(lit!(" />\n")))?;
        } else {
            let indent = {
                let fields = self.fields();
                fields.indent && fields.line_start
            };
            if indent {
                let nesting = self.fields().nesting;
                self.append_indent(nesting)?;
            }
            self.append_string(Some(lit!("</")))?;
            if let Some(namespace) = namespace {
                self.append_string(Some(namespace))?;
                self.append_char(58)?;
            }
            self.append_string(name)?;
            self.append_string(Some(lit!(">\n")))?;
        }
        let mut fields = self.fields();
        fields.line_start = true;
        fields.in_tag = false;
        Ok(self)
    }
    /// # Safety
    /// Same configured receiver and primitive IO conditions as start_document.
    pub unsafe fn text(&self, text: Option<&[u16]>) -> Result<&Self> {
        if self.fields().in_tag {
            self.append_char(62)?;
            self.fields().in_tag = false;
        }
        self.escape_string(text)?;
        if self.fields().indent {
            self.fields().line_start = text.is_some_and(|text| text.last() == Some(&10));
        }
        Ok(self)
    }
    /// Original live char[] overload, including its unchecked final start+len-1 read.
    /// # Safety
    /// Same configured receiver and primitive IO conditions as start_document.
    pub unsafe fn text_chars(
        &self,
        text: Option<&CharArray>,
        start: i32,
        len: i32,
    ) -> Result<&Self> {
        if self.fields().in_tag {
            self.append_char(62)?;
            self.fields().in_tag = false;
        }
        self.escape_chars(text, start, len)?;
        if self.fields().indent {
            let text = text.ok_or_else(|| {
                native_throwable_sdk::null_pointer_message(Some(lit!(
                    "Attempt to read from null array"
                )))
            })?;
            let end = text.get(start.wrapping_add(len).wrapping_sub(1))? == 10;
            self.fields().line_start = end;
        }
        Ok(self)
    }
    unsafe fn append_char(&self, value: u16) -> Result<()> {
        let mut pos = self.fields().pos;
        if pos >= self.buffer_len - 1 {
            self.flush()?;
            pos = self.fields().pos;
        }
        self.text.set(pos, value)?;
        self.fields().pos = pos.wrapping_add(1);
        Ok(())
    }
    unsafe fn append_string(&self, text: Option<&[u16]>) -> Result<()> {
        let text = text.ok_or_else(|| null("int java.lang.String.length()"))?;
        self.append_string_range(text, 0, text.len() as i32)
    }
    unsafe fn append_string_range(&self, text: &[u16], mut offset: i32, length: i32) -> Result<()> {
        if length > self.buffer_len {
            let end = offset.wrapping_add(length);
            while offset < end {
                let next = offset.wrapping_add(self.buffer_len);
                self.append_string_range(
                    text,
                    offset,
                    if next < end {
                        self.buffer_len
                    } else {
                        end.wrapping_sub(offset)
                    },
                )?;
                offset = next;
            }
            return Ok(());
        }
        let mut pos = self.fields().pos;
        if pos.wrapping_add(length) > self.buffer_len {
            self.flush()?;
            pos = self.fields().pos;
        }
        self.text
            .copy_string(pos, Some(text), offset, offset.wrapping_add(length))?;
        self.fields().pos = pos.wrapping_add(length);
        Ok(())
    }
    unsafe fn append_chars(
        &self,
        text: Option<&CharArray>,
        mut offset: i32,
        length: i32,
    ) -> Result<()> {
        if length > self.buffer_len {
            let end = offset.wrapping_add(length);
            while offset < end {
                let next = offset.wrapping_add(self.buffer_len);
                self.append_chars(
                    text,
                    offset,
                    if next < end {
                        self.buffer_len
                    } else {
                        end.wrapping_sub(offset)
                    },
                )?;
                offset = next;
            }
            return Ok(());
        }
        let mut pos = self.fields().pos;
        if pos.wrapping_add(length) > self.buffer_len {
            self.flush()?;
            pos = self.fields().pos;
        }
        self.text.copy_from(pos, text, offset, length)?;
        self.fields().pos = pos.wrapping_add(length);
        Ok(())
    }
    unsafe fn append_indent(&self, indent: i32) -> Result<()> {
        let indent = indent.wrapping_mul(4).min(SPACE.len() as i32);
        self.append_string_range(&SPACE, 0, indent)
    }
    unsafe fn escape_string(&self, text: Option<&[u16]>) -> Result<()> {
        let text = text.ok_or_else(|| null("int java.lang.String.length()"))?;
        let mut last = 0;
        let mut pos = 0;
        while pos < text.len() {
            let c = text[pos] as usize;
            pos += 1;
            let Some(escape) = ESCAPE.get(c).copied().flatten() else {
                continue;
            };
            let index = pos - 1;
            if last < index {
                self.append_string_range(text, last as i32, (index - last) as i32)?;
            }
            last = pos;
            self.append_string(Some(escape))?;
        }
        if last < pos {
            self.append_string_range(text, last as i32, (pos - last) as i32)?;
        }
        Ok(())
    }
    unsafe fn escape_chars(&self, text: Option<&CharArray>, start: i32, length: i32) -> Result<()> {
        let end = start.wrapping_add(length);
        let mut last = start;
        let mut pos = start;
        while pos < end {
            let array = text.ok_or_else(|| {
                native_throwable_sdk::null_pointer_message(Some(lit!(
                    "Attempt to read from null array"
                )))
            })?;
            let c = array.get(pos)? as usize;
            if let Some(escape) = ESCAPE.get(c).copied().flatten() {
                if last < pos {
                    self.append_chars(text, last, pos.wrapping_sub(last))?;
                }
                last = pos.wrapping_add(1);
                self.append_string(Some(escape))?;
            }
            pos = pos.wrapping_add(1);
        }
        if last < pos {
            self.append_chars(text, last, pos.wrapping_sub(last))?;
        }
        Ok(())
    }
    unsafe fn flush_bytes(&self) -> Result<()> {
        let position = {
            let mut fields = self.fields();
            let pos = fields.byte_pos;
            if pos <= 0 {
                return Ok(());
            }
            fields.byte_limit = pos;
            fields.byte_pos = 0;
            pos
        };
        let stream = self
            .fields()
            .output
            .clone()
            .ok_or_else(|| null("void java.io.OutputStream.write(byte[], int, int)"))?;
        stream.write(&self.bytes, position)?;
        let mut fields = self.fields();
        fields.byte_pos = 0;
        fields.byte_limit = self.buffer_len;
        Ok(())
    }
    /// Original flush: encoding ends each pass, but it never calls CharsetEncoder.flush.
    /// # Safety
    /// Retain configured receivers/mappings; serialize primitive array aliases throughout IO.
    pub unsafe fn flush(&self) -> Result<()> {
        if self.fields().pos <= 0 {
            return Ok(());
        }
        if self.fields().output.is_some() {
            let limit = self.fields().pos;
            let mut input = 0;
            loop {
                let converted = {
                    let mut fields = self.fields();
                    let offset = fields.byte_pos;
                    let capacity = fields.byte_limit;
                    let encoder = fields
                        .charset
                        .as_mut()
                        .expect("setOutput publishes encoder before stream");
                    let result = self.text.with_units(|text| {
                        self.bytes.with_bytes_mut(|bytes| {
                            encoder.encode_data(
                                text.as_ptr(),
                                limit,
                                input,
                                bytes.as_mut_ptr(),
                                capacity,
                                offset,
                                true,
                            )
                        })
                    });
                    fields.byte_pos = match &result {
                        Ok(result) => result.output,
                        Err(failure) => failure.result.output,
                    };
                    result
                };
                let result = converted.map_err(|error| charset_failure(error.finish().error))?;
                input = result.input;
                match result.kind {
                    0 => break,
                    1 => self.flush_bytes()?,
                    2 | 3 => {
                        return Err(native_throwable_sdk::io_message(Some(
                            &format!(
                                "{}[{}]",
                                if result.kind == 2 {
                                    "MALFORMED"
                                } else {
                                    "UNMAPPABLE"
                                },
                                result.detail
                            )
                            .encode_utf16()
                            .collect::<Vec<_>>(),
                        ))
                        .into())
                    }
                    _ => unreachable!("original CharsetEncoder CoderResult declaration"),
                }
            }
            self.flush_bytes()?;
            let stream = self
                .fields()
                .output
                .clone()
                .ok_or_else(|| null("void java.io.OutputStream.flush()"))?;
            stream.flush()?;
        } else {
            let (writer, count) = {
                let fields = self.fields();
                (fields.writer.clone(), fields.pos)
            };
            let writer =
                writer.ok_or_else(|| null("void java.io.Writer.write(char[], int, int)"))?;
            writer
                .write_chars(Some(&self.text), 0, count)
                .map_err(|error| error.into_original())?;
            drop(writer);
            let writer = self
                .fields()
                .writer
                .clone()
                .ok_or_else(|| null("void java.io.Writer.flush()"))?;
            writer.flush().map_err(|error| error.into_original())?;
        }
        self.fields().pos = 0;
        Ok(())
    }
    /// # Safety
    /// Same configured receiver/mapping and array conditions as flush.
    pub unsafe fn end_document(&self) -> Result<()> {
        self.flush()
    }
    /// Existing Native UTF8 value-output entry; its private facade cannot leak
    /// a shared serializer alias or array identity into std::Write consumers.
    pub fn utf8(output: &'a mut dyn Write) -> Result<Utf8Serializer<'a>> {
        let serializer = Self::allocate(0)?;
        serializer.select_encoder(Some(lit!("UTF-8")))?;
        serializer.fields().output = Some(Stream::Native(Rc::new(RefCell::new(output))));
        Ok(Utf8Serializer { serializer })
    }
}
fn null(method: &str) -> CallbackFailure {
    native_throwable_sdk::null_pointer_message(Some(
        &format!("Attempt to invoke virtual method '{method}' on a null object reference")
            .encode_utf16()
            .collect::<Vec<_>>(),
    ))
}
fn charset_failure(error: native_core_oj::native_charset_encoder::Error) -> CallbackFailure {
    native_throwable_sdk::callback_failure_from_print_completion(
        native_throwable_print_abi::CallResult::Format(error.into_original()),
    )
}
/// Exclusive Native facade over the same full serializer, for its pre-existing
/// std::Write value-buffer consumers. It owns no second formatting/charset state.
pub struct Utf8Serializer<'a> {
    serializer: FastXmlSerializer<'a>,
}
impl Utf8Serializer<'_> {
    /// Native value-argument projection of the original set_indent_output operation.
    pub fn set_indent_output(&mut self, state: bool) {
        self.serializer
            .set_feature(
                Some(lit!(
                    "http://xmlpull.org/v1/doc/features.html#indent-output"
                )),
                state,
            )
            .expect("recognized original feature");
    }
    /// Native value-argument projection of the original start_document operation.
    pub fn start_document(&mut self, standalone: Option<bool>) -> Result<()> {
        unsafe { self.serializer.start_document(None, standalone) }
    }
    /// Native value-argument projection of the original start_tag operation.
    pub fn start_tag(&mut self, namespace: Option<&str>, name: &str) -> Result<()> {
        let namespace = namespace.map(|s| s.encode_utf16().collect::<Vec<_>>());
        let name: Vec<_> = name.encode_utf16().collect();
        unsafe {
            self.serializer
                .start_tag(namespace.as_deref(), Some(&name))?;
        }
        Ok(())
    }
    /// Native value-argument projection of the original attribute operation.
    pub fn attribute(&mut self, namespace: Option<&str>, name: &str, value: &[u16]) -> Result<()> {
        self.attribute_optional(namespace, name, Some(value))
    }
    /// Native value-argument projection of the original attribute_optional operation.
    pub fn attribute_optional(
        &mut self,
        namespace: Option<&str>,
        name: &str,
        value: Option<&[u16]>,
    ) -> Result<()> {
        let namespace = namespace.map(|s| s.encode_utf16().collect::<Vec<_>>());
        let name: Vec<_> = name.encode_utf16().collect();
        unsafe {
            self.serializer
                .attribute(namespace.as_deref(), Some(&name), value)?;
        }
        Ok(())
    }
    /// Native value-argument projection of the original end_tag operation.
    pub fn end_tag(&mut self, namespace: Option<&str>, name: &str) -> Result<()> {
        let namespace = namespace.map(|s| s.encode_utf16().collect::<Vec<_>>());
        let name: Vec<_> = name.encode_utf16().collect();
        unsafe {
            self.serializer.end_tag(namespace.as_deref(), Some(&name))?;
        }
        Ok(())
    }
    /// Native value-argument projection of the original text operation.
    pub fn text(&mut self, text: &[u16]) -> Result<()> {
        unsafe {
            self.serializer.text(Some(text))?;
        }
        Ok(())
    }
    /// Native value-argument projection of the original flush operation.
    pub fn flush(&mut self) -> Result<()> {
        unsafe { self.serializer.flush() }
    }
    /// Native value-argument projection of the original end_document operation.
    pub fn end_document(&mut self) -> Result<()> {
        unsafe { self.serializer.end_document() }
    }
}
