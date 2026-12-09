// SPDX-License-Identifier: MIT
//! Complete com/android/org/kxml2/io/KXmlParser.java, Android 14.
//! UTF-16 is retained throughout; no XML tokenizer, entities or state move to Expat.
#![allow(missing_docs)] // Original named XmlPullParser surface is documented by its AOSP declaration.
#[cfg(native_framework_libcore)]
use crate::native_core_oj::native_decimal_parse;
use super::{argument, index, owned, resize, state, units, Text};
use crate::native_char_array_storage::CharArray;
use native_handler_runtime::CallbackFailure;
use native_throwable_sdk as throwable;
use std::{cell::RefCell, collections::HashMap, rc::Rc};
type Result<T> = std::result::Result<T, CallbackFailure>;
pub const START_DOCUMENT: i32 = 0;
pub const END_DOCUMENT: i32 = 1;
pub const START_TAG: i32 = 2;
pub const END_TAG: i32 = 3;
pub const TEXT: i32 = 4;
pub const CDSECT: i32 = 5;
pub const ENTITY_REF: i32 = 6;
pub const IGNORABLE_WHITESPACE: i32 = 7;
pub const PROCESSING_INSTRUCTION: i32 = 8;
pub const COMMENT: i32 = 9;
pub const DOCDECL: i32 = 10;
const XML_DECLARATION: i32 = 998;
const ELEMENTDECL: i32 = 11;
const ENTITYDECL: i32 = 12;
const ATTLISTDECL: i32 = 13;
const NOTATIONDECL: i32 = 14;
const PARAMETER_ENTITY_REF: i32 = 15;
pub const PROCESS_NAMESPACES: &str = "http://xmlpull.org/v1/doc/features.html#process-namespaces";
pub const PROCESS_DOCDECL: &str = "http://xmlpull.org/v1/doc/features.html#process-docdecl";
pub const RELAXED: &str = "http://xmlpull.org/v1/doc/features.html#relaxed";
pub const XMLDECL_VERSION: &str = "http://xmlpull.org/v1/doc/properties.html#xmldecl-version";
pub const XMLDECL_STANDALONE: &str = "http://xmlpull.org/v1/doc/properties.html#xmldecl-standalone";
pub const LOCATION: &str = "http://xmlpull.org/v1/doc/properties.html#location";
const XMLNS: &str = "http://www.w3.org/2000/xmlns/";
const XML: &str = "http://www.w3.org/XML/1998/namespace";
const TYPES: [&str; 11] = [
    "START_DOCUMENT",
    "END_DOCUMENT",
    "START_TAG",
    "END_TAG",
    "TEXT",
    "CDSECT",
    "ENTITY_REF",
    "IGNORABLE_WHITESPACE",
    "PROCESSING_INSTRUCTION",
    "COMMENT",
    "DOCDECL",
];
fn eq(text: Option<&[u16]>, literal: &str) -> bool {
    super::equals_ascii(text, literal)
}
fn printable(text: Option<&[u16]>) -> Vec<u16> {
    text.map_or_else(|| units("null"), <[u16]>::to_vec)
}
fn append(out: &mut Vec<u16>, value: &[u16]) -> Result<()> {
    out.try_reserve(value.len())
        .map_err(|_| throwable::out_of_memory_failure())?;
    out.extend_from_slice(value);
    Ok(())
}
fn ascii(out: &mut Vec<u16>, value: &str) -> Result<()> {
    append(out, &units(value))
}
fn put<K: std::hash::Hash + Eq, T>(
    map: &mut HashMap<K, T>,
    key: K,
    value: T,
) -> std::result::Result<(), std::collections::TryReserveError> {
    if !map.contains_key(&key) {
        map.try_reserve(1)?;
    }
    map.insert(key, value);
    Ok(())
}
fn grow<T: Clone>(
    array: &mut Vec<T>,
    length: usize,
    value: T,
) -> std::result::Result<(), std::collections::TryReserveError> {
    array.try_reserve_exact(length.saturating_sub(array.len()))?;
    array.resize(length, value);
    Ok(())
}
/// Actual original Reader argument. Its owner supplies synchronization, virtual
/// IO/errors and diagnostic text. No buffer or cursor is stored in this facet.
pub trait Reader {
    /// # Safety
    /// Serialize actual receiver/escaped array aliases through this read; no
    /// array storage loan may span a callback or be required for IO completion.
    unsafe fn read(&self, array: &CharArray, offset: i32, count: i32) -> Result<i32>;
    fn close(&self) -> Result<()>;
    fn description(&self) -> Result<Option<Text>>;
}
/// Actual InputStream argument and its one fixed InputStreamReader constructor.
/// # Safety
/// Every operation uses the same original cursor/error/close owner. open_reader
/// calls CoreOj's sole StreamDecoder and retains this same input, without lookup
/// registries, alternative providers, a copied codec, or a second stream.
pub unsafe trait ByteInput {
    unsafe fn read_byte(&self) -> Result<i32>;
    unsafe fn read_array(
        &self,
        array: &crate::native_byte_array_storage::ByteArray,
        offset: i32,
        count: i32,
    ) -> Result<i32>;
    fn available(&self) -> Result<i32>;
    fn close(&self) -> Result<()>;
    fn open_reader(&self, encoding: &[u16]) -> Result<Rc<dyn Reader>>;
}
/// Original getProperty's only result alternatives; no Java Object/Boolean box.
#[derive(Clone)]
pub enum Property {
    Text(Text),
    Boolean(bool),
}
#[derive(Clone, Copy, PartialEq)]
enum ValueContext {
    Attribute,
    Text,
    EntityDeclaration,
}
struct ContentSource {
    buffer: CharArray,
    position: i32,
    limit: i32,
}
struct Fields {
    location: Option<Text>,
    version: Option<Text>,
    standalone: Option<bool>,
    root: Option<Text>,
    system_id: Option<Text>,
    public_id: Option<Text>,
    process_docdecl: bool,
    process_nsp: bool,
    relaxed: bool,
    keep_namespace_attributes: bool,
    capture: Option<Vec<u16>>,
    entities: Option<HashMap<Option<Text>, CharArray>>,
    defaults: Option<HashMap<Text, HashMap<Text, Text>>>,
    depth: i32,
    elements: Vec<Option<Text>>,
    namespaces: Vec<Option<Text>>,
    counts: Vec<i32>,
    reader: Option<Rc<dyn Reader>>,
    encoding: Option<Text>,
    sources: Vec<ContentSource>,
    buffer: CharArray,
    position: i32,
    limit: i32,
    line: i32,
    column: i32,
    event: i32,
    whitespace: bool,
    namespace: Option<Text>,
    prefix: Option<Text>,
    name: Option<Text>,
    text: Option<Text>,
    degenerated: bool,
    attribute_count: i32,
    top_level: bool,
    attributes: Vec<Option<Text>>,
    error: Option<Text>,
    unresolved: bool,
}
/// Original unsynchronized parser. Short field/array borrows end before virtual
/// Reader calls, diagnostic toString, Throwable construction and final releases.
/// - fields.reader / owned same Reader or folded InputStreamReader / IO and diagnostic / setInput replacement or last holder; close is explicit only.
/// - fields.location,version,root,system_id,public_id,encoding / owned immutable UTF-16 / original properties and DTD metadata / original assignment or final release (reset omissions preserved).
/// - fields.capture / owned UTF-16 builder / raw DTD across refills / readDoctype finally, even on error.
/// - fields.entities / owned map and original char[] values / literal or parsed entity source / non-null setInput or final release.
/// - fields.defaults / owned per-element attribute maps / DTD defaults / original updates or final release; intentionally survives setInput.
/// - fields.elements,namespaces,counts,attributes / owned original arrays / active and retired stack slots / original overwrite/growth or final release.
/// - fields.sources / owned suspended buffers/cursors / nested entity ContentSource chain / pop or final release (setInput omission preserved).
/// - fields.buffer / owned same char[] / actual escaped Reader array and entity contents / source pop/replacement or last escaped holder.
/// - fields.namespace,prefix,name,text,error / owned immutable UTF-16 / current token and deferred relaxed error / original overwrite or final release.
/// - pool / owned 512 immutable UTF-16 slots / original StringPool allocation reuse / collision overwrite or parser release; no identity guarantee.
/// No Drop calls close, flush, reads an external resource, or reports a failure.
pub struct KXmlParser {
    fields: RefCell<Fields>,
    pool: RefCell<Vec<Option<Text>>>,
}
impl KXmlParser {
    pub fn new() -> Result<Self> {
        let mut elements = Vec::new();
        resize(&mut elements, 16, None)?;
        let mut namespaces = Vec::new();
        resize(&mut namespaces, 8, None)?;
        let mut attributes = Vec::new();
        resize(&mut attributes, 16, None)?;
        let mut counts = Vec::new();
        resize(&mut counts, 4, 0)?;
        let mut pool = Vec::new();
        resize(&mut pool, 512, None)?;
        Ok(Self {
            fields: RefCell::new(Fields {
                location: None,
                version: None,
                standalone: None,
                root: None,
                system_id: None,
                public_id: None,
                process_docdecl: false,
                process_nsp: false,
                relaxed: false,
                keep_namespace_attributes: false,
                capture: None,
                entities: None,
                defaults: None,
                depth: 0,
                elements,
                namespaces,
                counts,
                reader: None,
                encoding: None,
                sources: Vec::new(),
                buffer: CharArray::new(8192)?,
                position: 0,
                limit: 0,
                line: 0,
                column: 0,
                event: 0,
                whitespace: false,
                namespace: None,
                prefix: None,
                name: None,
                text: None,
                degenerated: false,
                attribute_count: 0,
                top_level: false,
                attributes,
                error: None,
                unresolved: false,
            }),
            pool: RefCell::new(pool),
        })
    }
    fn pos(&self) -> i32 {
        self.fields.borrow().position
    }
    fn limit(&self) -> i32 {
        self.fields.borrow().limit
    }
    fn advance(&self, count: i32) {
        let position = self.fields.borrow().position;
        self.fields.borrow_mut().position = position.wrapping_add(count);
    }
    fn at(&self, index_: i32) -> Result<u16> {
        let buffer = self.fields.borrow().buffer.clone();
        buffer.get(index_)
    }
    fn span(&self, start: i32, end: i32) -> Result<Vec<u16>> {
        let buffer = self.fields.borrow().buffer.clone();
        if start < 0 || end < start || end > buffer.len() {
            return Err(throwable::index_out_of_bounds_failure());
        }
        let mut value = Vec::new();
        value
            .try_reserve_exact((end - start) as usize)
            .map_err(|_| throwable::out_of_memory_failure())?;
        buffer.with_units(|buffer| value.extend_from_slice(&buffer[start as usize..end as usize]));
        Ok(value)
    }
    fn pooled(&self, value: &[u16]) -> Result<Text> {
        let mut hash = 0u32;
        for &c in value {
            hash = hash.wrapping_mul(31).wrapping_add(u32::from(c));
        }
        hash ^= (hash >> 20) ^ (hash >> 12);
        hash ^= (hash >> 7) ^ (hash >> 4);
        let bucket = (hash & 511) as usize;
        if let Some(value_) = self.pool.borrow()[bucket]
            .as_ref()
            .filter(|cached| cached.as_ref() == value)
        {
            return Ok(value_.clone());
        }
        let value = owned(value)?;
        self.pool.borrow_mut()[bucket] = Some(value.clone());
        Ok(value)
    }
    fn token_text(&self, value: Option<Vec<u16>>) -> Result<()> {
        self.fields.borrow_mut().text = value.as_deref().map(owned).transpose()?;
        Ok(())
    }
    fn error(&self, message: &[u16]) -> CallbackFailure {
        // Position's actual Reader.toString runs before the Exception constructor.
        let position = match self.position_description() {
            Ok(position) => position,
            Err(error) => return error,
        };
        match super::super::native_xml_pull_parser_exception::with_parser(
            Some(message),
            Some(&position),
            || (self.line_number(), self.column_number()),
            None,
        ) {
            Ok(error) => error.into_failure(),
            Err(error) => error,
        }
    }
    fn err(&self, message: &str) -> CallbackFailure {
        self.error(&units(message))
    }
    fn check_relaxed(&self, message: &[u16]) -> Result<()> {
        if !self.fields.borrow().relaxed {
            return Err(self.error(message));
        }
        if self.fields.borrow().error.is_none() {
            let mut out = units("Error: ");
            append(&mut out, message)?;
            self.fields.borrow_mut().error = Some(owned(&out)?);
        }
        Ok(())
    }
    fn relaxed_check(&self, message: &str) -> Result<()> {
        self.check_relaxed(&units(message))
    }
    pub fn keep_namespace_attributes(&self) {
        self.fields.borrow_mut().keep_namespace_attributes = true;
    }
    pub fn set_input_reader(&self, reader: Option<Rc<dyn Reader>>) -> Result<()> {
        let retired = {
            let mut f = self.fields.borrow_mut();
            let old = std::mem::replace(&mut f.reader, reader);
            f.event = START_DOCUMENT;
            f.top_level = false;
            f.name = None;
            f.namespace = None;
            f.degenerated = false;
            f.attribute_count = -1;
            f.encoding = None;
            f.version = None;
            f.standalone = None;
            old
        };
        drop(retired);
        if self.fields.borrow().reader.is_none() {
            return Ok(());
        }
        let retired = {
            let mut f = self.fields.borrow_mut();
            f.position = 0;
            f.limit = 0;
            f.line = 0;
            f.column = 0;
            f.depth = 0;
            f.entities.take()
        };
        drop(retired);
        Ok(())
    }
    /// Same original stream, BOM sniff and constructor failure wrapping. Explicit
    /// charset peeks one decoded character; autodetection leaves the saved prefix.
    pub unsafe fn set_input_stream(
        &self,
        input: Option<&dyn ByteInput>,
        charset: Option<&[u16]>,
    ) -> Result<()> {
        {
            let mut f = self.fields.borrow_mut();
            f.position = 0;
            f.limit = 0;
        }
        let input = input.ok_or_else(|| argument("is == null"))?;
        let result = (|| {
            let mut charset = charset.map(owned).transpose()?;
            if charset.is_none() {
                let mut first = 0u32;
                while self.limit() < 4 {
                    let c = input.read_byte()?;
                    if c == -1 {
                        break;
                    }
                    first = (first << 8) | c as u32;
                    let limit = self.limit();
                    let b = self.fields.borrow().buffer.clone();
                    b.set(limit, c as u16)?;
                    self.fields.borrow_mut().limit += 1;
                }
                if self.limit() == 4 {
                    let mut prefix: Option<Vec<u16>> = None;
                    let name = match first {
                        0x0000feff => {
                            prefix = Some(vec![]);
                            Some("UTF-32BE")
                        }
                        0xfffe0000 => {
                            prefix = Some(vec![]);
                            Some("UTF-32LE")
                        }
                        0x0000003c => {
                            prefix = Some(vec![60]);
                            Some("UTF-32BE")
                        }
                        0x3c000000 => {
                            prefix = Some(vec![60]);
                            Some("UTF-32LE")
                        }
                        0x003c003f => {
                            prefix = Some(vec![60, 63]);
                            Some("UTF-16BE")
                        }
                        0x3c003f00 => {
                            prefix = Some(vec![60, 63]);
                            Some("UTF-16LE")
                        }
                        0x3c3f786d => {
                            loop {
                                let c = input.read_byte()?;
                                if c == -1 {
                                    break;
                                }
                                let limit = self.limit();
                                let b = self.fields.borrow().buffer.clone();
                                b.set(limit, c as u16)?;
                                self.fields.borrow_mut().limit += 1;
                                if c == 62 {
                                    let s = self.span(0, self.limit())?;
                                    let key = units("encoding");
                                    if let Some(mut i) =
                                        s.windows(key.len()).position(|part| part == key)
                                    {
                                        while s.get(i).copied().ok_or_else(|| {
                                            throwable::string_index_out_of_bounds_message(Some(
                                                &units(&format!("length={}; index={i}", s.len())),
                                            ))
                                        })? != 34
                                            && s[i] != 39
                                        {
                                            i += 1;
                                        }
                                        let delimiter = s[i];
                                        i += 1;
                                        let end = s[i..]
                                            .iter()
                                            .position(|&c| c == delimiter)
                                            .map(|n| i + n)
                                            .ok_or_else(|| {
                                                throwable::string_index_out_of_bounds_message(Some(
                                                    &units(&format!(
                                                        "begin {i}, end -1, length {}",
                                                        s.len()
                                                    )),
                                                ))
                                            })?;
                                        charset = Some(owned(&s[i..end])?);
                                    }
                                    break;
                                }
                            }
                            None
                        }
                        _ if first & 0xffff0000 == 0xfeff0000 => {
                            prefix = Some(vec![(self.at(2)? << 8) | self.at(3)?]);
                            Some("UTF-16BE")
                        }
                        _ if first & 0xffff0000 == 0xfffe0000 => {
                            prefix = Some(vec![(self.at(3)? << 8) | self.at(2)?]);
                            Some("UTF-16LE")
                        }
                        _ if first & 0xffffff00 == 0xefbbbf00 => {
                            prefix = Some(vec![self.at(3)?]);
                            Some("UTF-8")
                        }
                        _ => None,
                    };
                    if let Some(name) = name {
                        charset = Some(owned(&units(name))?);
                    }
                    if let Some(prefix) = prefix {
                        let b = self.fields.borrow().buffer.clone();
                        b.copy_string(0, Some(&prefix), 0, prefix.len() as i32)?;
                        self.fields.borrow_mut().limit = prefix.len() as i32;
                    }
                }
            }
            let charset = match charset {
                Some(name) => name,
                None => owned(&units("UTF-8"))?,
            };
            let saved_limit = self.limit();
            let reader = input.open_reader(&charset)?;
            self.set_input_reader(Some(reader))?;
            {
                let mut f = self.fields.borrow_mut();
                f.encoding = Some(charset);
                f.limit = saved_limit;
            }
            Ok(())
        })();
        // The explicit input flag belongs to the argument, not the detected name.
        let result = result.and_then(|()| {
            if charset.is_some() && self.peek_character()? == 0xfeff {
                let limit = self.limit() - 1;
                self.fields.borrow_mut().limit = limit;
                let b = self.fields.borrow().buffer.clone();
                b.copy_from(0, Some(&b), 1, limit)?;
            }
            Ok(())
        });
        match result {
            Err(original) if throwable::is_exception(&original) => {
                let diagnostic = throwable::callback_failure_to_string(&original)?;
                let mut message = units("Invalid stream or encoding: ");
                append(&mut message, &diagnostic)?;
                let position = self.position_description()?;
                Err(super::super::native_xml_pull_parser_exception::with_parser(
                    Some(&message),
                    Some(&position),
                    || (self.line_number(), self.column_number()),
                    Some(original),
                )?
                .into_failure())
            }
            other => other,
        }
    }
    pub fn close(&self) -> Result<()> {
        let reader = self.fields.borrow().reader.clone();
        if let Some(reader) = reader {
            reader.close()?;
        }
        Ok(())
    }
    pub fn get_feature(&self, feature: Option<&[u16]>) -> bool {
        let f = self.fields.borrow();
        if eq(feature, PROCESS_NAMESPACES) {
            f.process_nsp
        } else if eq(feature, RELAXED) {
            f.relaxed
        } else if eq(feature, PROCESS_DOCDECL) {
            f.process_docdecl
        } else {
            false
        }
    }
    pub fn set_feature(&self, feature: Option<&[u16]>, value: bool) -> Result<()> {
        if eq(feature, PROCESS_NAMESPACES) {
            self.fields.borrow_mut().process_nsp = value
        } else if eq(feature, PROCESS_DOCDECL) {
            self.fields.borrow_mut().process_docdecl = value
        } else if eq(feature, RELAXED) {
            self.fields.borrow_mut().relaxed = value
        } else {
            let mut msg = units("unsupported feature: ");
            append(&mut msg, &printable(feature))?;
            return Err(self.error(&msg));
        }
        Ok(())
    }
    /// value performs the actual String.valueOf(value): a null argument yields
    /// Some("null"), while a non-null receiver's null toString yields None.
    /// Keeping that distinction avoids introducing a Java Object wrapper.
    pub fn set_property(
        &self,
        property: Option<&[u16]>,
        value: impl FnOnce() -> Result<Option<Vec<u16>>>,
    ) -> Result<()> {
        let property = property.ok_or_else(throwable::null_pointer_failure)?;
        if eq(Some(property), LOCATION) {
            let value = value()?;
            self.fields.borrow_mut().location = value.as_deref().map(owned).transpose()?;
            Ok(())
        } else {
            let mut message = units("unsupported property: ");
            append(&mut message, property)?;
            Err(
                super::super::native_xml_pull_parser_exception::new_message(Some(&message))?
                    .into_callback_failure(),
            )
        }
    }
    pub fn get_property(&self, property: Option<&[u16]>) -> Result<Option<Property>> {
        let property = property.ok_or_else(throwable::null_pointer_failure)?;
        if eq(Some(property), XMLDECL_VERSION) {
            return Ok(self.fields.borrow().version.clone().map(Property::Text));
        }
        if eq(Some(property), XMLDECL_STANDALONE) {
            return Ok(self.fields.borrow().standalone.map(Property::Boolean));
        }
        if eq(Some(property), LOCATION) {
            let location = self.fields.borrow().location.clone();
            if let Some(location) = location {
                return Ok(Some(Property::Text(location)));
            }
            let reader = self
                .fields
                .borrow()
                .reader
                .clone()
                .ok_or_else(throwable::null_pointer_failure)?;
            return Ok(reader.description()?.map(Property::Text));
        }
        Ok(None)
    }
    pub fn input_encoding(&self) -> Option<Text> {
        self.fields.borrow().encoding.clone()
    }
    pub fn root_element_name(&self) -> Option<Text> {
        self.fields.borrow().root.clone()
    }
    pub fn system_id(&self) -> Option<Text> {
        self.fields.borrow().system_id.clone()
    }
    pub fn public_id(&self) -> Option<Text> {
        self.fields.borrow().public_id.clone()
    }
    pub fn depth(&self) -> i32 {
        self.fields.borrow().depth
    }
    pub fn event_type(&self) -> i32 {
        self.fields.borrow().event
    }
    pub fn namespace(&self) -> Option<Text> {
        self.fields.borrow().namespace.clone()
    }
    pub fn prefix(&self) -> Option<Text> {
        self.fields.borrow().prefix.clone()
    }
    pub fn name(&self) -> Option<Text> {
        self.fields.borrow().name.clone()
    }
    pub fn text(&self) -> Option<Text> {
        let f = self.fields.borrow();
        if f.event < TEXT || f.event == ENTITY_REF && f.unresolved {
            None
        } else {
            Some(f.text.clone().unwrap_or_else(|| std::sync::Arc::from([])))
        }
    }
    pub fn text_characters(&self, poslen: Option<&mut [i32]>) -> Result<Option<CharArray>> {
        let text = self.text();
        let poslen = poslen.ok_or_else(throwable::null_pointer_failure)?;
        if text.is_none() {
            if poslen.is_empty() {
                return Err(index(0, 0));
            }
            poslen[0] = -1;
            if poslen.len() < 2 {
                return Err(index(1, poslen.len()));
            }
            poslen[1] = -1;
            return Ok(None);
        }
        let text = text.unwrap();
        let array = CharArray::new(text.len() as i32)?;
        array.copy_string(0, Some(&text), 0, text.len() as i32)?;
        if poslen.is_empty() {
            return Err(index(0, 0));
        }
        poslen[0] = 0;
        if poslen.len() < 2 {
            return Err(index(1, poslen.len()));
        }
        poslen[1] = text.len() as i32;
        Ok(Some(array))
    }
    pub fn is_whitespace(&self) -> Result<bool> {
        if !matches!(self.event_type(), TEXT | IGNORABLE_WHITESPACE | CDSECT) {
            return Err(self.err("Wrong event type"));
        }
        Ok(self.fields.borrow().whitespace)
    }
    pub fn is_empty_element_tag(&self) -> Result<bool> {
        if self.event_type() != START_TAG {
            return Err(self.err("Wrong event type"));
        }
        Ok(self.fields.borrow().degenerated)
    }
    pub fn attribute_count(&self) -> i32 {
        self.fields.borrow().attribute_count
    }
    pub fn attribute_type(&self, _index: i32) -> &'static [u16] {
        &[67, 68, 65, 84, 65]
    }
    pub fn is_attribute_default(&self, _index: i32) -> bool {
        false
    }
    fn attribute(&self, index_: i32, part: i32) -> Result<Option<Text>> {
        if index_ >= self.attribute_count() {
            return Err(throwable::index_out_of_bounds_failure());
        }
        let (value, len) = {
            let f = self.fields.borrow();
            (
                f.attributes
                    .get((index_.wrapping_mul(4).wrapping_add(part)) as usize)
                    .cloned(),
                f.attributes.len(),
            )
        };
        value.ok_or_else(|| index(index_.wrapping_mul(4).wrapping_add(part), len))
    }
    pub fn attribute_namespace(&self, index_: i32) -> Result<Option<Text>> {
        self.attribute(index_, 0)
    }
    pub fn attribute_prefix(&self, index_: i32) -> Result<Option<Text>> {
        self.attribute(index_, 1)
    }
    pub fn attribute_name(&self, index_: i32) -> Result<Option<Text>> {
        self.attribute(index_, 2)
    }
    pub fn attribute_value(&self, index_: i32) -> Result<Option<Text>> {
        self.attribute(index_, 3)
    }
    pub fn attribute_value_by_name(
        &self,
        namespace: Option<&[u16]>,
        name: Option<&[u16]>,
    ) -> Result<Option<Text>> {
        for i in (0..self.attribute_count()).rev() {
            let attr_name = self
                .attribute_name(i)?
                .ok_or_else(throwable::null_pointer_failure)?;
            if Some(attr_name.as_ref()) == name {
                if let Some(namespace) = namespace {
                    let attr_ns = self
                        .attribute_namespace(i)?
                        .ok_or_else(throwable::null_pointer_failure)?;
                    if attr_ns.as_ref() != namespace {
                        continue;
                    }
                }
                return self.attribute_value(i);
            }
        }
        Ok(None)
    }
    pub fn namespace_count(&self, depth: i32) -> Result<i32> {
        if depth > self.depth() {
            return Err(throwable::index_out_of_bounds_failure());
        }
        let (value, len) = {
            let f = self.fields.borrow();
            (f.counts.get(depth as usize).copied(), f.counts.len())
        };
        value.ok_or_else(|| index(depth, len))
    }
    fn namespace_slot(&self, pos: i32, part: i32) -> Result<Option<Text>> {
        let i = pos.wrapping_mul(2).wrapping_add(part);
        let (value, len) = {
            let f = self.fields.borrow();
            (f.namespaces.get(i as usize).cloned(), f.namespaces.len())
        };
        value.ok_or_else(|| index(i, len))
    }
    pub fn namespace_prefix(&self, pos: i32) -> Result<Option<Text>> {
        self.namespace_slot(pos, 0)
    }
    pub fn namespace_uri(&self, pos: i32) -> Result<Option<Text>> {
        self.namespace_slot(pos, 1)
    }
    pub fn namespace_for_prefix(&self, prefix: Option<&[u16]>) -> Result<Option<Text>> {
        if eq(prefix, "xml") {
            return Ok(Some(owned(&units(XML))?));
        }
        if eq(prefix, "xmlns") {
            return Ok(Some(owned(&units(XMLNS))?));
        }
        for i in (0..self.namespace_count(self.depth())?).rev() {
            if self.namespace_prefix(i)?.as_deref() == prefix {
                return self.namespace_uri(i);
            }
        }
        Ok(None)
    }
    pub fn line_number(&self) -> i32 {
        let f = self.fields.borrow();
        let count = f.buffer.with_units(|b| {
            b[..f.position as usize]
                .iter()
                .filter(|&&c| c == 10)
                .count() as i32
        });
        f.line.wrapping_add(count).wrapping_add(1)
    }
    pub fn column_number(&self) -> i32 {
        let f = self.fields.borrow();
        f.buffer.with_units(|b| {
            let mut column = f.column;
            for &c in &b[..f.position as usize] {
                if c == 10 {
                    column = 0
                } else {
                    column = column.wrapping_add(1)
                }
            }
            column.wrapping_add(1)
        })
    }
    pub fn position_description(&self) -> Result<Text> {
        let event = self.event_type();
        let mut out = units(TYPES.get(event as usize).copied().unwrap_or("unknown"));
        ascii(&mut out, " ")?;
        if event == START_TAG || event == END_TAG {
            if self.fields.borrow().degenerated {
                ascii(&mut out, "(empty) ")?;
            }
            ascii(&mut out, "<")?;
            if event == END_TAG {
                ascii(&mut out, "/")?;
            }
            if let Some(prefix) = self.prefix() {
                ascii(&mut out, "{")?;
                append(&mut out, &printable(self.namespace().as_deref()))?;
                ascii(&mut out, "}")?;
                append(&mut out, &prefix)?;
                ascii(&mut out, ":")?;
            }
            append(&mut out, &printable(self.name().as_deref()))?;
            for i in 0..self.attribute_count() {
                ascii(&mut out, " ")?;
                if let Some(prefix) = self.attribute_prefix(i)? {
                    ascii(&mut out, "{")?;
                    append(
                        &mut out,
                        &printable(self.attribute_namespace(i)?.as_deref()),
                    )?;
                    ascii(&mut out, "}")?;
                    append(&mut out, &prefix)?;
                    ascii(&mut out, ":")?;
                }
                append(&mut out, &printable(self.attribute_name(i)?.as_deref()))?;
                ascii(&mut out, "='")?;
                append(&mut out, &printable(self.attribute_value(i)?.as_deref()))?;
                ascii(&mut out, "'")?;
            }
            ascii(&mut out, ">")?;
        } else if event == IGNORABLE_WHITESPACE {
        } else if event != TEXT {
            append(&mut out, &printable(self.text().as_deref()))?;
        } else if self.fields.borrow().whitespace {
            ascii(&mut out, "(whitespace)")?;
        } else {
            let text = self.text().ok_or_else(throwable::null_pointer_failure)?;
            append(&mut out, &text[..text.len().min(16)])?;
            if text.len() > 16 {
                ascii(&mut out, "...")?;
            }
        }
        ascii(
            &mut out,
            &format!("@{}:{}", self.line_number(), self.column_number()),
        )?;
        let location = self.fields.borrow().location.clone();
        if let Some(location) = location {
            ascii(&mut out, " in ")?;
            append(&mut out, &location)?;
        } else {
            let reader = self.fields.borrow().reader.clone();
            if let Some(reader) = reader {
                ascii(&mut out, " in ")?;
                append(&mut out, &printable(reader.description()?.as_deref()))?;
            }
        }
        owned(&out)
    }
    pub fn define_entity_replacement_text(
        &self,
        entity: Option<&[u16]>,
        value: Option<&[u16]>,
    ) -> Result<()> {
        if self.fields.borrow().process_docdecl {
            return Err(state(
                "Entity replacement text may not be defined with DOCTYPE processing enabled.",
            ));
        }
        if self.fields.borrow().reader.is_none() {
            return Err(state(
                "Entity replacement text must be defined after setInput()",
            ));
        }
        // HashMap accepts a null key too; it retains that value but no parsed
        // non-null entity reference can select it. Map creation precedes the
        // original value.toCharArray dereference.
        self.fields
            .borrow_mut()
            .entities
            .get_or_insert_with(HashMap::new);
        let value = value.ok_or_else(throwable::null_pointer_failure)?;
        let array = CharArray::from_units(value)?;
        let entity = entity.map(owned).transpose()?;
        let inserted = {
            let mut f = self.fields.borrow_mut();
            put(f.entities.as_mut().unwrap(), entity, array)
        };
        inserted.map_err(|_| throwable::out_of_memory_failure())?;
        Ok(())
    }
    pub unsafe fn next(&self) -> Result<i32> {
        self.advance_token(false)
    }
    pub unsafe fn next_token(&self) -> Result<i32> {
        self.advance_token(true)
    }
    unsafe fn advance_token(&self, just_one: bool) -> Result<i32> {
        if self.fields.borrow().reader.is_none() {
            return Err(self.err("setInput() must be called first."));
        }
        {
            let mut f = self.fields.borrow_mut();
            if f.event == END_TAG {
                f.depth -= 1;
            }
            if f.degenerated {
                f.degenerated = false;
                f.event = END_TAG;
                return Ok(END_TAG);
            }
            if let Some(error) = f.error.take() {
                if just_one {
                    f.text = Some(error);
                    f.event = COMMENT;
                    return Ok(COMMENT);
                }
            }
        }
        self.fields.borrow_mut().event = self.peek_type(false)?;
        if self.event_type() == XML_DECLARATION {
            self.read_xml_declaration()?;
            self.fields.borrow_mut().event = self.peek_type(false)?;
        }
        {
            let mut f = self.fields.borrow_mut();
            f.text = None;
            f.whitespace = true;
            f.prefix = None;
            f.name = None;
            f.namespace = None;
            f.attribute_count = -1;
        }
        loop {
            match self.event_type() {
                START_TAG => {
                    self.parse_start_tag(false, !just_one)?;
                    return Ok(self.event_type());
                }
                END_TAG => {
                    self.read_end_tag()?;
                    return Ok(self.event_type());
                }
                END_DOCUMENT => return Ok(END_DOCUMENT),
                ENTITY_REF if just_one => {
                    let mut text = Vec::new();
                    self.read_entity(&mut text, true, !just_one, ValueContext::Text)?;
                    self.token_text(Some(text))?;
                }
                ENTITY_REF | TEXT => {
                    let text = self.read_value(60, !just_one, !just_one, ValueContext::Text)?;
                    self.token_text(Some(text))?;
                    if self.depth() == 0 && self.fields.borrow().whitespace {
                        self.fields.borrow_mut().event = IGNORABLE_WHITESPACE;
                    }
                }
                CDSECT => {
                    self.read_literal("<![CDATA[")?;
                    let text = self.read_until("]]>", true)?;
                    self.token_text(text)?;
                }
                COMMENT => {
                    let text = self.read_comment(just_one)?;
                    if just_one {
                        self.token_text(text)?;
                    }
                }
                PROCESSING_INSTRUCTION => {
                    self.read_literal("<?")?;
                    let text = self.read_until("?>", just_one)?;
                    if just_one {
                        self.token_text(text)?;
                    }
                }
                DOCDECL => {
                    self.read_doctype(just_one)?;
                    if self.fields.borrow().top_level {
                        return Err(self.err("Unexpected token"));
                    }
                }
                _ => return Err(self.err("Unexpected token")),
            }
            if self.depth() == 0 && matches!(self.event_type(), ENTITY_REF | TEXT | CDSECT) {
                return Err(self.err("Unexpected token"));
            }
            if just_one {
                return Ok(self.event_type());
            }
            if self.event_type() == IGNORABLE_WHITESPACE {
                self.fields.borrow_mut().text = None;
            }
            let peek = self.peek_type(false)?;
            if self
                .fields
                .borrow()
                .text
                .as_ref()
                .map_or(false, |t| !t.is_empty())
                && peek < TEXT
            {
                self.fields.borrow_mut().event = TEXT;
                return Ok(TEXT);
            }
            self.fields.borrow_mut().event = peek;
        }
    }
    pub unsafe fn next_tag(&self) -> Result<i32> {
        self.next()?;
        if self.event_type() == TEXT && self.fields.borrow().whitespace {
            self.next()?;
        }
        if !matches!(self.event_type(), START_TAG | END_TAG) {
            return Err(self.err("unexpected type"));
        }
        Ok(self.event_type())
    }
    pub fn require(
        &self,
        event: i32,
        namespace: Option<&[u16]>,
        name: Option<&[u16]>,
    ) -> Result<()> {
        if event != self.event_type()
            || namespace.is_some() && namespace != self.namespace().as_deref()
            || name.is_some() && name != self.name().as_deref()
        {
            let event_name = TYPES
                .get(event as usize)
                .ok_or_else(|| index(event, TYPES.len()))?;
            let mut msg = units(&format!("expected: {event_name} {{"));
            append(&mut msg, &printable(namespace))?;
            ascii(&mut msg, "}")?;
            append(&mut msg, &printable(name))?;
            return Err(self.error(&msg));
        }
        Ok(())
    }
    pub unsafe fn next_text(&self) -> Result<Text> {
        if self.event_type() != START_TAG {
            return Err(self.err("precondition: START_TAG"));
        }
        self.next()?;
        let text = if self.event_type() == TEXT {
            let text = self.text().unwrap();
            self.next()?;
            text
        } else {
            owned(&[])?
        };
        if self.event_type() != END_TAG {
            return Err(self.err("END_TAG expected"));
        }
        Ok(text)
    }
    unsafe fn fill_buffer(&self, minimum: i32) -> Result<bool> {
        while !self.fields.borrow().sources.is_empty() {
            if self.pos() < self.limit() {
                return Err(self.err("Unbalanced entity!"));
            }
            let old = {
                let mut f = self.fields.borrow_mut();
                let source = f.sources.pop().unwrap();
                let old = std::mem::replace(&mut f.buffer, source.buffer);
                f.position = source.position;
                f.limit = source.limit;
                old
            };
            drop(old);
            if self.limit() - self.pos() >= minimum {
                return Ok(true);
            }
        }
        let (buffer, position) = {
            let f = self.fields.borrow();
            (f.buffer.clone(), f.position)
        };
        let (lines, column) = buffer.with_units(|b| {
            let mut lines = 0;
            let mut column = None;
            for &c in &b[..position as usize] {
                if c == 10 {
                    lines += 1;
                    column = Some(0);
                } else if let Some(value) = column.as_mut() {
                    *value += 1;
                }
            }
            (lines, column)
        });
        {
            let mut f = self.fields.borrow_mut();
            f.line = f.line.wrapping_add(lines);
            f.column = column.unwrap_or(f.column.wrapping_add(position));
        }
        let reserved = {
            let mut f = self.fields.borrow_mut();
            match f.capture.as_mut() {
                Some(capture) => capture.try_reserve(position as usize),
                None => Ok(()),
            }
        };
        reserved.map_err(|_| throwable::out_of_memory_failure())?;
        {
            let mut f = self.fields.borrow_mut();
            if let Some(capture) = f.capture.as_mut() {
                buffer.with_units(|b| capture.extend_from_slice(&b[..position as usize]));
            }
        }
        let remaining = {
            let mut f = self.fields.borrow_mut();
            f.limit = f.limit.wrapping_sub(position);
            f.limit
        };
        if remaining != 0 {
            buffer.copy_from(0, Some(&buffer), position, remaining)?;
        }
        self.fields.borrow_mut().position = 0;
        loop {
            let (reader, buffer, limit) = {
                let f = self.fields.borrow();
                (f.reader.clone(), f.buffer.clone(), f.limit)
            };
            let reader = reader.ok_or_else(throwable::null_pointer_failure)?;
            let total = reader.read(&buffer, limit, buffer.len() - limit)?;
            if total == -1 {
                return Ok(false);
            }
            let limit = self.fields.borrow().limit;
            self.fields.borrow_mut().limit = limit.wrapping_add(total);
            if self.limit() >= minimum {
                return Ok(true);
            }
        }
    }
    unsafe fn peek_character(&self) -> Result<i32> {
        if self.pos() < self.limit() || self.fill_buffer(1)? {
            Ok(i32::from(self.at(self.pos())?))
        } else {
            Ok(-1)
        }
    }
    unsafe fn skip(&self) -> Result<()> {
        while self.pos() < self.limit() || self.fill_buffer(1)? {
            if self.at(self.pos())? > 32 {
                break;
            }
            self.advance(1);
        }
        Ok(())
    }
    unsafe fn read_char(&self, expected: u16) -> Result<()> {
        let c = self.peek_character()?;
        if c != i32::from(expected) {
            let mut msg = units("expected: '");
            append(&mut msg, &[expected])?;
            ascii(&mut msg, "' actual: '")?;
            append(&mut msg, &[c as u16])?;
            ascii(&mut msg, "'")?;
            self.check_relaxed(&msg)?;
            if c == -1 {
                return Ok(());
            }
        }
        self.advance(1);
        Ok(())
    }
    unsafe fn read_literal(&self, literal: &str) -> Result<()> {
        let chars = units(literal);
        if self.pos() + chars.len() as i32 > self.limit() && !self.fill_buffer(chars.len() as i32)?
        {
            self.relaxed_check(&format!("expected: '{literal}' but was EOF"))?;
            return Ok(());
        }
        for (i, &c) in chars.iter().enumerate() {
            if self.at(self.pos() + i as i32)? != c {
                let mut msg = units(&format!("expected: \"{literal}\" but was \""));
                append(
                    &mut msg,
                    &self.span(self.pos(), self.pos() + chars.len() as i32)?,
                )?;
                ascii(&mut msg, "...\"")?;
                self.check_relaxed(&msg)?;
            }
        }
        self.advance(chars.len() as i32);
        Ok(())
    }
    unsafe fn peek_type(&self, declaration: bool) -> Result<i32> {
        if self.pos() >= self.limit() && !self.fill_buffer(1)? {
            return Ok(END_DOCUMENT);
        }
        match self.at(self.pos())? {
            38 => Ok(ENTITY_REF),
            60 => {
                if self.pos() + 3 >= self.limit() && !self.fill_buffer(4)? {
                    return Err(self.err("Dangling <"));
                }
                Ok(match self.at(self.pos() + 1)? {
                    47 => END_TAG,
                    63 => {
                        if (self.pos() + 5 < self.limit() || self.fill_buffer(6)?)
                            && matches!(self.at(self.pos() + 2)?, 120 | 88)
                            && matches!(self.at(self.pos() + 3)?, 109 | 77)
                            && matches!(self.at(self.pos() + 4)?, 108 | 76)
                            && self.at(self.pos() + 5)? == 32
                        {
                            XML_DECLARATION
                        } else {
                            PROCESSING_INSTRUCTION
                        }
                    }
                    33 => match self.at(self.pos() + 2)? {
                        68 => DOCDECL,
                        91 => CDSECT,
                        45 => COMMENT,
                        69 => match self.at(self.pos() + 3)? {
                            76 => ELEMENTDECL,
                            78 => ENTITYDECL,
                            _ => return Err(self.err("Unexpected <!")),
                        },
                        65 => ATTLISTDECL,
                        78 => NOTATIONDECL,
                        _ => return Err(self.err("Unexpected <!")),
                    },
                    _ => START_TAG,
                })
            }
            37 if declaration => Ok(PARAMETER_ENTITY_REF),
            _ => Ok(TEXT),
        }
    }
    unsafe fn read_name(&self) -> Result<Text> {
        if self.pos() >= self.limit() && !self.fill_buffer(1)? {
            self.relaxed_check("name expected")?;
            return owned(&[]);
        }
        let mut start = self.pos();
        let mut result: Option<Vec<u16>> = None;
        let c = self.at(self.pos())?;
        if matches!(c,97..=122|65..=90|95|58|0xc0..=0xffff) || self.fields.borrow().relaxed {
            self.advance(1)
        } else {
            self.relaxed_check("name expected")?;
            return owned(&[]);
        }
        loop {
            if self.pos() >= self.limit() {
                append(
                    result.get_or_insert_with(Vec::new),
                    &self.span(start, self.pos())?,
                )?;
                if !self.fill_buffer(1)? {
                    return owned(result.as_ref().unwrap());
                }
                start = self.pos();
            }
            let c = self.at(self.pos())?;
            if matches!(c,97..=122|65..=90|48..=57|95|45|58|46|0xb7..=0xffff) {
                self.advance(1);
                continue;
            }
            let last = self.span(start, self.pos())?;
            return if let Some(mut result) = result {
                append(&mut result, &last)?;
                owned(&result)
            } else {
                self.pooled(&last)
            };
        }
    }
    unsafe fn read_until(&self, delimiter: &str, return_text: bool) -> Result<Option<Vec<u16>>> {
        let delimiter = units(delimiter);
        let mut start = self.pos();
        let mut result = if return_text {
            self.fields.borrow().text.as_ref().map(|t| t.to_vec())
        } else {
            None
        };
        loop {
            if self.pos() + delimiter.len() as i32 > self.limit() {
                if start < self.pos() && return_text {
                    append(
                        result.get_or_insert_with(Vec::new),
                        &self.span(start, self.pos())?,
                    )?;
                }
                if !self.fill_buffer(delimiter.len() as i32)? {
                    self.relaxed_check("Unexpected EOF")?;
                    self.fields.borrow_mut().event = COMMENT;
                    return Ok(None);
                }
                start = self.pos();
            }
            let mut matches = true;
            for (i, &c) in delimiter.iter().enumerate() {
                if self.at(self.pos() + i as i32)? != c {
                    matches = false;
                    break;
                }
            }
            if matches {
                break;
            }
            self.advance(1);
        }
        let end = self.pos();
        self.advance(delimiter.len() as i32);
        if !return_text {
            return Ok(None);
        }
        let last = self.span(start, end)?;
        if let Some(mut result) = result {
            append(&mut result, &last)?;
            Ok(Some(result))
        } else {
            Ok(Some(self.pooled(&last)?.to_vec()))
        }
    }
    unsafe fn read_comment(&self, return_text: bool) -> Result<Option<Vec<u16>>> {
        self.read_literal("<!--")?;
        if self.fields.borrow().relaxed {
            return self.read_until("-->", return_text);
        }
        let text = self.read_until("--", return_text)?;
        if self.peek_character()? != 62 {
            return Err(self.err("Comments may not contain --"));
        }
        self.advance(1);
        Ok(text)
    }
    unsafe fn read_xml_declaration(&self) -> Result<()> {
        {
            let f = self.fields.borrow();
            if f.line != 0 || f.column != 0 || f.position != 0 {
                drop(f);
                self.relaxed_check("processing instructions must not start with xml")?;
            }
        }
        self.read_literal("<?")?;
        self.parse_start_tag(true, true)?;
        if self.attribute_count() < 1 || !eq(self.attribute_raw(2)?.as_deref(), "version") {
            self.relaxed_check("version expected")?;
        }
        self.fields.borrow_mut().version = self.attribute_raw(3)?;
        let mut pos = 1;
        if pos < self.attribute_count() && eq(self.attribute_raw(6)?.as_deref(), "encoding") {
            self.fields.borrow_mut().encoding = self.attribute_raw(7)?;
            pos += 1;
        }
        if pos < self.attribute_count()
            && eq(self.attribute_raw(pos * 4 + 2)?.as_deref(), "standalone")
        {
            let value = self.attribute_raw(pos * 4 + 3)?;
            if eq(value.as_deref(), "yes") {
                self.fields.borrow_mut().standalone = Some(true);
            } else if eq(value.as_deref(), "no") {
                self.fields.borrow_mut().standalone = Some(false);
            } else {
                let mut msg = units("illegal standalone value: ");
                append(&mut msg, &printable(value.as_deref()))?;
                self.check_relaxed(&msg)?;
            }
            pos += 1;
        }
        if pos != self.attribute_count() {
            self.relaxed_check("unexpected attributes in XML declaration")?;
        }
        let mut f = self.fields.borrow_mut();
        f.whitespace = true;
        f.text = None;
        Ok(())
    }
    fn attribute_raw(&self, i: i32) -> Result<Option<Text>> {
        let (value, len) = {
            let f = self.fields.borrow();
            (f.attributes.get(i as usize).cloned(), f.attributes.len())
        };
        value.ok_or_else(|| index(i, len))
    }
    fn set_attribute(&self, i: i32, value: Option<Text>) -> Result<()> {
        let mut f = self.fields.borrow_mut();
        let length = f.attributes.len();
        let slot = f.attributes.get_mut(i as usize);
        if let Some(slot) = slot {
            *slot = value;
            Ok(())
        } else {
            drop(f);
            Err(index(i, length))
        }
    }
    fn grow_strings(&self, elements: bool, length: usize) -> Result<()> {
        let result = {
            let mut f = self.fields.borrow_mut();
            let array = if elements {
                &mut f.elements
            } else {
                &mut f.attributes
            };
            if array.len() < length {
                grow(array, length + 16, None)
            } else {
                Ok(())
            }
        };
        result.map_err(|_| throwable::out_of_memory_failure())
    }
    unsafe fn parse_start_tag(&self, xml_decl: bool, throw_unresolved: bool) -> Result<()> {
        if !xml_decl {
            self.read_char(60)?;
        }
        let name = self.read_name()?;
        {
            let mut f = self.fields.borrow_mut();
            f.name = Some(name);
            f.attribute_count = 0;
        }
        loop {
            self.skip()?;
            if self.pos() >= self.limit() && !self.fill_buffer(1)? {
                self.relaxed_check("Unexpected EOF")?;
                return Ok(());
            }
            let c = self.at(self.pos())?;
            if xml_decl {
                if c == 63 {
                    self.advance(1);
                    self.read_char(62)?;
                    return Ok(());
                }
            } else if c == 47 {
                self.fields.borrow_mut().degenerated = true;
                self.advance(1);
                self.skip()?;
                self.read_char(62)?;
                break;
            } else if c == 62 {
                self.advance(1);
                break;
            }
            let name = self.read_name()?;
            let i = {
                let mut f = self.fields.borrow_mut();
                let i = f.attribute_count * 4;
                f.attribute_count += 1;
                i
            };
            self.grow_strings(false, (i + 4) as usize)?;
            self.set_attribute(i, Some(owned(&[])?))?;
            self.set_attribute(i + 1, None)?;
            self.set_attribute(i + 2, Some(name.clone()))?;
            self.skip()?;
            if self.pos() >= self.limit() && !self.fill_buffer(1)? {
                self.relaxed_check("Unexpected EOF")?;
                return Ok(());
            }
            if self.at(self.pos())? == 61 {
                self.advance(1);
                self.skip()?;
                if self.pos() >= self.limit() && !self.fill_buffer(1)? {
                    self.relaxed_check("Unexpected EOF")?;
                    return Ok(());
                }
                let mut delimiter = self.at(self.pos())?;
                if delimiter == 39 || delimiter == 34 {
                    self.advance(1);
                } else if self.fields.borrow().relaxed {
                    delimiter = 32;
                } else {
                    return Err(self.err("attr value delimiter missing!"));
                }
                let value =
                    self.read_value(delimiter, true, throw_unresolved, ValueContext::Attribute)?;
                self.set_attribute(i + 3, Some(owned(&value)?))?;
                if delimiter != 32 && self.peek_character()? == i32::from(delimiter) {
                    self.advance(1);
                }
            } else {
                if !self.fields.borrow().relaxed {
                    let mut msg = units("Attr.value missing f. ");
                    append(&mut msg, &name)?;
                    self.check_relaxed(&msg)?;
                }
                self.set_attribute(i + 3, Some(name))?;
            }
        }
        let sp = {
            let mut f = self.fields.borrow_mut();
            let sp = f.depth * 4;
            f.depth += 1;
            if f.depth == 1 {
                f.top_level = true;
            }
            sp
        };
        self.grow_strings(true, (sp + 4) as usize)?;
        {
            let mut f = self.fields.borrow_mut();
            f.elements[(sp + 3) as usize] = f.name.clone();
        }
        let depth = self.depth() as usize;
        let grown = {
            let mut f = self.fields.borrow_mut();
            if depth >= f.counts.len() {
                grow(&mut f.counts, depth + 4, 0)
            } else {
                Ok(())
            }
        };
        grown.map_err(|_| throwable::out_of_memory_failure())?;
        {
            let mut f = self.fields.borrow_mut();
            f.counts[depth] = f.counts[depth - 1];
        }
        if self.fields.borrow().process_nsp {
            self.adjust_nsp()?;
        } else {
            self.fields.borrow_mut().namespace = Some(owned(&[])?);
        }
        let defaults = {
            let f = self.fields.borrow();
            f.defaults
                .as_ref()
                .and_then(|all| f.name.as_ref().and_then(|name| all.get(name.as_ref())))
                .cloned()
        };
        if let Some(defaults) = defaults {
            for (name, value) in defaults {
                if self.attribute_value_by_name(None, Some(&name))?.is_some() {
                    continue;
                }
                let i = {
                    let mut f = self.fields.borrow_mut();
                    let i = f.attribute_count * 4;
                    f.attribute_count += 1;
                    i
                };
                self.grow_strings(false, (i + 4) as usize)?;
                self.set_attribute(i, Some(owned(&[])?))?;
                self.set_attribute(i + 1, None)?;
                self.set_attribute(i + 2, Some(name))?;
                self.set_attribute(i + 3, Some(value))?;
            }
        }
        let mut f = self.fields.borrow_mut();
        f.elements[sp as usize] = f.namespace.clone();
        f.elements[(sp + 1) as usize] = f.prefix.clone();
        f.elements[(sp + 2) as usize] = f.name.clone();
        Ok(())
    }
    fn adjust_nsp(&self) -> Result<bool> {
        let mut any = false;
        let mut i = 0;
        while i < self.attribute_count() * 4 {
            let name = self
                .attribute_raw(i + 2)?
                .ok_or_else(throwable::null_pointer_failure)?;
            let cut = name.iter().position(|&c| c == 58);
            let (prefix, name) = if let Some(cut) = cut {
                (owned(&name[..cut])?, Some(owned(&name[cut + 1..])?))
            } else if eq(Some(&name), "xmlns") {
                (name.clone(), None)
            } else {
                i += 4;
                continue;
            };
            if !eq(Some(&prefix), "xmlns") {
                any = true;
            } else {
                let j = {
                    let mut f = self.fields.borrow_mut();
                    let depth = f.depth as usize;
                    let j = f.counts[depth] * 2;
                    f.counts[depth] += 1;
                    j
                };
                let value = self.attribute_raw(i + 3)?;
                let grown = {
                    let mut f = self.fields.borrow_mut();
                    if f.namespaces.len() < (j + 2) as usize {
                        grow(&mut f.namespaces, (j + 18) as usize, None)
                    } else {
                        Ok(())
                    }
                };
                grown.map_err(|_| throwable::out_of_memory_failure())?;
                {
                    let mut f = self.fields.borrow_mut();
                    f.namespaces[j as usize] = name.clone();
                    f.namespaces[(j + 1) as usize] = value.clone();
                }
                if name.is_some()
                    && value
                        .as_ref()
                        .ok_or_else(throwable::null_pointer_failure)?
                        .is_empty()
                {
                    self.relaxed_check("illegal empty namespace")?;
                }
                if self.fields.borrow().keep_namespace_attributes {
                    self.set_attribute(i, Some(owned(&units(XMLNS))?))?;
                    any = true;
                } else {
                    let mut f = self.fields.borrow_mut();
                    f.attribute_count -= 1;
                    let end = f.attribute_count * 4;
                    for j in i..end {
                        f.attributes[j as usize] = f.attributes[(j + 4) as usize].clone();
                    }
                    i -= 4;
                }
            }
            i += 4;
        }
        if any {
            for i in (0..self.attribute_count()).rev().map(|i| i * 4) {
                let name = self
                    .attribute_raw(i + 2)?
                    .ok_or_else(throwable::null_pointer_failure)?;
                if let Some(cut) = name.iter().position(|&c| c == 58) {
                    if cut == 0 && !self.fields.borrow().relaxed {
                        let mut msg = units("illegal attribute name: ");
                        append(&mut msg, &name)?;
                        ascii(&mut msg, " at ")?;
                        append(
                            &mut msg,
                            &units("Native com.android.org.kxml2.io.KXmlParser"),
                        )?;
                        return Err(throwable::runtime_exception_message(Some(&msg)));
                    }
                    let prefix = owned(&name[..cut])?;
                    let name = owned(&name[cut + 1..])?;
                    let ns = self.namespace_for_prefix(Some(&prefix))?;
                    if ns.is_none() && !self.fields.borrow().relaxed {
                        let mut msg = units("Undefined Prefix: ");
                        append(&mut msg, &prefix)?;
                        ascii(&mut msg, " in ")?;
                        append(
                            &mut msg,
                            &units("Native com.android.org.kxml2.io.KXmlParser"),
                        )?;
                        return Err(throwable::runtime_exception_message(Some(&msg)));
                    }
                    self.set_attribute(i, ns)?;
                    self.set_attribute(i + 1, Some(prefix))?;
                    self.set_attribute(i + 2, Some(name))?;
                }
            }
        }
        let name = self.name().ok_or_else(throwable::null_pointer_failure)?;
        if let Some(cut) = name.iter().position(|&c| c == 58) {
            if cut == 0 {
                let mut msg = units("illegal tag name: ");
                append(&mut msg, &name)?;
                self.check_relaxed(&msg)?;
            }
            let prefix = owned(&name[..cut])?;
            let name = owned(&name[cut + 1..])?;
            let mut f = self.fields.borrow_mut();
            f.prefix = Some(prefix);
            f.name = Some(name);
        }
        let ns = self.namespace_for_prefix(self.prefix().as_deref())?;
        if ns.is_none() {
            if let Some(prefix) = self.prefix() {
                let mut msg = units("undefined prefix: ");
                append(&mut msg, &prefix)?;
                self.check_relaxed(&msg)?;
            }
            self.fields.borrow_mut().namespace = Some(owned(&[])?);
        } else {
            self.fields.borrow_mut().namespace = ns;
        }
        Ok(any)
    }
    unsafe fn read_end_tag(&self) -> Result<()> {
        self.read_char(60)?;
        self.read_char(47)?;
        let name = self.read_name()?;
        self.fields.borrow_mut().name = Some(name.clone());
        self.skip()?;
        self.read_char(62)?;
        if self.depth() == 0 {
            let mut msg = units("read end tag ");
            append(&mut msg, &name)?;
            ascii(&mut msg, " with no tags open")?;
            self.check_relaxed(&msg)?;
            self.fields.borrow_mut().event = COMMENT;
            return Ok(());
        }
        let sp = ((self.depth() - 1) * 4) as usize;
        let expected = self.fields.borrow().elements[sp + 3].clone();
        if expected.as_deref() == Some(name.as_ref()) {
            let mut f = self.fields.borrow_mut();
            f.namespace = f.elements[sp].clone();
            f.prefix = f.elements[sp + 1].clone();
            f.name = f.elements[sp + 2].clone();
        } else if !self.fields.borrow().relaxed {
            let mut msg = units("expected: /");
            append(&mut msg, &printable(expected.as_deref()))?;
            ascii(&mut msg, " read: ")?;
            append(&mut msg, &name)?;
            return Err(self.error(&msg));
        }
        Ok(())
    }
    unsafe fn read_entity(
        &self,
        out: &mut Vec<u16>,
        entity_token: bool,
        throw_unresolved: bool,
        context: ValueContext,
    ) -> Result<()> {
        let start = out.len();
        let c = self.at(self.pos())?;
        self.advance(1);
        if c != 38 {
            return Err(throwable::assertion_error_message(&[]));
        }
        append(out, &[38])?;
        loop {
            let c = self.peek_character()?;
            if c == 59 {
                append(out, &[59])?;
                self.advance(1);
                break;
            } else if c >= 128 || matches!(c,48..=57|97..=122|65..=90|95|45|35) {
                self.advance(1);
                append(out, &[c as u16])?;
            } else if self.fields.borrow().relaxed {
                return Ok(());
            } else {
                return Err(self.err("unterminated entity ref"));
            }
        }
        let code = owned(&out[start + 1..out.len() - 1])?;
        if entity_token {
            self.fields.borrow_mut().name = Some(code.clone());
        }
        if code.first() == Some(&35) {
            let hex = code.get(1) == Some(&120);
            let digits = &code[if hex { 2 } else { 1 }..];
            let point = parse_int(digits, if hex { 16 } else { 10 })
                .filter(|&point| (0..=0x10ffff).contains(&point));
            if let Some(point) = point {
                out.truncate(start);
                if point <= 0xffff {
                    append(out, &[point as u16])?;
                } else {
                    let p = point as u32 - 0x10000;
                    append(
                        out,
                        &[0xd800 | (p >> 10) as u16, 0xdc00 | (p & 0x3ff) as u16],
                    )?;
                }
                self.fields.borrow_mut().unresolved = false;
                return Ok(());
            }
            let mut msg = units("Invalid character reference: &");
            append(&mut msg, &code)?;
            return Err(
                super::super::native_xml_pull_parser_exception::new_message(Some(&msg))?.into_callback_failure()
            );
        }
        if context == ValueContext::EntityDeclaration {
            return Ok(());
        }
        let default = if eq(Some(&code), "lt") {
            Some(60)
        } else if eq(Some(&code), "gt") {
            Some(62)
        } else if eq(Some(&code), "amp") {
            Some(38)
        } else if eq(Some(&code), "apos") {
            Some(39)
        } else if eq(Some(&code), "quot") {
            Some(34)
        } else {
            None
        };
        if let Some(default) = default {
            out.truncate(start);
            self.fields.borrow_mut().unresolved = false;
            append(out, &[default])?;
            return Ok(());
        }
        let resolved = {
            let f = self.fields.borrow();
            f.entities
                .as_ref()
                .and_then(|entities| entities.get(&Some(code.clone())))
                .cloned()
        };
        if let Some(resolved) = resolved {
            out.truncate(start);
            self.fields.borrow_mut().unresolved = false;
            if self.fields.borrow().process_docdecl {
                let reserve = { self.fields.borrow_mut().sources.try_reserve(1) };
                reserve.map_err(|_| throwable::out_of_memory_failure())?;
                let mut f = self.fields.borrow_mut();
                let source = ContentSource {
                    buffer: f.buffer.clone(),
                    position: f.position,
                    limit: f.limit,
                };
                f.sources.push(source);
                f.buffer = resolved;
                f.position = 0;
                f.limit = f.buffer.len();
            } else {
                let value = resolved.with_units(<[u16]>::to_vec);
                append(out, &value)?;
            }
            return Ok(());
        }
        if self.fields.borrow().system_id.is_some() {
            out.truncate(start);
            return Ok(());
        }
        self.fields.borrow_mut().unresolved = true;
        if throw_unresolved {
            let mut msg = units("unresolved: &");
            append(&mut msg, &code)?;
            ascii(&mut msg, ";")?;
            self.check_relaxed(&msg)?;
        }
        Ok(())
    }
    unsafe fn read_value(
        &self,
        delimiter: u16,
        resolve: bool,
        throw_unresolved: bool,
        context: ValueContext,
    ) -> Result<Vec<u16>> {
        let mut start = self.pos();
        let mut result = if context == ValueContext::Text {
            self.fields.borrow().text.as_ref().map(|t| t.to_vec())
        } else {
            None
        };
        loop {
            if self.pos() >= self.limit() {
                if start < self.pos() {
                    append(
                        result.get_or_insert_with(Vec::new),
                        &self.span(start, self.pos())?,
                    )?;
                }
                if !self.fill_buffer(1)? {
                    return Ok(result.unwrap_or_default());
                }
                start = self.pos();
            }
            let mut c = self.at(self.pos())?;
            if c == delimiter || delimiter == 32 && (c <= 32 || c == 62) || c == 38 && !resolve {
                break;
            }
            if c != 13
                && (c != 10 || context != ValueContext::Attribute)
                && c != 38
                && c != 60
                && (c != 93 || context != ValueContext::Text)
                && (c != 37 || context != ValueContext::EntityDeclaration)
            {
                self.fields.borrow_mut().whitespace &= c <= 32;
                self.advance(1);
                continue;
            }
            let out = result.get_or_insert_with(Vec::new);
            append(out, &self.span(start, self.pos())?)?;
            match c {
                13 => {
                    if (self.pos() + 1 < self.limit() || self.fill_buffer(2)?)
                        && self.at(self.pos() + 1)? == 10
                    {
                        self.advance(1);
                    }
                    c = if context == ValueContext::Attribute {
                        32
                    } else {
                        10
                    };
                }
                10 => c = 32,
                38 => {
                    self.fields.borrow_mut().whitespace = false;
                    self.read_entity(out, false, throw_unresolved, context)?;
                    start = self.pos();
                    continue;
                }
                60 => {
                    if context == ValueContext::Attribute {
                        self.relaxed_check("Illegal: \"<\" inside attribute value")?;
                    }
                    self.fields.borrow_mut().whitespace = false;
                }
                93 => {
                    if (self.pos() + 2 < self.limit() || self.fill_buffer(3)?)
                        && self.at(self.pos() + 1)? == 93
                        && self.at(self.pos() + 2)? == 62
                    {
                        self.relaxed_check("Illegal: \"]]>\" outside CDATA section")?;
                    }
                    self.fields.borrow_mut().whitespace = false;
                }
                37 => return Err(self.err("This parser doesn't support parameter entities")),
                _ => return Err(throwable::assertion_error_message(&[])),
            }
            self.advance(1);
            append(out, &[c])?;
            start = self.pos();
        }
        let last = self.span(start, self.pos())?;
        if let Some(mut result) = result {
            append(&mut result, &last)?;
            Ok(result)
        } else {
            Ok(self.pooled(&last)?.to_vec())
        }
    }
    unsafe fn read_doctype(&self, save: bool) -> Result<()> {
        self.read_literal("<!DOCTYPE")?;
        let start = if save {
            self.fields.borrow_mut().capture = Some(Vec::new());
            self.pos()
        } else {
            -1
        };
        let result = (|| {
            self.skip()?;
            let name = self.read_name()?;
            self.fields.borrow_mut().root = Some(name);
            self.read_external_id(true, true)?;
            self.skip()?;
            if self.peek_character()? == 91 {
                self.read_internal_subset()?;
            }
            self.skip()
        })();
        if save {
            let prefix = self.span(0, self.pos())?;
            if self.fields.borrow().capture.is_none() {
                return Err(throwable::null_pointer_failure());
            }
            let reserve = {
                let mut f = self.fields.borrow_mut();
                f.capture.as_mut().unwrap().try_reserve(prefix.len())
            };
            reserve.map_err(|_| throwable::out_of_memory_failure())?;
            let snapshot = {
                let mut f = self.fields.borrow_mut();
                let capture = f.capture.as_mut().unwrap();
                capture.extend_from_slice(&prefix);
                let end = (start as usize).min(capture.len());
                capture.drain(..end);
                let mut snapshot = Vec::new();
                match snapshot.try_reserve_exact(capture.len()) {
                    Ok(()) => {
                        snapshot.extend_from_slice(capture);
                        Ok(snapshot)
                    }
                    Err(error) => Err(error),
                }
            }
            .map_err(|_| throwable::out_of_memory_failure())?;
            let captured = std::sync::Arc::from(snapshot.into_boxed_slice());
            let mut f = self.fields.borrow_mut();
            f.text = Some(captured);
            f.capture = None;
        }
        result?;
        self.read_char(62)?;
        self.skip()
    }
    unsafe fn read_quoted_id(&self, return_text: bool) -> Result<Option<Vec<u16>>> {
        let quote = self.peek_character()?;
        if quote != 34 && quote != 39 {
            return Err(self.err("Expected a quoted string"));
        }
        self.advance(1);
        self.read_until(if quote == 34 { "\"" } else { "'" }, return_text)
    }
    unsafe fn read_external_id(&self, require_system: bool, assign: bool) -> Result<bool> {
        self.skip()?;
        match self.peek_character()? {
            83 => self.read_literal("SYSTEM")?,
            80 => {
                self.read_literal("PUBLIC")?;
                self.skip()?;
                let id = self.read_quoted_id(assign)?;
                if assign {
                    self.fields.borrow_mut().public_id = id.as_deref().map(owned).transpose()?;
                }
            }
            _ => return Ok(false),
        }
        self.skip()?;
        if !require_system {
            let delimiter = self.peek_character()?;
            if delimiter != 34 && delimiter != 39 {
                return Ok(true);
            }
        }
        let id = self.read_quoted_id(assign)?;
        if assign {
            self.fields.borrow_mut().system_id = id.as_deref().map(owned).transpose()?;
        }
        Ok(true)
    }
    unsafe fn read_internal_subset(&self) -> Result<()> {
        self.read_char(91)?;
        loop {
            self.skip()?;
            if self.peek_character()? == 93 {
                self.advance(1);
                return Ok(());
            }
            match self.peek_type(true)? {
                ELEMENTDECL => self.read_element_declaration()?,
                ATTLISTDECL => self.read_attribute_list_declaration()?,
                ENTITYDECL => self.read_entity_declaration()?,
                NOTATIONDECL => self.read_notation_declaration()?,
                PROCESSING_INSTRUCTION => {
                    self.read_literal("<?")?;
                    self.read_until("?>", false)?;
                }
                COMMENT => {
                    self.read_comment(false)?;
                }
                PARAMETER_ENTITY_REF => {
                    return Err(self.err("Parameter entity references are not supported"))
                }
                _ => return Err(self.err("Unexpected token")),
            }
        }
    }
    unsafe fn read_element_declaration(&self) -> Result<()> {
        self.read_literal("<!ELEMENT")?;
        self.skip()?;
        self.read_name()?;
        self.read_content_spec()?;
        self.skip()?;
        self.read_char(62)
    }
    unsafe fn read_content_spec(&self) -> Result<()> {
        self.skip()?;
        let mut c = self.peek_character()?;
        if c == 40 {
            let mut depth = 0;
            loop {
                if c == 40 {
                    depth += 1;
                } else if c == 41 {
                    depth -= 1;
                } else if c == -1 {
                    return Err(self.err("Unterminated element content spec"));
                }
                self.advance(1);
                c = self.peek_character()?;
                if depth <= 0 {
                    break;
                }
            }
            if matches!(c, 42 | 63 | 43) {
                self.advance(1);
            }
        } else if c == 69 {
            self.read_literal("EMPTY")?;
        } else if c == 65 {
            self.read_literal("ANY")?;
        } else {
            return Err(self.err("Expected element content spec"));
        }
        Ok(())
    }
    unsafe fn read_attribute_list_declaration(&self) -> Result<()> {
        self.read_literal("<!ATTLIST")?;
        self.skip()?;
        let element = self.read_name()?;
        loop {
            self.skip()?;
            if self.peek_character()? == 62 {
                self.advance(1);
                return Ok(());
            }
            let attribute = self.read_name()?;
            self.skip()?;
            if self.pos() + 1 >= self.limit() && !self.fill_buffer(2)? {
                return Err(self.err("Malformed attribute list"));
            }
            if self.at(self.pos())? == 78 && self.at(self.pos() + 1)? == 79 {
                self.read_literal("NOTATION")?;
                self.skip()?;
            }
            if self.peek_character()? == 40 {
                self.advance(1);
                loop {
                    self.skip()?;
                    self.read_name()?;
                    self.skip()?;
                    match self.peek_character()? {
                        41 => {
                            self.advance(1);
                            break;
                        }
                        124 => self.advance(1),
                        _ => return Err(self.err("Malformed attribute type")),
                    }
                }
            } else {
                self.read_name()?;
            }
            self.skip()?;
            let mut c = self.peek_character()?;
            if c == 35 {
                self.advance(1);
                match self.peek_character()? {
                    82 => self.read_literal("REQUIRED")?,
                    73 => self.read_literal("IMPLIED")?,
                    70 => self.read_literal("FIXED")?,
                    _ => return Err(self.err("Malformed attribute type")),
                }
                self.skip()?;
                c = self.peek_character()?;
            }
            if c == 34 || c == 39 {
                self.advance(1);
                let value = self.read_value(c as u16, true, true, ValueContext::Attribute)?;
                if self.peek_character()? == c {
                    self.advance(1);
                }
                let value = owned(&value)?;
                let inserted = (|| {
                    let mut f = self.fields.borrow_mut();
                    let defaults = f.defaults.get_or_insert_with(HashMap::new);
                    if !defaults.contains_key(element.as_ref()) {
                        put(defaults, element.clone(), HashMap::new())?;
                    }
                    put(
                        defaults.get_mut(element.as_ref()).unwrap(),
                        attribute,
                        value,
                    )
                })();
                inserted.map_err(|_| throwable::out_of_memory_failure())?;
            }
        }
    }
    unsafe fn read_entity_declaration(&self) -> Result<()> {
        self.read_literal("<!ENTITY")?;
        self.skip()?;
        let general = if self.peek_character()? == 37 {
            self.advance(1);
            self.skip()?;
            false
        } else {
            true
        };
        let name = self.read_name()?;
        self.skip()?;
        let quote = self.peek_character()?;
        let value = if quote == 34 || quote == 39 {
            self.advance(1);
            let value =
                self.read_value(quote as u16, true, false, ValueContext::EntityDeclaration)?;
            if self.peek_character()? == quote {
                self.advance(1);
            }
            value
        } else if self.read_external_id(true, false)? {
            self.skip()?;
            if self.peek_character()? == 78 {
                self.read_literal("NDATA")?;
                self.skip()?;
                self.read_name()?;
            }
            Vec::new()
        } else {
            return Err(self.err("Expected entity value or external ID"));
        };
        if general && self.fields.borrow().process_docdecl {
            let array = CharArray::new(value.len() as i32)?;
            array.copy_string(0, Some(&value), 0, value.len() as i32)?;
            let inserted = {
                let mut f = self.fields.borrow_mut();
                put(
                    f.entities.get_or_insert_with(HashMap::new),
                    Some(name),
                    array,
                )
            };
            inserted.map_err(|_| throwable::out_of_memory_failure())?;
        }
        self.skip()?;
        self.read_char(62)
    }
    unsafe fn read_notation_declaration(&self) -> Result<()> {
        self.read_literal("<!NOTATION")?;
        self.skip()?;
        self.read_name()?;
        if !self.read_external_id(false, false)? {
            return Err(self.err("Expected external ID or public ID for notation"));
        }
        self.skip()?;
        self.read_char(62)
    }
}
// Integer.parseInt's signed overflow and Unicode-decimal digits live in the
// same original libcore number owner, supplied as a primitive below.
fn parse_int(digits: &[u16], radix: i32) -> Option<i32> {
    native_decimal_parse::i32_radix_from_utf16(digits, radix)
}

// PORTING_GUIDE §11 source self-check: the original single caller thread and
// Reader callbacks are retained, with no field/array loan across virtual IO or
// diagnostics. next/nextToken preserve text coalescing and relaxed COMMENT
// recovery; DTD values/defaults, entity content-source boundaries, namespace
// shadowing/retained xmlns attributes, BOM/charset sniffing, UTF-16 numeric
// references, line/column and partial-error prefixes follow the original file.
// setInput intentionally retains the original reset omissions (location, DTD
// identifiers/defaults, error, content sources and unused stack slots). It never
// closes the replaced Reader; close is an explicit virtual call, not Drop.
// EOF is the original KXml contract, including incomplete open elements; no
// extra well-formedness policy or external resource resolver is added. The
// original inherited PullParserTest/PullParserDtdTest 110 methods accompany the
// unit. Device/runtime evidence is recorded separately, never inferred here.
