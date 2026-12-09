// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Thin C SDK calls to Framework's original binary Xml APIs. This file contains
//! no XML, FastData or character-codec implementation and no persistent state.
mod binary_sdk_abi;
use binary_sdk_abi as abi;
use native_handler_runtime::CallbackFailure;
use std::{
    ffi::c_void,
    io::{self, Write},
    marker::PhantomData,
    ptr::NonNull,
};

extern "C" {
    fn native_xml_binary_pull_new(
        bytes: *const u8,
        length: usize,
        failure: *mut *mut c_void,
    ) -> *mut c_void;
    fn native_xml_binary_pull_resolve(
        bytes: *const u8,
        length: usize,
        failure: *mut *mut c_void,
    ) -> *mut c_void;
    fn native_xml_base64_decode(
        input: abi::Utf16,
        flags: i32,
        context: *mut c_void,
        receive: unsafe extern "C" fn(*mut c_void, *const u8, usize) -> bool,
    ) -> *mut c_void;
    fn native_xml_base64_encode(
        input: *const u8,
        length: usize,
        flags: i32,
        context: *mut c_void,
        receive: unsafe extern "C" fn(*mut c_void, *const u16, usize) -> bool,
    ) -> *mut c_void;
    fn native_xml_binary_pull_next(
        parser: *mut c_void,
        output: *mut abi::Event,
        failure: *mut *mut c_void,
    ) -> u32;
    fn native_xml_binary_pull_attribute(
        parser: *mut c_void,
        name: abi::Text,
        output: *mut abi::Utf16,
        present: *mut bool,
        failure: *mut *mut c_void,
    ) -> u32;
    fn native_xml_binary_pull_attribute_int(
        parser: *mut c_void,
        name: abi::Text,
        output: *mut i32,
        failure: *mut *mut c_void,
    ) -> u32;
    fn native_xml_binary_pull_attribute_boolean(
        parser: *mut c_void,
        name: abi::Text,
        default: bool,
        output: *mut bool,
        failure: *mut *mut c_void,
    ) -> u32;
    fn native_xml_binary_pull_release(parser: *mut c_void);
    fn native_xml_binary_serializer_new(
        output: abi::Output,
        failure: *mut *mut c_void,
    ) -> *mut c_void;
    fn native_xml_binary_serializer_release(serializer: *mut c_void);
    fn native_xml_binary_serializer_start_document(
        serializer: *mut c_void,
        failure: *mut *mut c_void,
    ) -> u32;
    fn native_xml_binary_serializer_start_tag(
        serializer: *mut c_void,
        name: abi::Text,
        failure: *mut *mut c_void,
    ) -> u32;
    fn native_xml_binary_serializer_end_tag(
        serializer: *mut c_void,
        name: abi::Text,
        failure: *mut *mut c_void,
    ) -> u32;
    fn native_xml_binary_serializer_attribute(
        serializer: *mut c_void,
        name: abi::Text,
        value: abi::Text,
        failure: *mut *mut c_void,
    ) -> u32;
    fn native_xml_binary_serializer_attribute_int(
        serializer: *mut c_void,
        name: abi::Text,
        value: i32,
        failure: *mut *mut c_void,
    ) -> u32;
    fn native_xml_binary_serializer_attribute_boolean(
        serializer: *mut c_void,
        name: abi::Text,
        value: bool,
        failure: *mut *mut c_void,
    ) -> u32;
    fn native_xml_binary_serializer_end_document(
        serializer: *mut c_void,
        failure: *mut *mut c_void,
    ) -> u32;
}
fn owned_failure(failure: *mut c_void) -> io::Error {
    if failure.is_null() {
        return io::Error::new(io::ErrorKind::Other, "invalid XML SDK failure completion");
    }
    io::Error::new(io::ErrorKind::Other, unsafe {
        CallbackFailure::from_owned_handle(failure)
    })
}
unsafe fn copied_text(value: abi::Text) -> io::Result<String> {
    // The paired Framework producer owns valid scalar UTF-8, and the complete
    // loan is copied before any next/getter/release operation can invalidate it.
    let mut bytes = Vec::new();
    bytes.try_reserve_exact(value.length).map_err(|_| {
        io::Error::new(
            io::ErrorKind::Other,
            native_throwable_sdk::out_of_memory_failure(),
        )
    })?;
    bytes.extend_from_slice(std::slice::from_raw_parts(value.data, value.length));
    Ok(String::from_utf8_unchecked(bytes))
}

