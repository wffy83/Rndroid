// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! android.util.Xml's three real SAX parse overloads and Encoding enum.
//! Fixed XmlObjectFactory.newXMLReader is a direct CoreLibart constructor;
//! no class loading or SAXParserFactory/JAXP provider discovery is recreated.
#[cfg(native_framework_libcore)]
use crate::native_system;
#[cfg(not(native_framework_libcore))]
use native_core_oj::native_system_sdk as native_system;

#[cfg(native_core_oj_image)]
use crate::native_core_oj;
use crate::native_expat;
pub use crate::native_expat::{ContentHandler, Error, ExpatReader, InputSource, Result};
#[cfg(not(native_framework_libcore))]
pub use crate::native_expat::{
    Attributes, ByteInput, ClonedAttributes, ContentEvent, DtdHandler, EntityResolver, ErrorHandler,
    ErrorKind, LexicalEvent, LexicalHandler, Locator, Name, Reader, SaxError, Text, NAMESPACES,
    NAMESPACE_PREFIXES,
};
use native_core_oj::{
    native_input_stream_reader::XmlReader, native_print_writer::string_reader::StringReader,
    native_throwable_sdk as throwable,
};
use native_handler_runtime::CallbackFailure;
use std::{rc::Rc, sync::Arc};
struct PlatformEncoding;
impl native_expat::Encoding for PlatformEncoding {
    fn encode(
        &self,
        chars: &[u16],
        charset: &[u16],
    ) -> std::result::Result<Vec<u8>, CallbackFailure> {
        native_core_oj::native_java_lang_string::get_bytes_named(chars, charset)
    }
    fn log_resolution_failure(
        &self,
        message: &[u16],
        error: &CallbackFailure,
    ) -> std::result::Result<(), CallbackFailure> {
        let readout = throwable::borrowed_readout(error).ok_or_else(|| error.clone())?;
        unsafe { native_system::log_info_with_exception(message, readout) }
            .map_err(throwable::callback_failure_from_print_completion)
    }
}
/// Platform-default reader, once in the original CoreLibart owner. The fixed
/// dependency supplies only the existing CoreOj charset/logging operations.
pub fn new_xml_reader() -> Rc<ExpatReader> {
    Rc::new(ExpatReader::new(Rc::new(PlatformEncoding)))
}
/// Xml.parse(String, ContentHandler). The original StringReader is private to
/// this operation; ordinary IO failures cannot originate from its open memory
/// read. Callback-produced IOException retains the original AssertionError
/// catch boundary as a typed error containing the same cause.
pub fn parse_string(xml: Option<&[u16]>, handler: Option<Rc<dyn ContentHandler>>) -> Result {
    crate::native_xml::enable_binary_default();
    let reader = new_xml_reader();
    reader.set_content_handler(handler);
    let source = Arc::new(StringReader::new(xml.map(|s| Arc::new(s.to_vec())))?);
    let input = Rc::new(XmlReader {
        reader: source,
        describe: Rc::new(|| {
            Ok(Some(Arc::from(
                "Native java.io.StringReader"
                    .encode_utf16()
                    .collect::<Vec<_>>(),
            )))
        }),
    });
    match reader.parse(&InputSource::character(input)) {
        Err(Error::Callback(cause))
            if throwable::has_catch_membership(&cause, throwable::CatchMembership::IOException) =>
        {
            let message = crate::native_xml::error_to_string(&cause)?;
            Err(Error::Assertion {
                message: message.map(Arc::from),
                cause,
            })
        }
        result => result,
    }
}
/// Xml.parse(Reader, ContentHandler), preserving the same read/close owner.
pub fn parse_reader(
    input: Option<Rc<dyn native_expat::Reader>>,
    handler: Option<Rc<dyn ContentHandler>>,
) -> Result {
    crate::native_xml::enable_binary_default();
    let reader = new_xml_reader();
    reader.set_content_handler(handler);
    match input {
        Some(input) => reader.parse(&InputSource::character(input)),
        None => reader.parse_missing_input(),
    }
}
/// Xml.parse(InputStream, Encoding, ContentHandler). The declared encoding is
/// passed to Expat; this does not insert a decoding Reader or KXml parser.
pub fn parse_input_stream(
    input: Option<Rc<dyn native_expat::ByteInput>>,
    encoding: Option<Encoding>,
    handler: Option<Rc<dyn ContentHandler>>,
) -> Result {
    crate::native_xml::enable_binary_default();
    let reader = new_xml_reader();
    reader.set_content_handler(handler);
    let encoding = encoding.ok_or_else(throwable::null_pointer_failure)?;
    let Some(input) = input else {
        return reader.parse_missing_input();
    };
    let mut source = InputSource::bytes(input);
    source.encoding = Some(Arc::from(
        encoding.expat_name().encode_utf16().collect::<Vec<_>>(),
    ));
    reader.parse(&source)
}
/// Original Xml.Encoding constants and their Expat encoding names.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Encoding {
    /// Seven-bit US-ASCII.
    UsAscii,
    /// UTF-8.
    Utf8,
    /// BOM-aware UTF-16.
    Utf16,
    /// ISO-8859-1.
    Iso88591,
}
impl Encoding {
    /// Original Encoding.expatName, passed unchanged to the shared engine.
    pub const fn expat_name(self) -> &'static str {
        match self {
            Self::UsAscii => "US-ASCII",
            Self::Utf8 => "UTF-8",
            Self::Utf16 => "UTF-16",
            Self::Iso88591 => "ISO-8859-1",
        }
    }
}
/// Original equalsIgnoreCase search, including its UTF-16 Character folding;
/// absence defaults to UTF-8. No locale or ICU global default is consulted.
pub fn find_encoding_by_name(
    name: Option<&[u16]>,
) -> std::result::Result<Encoding, CallbackFailure> {
    crate::native_xml::enable_binary_default();
    let Some(name) = name else {
        return Ok(Encoding::Utf8);
    };
    for encoding in [
        Encoding::UsAscii,
        Encoding::Utf8,
        Encoding::Utf16,
        Encoding::Iso88591,
    ] {
        let candidate: Vec<u16> = encoding.expat_name().encode_utf16().collect();
        if native_core_oj::native_java_lang_string::compare_to_ignore_case(&candidate, name) == 0 {
            return Ok(encoding);
        }
    }
    Err(unsafe {
        throwable::constructor_failure(
            native_core_oj::native_throwable_sdk_owner::io_subclass_message(
                "java.io.UnsupportedEncodingException",
                Some(name),
            ),
        )
    })
}
