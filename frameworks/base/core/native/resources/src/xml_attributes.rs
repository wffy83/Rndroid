// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! XmlBlock.Parser's actual AttributeSet facet. Delegates to its original
//! ResXMLParser/StringBlock, preserving precompiled values and same-cursor state.
use crate::native_attribute_set::{AttributeSet, Lookup, Options, PullAttributeSource, Result, Text};
#[cfg(native_framework_libcore)]
use crate::native_framework_resources;
use native_handler_runtime::CallbackFailure;
use native_framework_resources::{CompiledXmlEvent, PackageResourcesError};
use native_system_resources_client::ClassifiedXmlResourceError;
use std::{ffi::c_void, sync::Arc};
use native_utf16::EncodeUtf16 as _;
use super::Cursor;

extern "C" {
    fn native_compiled_xml_attribute_count(parser: *const c_void) -> i32;
    fn native_compiled_xml_attribute_namespace(parser: *const c_void, index: i32) -> i32;
    fn native_compiled_xml_attribute_name(parser: *const c_void, index: i32) -> i32;
    fn native_compiled_xml_attribute_resource(parser: *const c_void, index: i32) -> i32;
    fn native_compiled_xml_attribute_index(parser: *const c_void, namespace: *const u16, namespace_length: usize,
        name: *const u16, name_length: usize) -> i32;
    fn native_compiled_xml_attribute_data_type(parser: *const c_void, index: i32) -> i32;
    fn native_compiled_xml_attribute_data(parser: *const c_void, index: i32) -> i32;
    fn native_compiled_xml_id_attribute(parser: *const c_void) -> i32;
    fn native_compiled_xml_class_attribute(parser: *const c_void) -> i32;
    fn native_compiled_xml_style_attribute(parser: *const c_void) -> i32;
}

/// Holding table:
/// - cursor / independently retained same-owner member / original XmlBlock.Parser,
///   mutable parse state and final StringBlock / last parser or attributes handle
///   release; explicit close invalidates the shared parse state immediately.
/// Reads and final release stay on the original serialized caller; this handle
/// is neither Send nor Sync. No attribute snapshot or extra parser is allocated.
pub struct XmlAttributes { cursor: Arc<Cursor> }
impl Clone for XmlAttributes { fn clone(&self) -> Self { Self { cursor: self.cursor.clone() } } }

/// Direct owner projection of the original resource parser, without SDK calls
/// for attribute operations. The existing SDK reference supplies the same body.
/// # Safety
/// The parser is this Framework owner's same-version XmlBlock.Parser. Its
/// operations/close and all projected facets are serialized on the caller.
pub unsafe fn xml_attribute_set(parser: &native_system_resources_client::XmlResourceParser) -> Result<XmlAttributes> {
    let view = parser.sdk_view()?;
    // sdk_view retains the original allocation; adopt a separate original Arc
    // obligation before that temporary view goes away.
    let pointer = view.as_handle().cast::<Cursor>();
    Arc::increment_strong_count(pointer);
    Ok(XmlAttributes { cursor: Arc::from_raw(pointer) })
}

/// Original ResourcesImpl layout parser factory over an already selected same
/// AssetManager. Reuses loadXmlResourceParser/XmlBlock and its existing cache;
/// callers hold their own original resources, without constructing a Context.
pub fn xml_layout_parser(assets: &native_framework_resources::ResourceAssets, id: u32)
    -> std::result::Result<native_system_resources_client::XmlResourceParser, PackageResourcesError> {
    let handle = super::open_result(assets, id, "layout")?;
    Ok(unsafe { super::adopt_layout_parser(handle) })
}

fn null_document() -> CallbackFailure {
    native_throwable_sdk::null_pointer_message(Some(&"Null document".to_utf16_vec()))
}
impl XmlAttributes {
    fn handle(&self) -> *const c_void { Arc::as_ptr(&self.cursor).cast() }

    /// Advances the same XmlBlock.Parser, moving the original event strings to its caller.
    /// # Safety
    /// All parser and AttributeSet operations are serialized on the original caller.
    pub(crate) unsafe fn next_event(&mut self) -> std::result::Result<CompiledXmlEvent, ClassifiedXmlResourceError> {
        let state = unsafe { &mut *self.cursor.0.get() };
        state.next().map(|(_, event)| event).map_err(|cause| {
            let is_parser_error = matches!(cause, PackageResourcesError::XmlParser(_));
            let error = super::xml_read_error(cause);
            if is_parser_error { ClassifiedXmlResourceError::Parser(error) }
            else { ClassifiedXmlResourceError::Resource(error) }
        })
    }