unsafe fn copied_utf16(value: abi::Utf16) -> io::Result<Vec<u16>> {
    let mut units = Vec::new();
    units.try_reserve_exact(value.length).map_err(|_| {
        io::Error::new(
            io::ErrorKind::Other,
            native_throwable_sdk::out_of_memory_failure(),
        )
    })?;
    units.extend_from_slice(std::slice::from_raw_parts(value.data, value.length));
    Ok(units)
}

/// Original Android Base64.decode(String, flags); all UTF-8 conversion, decoding,
/// skip/padding rules and actual IllegalArgumentException stay in Frame/Core.
pub fn base64_decode(input: &[u16], flags: i32) -> io::Result<Vec<u8>> {
    // API: M:android.util.Base64#decode(String,int)
    unsafe extern "C" fn receive_decoded_bytes(
        context: *mut c_void,
        data: *const u8,
        length: usize,
    ) -> bool {
        let result = &mut *context.cast::<Vec<u8>>();
        if result.try_reserve_exact(length).is_err() {
            return false;
        }
        result.extend_from_slice(std::slice::from_raw_parts(data, length));
        true
    }
    let mut result = Vec::new();
    let failure = unsafe {
        native_xml_base64_decode(
            abi::Utf16::new(input),
            flags,
            (&mut result as *mut Vec<u8>).cast(),
            receive_decoded_bytes,
        )
    };
    if failure.is_null() {
        Ok(result)
    } else {
        Err(owned_failure(failure))
    }
}

/// Original Android Base64.encodeToString(byte[], flags), using the existing
/// Framework encoder. Its result is guaranteed ASCII by that original API.
pub fn base64_encode(input: &[u8], flags: i32) -> io::Result<String> {
    // API: M:android.util.Base64#encodeToString(byte[],int)
    unsafe extern "C" fn receive_encoded_ascii(
        context: *mut c_void,
        units: *const u16,
        length: usize,
    ) -> bool {
        let result = &mut *context.cast::<Vec<u8>>();
        if result.try_reserve_exact(length).is_err() {
            return false;
        }
        // The actual paired encoder produces only its ASCII alphabet/padding/newlines.
        result.extend(
            std::slice::from_raw_parts(units, length)
                .iter()
                .map(|unit| *unit as u8),
        );
        true
    }
    let mut result = Vec::new();
    let failure = unsafe {
        native_xml_base64_encode(
            input.as_ptr(),
            input.len(),
            flags,
            (&mut result as *mut Vec<u8>).cast(),
            receive_encoded_ascii,
        )
    };
    if failure.is_null() {
        Ok(unsafe { String::from_utf8_unchecked(result) })
    } else {
        Err(owned_failure(failure))
    }
}

