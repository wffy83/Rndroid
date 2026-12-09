// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Xml.newBinaryPullParser/newBinarySerializer SDK projections for the original
//! SettingsProvider consumer. The same Framework ABX/FastData and Core codecs
//! execute here; APP code transports API arguments/results and its actual IO.
use super::binary_sdk_abi as abi;
use crate::android_binary_xml::{Reader, Writer};
use native_handler_runtime::CallbackFailure;
use super::xml_pull_attributes::{BinaryParserAttributes, Lookup};
use std::cell::RefCell;
use std::{
    ffi::c_void,
    io::{self, Cursor, Write},
};

#[derive(Debug)]
struct Upstream;
impl std::fmt::Display for Upstream {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        output.write_str("original upstream output failure")
    }
}
impl std::error::Error for Upstream {}
// ops.context / external borrow / same APP OutputStream SDK receiver / serializer release.
struct RemoteOutput(abi::Output);
impl Write for RemoteOutput {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if unsafe { (self.0.write)(self.0.context, bytes.as_ptr(), bytes.len()) } {
            Ok(bytes.len())
        } else {
            Err(io::Error::new(io::ErrorKind::Other, Upstream))
        }
    }
    fn flush(&mut self) -> io::Result<()> {
        if unsafe { (self.0.flush)(self.0.context) } {
            Ok(())
        } else {
            Err(io::Error::new(io::ErrorKind::Other, Upstream))
        }
    }
}
/// reader / member / same complete Framework binary parser / SDK release.
/// name_loan / member / current scalar name projection for this SDK consumer /
/// next token or SDK release.
/// string_loan / member / actual getter UTF-16 alias / next getter/token or release.
/// input / external borrow / original immutable caller slice / SDK release.
struct Pull {
    reader: BinaryParserAttributes<Cursor<&'static [u8]>>,
    name_loan: Option<String>,
    string_loan: Option<std::sync::Arc<Vec<u16>>>,
}
// Constructs only the actual producer's existing failure or retains an opaque
// Native failure. No classification by text/ErrorKind and no Java exception shell.
fn owned_failure(error: io::Error) -> *mut c_void {
    let error = super::capture_binary_exception(error);
    if let Some(original) = error
        .get_ref()
        .and_then(|value| value.downcast_ref::<CallbackFailure>())
    {
        return original.clone().into_owned_handle();
    }
    let original = match super::into_uncaught(error) {
        Ok(original) => unsafe { CallbackFailure::from_uncaught(original) },
        Err(error) => CallbackFailure::new(error),
    };
    original.into_owned_handle()
}
fn result(result: io::Result<()>, failure: *mut *mut c_void) -> u32 {
    match result {
        Ok(()) => 0,
        Err(error)
            if error
                .get_ref()
                .map_or(false, |value| value.is::<Upstream>()) =>
        {
            1
        }
        Err(error) => {
            unsafe { *failure = owned_failure(error) };
            2
        }
    }
}
// All strings come from the paired SDK's &str arguments. The raw SDK operation
// borrows their valid scalar UTF-8 bytes synchronously, without String identity.
unsafe fn text<'a>(value: abi::Text) -> &'a str {
    std::str::from_utf8_unchecked(std::slice::from_raw_parts(value.data, value.length))
}

