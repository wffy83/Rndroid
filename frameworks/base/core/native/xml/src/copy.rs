// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Complete Xml.copy/normalizeNamespace control flow over real parser/serializer
//! owners. No tokenizer, codec, forwarding object, or event snapshot is added.
#![allow(missing_docs)]

#[cfg(native_core_oj_image)]
use crate::native_core_oj;
#[cfg(all(target_os = "android", not(native_core_oj_image)))]
use native_framework::native_core_oj;
#[cfg(target_os = "android")]
use native_core_oj::native_core_libart;
use native_core_libart::native_kxml::{parser::*, KXmlParser, KXmlSerializer};
use native_handler_runtime::CallbackFailure;
use native_throwable_sdk as t;
use std::{
    io::{self},
    sync::Arc,
};
/// The actual parser getter/advance responsibilities used by this utility.
/// Getter calls remain separate so prefix output and failures preserve order.
pub trait CopyInput {
    type Error;
    type Text: CopyText;
    fn event_type(&self) -> Result<i32, Self::Error>;
    fn input_encoding(&self) -> Result<Option<Self::Text>, Self::Error>;
    unsafe fn next_token(&mut self) -> Result<i32, Self::Error>;
    fn namespace(&self) -> Result<Option<Self::Text>, Self::Error>;
    fn name(&self) -> Result<Option<Self::Text>, Self::Error>;
    fn text(&self) -> Result<Option<Self::Text>, Self::Error>;
    fn attribute_count(&self) -> Result<i32, Self::Error>;
    fn attribute_namespace(&self, index: i32) -> Result<Option<Self::Text>, Self::Error>;
    fn attribute_name(&self, index: i32) -> Result<Option<Self::Text>, Self::Error>;
    fn attribute_value(&self, index: i32) -> Result<Option<Self::Text>, Self::Error>;
}
/// Borrowed arguments to the original serializer calls. The utility owns no
/// copied graph, attribute array, serializer state, stream or registration.
pub enum CopyEvent<'a> {
    StartDocument(Option<&'a [u16]>),
    EndDocument,
    StartTag(Option<&'a [u16]>, Option<&'a [u16]>),
    EndTag(Option<&'a [u16]>, Option<&'a [u16]>),
    Attribute(Option<&'a [u16]>, Option<&'a [u16]>, Option<&'a [u16]>),
    Text(Option<&'a [u16]>),
    Cdata(Option<&'a [u16]>),
    Entity(Option<&'a [u16]>),
    Whitespace(Option<&'a [u16]>),
    Instruction(Option<&'a [u16]>),
    Comment(Option<&'a [u16]>),
    Doctype(Option<&'a [u16]>),
}
pub trait CopyOutput {
    type Error;
    unsafe fn emit(&mut self, event: CopyEvent<'_>) -> Result<(), Self::Error>;
}
#[derive(Debug)]
pub enum CopyError<P, S> {
    Input(P),
    Output(S),
    Original(CallbackFailure),
}
pub trait CopyText {
    fn units(&self) -> &[u16];
}
impl CopyText for Arc<[u16]> {
    fn units(&self) -> &[u16] {
        self
    }
}
impl CopyText for Arc<Vec<u16>> {
    fn units(&self) -> &[u16] {
        self.as_slice()
    }
}
fn units<T: CopyText>(text: &Option<T>) -> Option<&[u16]> {
    text.as_ref().map(CopyText::units)
}
fn normalize(namespace: Option<&[u16]>) -> Option<&[u16]> {
    namespace.filter(|v| !v.is_empty())
}
unsafe fn emit<P, S: CopyOutput>(
    output: &mut Option<&mut S>,
    event: CopyEvent<'_>,
) -> Result<(), CopyError<P, S::Error>> {
    output
        .as_deref_mut()
        .ok_or_else(|| CopyError::Original(t::null_pointer_failure()))?
        .emit(event)
        .map_err(CopyError::Output)
}
/// Original Xml.copy. No close or implicit flush is added; endDocument keeps
/// the chosen serializer's own behavior. Null output is checked at its actual
/// invocation, after evaluating the original parser getter arguments.
/// # Safety
/// Meet both actual owners' IO/mapping/array conditions through every callback.
pub unsafe fn copy<P: CopyInput, S: CopyOutput>(
    input: Option<&mut P>,
    mut output: Option<&mut S>,
) -> Result<(), CopyError<P::Error, S::Error>> {
    super::serializer::initialize();
    let input = input.ok_or_else(|| CopyError::Original(t::null_pointer_failure()))?;
    if input.event_type().map_err(CopyError::Input)? == START_DOCUMENT {
        let encoding = input.input_encoding().map_err(CopyError::Input)?;
        emit::<P::Error, S>(&mut output, CopyEvent::StartDocument(units(&encoding)))?;
    }
    loop {
        match input.next_token().map_err(CopyError::Input)? {
            START_DOCUMENT => {
                let encoding = input.input_encoding().map_err(CopyError::Input)?;
                emit::<P::Error, S>(&mut output, CopyEvent::StartDocument(units(&encoding)))?;
            }
            END_DOCUMENT => {
                emit::<P::Error, S>(&mut output, CopyEvent::EndDocument)?;
                return Ok(());
            }
            START_TAG => {
                let namespace = input.namespace().map_err(CopyError::Input)?;
                let name = input.name().map_err(CopyError::Input)?;
                emit::<P::Error, S>(
                    &mut output,
                    CopyEvent::StartTag(normalize(units(&namespace)), units(&name)),
                )?;
                let mut index = 0;
                while index < input.attribute_count().map_err(CopyError::Input)? {
                    let namespace = input.attribute_namespace(index).map_err(CopyError::Input)?;
                    let name = input.attribute_name(index).map_err(CopyError::Input)?;
                    let value = input.attribute_value(index).map_err(CopyError::Input)?;
                    emit::<P::Error, S>(
                        &mut output,
                        CopyEvent::Attribute(
                            normalize(units(&namespace)),
                            units(&name),
                            units(&value),
                        ),
                    )?;
                    index += 1;
                }
            }
            END_TAG => {
                let namespace = input.namespace().map_err(CopyError::Input)?;
                let name = input.name().map_err(CopyError::Input)?;
                emit::<P::Error, S>(
                    &mut output,
                    CopyEvent::EndTag(normalize(units(&namespace)), units(&name)),
                )?;
            }
            ENTITY_REF => {
                let name = input.name().map_err(CopyError::Input)?;
                emit::<P::Error, S>(&mut output, CopyEvent::Entity(units(&name)))?;
            }
            token @ (TEXT
            | CDSECT
            | IGNORABLE_WHITESPACE
            | PROCESSING_INSTRUCTION
            | COMMENT
            | DOCDECL) => {
                let text = input.text().map_err(CopyError::Input)?;
                emit::<P::Error, S>(
                    &mut output,
                    match token {
                        TEXT => CopyEvent::Text(units(&text)),
                        CDSECT => CopyEvent::Cdata(units(&text)),
                        IGNORABLE_WHITESPACE => CopyEvent::Whitespace(units(&text)),
                        PROCESSING_INSTRUCTION => CopyEvent::Instruction(units(&text)),
                        COMMENT => CopyEvent::Comment(units(&text)),
                        DOCDECL => CopyEvent::Doctype(units(&text)),
                        _ => unreachable!(),
                    },
                )?;
            }
            token => {
                return Err(CopyError::Original(t::illegal_state_message(Some(
                    &format!("Unknown token {token}")
                        .encode_utf16()
                        .collect::<Vec<_>>(),
                ))))
            }
        }
    }
}
macro_rules! kxml_input {
    ($ty:ty) => {
        impl CopyInput for $ty {
            type Error = CallbackFailure;
            type Text = Arc<[u16]>;
            fn event_type(&self) -> Result<i32, Self::Error> {
                let p: &KXmlParser = self;
                Ok(p.event_type())
            }
            fn input_encoding(&self) -> Result<Option<Self::Text>, Self::Error> {
                let p: &KXmlParser = self;
                Ok(p.input_encoding())
            }
            unsafe fn next_token(&mut self) -> Result<i32, Self::Error> {
                let p: &KXmlParser = self;
                p.next_token()
            }
            fn namespace(&self) -> Result<Option<Self::Text>, Self::Error> {
                let p: &KXmlParser = self;
                Ok(p.namespace())
            }
            fn name(&self) -> Result<Option<Self::Text>, Self::Error> {
                let p: &KXmlParser = self;
                Ok(p.name())
            }
            fn text(&self) -> Result<Option<Self::Text>, Self::Error> {
                let p: &KXmlParser = self;
                Ok(p.text())
            }
            fn attribute_count(&self) -> Result<i32, Self::Error> {
                let p: &KXmlParser = self;
                Ok(p.attribute_count())
            }
            fn attribute_namespace(&self, i: i32) -> Result<Option<Self::Text>, Self::Error> {
                let p: &KXmlParser = self;
                p.attribute_namespace(i)
            }
            fn attribute_name(&self, i: i32) -> Result<Option<Self::Text>, Self::Error> {
                let p: &KXmlParser = self;
                p.attribute_name(i)
            }
            fn attribute_value(&self, i: i32) -> Result<Option<Self::Text>, Self::Error> {
                let p: &KXmlParser = self;
                p.attribute_value(i)
            }
        }
    };
}
kxml_input!(KXmlParser);
kxml_input!(super::TypedKXmlParser);
impl CopyOutput for KXmlSerializer {
    type Error = CallbackFailure;
    unsafe fn emit(&mut self, event: CopyEvent<'_>) -> Result<(), Self::Error> {
        match event {
            CopyEvent::StartDocument(e) => self.start_document(e, Some(true)),
            CopyEvent::EndDocument => self.end_document(),
            CopyEvent::StartTag(ns, n) => self.start_tag(ns, n).map(|_| ()),
            CopyEvent::EndTag(ns, n) => self.end_tag(ns, n).map(|_| ()),
            CopyEvent::Attribute(ns, n, v) => self.attribute(ns, n, v).map(|_| ()),
            CopyEvent::Text(v) => self.text(v).map(|_| ()),
            CopyEvent::Cdata(v) => self.cdsect(v),
            CopyEvent::Entity(v) => self.entity_ref(v),
            CopyEvent::Whitespace(v) => self.ignorable_whitespace(v),
            CopyEvent::Instruction(v) => self.processing_instruction(v),
            CopyEvent::Comment(v) => self.comment(v),
            CopyEvent::Doctype(v) => self.docdecl(v),
        }
    }
}
impl<'a> CopyOutput for Arc<crate::native_fast_xml_serializer::FastXmlSerializer<'a>> {
    type Error = crate::native_fast_xml_serializer::Error;
    unsafe fn emit(&mut self, event: CopyEvent<'_>) -> Result<(), Self::Error> {
        match event {
            CopyEvent::StartDocument(e) => self.start_document(e, Some(true)),
            CopyEvent::EndDocument => self.end_document(),
            CopyEvent::StartTag(ns, n) => self.start_tag(ns, n).map(|_| ()),
            CopyEvent::EndTag(ns, n) => self.end_tag(ns, n).map(|_| ()),
            CopyEvent::Attribute(ns, n, v) => self.attribute(ns, n, v).map(|_| ()),
            CopyEvent::Text(v) => self.text(v).map(|_| ()),
            CopyEvent::Cdata(v) => self.cdsect(v),
            CopyEvent::Entity(v) => self.entity_ref(v),
            CopyEvent::Whitespace(v) => self.ignorable_whitespace(v),
            CopyEvent::Instruction(v) => self.processing_instruction(v),
            CopyEvent::Comment(v) => self.comment(v),
            CopyEvent::Doctype(v) => self.docdecl(v),
        }
    }
}
impl<R: crate::android_binary_xml::Input> CopyInput for crate::android_binary_xml::ArtBinaryXmlPullParser<R> {
    type Error = io::Error;
    type Text = Arc<Vec<u16>>;
    fn event_type(&self) -> io::Result<i32> {
        Ok(self.get_event_type().into())
    }
    fn input_encoding(&self) -> io::Result<Option<Self::Text>> {
        Ok(Some(Arc::new(
            self.get_input_encoding().encode_utf16().collect(),
        )))
    }
    unsafe fn next_token(&mut self) -> io::Result<i32> {
        self.next_token().map(i32::from)
    }
    fn namespace(&self) -> io::Result<Option<Self::Text>> {
        Ok(self.get_namespace().map(|v| Arc::new(v.to_vec())))
    }
    fn name(&self) -> io::Result<Option<Self::Text>> {
        Ok(self.get_name())
    }
    fn text(&self) -> io::Result<Option<Self::Text>> {
        Ok(self.get_text())
    }
    fn attribute_count(&self) -> io::Result<i32> {
        Ok(self.get_attribute_count())
    }
    fn attribute_namespace(&self, i: i32) -> io::Result<Option<Self::Text>> {
        Ok(Some(Arc::new(self.get_attribute_namespace(i).to_vec())))
    }
    fn attribute_name(&self, i: i32) -> io::Result<Option<Self::Text>> {
        self.get_attribute_name(i)
    }
    fn attribute_value(&self, i: i32) -> io::Result<Option<Self::Text>> {
        self.get_attribute_value(i)
    }
}
impl<W: crate::android_binary_xml::Output> CopyOutput for crate::android_binary_xml::ArtBinaryXmlSerializer<W> {
    type Error = io::Error;
    unsafe fn emit(&mut self, event: CopyEvent<'_>) -> io::Result<()> {
        match event {
            CopyEvent::StartDocument(e) => self.start_document(e, Some(true)),
            CopyEvent::EndDocument => self.end_document().map(|_| ()),
            CopyEvent::StartTag(ns, n) => self.start_tag(ns, n),
            CopyEvent::EndTag(ns, n) => self.end_tag(ns, n),
            CopyEvent::Attribute(ns, n, v) => self.attribute(ns, n, v),
            CopyEvent::Text(v) => self.text(v),
            CopyEvent::Cdata(v) => self.cdsect(v),
            CopyEvent::Entity(v) => self.entity_ref(v),
            CopyEvent::Whitespace(v) => self.ignorable_whitespace(v),
            CopyEvent::Instruction(v) => self.processing_instruction(v),
            CopyEvent::Comment(v) => self.comment(v),
            CopyEvent::Doctype(v) => self.docdecl(v),
        }
    }
}

// Same complete parser behind Xml's zero-allocation returned interface view.
impl<P: CopyInput> CopyInput for super::PullParser<P> {
    type Error = P::Error;
    type Text = P::Text;
    fn event_type(&self) -> Result<i32, Self::Error> { CopyInput::event_type(&self.0) }
    fn input_encoding(&self) -> Result<Option<Self::Text>, Self::Error> { CopyInput::input_encoding(&self.0) }
    unsafe fn next_token(&mut self) -> Result<i32, Self::Error> { CopyInput::next_token(&mut self.0) }
    fn namespace(&self) -> Result<Option<Self::Text>, Self::Error> { CopyInput::namespace(&self.0) }
    fn name(&self) -> Result<Option<Self::Text>, Self::Error> { CopyInput::name(&self.0) }
    fn text(&self) -> Result<Option<Self::Text>, Self::Error> { CopyInput::text(&self.0) }
    fn attribute_count(&self) -> Result<i32, Self::Error> { CopyInput::attribute_count(&self.0) }
    fn attribute_namespace(&self, i: i32) -> Result<Option<Self::Text>, Self::Error> { CopyInput::attribute_namespace(&self.0, i) }
    fn attribute_name(&self, i: i32) -> Result<Option<Self::Text>, Self::Error> { CopyInput::attribute_name(&self.0, i) }
    fn attribute_value(&self, i: i32) -> Result<Option<Self::Text>, Self::Error> { CopyInput::attribute_value(&self.0, i) }
}