/// handle / member / same Framework parser / final SDK release.
/// input / external borrow / actual caller's immutable bytes / final SDK release.
/// The lifetime prevents both input invalidation and parser release while a
/// current Element is borrowed. No APP class, object map or codec is created.
pub struct Reader<'a> {
    handle: NonNull<c_void>,
    input: PhantomData<&'a [u8]>,
}
impl<'a> Reader<'a> {
    /// Original binary factory and setInput on the same borrowed source bytes.
    pub fn new(bytes: &'a [u8]) -> io::Result<Self> {
        Self::construct(bytes, false)
    }
    /// Original resolvePullParser's preselected binary branch, including its
    /// IOException(parser exception) cause wrapper on setInput failure.
    pub fn resolve_binary(bytes: &'a [u8]) -> io::Result<Self> {
        Self::construct(bytes, true)
    }
    fn construct(bytes: &'a [u8], resolve: bool) -> io::Result<Self> {
        let mut failure = std::ptr::null_mut();
        let handle = unsafe {
            if resolve {
                native_xml_binary_pull_resolve(bytes.as_ptr(), bytes.len(), &mut failure)
            } else {
                native_xml_binary_pull_new(bytes.as_ptr(), bytes.len(), &mut failure)
            }
        };
        Ok(Self {
            handle: NonNull::new(handle).ok_or_else(|| owned_failure(failure))?,
            input: PhantomData,
        })
    }
    /// Advances the same parser. Current-tag getter access borrows this Reader,
    /// so a safe consumer cannot advance/release it while using that tag.
    pub fn next_event(&mut self) -> io::Result<Event<'_>> {
        let mut output = std::mem::MaybeUninit::uninit();
        let mut failure = std::ptr::null_mut();
        let status = unsafe {
            native_xml_binary_pull_next(self.handle.as_ptr(), output.as_mut_ptr(), &mut failure)
        };
        if status != 0 {
            return Err(owned_failure(failure));
        }
        let output = unsafe { output.assume_init() };
        Ok(match output.kind {
            2 => Event::Start(Element {
                name: unsafe { copied_text(output.name)? },
                depth: output.depth,
                handle: self.handle,
                reader: PhantomData,
            }),
            3 => Event::End {
                name: unsafe { copied_text(output.name)? },
                depth: output.depth,
            },
            1 => Event::EndDocument,
            _ => Event::Text,
        })
    }
}
impl Drop for Reader<'_> {
    fn drop(&mut self) {
        unsafe { native_xml_binary_pull_release(self.handle.as_ptr()) };
    }
}
/// A current-tag API view; all getter algorithms and typed failures stay in Frame.
pub struct Element<'a> {
    /// Current local name, copied during its synchronous getter loan.
    pub name: String,
    /// Current start-tag depth.
    pub depth: i32,
    handle: NonNull<c_void>,
    reader: PhantomData<&'a ()>,
}
impl Element<'_> {
    /// Original nullable getAttributeValue(null, name), copied as complete UTF-16
    /// rather than forcing a scalar string at the shared parser boundary.
    pub fn utf16(&self, name: &str) -> io::Result<Option<Vec<u16>>> {
        let mut output = std::mem::MaybeUninit::uninit();
        let mut present = false;
        let mut failure = std::ptr::null_mut();
        let status = unsafe {
            native_xml_binary_pull_attribute(
                self.handle.as_ptr(),
                abi::Text::new(name),
                output.as_mut_ptr(),
                &mut present,
                &mut failure,
            )
        };
        if status != 0 {
            return Err(owned_failure(failure));
        }
        if present {
            Ok(Some(unsafe { copied_utf16(output.assume_init())? }))
        } else {
            Ok(None)
        }
    }
    /// Original mandatory typed integer getter, including its real parser exception.
    pub fn integer(&self, name: &str) -> io::Result<i32> {
        let mut output = 0;
        let mut failure = std::ptr::null_mut();
        let status = unsafe {
            native_xml_binary_pull_attribute_int(
                self.handle.as_ptr(),
                abi::Text::new(name),
                &mut output,
                &mut failure,
            )
        };
        if status == 0 {
            Ok(output)
        } else {
            Err(owned_failure(failure))
        }
    }
    /// Original default typed boolean getter; Frame retains the malformed/missing catch.
    pub fn boolean(&self, name: &str, default: bool) -> io::Result<bool> {
        let mut output = default;
        let mut failure = std::ptr::null_mut();
        let status = unsafe { native_xml_binary_pull_attribute_boolean(
            self.handle.as_ptr(), abi::Text::new(name), default, &mut output, &mut failure) };
        if status == 0 { Ok(output) } else { Err(owned_failure(failure)) }
    }
}
/// Copied token data plus a borrow of the same parser for current-tag getters.
pub enum Event<'a> {
    /// Original START_TAG.
    Start(Element<'a>),
    /// Original END_TAG and its pre-pop depth.
    End {
        /// Local name.
        name: String,
        /// Original depth.
        depth: i32,
    },
    /// Text ignored by this original SettingsState consumer.
    Text,
    /// Original END_DOCUMENT.
    EndDocument,
}

struct Output<'a, W> {
    output: &'a mut W,
    failure: Option<io::Error>,
}
// API: M:java.io.OutputStream#write(byte[],int,int)
unsafe extern "C" fn write<W: Write>(
    context: *mut c_void,
    bytes: *const u8,
    length: usize,
) -> bool {
    let context = &mut *context.cast::<Output<'_, W>>();
    match context
        .output
        .write_all(std::slice::from_raw_parts(bytes, length))
    {
        Ok(()) => true,
        Err(error) => {
            context.failure = Some(error);
            false
        }
    }
}
// API: M:java.io.OutputStream#flush()
unsafe extern "C" fn flush<W: Write>(context: *mut c_void) -> bool {
    let context = &mut *context.cast::<Output<'_, W>>();
    match context.output.flush() {
        Ok(()) => true,
        Err(error) => {
            context.failure = Some(error);
            false
        }
    }
}