fn new_pull(bytes: &'static [u8]) -> io::Result<Pull> {
    Reader::new_art(Cursor::new(bytes)).map(|reader| {
        Pull { reader: BinaryParserAttributes(RefCell::new(reader)), name_loan: None, string_loan: None }
    }).map_err(super::capture_binary_exception)
}
/// Original factory plus setInput(ByteArrayInputStream, null). The client keeps
/// the actual source bytes live and immutable until the paired release.
/// # Safety
/// Input is a live readable byte slice; failure is writable. Release the returned
/// unique parser before invalidating input and serialize all parser operations.
// API: M:android.util.Xml#newBinaryPullParser(), M:org.xmlpull.v1.XmlPullParser#setInput(java.io.InputStream,String)
#[no_mangle]
pub unsafe extern "C" fn native_xml_binary_pull_new(
    input: *const u8,
    length: usize,
    failure: *mut *mut c_void,
) -> *mut c_void {
    match new_pull(std::slice::from_raw_parts(input, length)) {
        Ok(parser) => Box::into_raw(Box::new(parser)).cast(),
        Err(error) => {
            *failure = owned_failure(error);
            std::ptr::null_mut()
        }
    }
}
/// Binary branch of the original resolvePullParser: the actual caller already
/// selected ABX from these same bytes. Preserve IOException(XmlPullParserException)
/// at resolve's catch, without changing the factory's own setInput exception.
/// # Safety
/// Same live immutable input, writable failure and unique parser/release contract.
// API: M:android.util.Xml#resolvePullParser(java.io.InputStream)
#[no_mangle]
pub unsafe extern "C" fn native_xml_binary_pull_resolve(
    input: *const u8,
    length: usize,
    failure: *mut *mut c_void,
) -> *mut c_void {
    match new_pull(std::slice::from_raw_parts(input, length)) {
        Ok(parser) => Box::into_raw(Box::new(parser)).cast(),
        Err(error) => {
            let error =
                if super::file_exception(&error) == Some(super::FileException::XmlPullParser) {
                    super::resolve_set_input_failure(error)
                } else {
                    error
                };
            *failure = owned_failure(error);
            std::ptr::null_mut()
        }
    }
}
/// Advances the same parser and lends its current token/getter values.
/// # Safety
/// Parser is the live unique factory result; output/failure are writable. Getter
/// loans must end before this call or the paired final release.
// API: M:org.xmlpull.v1.XmlPullParser#nextToken(), M:org.xmlpull.v1.XmlPullParser#getName(), M:org.xmlpull.v1.XmlPullParser#getDepth()
#[no_mangle]
pub unsafe extern "C" fn native_xml_binary_pull_next(
    parser: *mut c_void,
    output: *mut abi::Event,
    failure: *mut *mut c_void,
) -> u32 {
    let parser = &mut *parser.cast::<Pull>();
    parser.string_loan = None;
    let mut reader = parser.reader.0.borrow_mut();
    let state = reader.parser();
    match state.next_token() {
        Ok(token) => {
            parser.name_loan = match state.get_name() {
                Some(name) => match String::from_utf16(&name) {
                    Ok(name) => Some(name),
                    Err(_) => { *failure = owned_failure(io::Error::new(io::ErrorKind::Other,
                        "unpaired UTF-16 at Settings scalar-name boundary")); return 2; }
                },
                None => None,
            };
            *output = abi::Event { kind: token as i32, depth: state.get_depth(),
                name: abi::Text::new(parser.name_loan.as_deref().unwrap_or("")),
                name_present: parser.name_loan.is_some() };
            0
        }
        Err(error) => { *failure = owned_failure(error); 2 }
    }
}
/// Original getAttributeValue(null, name), retaining the same UTF-16 alias.
/// # Safety
/// Parser/name follow the factory loan contract; copy output before the next
/// getter/token operation or final release.
// API: M:org.xmlpull.v1.XmlPullParser#getAttributeValue(String,String)
#[no_mangle]
pub unsafe extern "C" fn native_xml_binary_pull_attribute(
    parser: *mut c_void,
    name: abi::Text,
    output: *mut abi::Utf16,
    present: *mut bool,
    failure: *mut *mut c_void,
) -> u32 {
    let parser = &mut *parser.cast::<Pull>();
    parser.string_loan = None;
    let name: Vec<_> = text(name).encode_utf16().collect();
    let attributes = super::as_attribute_set(Some(&parser.reader));
    match attributes.attributes().attribute_value(Lookup::Name { namespace: None, name: Some(&name) }) {
        Ok(value) => {
            parser.string_loan = value;
            *present = parser.string_loan.is_some();
            *output = abi::Utf16::new(parser.string_loan.as_deref().map(Vec::as_slice).unwrap_or(&[]));
            0
        }
        Err(error) => { *failure = error.into_owned_handle(); 2 }
    }
}

/// Original mandatory TypedXmlPullParser.getAttributeInt(null, name).
/// # Safety
/// Meet the paired parser/name loan and writable output/failure contract.
// API: M:com.android.modules.utils.TypedXmlPullParser#getAttributeInt(java.lang.String,java.lang.String)
#[no_mangle]
pub unsafe extern "C" fn native_xml_binary_pull_attribute_int(
    parser: *mut c_void,
    name: abi::Text,
    output: *mut i32,
    failure: *mut *mut c_void,
) -> u32 {
    let parser = &mut *parser.cast::<Pull>();
    let name = text(name);
    let name_units: Vec<_> = name.encode_utf16().collect();
    let mut reader = parser.reader.0.borrow_mut();
    let state = reader.parser();
    let value = state.get_attribute_index(None, Some(&name_units)).and_then(|index|
        if index == -1 { Err(super::xml_parser_exception(&format!("Missing attribute {name}"))) }
        else { state.get_attribute_int(index) });
    match value {
        Ok(value) => {
            *output = value;
            0
        }
        Err(error) => {
            *failure = owned_failure(error);
            2
        }
    }
}
/// Original default boolean getter; absent/malformed attributes use the caller's
/// default at the original typed getter's catch boundary.
/// # Safety
/// Meet the paired parser/name loan contract.
// API: M:com.android.modules.utils.TypedXmlPullParser#getAttributeBoolean(java.lang.String,java.lang.String,boolean)
#[no_mangle]
pub unsafe extern "C" fn native_xml_binary_pull_attribute_boolean(
    parser: *mut c_void,
    name: abi::Text,
    default: bool,
    output: *mut bool,
    failure: *mut *mut c_void,
) -> u32 {
    let parser = &mut *parser.cast::<Pull>();
    let name: Vec<_> = text(name).encode_utf16().collect();
    let mut reader = parser.reader.0.borrow_mut();
    let state = reader.parser();
    let result = state.get_attribute_index(None, Some(&name)).and_then(|index|
        if index == -1 { Ok(default) } else { state.get_attribute_boolean(index) });
    match result {
        Ok(value) => { *output = value; 0 }
        Err(error) if matches!(crate::android_binary_xml::parser_failure(&error),
            Some(crate::android_binary_xml::ParserFailure::XmlPullParser(_))) => { *output = default; 0 }
        Err(error) => { *failure = owned_failure(error); 2 }
    }
}