    /// # Safety
    /// No other parser or AttributeSet operation can be in progress.
    pub(crate) unsafe fn close(&mut self) {
        unsafe { (*self.cursor.0.get()).close(); }
    }

    fn read<T>(&self, body: impl FnOnce(*mut c_void) -> T) -> Result<T> {
        let result = unsafe {
            let state = &*self.cursor.0.get();
            let parser = state.parser.as_ref().ok_or_else(null_document)?;
            parser.with_native_parser_read(|parser| Ok(body(parser)))
        };
        result.map_err(|error| match error {
            PackageResourcesError::Original { failure, .. } => failure,
            error => CallbackFailure::new(error),
        })
    }
    fn native(&self, body: impl FnOnce(*mut c_void) -> i32) -> Result<i32> {
        // Original JNI returns its sentinel in the same jint as actual data;
        // XmlBlock checks that result even when the parser is otherwise live.
        let value = self.read(body)?;
        if value == i32::MIN + 8 { Err(null_document()) } else { Ok(value) }
    }
    fn index(&self, namespace: Option<&[u16]>, name: Option<&[u16]>) -> Result<i32> {
        // nativeGetAttributeIndex has a message-less NPE for either null state
        // or name, unlike nativeGetAttributeData/Name's Null document sentinel.
        if unsafe { (*self.cursor.0.get()).parser.is_none() } || name.is_none() {
            return Err(native_throwable_sdk::null_pointer_failure());
        }
        let name = name.unwrap();
        self.read(|parser| unsafe { native_compiled_xml_attribute_index(parser,
            namespace.map_or(std::ptr::null(), <[u16]>::as_ptr), namespace.map_or(0, <[u16]>::len),
            name.as_ptr(), name.len()) })
    }
    fn lookup(&self, lookup: Lookup<'_>) -> Result<i32> {
        match lookup { Lookup::Index(index) => Ok(index),
            Lookup::Name { namespace, name } => self.index(namespace, name) }
    }
    fn kind(&self, index: i32) -> Result<i32> {
        self.native(|parser| unsafe { native_compiled_xml_attribute_data_type(parser, index) })
    }
    fn data(&self, index: i32) -> Result<i32> {
        self.native(|parser| unsafe { native_compiled_xml_attribute_data(parser, index) })
    }
    fn sequence(&self, id: i32) -> Result<Option<Text>> {
        let text = unsafe { super::pooled_text(self.handle(), id as u32)? };
        let text = text.ok_or_else(|| native_throwable_sdk::illegal_state_message(Some(
            &"Retrieving a string from the StringPool of an XmlBlock should never fail".to_utf16_vec())))?;
        Ok(Some(text.text().string_value()?))
    }
    fn indexed_int(&self, index: i32, default: i32) -> Result<i32> {
        if (16..=31).contains(&self.kind(index)?) { self.data(index) } else { Ok(default) }
    }
}
impl AttributeSet for XmlAttributes {
    fn attribute_count(&self) -> Result<i32> {
        if unsafe { (*self.cursor.0.get()).event } == 2 {
            self.native(|parser| unsafe { native_compiled_xml_attribute_count(parser) })
        } else { Ok(-1) }
    }
    fn attribute_namespace(&self, index: i32) -> Result<Option<Text>> {
        match self.native(|parser| unsafe { native_compiled_xml_attribute_namespace(parser, index) })? {
            id if id >= 0 => self.sequence(id),
            -1 => Ok(Some(Arc::new(Vec::new()))),
            _ => Err(native_throwable_sdk::index_out_of_bounds_message(Some(&index.to_string().to_utf16_vec()))),
        }
    }
    fn attribute_name(&self, index: i32) -> Result<Option<Text>> {
        let id = self.native(|parser| unsafe { native_compiled_xml_attribute_name(parser, index) })?;
        if id >= 0 { self.sequence(id) }
        else { Err(native_throwable_sdk::index_out_of_bounds_message(Some(&index.to_string().to_utf16_vec()))) }
    }
    fn attribute_value(&self, lookup: Lookup<'_>) -> Result<Option<Text>> {
        let index = self.lookup(lookup)?;
        if matches!(lookup, Lookup::Name { .. }) && index < 0 { return Ok(None); }
        // Match the same original accessor including close failure, StringBlock
        // callbacks and TypedValue coercion; never read a snapshot's rawValue.
        if unsafe { (*self.cursor.0.get()).parser.is_none() } { return Err(null_document()); }
        unsafe { super::original_attributes::attribute_value(self.handle(), index) }
    }
    fn position_description(&self) -> Result<Option<Text>> {
        let value = unsafe { (*self.cursor.0.get()).parser.as_ref()
            .and_then(native_framework_resources::CompiledResourceXml::position_description) };
        value.map(|value| Some(Arc::new(value))).ok_or_else(null_document)
    }
    fn attribute_name_resource(&self, index: i32) -> Result<i32> {
        self.native(|parser| unsafe { native_compiled_xml_attribute_resource(parser, index) })
    }
    fn attribute_list_value(&self, lookup: Lookup<'_>, options: Options<'_>, default: i32) -> Result<i32> {
        let index = self.lookup(lookup)?;
        if matches!(lookup, Lookup::Name { .. }) && index < 0 { return Ok(default); }
        let kind = self.kind(index)?;
        let value = self.data(index)?;
        if kind == 3 {
            // XmlBlock passes the StringBlock CharSequence, not its toString.
            // For actual String sequences equals uses UTF-16 contents; styled
            // sequences retain Object.equals and cannot equal String options.
            let text = unsafe { super::pooled_text(self.handle(), value as u32)? };
            let Some(text) = text else { return Ok(default); };
            if text.text().len()? == 0 { return Ok(default); }
            let options = options.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            if text.text().as_any().is::<crate::native_spannable::PlainText>() {
                let units = text.text().string_value()?;
                Ok(options.iter().position(|option| *option == Some(units.as_slice())).map_or(default, |index| index as i32))
            } else { Ok(default) }
        } else { Ok(value) }
    }
    fn attribute_boolean_value(&self, lookup: Lookup<'_>, default: bool) -> Result<bool> {
        let index = self.lookup(lookup)?;
        if matches!(lookup, Lookup::Name { .. }) && index < 0 { return Ok(default); }
        if (16..=31).contains(&self.kind(index)?) { Ok(self.data(index)? != 0) } else { Ok(default) }
    }
    fn attribute_resource_value(&self, lookup: Lookup<'_>, default: i32) -> Result<i32> {
        let index = self.lookup(lookup)?;
        if matches!(lookup, Lookup::Name { .. }) && index < 0 { return Ok(default); }
        if self.kind(index)? == 1 { self.data(index) } else { Ok(default) }
    }
    fn attribute_int_value(&self, lookup: Lookup<'_>, default: i32) -> Result<i32> {
        let index = self.lookup(lookup)?;
        if matches!(lookup, Lookup::Name { .. }) && index < 0 { return Ok(default); }
        self.indexed_int(index, default)
    }
    fn attribute_unsigned_int_value(&self, lookup: Lookup<'_>, default: i32) -> Result<i32> {
        self.attribute_int_value(lookup, default)
    }
    fn attribute_float_value(&self, lookup: Lookup<'_>, default: f32) -> Result<f32> {
        let index = self.lookup(lookup)?;
        if matches!(lookup, Lookup::Name { .. }) && index < 0 { return Ok(default); }
        if self.kind(index)? == 4 { Ok(f32::from_bits(self.data(index)? as u32)) }
        else { Err(native_throwable_sdk::runtime_exception_message(Some(&"not a float!".to_utf16_vec()))) }
    }
    fn id_attribute(&self) -> Result<Option<Text>> {
        let id = self.native(|parser| unsafe { native_compiled_xml_id_attribute(parser) })?;
        if id >= 0 { self.sequence(id) } else { Ok(None) }
    }
    fn class_attribute(&self) -> Result<Option<Text>> {
        let id = self.native(|parser| unsafe { native_compiled_xml_class_attribute(parser) })?;
        if id >= 0 { self.sequence(id) } else { Ok(None) }
    }
    fn id_attribute_resource_value(&self, default: i32) -> Result<i32> {
        self.attribute_resource_value(Lookup::Name { namespace: None, name: Some(&[105, 100]) }, default)
    }
    fn style_attribute(&self) -> Result<i32> {
        self.native(|parser| unsafe { native_compiled_xml_style_attribute(parser) })
    }
}
impl PullAttributeSource for XmlAttributes {
    fn attribute_count(&self) -> Result<i32> { AttributeSet::attribute_count(self) }
    fn attribute_namespace(&self, index: i32) -> Result<Option<Text>> { AttributeSet::attribute_namespace(self, index) }
    fn attribute_name(&self, index: i32) -> Result<Option<Text>> { AttributeSet::attribute_name(self, index) }
    fn attribute_value(&self, lookup: Lookup<'_>) -> Result<Option<Text>> { AttributeSet::attribute_value(self, lookup) }
    fn position_description(&self) -> Result<Option<Text>> { AttributeSet::position_description(self) }
    fn attribute_set(&self) -> Option<&dyn AttributeSet> { Some(self) }
}