/// handle / member / same Framework serializer and its pending bytes / release.
/// context / member / stable SDK callback context / after Framework release.
/// context.output / external borrow / original same output receiver / owner end.
/// context.failure / member / actual upstream failure payload / returned error.
/// Drop releases only the serializer; no aborted write or flush occurs implicitly.
pub struct Writer<'a, W: Write> {
    handle: NonNull<c_void>,
    context: Box<Output<'a, W>>,
}
impl<'a, W: Write> Writer<'a, W> {
    /// Creates the original Framework ArtBinaryXmlSerializer on this actual stream.
    pub fn new(output: &'a mut W) -> io::Result<Self> {
        let mut context = Box::new(Output {
            output,
            failure: None,
        });
        let ops = abi::Output {
            context: (&mut *context as *mut Output<'a, W>).cast(),
            write: write::<W>,
            flush: flush::<W>,
        };
        let mut failure = std::ptr::null_mut();
        let handle = unsafe { native_xml_binary_serializer_new(ops, &mut failure) };
        Ok(Self {
            handle: NonNull::new(handle).ok_or_else(|| owned_failure(failure))?,
            context,
        })
    }
    fn invoke(
        &mut self,
        call: impl FnOnce(*mut c_void, *mut *mut c_void) -> u32,
    ) -> io::Result<()> {
        let mut failure = std::ptr::null_mut();
        match call(self.handle.as_ptr(), &mut failure) {
            0 => Ok(()),
            1 => Err(self.context.failure.take().unwrap_or_else(|| {
                io::Error::new(io::ErrorKind::Other, "invalid upstream XML SDK completion")
            })),
            _ => Err(owned_failure(failure)),
        }
    }
    /// Original startDocument(null, true).
    pub fn start_document(&mut self) -> io::Result<()> {
        self.invoke(|handle, failure| unsafe {
            native_xml_binary_serializer_start_document(handle, failure)
        })
    }
    /// Original no-namespace startTag.
    pub fn start_tag(&mut self, name: &str) -> io::Result<()> {
        self.invoke(|handle, failure| unsafe {
            native_xml_binary_serializer_start_tag(handle, abi::Text::new(name), failure)
        })
    }
    /// Original no-namespace endTag.
    pub fn end_tag(&mut self, name: &str) -> io::Result<()> {
        self.invoke(|handle, failure| unsafe {
            native_xml_binary_serializer_end_tag(handle, abi::Text::new(name), failure)
        })
    }
    /// Original no-namespace string attribute.
    pub fn attribute_string(&mut self, name: &str, value: &str) -> io::Result<()> {
        self.invoke(|handle, failure| unsafe {
            native_xml_binary_serializer_attribute(
                handle,
                abi::Text::new(name),
                abi::Text::new(value),
                failure,
            )
        })
    }
    /// Original typed integer attribute.
    pub fn attribute_int(&mut self, name: &str, value: i32) -> io::Result<()> {
        self.invoke(|handle, failure| unsafe {
            native_xml_binary_serializer_attribute_int(handle, abi::Text::new(name), value, failure)
        })
    }
    /// Original typed boolean attribute.
    pub fn attribute_boolean(&mut self, name: &str, value: bool) -> io::Result<()> {
        self.invoke(|handle, failure| unsafe {
            native_xml_binary_serializer_attribute_boolean(
                handle,
                abi::Text::new(name),
                value,
                failure,
            )
        })
    }
    /// Original endDocument, draining and flushing only on this explicit call.
    pub fn end_document(&mut self) -> io::Result<()> {
        self.invoke(|handle, failure| unsafe {
            native_xml_binary_serializer_end_document(handle, failure)
        })
    }
}
impl<W: Write> Drop for Writer<'_, W> {
    fn drop(&mut self) {
        unsafe { native_xml_binary_serializer_release(self.handle.as_ptr()) };
    }
}
