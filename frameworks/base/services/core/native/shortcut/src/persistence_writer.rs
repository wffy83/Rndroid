// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Shortcut's writeAttr overloads over Xml's original shared selected serializer.

use std::io::{self, Write};
#[cfg(target_os = "android")]
use native_framework::native_xml::serializer::{self, ResolvedSerializer};
#[cfg(target_os = "android")]
pub(super) struct Writer<'a>(ResolvedSerializer<'a>);
#[cfg(not(target_os = "android"))]
pub(super) struct Writer<'a>(android_binary_xml::Writer<&'a mut dyn Write>);
#[cfg(target_os = "android")]
#[derive(Debug)]
pub(in crate::native_shortcut_state) struct OriginalWriteFailure(pub native_handler_runtime::CallbackFailure);
#[cfg(target_os = "android")]
pub(super) fn unpaired(message: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::Other, OriginalWriteFailure(
        native_handler_runtime::CallbackFailure::new(io::Error::new(io::ErrorKind::Unsupported, message))))
}
#[cfg(target_os = "android")]
impl std::fmt::Display for OriginalWriteFailure {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { self.0.fmt(out) }
}
#[cfg(target_os = "android")]
impl std::error::Error for OriginalWriteFailure {}
#[cfg(target_os = "android")]
fn error(error: Box<dyn std::error::Error + Send + Sync>) -> io::Error {
    match serializer::original_failure(error) {
        serializer::OriginalFailure::Io(error) => error,
        serializer::OriginalFailure::Throwable { failure, .. } => io::Error::new(io::ErrorKind::Other, OriginalWriteFailure(failure)),
        serializer::OriginalFailure::Native(error) => io::Error::new(io::ErrorKind::Other,
            OriginalWriteFailure(native_handler_runtime::CallbackFailure::from_boxed(error))),
    }
}
impl<'a> Writer<'a> {
    pub fn new(output: &'a mut dyn Write) -> io::Result<Self> {
        #[cfg(target_os = "android")]
        { ResolvedSerializer::new(output).map(Self).map_err(error) }
        #[cfg(not(target_os = "android"))]
        { android_binary_xml::Writer::new(output).map(Self) }
    }
    pub fn start_document(&mut self) -> io::Result<()> {
        #[cfg(target_os = "android")]
        { self.0.start_document_with_indent(false).map_err(error) }
        #[cfg(not(target_os = "android"))]
        { self.0.start_document() }
    }
    pub fn start_tag(&mut self, tag: &str) -> io::Result<()> {
        #[cfg(target_os = "android")]
        { self.0.start_tag(tag).map_err(error) }
        #[cfg(not(target_os = "android"))]
        { self.0.start_tag(tag) }
    }
    pub fn end_tag(&mut self, tag: &str) -> io::Result<()> {
        #[cfg(target_os = "android")]
        { self.0.end_tag(tag).map_err(error) }
        #[cfg(not(target_os = "android"))]
        { self.0.end_tag(tag) }
    }
    pub fn end_document(&mut self) -> io::Result<()> {
        #[cfg(target_os = "android")]
        { self.0.end_document().map_err(error) }
        #[cfg(not(target_os = "android"))]
        { self.0.end_document() }
    }
    pub fn attribute_string(&mut self, name: &str, text: &str) -> io::Result<()> {
        #[cfg(target_os = "android")]
        { self.0.attribute(name, text).map_err(error) }
        #[cfg(not(target_os = "android"))]
        { self.0.attribute_string(name, text) }
    }
    pub fn attribute_string_utf16(&mut self, name: &str, text: &[u16]) -> io::Result<()> {
        #[cfg(target_os = "android")]
        { self.0.attribute_utf16(name, text).map_err(error) }
        #[cfg(not(target_os = "android"))]
        { self.0.attribute_string_utf16(name, text) }
    }
    // Original ShortcutService.writeAttr uses decimal/0/1 Strings, not typed numbers.
    pub fn attribute_int(&mut self, name: &str, value: i32) -> io::Result<()> { self.attribute_string(name, &value.to_string()) }
    pub fn attribute_long(&mut self, name: &str, value: i64) -> io::Result<()> { self.attribute_string(name, &value.to_string()) }
    pub fn attribute_boolean(&mut self, name: &str, value: bool) -> io::Result<()> { self.attribute_string(name, if value { "1" } else { "0" }) }
    pub fn attribute_typed_int(&mut self, name: &str, value: i32) -> io::Result<()> {
        #[cfg(target_os = "android")]
        { self.0.attribute_int(name, value).map_err(error) }
        #[cfg(not(target_os = "android"))]
        { self.0.attribute_int(name, value) }
    }
    pub fn attribute_bytes_base64(&mut self, name: &str, value: &[u8]) -> io::Result<()> {
        #[cfg(target_os = "android")]
        { let _ = (name, value); Err(unpaired(
                "NativeBoundary: selected Shortcut Java Base64 String producer is not paired")) }
        #[cfg(not(target_os = "android"))]
        { self.0.attribute_bytes_base64(name, value) }
    }
}