/// Releases the SDK's unique parser and its current getter loans, without closing
/// an unrelated input alias or creating an implicit flush/IO operation.
/// # Safety
/// Parser is a still-owned factory result, with no active getter loans.
// API: M:android.util.Xml#newBinaryPullParser()
#[no_mangle]
pub unsafe extern "C" fn native_xml_binary_pull_release(parser: *mut c_void) {
    drop(Box::from_raw(parser.cast::<Pull>()));
}

/// Creates the same ArtBinaryXmlSerializer and binds the actual caller output.
/// # Safety
/// Operations/context stay valid through release; failure is writable. Calls are
/// serialized, and string arguments must be the paired SDK's live scalar loans.
// API: M:android.util.Xml#newBinarySerializer(), M:org.xmlpull.v1.XmlSerializer#setOutput(java.io.OutputStream,String)
#[no_mangle]
pub unsafe extern "C" fn native_xml_binary_serializer_new(
    output: abi::Output,
    failure: *mut *mut c_void,
) -> *mut c_void {
    match Writer::new_art(RemoteOutput(output)) {
        Ok(writer) => Box::into_raw(Box::new(writer)).cast(),
        Err(error) => {
            *failure = owned_failure(error);
            std::ptr::null_mut()
        }
    }
}
type Serializer = Writer<RemoteOutput>;
/// Releases the unique serializer only. Aborted documents never flush from Drop.
/// # Safety
/// Serializer is its still-owned factory result, with no operation in flight.
// API: M:android.util.Xml#newBinarySerializer()
#[no_mangle]
pub unsafe extern "C" fn native_xml_binary_serializer_release(serializer: *mut c_void) {
    drop(Box::from_raw(serializer.cast::<Serializer>()));
}

