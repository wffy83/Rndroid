// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/util/Xml.java
// Copyright (C) 2007 The Android Open Source Project

//! Actual android.util.Xml KXml consumers. Parsing, DTD/entity rules, namespaces,
//! UTF-16, encoding and errors reside once in original CoreLibart/CoreOj owners.

#[cfg(native_core_oj_image)]
use crate::native_core_oj;
#[cfg(all(target_os = "android", not(native_core_oj_image)))]
use native_framework::native_core_oj;
#[cfg(target_os = "android")]
use native_core_oj::native_core_libart;
use super::{Attribute, Element, Event};
use native_core_libart::native_kxml::{
    parser::{self, ByteInput},
    KXmlParser,
};
use native_core_oj::{
    native_buffered_input_stream::ByteArray, native_input_stream_reader::NamedReader,
};
use native_handler_runtime::CallbackFailure;
use std::{
    cell::RefCell,
    io::{self, Read},
    rc::Rc,
};
fn failure(error: CallbackFailure) -> io::Error {
    io::Error::new(io::ErrorKind::Other, error)
}
fn original(error: io::Error) -> CallbackFailure {
    if let Some(error) = error
        .get_ref()
        .and_then(|e| e.downcast_ref::<CallbackFailure>())
    {
        return error.clone();
    }
    match super::into_uncaught(error) {
        Ok(error) => unsafe { CallbackFailure::from_uncaught(error) },
        Err(error) => CallbackFailure::new(error),
    }
}
/// The existing Rust Read arguments used by Native persistence fixtures/helpers.
/// This is only their original IO projection; actual Android FileInputStream
/// paths keep their typed stream above and never enter this erased Read facet.
/// input / same owned Rust input / original exclusive Read call / last holder.
#[derive(Clone)]
struct ReadInput(Rc<RefCell<Box<dyn Read>>>);
unsafe impl ByteInput for ReadInput {
    unsafe fn read_byte(&self) -> Result<i32, CallbackFailure> {
        let mut one = [0];
        let count = self.0.borrow_mut().read(&mut one).map_err(original)?;
        Ok(if count == 0 { -1 } else { i32::from(one[0]) })
    }
    unsafe fn read_array(
        &self,
        array: &ByteArray,
        offset: i32,
        count: i32,
    ) -> Result<i32, CallbackFailure> {
        // Rust Read cannot retain this original mutable slice. No callback can
        // legally borrow the same exclusive input during this synchronous call.
        let result = array.with_bytes_mut(|bytes| {
            self.0
                .borrow_mut()
                .read(&mut bytes[offset as usize..(offset + count) as usize])
        });
        result
            .map(|n| if n == 0 && count > 0 { -1 } else { n as i32 })
            .map_err(original)
    }
    fn available(&self) -> Result<i32, CallbackFailure> {
        Ok(0)
    }
    fn close(&self) -> Result<(), CallbackFailure> {
        Ok(())
    }
    fn open_reader(&self, name: &[u16]) -> Result<Rc<dyn parser::Reader>, CallbackFailure> {
        Ok(Rc::new(NamedReader::new(Rc::new(self.clone()), name)?))
    }
}
/// - parser / owned same CoreLibart KXml / original pull state and input / reader release; caller retains explicit input close.
/// This structural projection is the existing policy consumers' event boundary;
/// the full KXml UTF-16 token/property API remains directly available from Xml.
pub(super) struct TextReader {
    parser: KXmlParser,
}
impl TextReader {
    pub(super) fn from_fast_original(
        input: Rc<dyn ByteInput>,
        encoding: Option<&[u16]>,
    ) -> io::Result<Self> {
        // makeTyped's forwarding allocation folds away for this existing
        // structural event consumer; its same KXml and typed Element operations
        // remain in their original owners.
        let parser = super::new_fast_pull_parser().map_err(failure)?.0;
        unsafe { parser.set_input_stream(Some(input.as_ref()), encoding) }.map_err(failure)?;
        Ok(Self { parser })
    }

    pub(super) fn from_original(
        input: Rc<dyn ByteInput>,
        encoding: Option<&[u16]>,
    ) -> io::Result<Self> {
        let parser = super::new_pull_parser().map_err(failure)?.0;
        unsafe { parser.set_input_stream(Some(input.as_ref()), encoding) }.map_err(failure)?;
        Ok(Self { parser })
    }
    pub(super) fn new(file: std::fs::File) -> io::Result<Self> {
        Self::from_stream(Box::new(file))
    }
    pub(super) fn from_stream(input: Box<dyn Read>) -> io::Result<Self> {
        Self::from_kxml_stream(input)
    }
    pub(super) fn from_kxml_stream(input: Box<dyn Read>) -> io::Result<Self> {
        Self::from_original(
            Rc::new(ReadInput(Rc::new(RefCell::new(input)))),
            Some(&"UTF-8".encode_utf16().collect::<Vec<_>>()),
        )
    }
    pub(super) fn next_event(&mut self) -> io::Result<Event> {
        loop {
            let event = unsafe { self.parser.next() }.map_err(failure)?;
            match event {
                parser::START_TAG => {
                    let name = self.parser.name().expect("START_TAG has name");
                    let mut attributes = Vec::new();
                    attributes
                        .try_reserve(self.parser.attribute_count().max(0) as usize)
                        .map_err(|_| failure(native_throwable_sdk::out_of_memory_failure()))?;
                    for i in 0..self.parser.attribute_count() {
                        attributes.push(Attribute {
                            name: String::from_utf16_lossy(
                                self.parser
                                    .attribute_name(i)
                                    .map_err(failure)?
                                    .as_deref()
                                    .unwrap_or(&[]),
                            ),
                            namespace: self
                                .parser
                                .attribute_namespace(i)
                                .map_err(failure)?
                                .map(|ns| String::from_utf16_lossy(&ns))
                                .filter(|ns| !ns.is_empty()),
                            value: crate::android_binary_xml::AttributeValue::Utf16(
                                self.parser
                                    .attribute_value(i)
                                    .map_err(failure)?
                                    .map_or_else(Vec::new, |text| text.to_vec()),
                            ),
                            binary_type: None,
                        });
                    }
                    return Ok(Event::Start(Element {
                        name: String::from_utf16_lossy(&name),
                        depth: self.parser.depth() as usize,
                        attributes,
                    }));
                }
                parser::END_TAG => {
                    return Ok(Event::End {
                        name: String::from_utf16_lossy(
                            self.parser.name().as_deref().unwrap_or(&[]),
                        ),
                        depth: self.parser.depth() as usize,
                    })
                }
                parser::TEXT => {
                    return Ok(Event::Text(String::from_utf16_lossy(
                        self.parser.text().as_deref().unwrap_or(&[]),
                    )))
                }
                parser::END_DOCUMENT => return Ok(Event::EndDocument),
                _ => {}
            }
        }
    }
}