/// Original startDocument(null, true).
/// # Safety
/// Meet the paired constructor's serialized handle/context and writable failure contract.
// API: M:org.xmlpull.v1.XmlSerializer#startDocument(String,Boolean)
#[no_mangle]
pub unsafe extern "C" fn native_xml_binary_serializer_start_document(
    serializer: *mut c_void,
    failure: *mut *mut c_void,
) -> u32 {
    result(
        (&mut *serializer.cast::<Serializer>()).start_document(),
        failure,
    )
}
/// Original no-namespace startTag.
/// # Safety
/// Meet the paired handle/context contract and keep name's scalar loan live.
// API: M:org.xmlpull.v1.XmlSerializer#startTag(String,String)
#[no_mangle]
pub unsafe extern "C" fn native_xml_binary_serializer_start_tag(
    serializer: *mut c_void,
    name: abi::Text,
    failure: *mut *mut c_void,
) -> u32 {
    result(
        (&mut *serializer.cast::<Serializer>()).start_tag(text(name)),
        failure,
    )
}
/// Original no-namespace endTag.
/// # Safety
/// Meet the paired handle/context contract and keep name's scalar loan live.
// API: M:org.xmlpull.v1.XmlSerializer#endTag(String,String)
#[no_mangle]
pub unsafe extern "C" fn native_xml_binary_serializer_end_tag(
    serializer: *mut c_void,
    name: abi::Text,
    failure: *mut *mut c_void,
) -> u32 {
    result(
        (&mut *serializer.cast::<Serializer>()).end_tag(text(name)),
        failure,
    )
}
/// Original no-namespace string attribute.
/// # Safety
/// Meet the paired handle/context contract and keep both scalar loans live.
// API: M:org.xmlpull.v1.XmlSerializer#attribute(String,String,String)
#[no_mangle]
pub unsafe extern "C" fn native_xml_binary_serializer_attribute(
    serializer: *mut c_void,
    name: abi::Text,
    value: abi::Text,
    failure: *mut *mut c_void,
) -> u32 {
    result(
        (&mut *serializer.cast::<Serializer>()).attribute_string(text(name), text(value)),
        failure,
    )
}
/// Original TypedXmlSerializer integer attribute.
/// # Safety
/// Meet the paired handle/context contract and keep name's scalar loan live.
// API: M:com.android.modules.utils.TypedXmlSerializer#attributeInt(java.lang.String,java.lang.String,int)
#[no_mangle]
pub unsafe extern "C" fn native_xml_binary_serializer_attribute_int(
    serializer: *mut c_void,
    name: abi::Text,
    value: i32,
    failure: *mut *mut c_void,
) -> u32 {
    result(
        (&mut *serializer.cast::<Serializer>()).attribute_int(text(name), value),
        failure,
    )
}
/// Original TypedXmlSerializer boolean attribute.
/// # Safety
/// Meet the paired handle/context contract and keep name's scalar loan live.
// API: M:com.android.modules.utils.TypedXmlSerializer#attributeBoolean(java.lang.String,java.lang.String,boolean)
#[no_mangle]
pub unsafe extern "C" fn native_xml_binary_serializer_attribute_boolean(
    serializer: *mut c_void,
    name: abi::Text,
    value: bool,
    failure: *mut *mut c_void,
) -> u32 {
    result(
        (&mut *serializer.cast::<Serializer>()).attribute_boolean(text(name), value),
        failure,
    )
}
/// Original endDocument, including drain then the same output's flush.
/// # Safety
/// Meet the paired constructor's serialized handle/context and writable failure contract.
// API: M:org.xmlpull.v1.XmlSerializer#endDocument()
#[no_mangle]
pub unsafe extern "C" fn native_xml_binary_serializer_end_document(
    serializer: *mut c_void,
    failure: *mut *mut c_void,
) -> u32 {
    result(
        (&mut *serializer.cast::<Serializer>()).end_document(),
        failure,
    )
}

/// Original Android Base64.decode(String, flags), returning the actual byte[]
/// through a synchronous SDK loan. Decoder state/UTF-8 conversion stay in Frame/Core.
/// # Safety
/// Input is a live UTF-16 slice; receive/context stay paired through this call.
/// Receive copies the private result before returning; false reports allocation failure.
// API: M:android.util.Base64#decode(String,int)
#[no_mangle]
pub unsafe extern "C" fn native_xml_base64_decode(
    input: abi::Utf16,
    flags: i32,
    context: *mut c_void,
    receive: unsafe extern "C" fn(*mut c_void, *const u8, usize) -> bool,
) -> *mut c_void {
    let units = std::slice::from_raw_parts(input.data, input.length);
    match crate::native_android_util_base64::decode_utf16(Some(units), flags) {
        Ok(bytes) => {
            // This fresh result has no external aliases; the paired SDK callback
            // only copies its value and cannot obtain/reenter its private array.
            let copied = bytes
                .storage()
                .with_bytes(|bytes| receive(context, bytes.as_ptr(), bytes.len()));
            if copied {
                std::ptr::null_mut()
            } else {
                native_throwable_sdk::out_of_memory_failure().into_owned_handle()
            }
        }
        Err(original) => original.into_owned_handle(),
    }
}

/// Original Base64.encodeToString(byte[], flags), through the same Framework
/// encoder and its ASCII String producer; no encoder is copied into an APP.
/// # Safety
/// Input is a live byte slice; receive/context stay paired through this call.
/// Receive copies the private String before returning; false reports allocation failure.
// API: M:android.util.Base64#encodeToString(byte[],int)
#[no_mangle]
pub unsafe extern "C" fn native_xml_base64_encode(
    input: *const u8,
    length: usize,
    flags: i32,
    context: *mut c_void,
    receive: unsafe extern "C" fn(*mut c_void, *const u16, usize) -> bool,
) -> *mut c_void {
    let mut bytes = Vec::new();
    if bytes.try_reserve_exact(length).is_err() {
        return native_throwable_sdk::out_of_memory_failure().into_owned_handle();
    }
    bytes.extend_from_slice(std::slice::from_raw_parts(input, length));
    let result = crate::native_android_util_base64::ByteArray::from_vec(bytes)
        .and_then(|bytes| crate::native_android_util_base64::encode_to_string(Some(&bytes), flags));
    match result {
        Ok(value) if receive(context, value.as_ptr(), value.len()) => std::ptr::null_mut(),
        Ok(_) => native_throwable_sdk::out_of_memory_failure().into_owned_handle(),
        Err(original) => original.into_owned_handle(),
    }
}
