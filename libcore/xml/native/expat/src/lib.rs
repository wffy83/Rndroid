// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! org/apache/harmony/xml/{ExpatReader,ExpatParser,ExpatAttributes,ExpatException}.java.
//! Fixed XmlObjectFactory.newXMLReader construction folds into ExpatReader::new.
//! This is the explicit-stream SAX surface. The original URL/URLConnection
//! input constructors are not exported until their actual Core owner is ported.
//! No JAXP provider lookup, Java reflection, DOM, or alternate XML engine.
//!
//! §11 source review: original 8096-byte/4048-character read sizes, stream
//! priority, EOF/final parse, callback failure precedence, finally-close and
//! entity wrapper/depth order are retained. Parser/handlers remain synchronous
//! on the caller thread; there is no Binder identity or persistence boundary.
//! Short data borrows end before all callbacks. Attribute/Locator lifetime
//! differences below replace the original raw-pointer/finalizer hazards and
//! apply to escaping SAX consumers only. Module/build evidence is tracked by
//! the project, separately from runtime evidence; this source is not a Native
//! verified claim. URL-only construction/download stays an explicit partial
//! source-unit dependency, with no unsupported runtime or local substitute.
#![allow(missing_docs)]

#[cfg(native_core_oj_image)]
use crate::native_core_oj;
#[cfg(target_os = "android")]
use native_core_oj::native_core_libart;
use crate::native_byte_array_storage::ByteArray;
use crate::native_char_array_storage::CharArray;
use native_handler_runtime::CallbackFailure;
pub use native_core_libart::native_kxml::parser::{ByteInput, Reader};
use native_throwable_sdk as throwable;
use std::{
    cell::{Cell, RefCell},
    ffi::{c_char, c_void, CString},
    rc::Rc,
    sync::Arc,
};
mod uri;
pub type Text = Arc<[u16]>;
pub type Result<T = ()> = std::result::Result<T, Error>;
fn u(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}
fn text(s: &str) -> Text {
    Arc::from(u(s))
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ErrorKind {
    Sax,
    Parse,
    NotRecognized,
    NotSupported,
    NullPointer,
    IllegalState,
}
/// - message / member immutable UTF-16 / original SAX exception text / final error.
/// - public_id,system_id / member original metadata / parse-location access / final error.
#[derive(Debug)]
pub struct SaxError {
    pub kind: ErrorKind,
    pub message: Text,
    pub public_id: Option<Text>,
    pub system_id: Option<Text>,
    pub line: i32,
    pub column: i32,
}
#[derive(Debug)]
pub enum Error {
    Callback(CallbackFailure),
    Sax(SaxError),
    Assertion {
        message: Option<Text>,
        cause: CallbackFailure,
    },
}
impl From<CallbackFailure> for Error {
    fn from(e: CallbackFailure) -> Self {
        Self::Callback(e)
    }
}
impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Callback(e) => e.fmt(f),
            Self::Assertion { message, .. } => {
                f.write_str("java.lang.AssertionError")?;
                if let Some(message) = message {
                    write!(f, ": {}", String::from_utf16_lossy(message))?;
                }
                Ok(())
            }
            Self::Sax(e) => String::from_utf16_lossy(&e.message).fmt(f),
        }
    }
}
impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Callback(cause) | Self::Assertion { cause, .. } => Some(cause),
            Self::Sax(_) => None,
        }
    }
}
fn error(kind: ErrorKind, message: &[u16]) -> Error {
    Error::Sax(SaxError {
        kind,
        message: Arc::from(message),
        public_id: None,
        system_id: None,
        line: -1,
        column: -1,
    })
}
fn null(name: &str) -> Error {
    error(ErrorKind::NullPointer, &u(&format!("{name} == null")))
}
fn named<'a>(name: Option<&'a [u16]>, label: &str) -> Result<&'a [u16]> {
    name.ok_or_else(|| null(label))
}
fn eq(s: &[u16], ascii: &str) -> bool {
    s.iter().copied().eq(ascii.encode_utf16())
}
pub const LEXICAL_HANDLER: &str = "http://xml.org/sax/properties/lexical-handler";
pub const NAMESPACES: &str = "http://xml.org/sax/features/namespaces";
pub const NAMESPACE_PREFIXES: &str = "http://xml.org/sax/features/namespace-prefixes";

/// Original SAX callback responsibilities expressed as scoped Native values.
/// No field borrow spans event(), allowing setters and nested reader.parse.
/// The original String.getBytes charset operation, supplied by its one CoreOj
/// owner at the fixed platform construction. Invoked only for entity wrappers.
/// log_resolution_failure delegates the original System.logI diagnostic on the
/// same thread; it does not run on ordinary successful URI resolution.
pub trait Encoding {
    fn encode(
        &self,
        chars: &[u16],
        charset: &[u16],
    ) -> std::result::Result<Vec<u8>, CallbackFailure>;
    fn log_resolution_failure(
        &self,
        message: &[u16],
        cause: &CallbackFailure,
    ) -> std::result::Result<(), CallbackFailure>;
}
pub trait ContentHandler {
    fn event(&self, event: ContentEvent<'_>) -> Result;
}
pub enum ContentEvent<'a> {
    Locator(Rc<Locator>),
    StartDocument,
    EndDocument,
    StartPrefixMapping(&'a [u16], &'a [u16]),
    EndPrefixMapping(&'a [u16]),
    StartElement(&'a Name, Attributes<'a>),
    EndElement(&'a Name),
    Characters(&'a [u16]),
    ProcessingInstruction(&'a [u16], &'a [u16]),
}
pub trait LexicalHandler {
    fn event(&self, event: LexicalEvent<'_>) -> Result;
}
pub enum LexicalEvent<'a> {
    Comment(&'a [u16]),
    StartCdata,
    EndCdata,
    StartDtd(&'a [u16], Option<&'a [u16]>, Option<&'a [u16]>),
    EndDtd,
}
pub trait DtdHandler {
    fn notation_decl(
        &self,
        name: &[u16],
        public_id: Option<&[u16]>,
        system_id: Option<&[u16]>,
    ) -> Result;
    fn unparsed_entity_decl(
        &self,
        name: &[u16],
        public_id: Option<&[u16]>,
        system_id: Option<&[u16]>,
        notation_name: &[u16],
    ) -> Result;
}
pub trait EntityResolver {
    fn resolve_entity(
        &self,
        public_id: Option<&[u16]>,
        system_id: Option<&[u16]>,
    ) -> Result<Option<InputSource>>;
}
/// The original ExpatReader stores this handler but never calls it; parser
/// errors are returned directly rather than manufacturing fatalError callbacks.
pub trait ErrorHandler {
    fn warning(&self, error: &SaxError) -> Result;
    fn error(&self, error: &SaxError) -> Result;
    fn fatal_error(&self, error: &SaxError) -> Result;
}

/// Original InputSource's explicit streams and metadata. Construction requires
/// a real stream; no unimplemented URL-only constructor is exposed.
/// - character,bytes / member / same cursor and explicit close owner / replacement or source release.
/// - public_id,system_id,encoding / member immutable UTF-16 / original metadata / replacement or final holder.
pub struct InputSource {
    character: Option<Rc<dyn Reader>>,
    bytes: Option<Rc<dyn ByteInput>>,
    pub public_id: Option<Text>,
    pub system_id: Option<Text>,
    pub encoding: Option<Text>,
}
impl InputSource {
    pub fn character(reader: Rc<dyn Reader>) -> Self {
        Self {
            character: Some(reader),
            bytes: None,
            public_id: None,
            system_id: None,
            encoding: None,
        }
    }
    pub fn bytes(input: Rc<dyn ByteInput>) -> Self {
        Self {
            character: None,
            bytes: Some(input),
            public_id: None,
            system_id: None,
            encoding: None,
        }
    }
    pub fn set_character_stream(&mut self, reader: Rc<dyn Reader>) {
        self.character = Some(reader);
    }
    pub fn set_byte_stream(&mut self, input: Rc<dyn ByteInput>) {
        self.bytes = Some(input);
    }
    pub fn character_stream(&self) -> Option<Rc<dyn Reader>> {
        self.character.clone()
    }
    pub fn byte_stream(&self) -> Option<Rc<dyn ByteInput>> {
        self.bytes.clone()
    }
}
struct Handlers {
    content: Option<Rc<dyn ContentHandler>>,
    lexical: Option<Rc<dyn LexicalHandler>>,
    dtd: Option<Rc<dyn DtdHandler>>,
    entity: Option<Rc<dyn EntityResolver>>,
    error: Option<Rc<dyn ErrorHandler>>,
}
/// Unsynchronized original reader, used on its caller's thread.
/// - encoding / member fixed CoreOj operation / wrapper charset encoding and original resolution logging / final reader.
/// - handlers.content / registration member / current content callback recipient / setter replacement or reader release.
/// - handlers.lexical / registration member / current lexical callback recipient / setter replacement or reader release.
/// - handlers.dtd / registration member / current declaration callback recipient / setter replacement or reader release.
/// - handlers.entity / registration member / current entity resolver / setter replacement or reader release.
/// - handlers.error / registration member / original stored, uncalled error handler / setter replacement or reader release.
/// Selected callback recipients are separately pinned through their return.
/// Parser -> reader is an operation-scoped member. Callback backedges to this
/// reader use Weak; clients retaining callbacks own their registration lifetime.
/// No new locks, threads, process authority, or global parser registry.
pub struct ExpatReader {
    encoding: Rc<dyn Encoding>,
    handlers: RefCell<Handlers>,
    namespaces: Cell<bool>,
    prefixes: Cell<bool>,
}
impl ExpatReader {
    pub fn new(encoding: Rc<dyn Encoding>) -> Self {
        Self {
            encoding,
            handlers: RefCell::new(Handlers {
                content: None,
                lexical: None,
                dtd: None,
                entity: None,
                error: None,
            }),
            namespaces: Cell::new(true),
            prefixes: Cell::new(false),
        }
    }
    pub fn get_feature(&self, name: Option<&[u16]>) -> Result<bool> {
        let n = named(name, "name")?;
        if [
            "validation",
            "external-general-entities",
            "external-parameter-entities",
        ]
        .iter()
        .any(|v| eq(n, &format!("http://xml.org/sax/features/{v}")))
        {
            return Ok(false);
        }
        if eq(n, NAMESPACES) {
            return Ok(self.namespaces.get());
        }
        if eq(n, NAMESPACE_PREFIXES) {
            return Ok(self.prefixes.get());
        }
        if eq(n, "http://xml.org/sax/features/string-interning") {
            return Ok(true);
        }
        Err(error(ErrorKind::NotRecognized, n))
    }
    pub fn set_feature(&self, name: Option<&[u16]>, value: bool) -> Result {
        let n = named(name, "name")?;
        if [
            "validation",
            "external-general-entities",
            "external-parameter-entities",
        ]
        .iter()
        .any(|v| eq(n, &format!("http://xml.org/sax/features/{v}")))
        {
            if !value {
                return Ok(());
            }
            let mut message = u("Cannot enable ");
            message.extend_from_slice(n);
            return Err(error(ErrorKind::NotSupported, &message));
        }
        if eq(n, NAMESPACES) {
            self.namespaces.set(value);
            return Ok(());
        }
        if eq(n, NAMESPACE_PREFIXES) {
            self.prefixes.set(value);
            return Ok(());
        }
        if eq(n, "http://xml.org/sax/features/string-interning") {
            if value {
                return Ok(());
            }
            let mut message = u("Cannot disable ");
            message.extend_from_slice(n);
            return Err(error(ErrorKind::NotSupported, &message));
        }
        Err(error(ErrorKind::NotRecognized, n))
    }
    pub fn get_property(&self, name: Option<&[u16]>) -> Result<Option<Rc<dyn LexicalHandler>>> {
        let name = named(name, "name")?;
        if eq(name, LEXICAL_HANDLER) {
            Ok(self.lexical_handler())
        } else {
            Err(error(ErrorKind::NotRecognized, name))
        }
    }
    pub fn set_property(
        &self,
        name: Option<&[u16]>,
        value: Option<Rc<dyn LexicalHandler>>,
    ) -> Result {
        let name = named(name, "name")?;
        if eq(name, LEXICAL_HANDLER) {
            self.set_lexical_handler(value);
            Ok(())
        } else {
            Err(error(ErrorKind::NotRecognized, name))
        }
    }
    pub fn set_namespace_processing_enabled(&self, enabled: bool) {
        self.namespaces.set(enabled);
    }
    pub fn is_namespace_processing_enabled(&self) -> bool {
        self.namespaces.get()
    }
    pub fn content_handler(&self) -> Option<Rc<dyn ContentHandler>> {
        self.handlers.borrow().content.clone()
    }
    pub fn lexical_handler(&self) -> Option<Rc<dyn LexicalHandler>> {
        self.handlers.borrow().lexical.clone()
    }
    pub fn dtd_handler(&self) -> Option<Rc<dyn DtdHandler>> {
        self.handlers.borrow().dtd.clone()
    }
    pub fn entity_resolver(&self) -> Option<Rc<dyn EntityResolver>> {
        self.handlers.borrow().entity.clone()
    }
    pub fn error_handler(&self) -> Option<Rc<dyn ErrorHandler>> {
        self.handlers.borrow().error.clone()
    }
    pub fn set_content_handler(&self, value: Option<Rc<dyn ContentHandler>>) {
        let old = std::mem::replace(&mut self.handlers.borrow_mut().content, value);
        drop(old);
    }
    pub fn set_lexical_handler(&self, value: Option<Rc<dyn LexicalHandler>>) {
        let old = std::mem::replace(&mut self.handlers.borrow_mut().lexical, value);
        drop(old);
    }
    pub fn set_dtd_handler(&self, value: Option<Rc<dyn DtdHandler>>) {
        let old = std::mem::replace(&mut self.handlers.borrow_mut().dtd, value);
        drop(old);
    }
    pub fn set_entity_resolver(&self, value: Option<Rc<dyn EntityResolver>>) {
        let old = std::mem::replace(&mut self.handlers.borrow_mut().entity, value);
        drop(old);
    }
    pub fn set_error_handler(&self, value: Option<Rc<dyn ErrorHandler>>) {
        let old = std::mem::replace(&mut self.handlers.borrow_mut().error, value);
        drop(old);
    }
    /// Original absent stream AND absent systemId failure. URL-only InputSource
    /// construction remains outside this delivered Native surface.
    pub fn parse_missing_input(&self) -> Result {
        self.check_namespaces()?;
        Err(error(ErrorKind::Sax, &u("No input specified.")))
    }
    fn check_namespaces(&self) -> Result {
        if self.namespaces.get() && self.prefixes.get() {
            return Err(error(ErrorKind::NotSupported, &u("The 'namespace-prefix' feature is not supported while the 'namespaces' feature is enabled.")));
        }
        Ok(())
    }
    pub fn parse(self: &Rc<Self>, source: &InputSource) -> Result {
        self.check_namespaces()?;
        let encoding = if source.character.is_some() {
            text("UTF-16")
        } else {
            source.encoding.clone().unwrap_or_else(|| text("UTF-8"))
        };
        let result = (|| {
            let parser = ExpatParser::new(
                encoding,
                self.clone(),
                source.public_id.clone(),
                source.system_id.clone(),
                None,
            )?;
            parser.start_document()?;
            parser.fragment(source)?;
            parser.finish()?;
            parser.end_document()
        })();
        close_source(source, result)
    }
}
fn close_source(source: &InputSource, result: Result) -> Result {
    let close = if let Some(reader) = source.character.as_ref() {
        reader.close()
    } else {
        source
            .bytes
            .as_ref()
            .expect("stream InputSource invariant")
            .close()
    };
    match close {
        // IoUtils.closeQuietly rethrows RuntimeException and Error; it ignores
        // all other Exception subclasses, not just IOException.
        Err(e)
            if throwable::borrowed_readout(&e)
                .map_or(false, |v| v.operations.runtime_exception)
                || !throwable::has_catch_membership(&e, throwable::CatchMembership::Exception) =>
        {
            Err(e.into())
        }
        _ => result,
    }
}
/// - uri,local_name,q_name / member immutable UTF-16 / SAX element or attribute names / final name holder.
#[derive(Clone)]
pub struct Name {
    pub uri: Text,
    pub local_name: Text,
    pub q_name: Text,
}
/// - name,value / member immutable names and value / current or cloned attributes / final attribute holder.
#[derive(Clone)]
struct Attribute {
    name: Name,
    value: Text,
}
/// Attributes are borrowed only during startElement. clone_attributes explicitly
/// copies the tiny owning Arc list; immutable names/values can safely escape.
/// This replaces CurrentAttributes' dynamic inStartElement/raw pointer checks:
/// Rust cannot retain a borrowed Attributes past the callback. No stale C array
/// or parser-pointer dependency survives in ClonedAttributes (original latent
/// UAF); cloned values remain usable until the final clone, including after EOF.
#[derive(Clone, Copy)]
pub struct Attributes<'a> {
    values: &'a [Attribute],
}
/// - values / member immutable names and values / cloned SAX attribute snapshot / last clone.
pub struct ClonedAttributes {
    values: Vec<Attribute>,
}
impl ClonedAttributes {
    pub fn attributes(&self) -> Attributes<'_> {
        Attributes {
            values: &self.values,
        }
    }
}
impl Attributes<'_> {
    pub fn length(&self) -> i32 {
        self.values.len() as i32
    }
    fn at(&self, index: i32) -> Option<&Attribute> {
        usize::try_from(index).ok().and_then(|i| self.values.get(i))
    }
    pub fn uri(&self, index: i32) -> Option<&[u16]> {
        self.at(index).map(|v| v.name.uri.as_ref())
    }
    pub fn local_name(&self, index: i32) -> Option<&[u16]> {
        self.at(index).map(|v| v.name.local_name.as_ref())
    }
    pub fn q_name(&self, index: i32) -> Option<&[u16]> {
        self.at(index).map(|v| v.name.q_name.as_ref())
    }
    pub fn value(&self, index: i32) -> Option<&[u16]> {
        self.at(index).map(|v| v.value.as_ref())
    }
    pub fn attribute_type(&self, index: i32) -> Option<&'static str> {
        self.at(index).map(|_| "CDATA")
    }
    pub fn index(&self, uri: Option<&[u16]>, local: Option<&[u16]>) -> Result<i32> {
        let uri = named(uri, "uri")?;
        let local = named(local, "localName")?;
        Ok(self
            .values
            .iter()
            .position(|v| v.name.uri.as_ref() == uri && v.name.local_name.as_ref() == local)
            .map_or(-1, |i| i as i32))
    }
    pub fn index_q_name(&self, name: Option<&[u16]>) -> Result<i32> {
        let name = named(name, "qName")?;
        Ok(self
            .values
            .iter()
            .position(|v| {
                // Original matchesQName compares localName whenever the
                // query has no colon, even for a namespace-prefixed attribute.
                if name.contains(&58) {
                    v.name.q_name.as_ref() == name
                } else {
                    v.name.local_name.as_ref() == name
                }
            })
            .map_or(-1, |i| i as i32))
    }
    pub fn type_by_name(
        &self,
        uri: Option<&[u16]>,
        local: Option<&[u16]>,
    ) -> Result<Option<&'static str>> {
        Ok(self.attribute_type(self.index(uri, local)?))
    }
    pub fn type_by_q_name(&self, name: Option<&[u16]>) -> Result<Option<&'static str>> {
        Ok(self.attribute_type(self.index_q_name(name)?))
    }
    pub fn value_by_name(
        &self,
        uri: Option<&[u16]>,
        local: Option<&[u16]>,
    ) -> Result<Option<&[u16]>> {
        Ok(self.value(self.index(uri, local)?))
    }
    pub fn value_by_q_name(&self, name: Option<&[u16]>) -> Result<Option<&[u16]>> {
        Ok(self.value(self.index_q_name(name)?))
    }
    pub fn clone_attributes(&self) -> Result<ClonedAttributes> {
        let mut values = Vec::new();
        values
            .try_reserve_exact(self.values.len())
            .map_err(|_| throwable::out_of_memory_failure())?;
        values.extend_from_slice(self.values);
        Ok(ClonedAttributes { values })
    }
}
#[repr(C)]
struct Event {
    kind: i32,
    first: *const c_char,
    second: *const c_char,
    third: *const c_char,
    fourth: *const c_char,
    attributes: *const *const c_char,
    length: usize,
}
fn encoded_name(units: &[u16]) -> Result<CString> {
    let length = unsafe { native_platform_string_encoded_length(units.as_ptr(), units.len()) };
    let mut bytes = Vec::new();
    bytes
        .try_reserve_exact(
            length
                .checked_add(1)
                .ok_or_else(throwable::out_of_memory_failure)?,
        )
        .map_err(|_| throwable::out_of_memory_failure())?;
    bytes.resize(length + 1, 0);
    unsafe {
        native_platform_string_encode(units.as_ptr(), units.len(), bytes.as_mut_ptr().cast());
    }
    Ok(CString::from_vec_with_nul(bytes).expect("original modified UTF-8 has one trailing NUL"))
}
extern "C" {
    fn native_string_utf_length(input: *const c_char) -> usize;
    fn native_platform_string_decode(input: *const c_char, output: *mut u16) -> usize;
    fn native_platform_string_encoded_length(units: *const u16, length: usize) -> usize;
    fn native_platform_string_encode(
        units: *const u16,
        length: usize,
        output: *mut c_char,
    ) -> usize;
    fn native_expat_create(
        encoding: *const c_char,
        namespaces: bool,
        receiver: *mut c_void,
        callback: unsafe extern "C" fn(*mut c_void, *const Event) -> i32,
    ) -> *mut c_void;
    fn native_expat_create_entity(
        parent: *mut c_void,
        context: *const c_char,
        receiver: *mut c_void,
        callback: unsafe extern "C" fn(*mut c_void, *const Event) -> i32,
    ) -> *mut c_void;
    fn native_expat_free(parser: *mut c_void);
    fn native_expat_append(
        parser: *mut c_void,
        bytes: *const c_void,
        count: i32,
        final_: bool,
    ) -> bool;
    fn native_expat_line(parser: *mut c_void) -> i32;
    fn native_expat_column(parser: *mut c_void) -> i32;
    fn native_expat_error(parser: *mut c_void) -> *const c_char;
}
/// - parent / member original parent parser for external entities / native shared DTD lifetime / final child parser.
/// - pointer / member original C++ XML_Parser / parse and location / last legal parser or Locator holder.
/// RAII replaces finalization, no Java reachability-sensitive native pointer.
struct NativeParser {
    pointer: Cell<*mut c_void>,
    _parent: Option<Rc<NativeParser>>,
}
impl Drop for NativeParser {
    fn drop(&mut self) {
        let p = self.pointer.get();
        if !p.is_null() {
            unsafe { native_expat_free(p) };
        }
    }
}
/// - native / external loan / same live parser location, never a dangling raw pointer / final locator.
/// - public_id,system_id / member / original immutable metadata / final locator.
pub struct Locator {
    native: Rc<NativeParser>,
    pub public_id: Option<Text>,
    pub system_id: Option<Text>,
}
impl Locator {
    pub fn line_number(&self) -> i32 {
        unsafe { native_expat_line(self.native.pointer.get()) }
    }
    pub fn column_number(&self) -> i32 {
        unsafe { native_expat_column(self.native.pointer.get()) }
    }
    pub fn description(&self) -> std::result::Result<Vec<u16>, CallbackFailure> {
        let public = self.public_id.as_deref().unwrap_or(&[110, 117, 108, 108]);
        let system = self.system_id.as_deref().unwrap_or(&[110, 117, 108, 108]);
        let suffix = format!(
            ", line: {}, column: {}]",
            self.line_number(),
            self.column_number()
        );
        let capacity = public
            .len()
            .checked_add(system.len())
            .and_then(|v| v.checked_add(34 + suffix.len()))
            .ok_or_else(throwable::out_of_memory_failure)?;
        let mut out = Vec::new();
        out.try_reserve_exact(capacity)
            .map_err(|_| throwable::out_of_memory_failure())?;
        out.extend("Locator[publicId: ".encode_utf16());
        out.extend_from_slice(public);
        out.extend(", systemId: ".encode_utf16());
        out.extend_from_slice(system);
        out.extend(suffix.encode_utf16());
        Ok(out)
    }
}
/// One original document/entity operation, not reusable across documents.
/// - locator / member same native parser / metadata and escaped location / final parser or escaped locator.
/// - reader / member operation pin / live handlers re-read at each callback / parse completion.
/// - encoding / member immutable UTF-16 / original external wrapper encoding / final parser.
/// - stack / member original element names / matching end callbacks / pop or final parser.
/// - failure / member original callback failure / first failure wins through C++ return / append return.
/// Current attributes/text use scoped borrows, replacing finalizers/string global
/// JNI references. UTF-16 value semantics remain; Java global intern identity is
/// retired with String's VM identity contract, no new global intern table.
struct ExpatParser {
    locator: Rc<Locator>,
    reader: Rc<ExpatReader>,
    encoding: Text,
    namespaces: bool,
    stack: RefCell<Vec<Name>>,
    failure: RefCell<Option<Error>>,
    entity_depth: Cell<Option<i32>>,
}
impl ExpatParser {
    fn new(
        encoding: Text,
        reader: Rc<ExpatReader>,
        public_id: Option<Text>,
        system_id: Option<Text>,
        parent: Option<(&ExpatParser, *const c_char)>,
    ) -> Result<Rc<Self>> {
        let namespaces = parent.map_or_else(|| reader.namespaces.get(), |(p, _)| p.namespaces);
        let parser = Rc::new(Self {
            locator: Rc::new(Locator {
                native: Rc::new(NativeParser {
                    pointer: Cell::new(std::ptr::null_mut()),
                    _parent: parent.map(|(p, _)| p.locator.native.clone()),
                }),
                public_id,
                system_id,
            }),
            reader,
            encoding,
            namespaces,
            stack: RefCell::new(Vec::new()),
            failure: RefCell::new(None),
            entity_depth: Cell::new(parent.map(|_| 0)),
        });
        let receiver = Rc::as_ptr(&parser).cast_mut().cast();
        let pointer = unsafe {
            match parent {
                Some((parent, context)) => native_expat_create_entity(
                    parent.locator.native.pointer.get(),
                    context,
                    receiver,
                    dispatch,
                ),
                None => {
                    let name = encoded_name(&parser.encoding)?;
                    native_expat_create(name.as_ptr(), namespaces, receiver, dispatch)
                }
            }
        };
        if pointer.is_null() {
            return Err(throwable::out_of_memory_failure().into());
        }
        parser.locator.native.pointer.set(pointer);
        Ok(parser)
    }
    fn parse_exception(&self, message: &[u16]) -> Error {
        let line = self.locator.line_number();
        let column = self.locator.column_number();
        let mut out = u(&format!("At line {line}, column {column}: "));
        out.extend_from_slice(message);
        Error::Sax(SaxError {
            kind: ErrorKind::Parse,
            message: Arc::from(out),
            public_id: self.locator.public_id.clone(),
            system_id: self.locator.system_id.clone(),
            line,
            column,
        })
    }
    fn append_raw(&self, bytes: &[u8], final_: bool) -> Result {
        let count = i32::try_from(bytes.len()).map_err(|_| throwable::out_of_memory_failure())?;
        let ok = unsafe {
            native_expat_append(
                self.locator.native.pointer.get(),
                bytes.as_ptr().cast(),
                count,
                final_,
            )
        };
        if let Some(error) = self.failure.borrow_mut().take() {
            return Err(error);
        }
        if ok {
            Ok(())
        } else {
            let message = unsafe { ctext(native_expat_error(self.locator.native.pointer.get()))? }
                .unwrap_or_else(|| text("unknown error"));
            Err(self.parse_exception(&message))
        }
    }
    pub fn append_bytes(&self, bytes: &[u8]) -> Result {
        self.append_raw(bytes, false)
    }
    pub fn append_chars(&self, chars: &[u16]) -> Result {
        let bytes = unsafe { std::slice::from_raw_parts(chars.as_ptr().cast(), chars.len() * 2) };
        self.append_raw(bytes, false)
    }
    pub fn append_string(&self, chars: &[u16]) -> Result {
        self.append_chars(chars)
    }
    pub fn finish(&self) -> Result {
        self.append_raw(&[], true)
    }
    fn content(&self, event: ContentEvent<'_>) -> Result {
        if let Some(handler) = self.reader.content_handler() {
            handler.event(event)
        } else {
            Ok(())
        }
    }
    fn lexical(&self, event: LexicalEvent<'_>) -> Result {
        if let Some(handler) = self.reader.lexical_handler() {
            handler.event(event)
        } else {
            Ok(())
        }
    }
    fn start_document(&self) -> Result {
        if let Some(handler) = self.reader.content_handler() {
            handler.event(ContentEvent::Locator(self.locator.clone()))?;
            handler.event(ContentEvent::StartDocument)?;
        }
        Ok(())
    }
    fn end_document(&self) -> Result {
        self.content(ContentEvent::EndDocument)
    }
    fn fragment(&self, source: &InputSource) -> Result {
        if let Some(reader) = source.character.as_ref() {
            let buffer = CharArray::new(4048)?;
            loop {
                let count = unsafe { reader.read(&buffer, 0, 4048)? };
                if count == -1 {
                    break;
                }
                let mut copy = [0u16; 4048];
                buffer.with_units(|v| copy[..count as usize].copy_from_slice(&v[..count as usize]));
                self.append_chars(&copy[..count as usize])?;
            }
        } else {
            let reader = source.bytes.as_ref().expect("stream InputSource invariant");
            let buffer = ByteArray::new(8096).map_err(|_| throwable::out_of_memory_failure())?;
            loop {
                let count = unsafe { reader.read_array(&buffer, 0, 8096)? };
                if count == -1 {
                    break;
                }
                let mut copy = [0u8; 8096];
                buffer.with_bytes(|v| copy[..count as usize].copy_from_slice(&v[..count as usize]));
                self.append_bytes(&copy[..count as usize])?;
            }
        }
        Ok(())
    }
    fn external(&self, event: &Event) -> Result {
        let Some(resolver) = self.reader.entity_resolver() else {
            return Ok(());
        };
        let public = unsafe { ctext(event.second)? };
        let system = unsafe { ctext(event.third)? };
        let system = match (self.locator.system_id.as_deref(), system.as_deref()) {
            (Some(base), Some(child)) => match uri::resolve(base, child) {
                Ok(resolved) => Some(Arc::from(resolved)),
                Err(cause) => {
                    // The original catch is Exception, not Throwable. OOME
                    // constructing/parsing URI must not turn into a skipped URI.
                    if !throwable::is_exception(&cause) {
                        return Err(cause.into());
                    }
                    let locator = self.locator.description()?;
                    let capacity = child
                        .len()
                        .checked_add(base.len())
                        .and_then(|v| v.checked_add(locator.len()))
                        .and_then(|v| v.checked_add(42))
                        .ok_or_else(throwable::out_of_memory_failure)?;
                    let mut message = Vec::new();
                    message
                        .try_reserve_exact(capacity)
                        .map_err(|_| throwable::out_of_memory_failure())?;
                    message.extend("Could not resolve '".encode_utf16());
                    message.extend_from_slice(child);
                    message.extend_from_slice(&u("' relative to '"));
                    message.extend_from_slice(base);
                    message.extend_from_slice(&u("' at "));
                    message.extend_from_slice(&locator);
                    self.reader
                        .encoding
                        .log_resolution_failure(&message, &cause)?;
                    system
                }
            },
            _ => system,
        };
        let Some(source) = resolver.resolve_entity(public.as_deref(), system.as_deref())? else {
            return Ok(());
        };
        let encoding = if source.character.is_some() {
            text("UTF-16")
        } else {
            source.encoding.clone().unwrap_or_else(|| text("UTF-8"))
        };
        // createEntityParser occurs before the original parseExternalEntity's
        // try/finally; construction failure must not close the stream.
        let child = Self::new(
            encoding,
            self.reader.clone(),
            source.public_id.clone(),
            source.system_id.clone(),
            Some((self, event.first)),
        )?;
        let result = (|| {
            child.wrapper("<externalEntity>", source.character.is_some())?;
            child.fragment(&source)?;
            child.wrapper("</externalEntity>", source.character.is_some())
        })();
        close_source(&source, result)
    }
    fn wrapper(&self, value: &str, chars: bool) -> Result {
        if chars {
            return self.append_string(&u(value));
        }
        let bytes = self.reader.encoding.encode(&u(value), &self.encoding)?;
        self.append_bytes(&bytes)
    }
    unsafe fn event(&self, e: &Event) -> Result {
        match e.kind {
            0 => {
                let element = name(e.first, self.namespaces, false)?;
                let reserved = self.stack.borrow_mut().try_reserve(1);
                reserved.map_err(|_| throwable::out_of_memory_failure())?;
                self.stack.borrow_mut().push(element.clone());
                if let Some(depth) = self.entity_depth.get() {
                    self.entity_depth.set(Some(depth + 1));
                    if depth == 0 {
                        return Ok(());
                    }
                }
                let Some(handler) = self.reader.content_handler() else {
                    return Ok(());
                };
                let mut attributes = Vec::new();
                let mut index = 0;
                while !(*e.attributes.add(index)).is_null() {
                    let n = name(*e.attributes.add(index), self.namespaces, true)?;
                    let value = ctext(*e.attributes.add(index + 1))?.unwrap();
                    attributes
                        .try_reserve(1)
                        .map_err(|_| throwable::out_of_memory_failure())?;
                    attributes.push(Attribute { name: n, value });
                    index += 2;
                }
                handler.event(ContentEvent::StartElement(
                    &element,
                    Attributes {
                        values: &attributes,
                    },
                ))
            }
            1 => {
                let name = self
                    .stack
                    .borrow_mut()
                    .pop()
                    .expect("libexpat paired elements");
                if let Some(depth) = self.entity_depth.get() {
                    self.entity_depth.set(Some(depth - 1));
                    if depth - 1 == 0 {
                        return Ok(());
                    }
                }
                self.content(ContentEvent::EndElement(&name))
            }
            2 | 3 => {
                let chars = decode(std::slice::from_raw_parts(e.first.cast::<u8>(), e.length))?;
                if e.kind == 2 {
                    self.content(ContentEvent::Characters(&chars))
                } else {
                    self.lexical(LexicalEvent::Comment(&chars))
                }
            }
            4 => self.lexical(LexicalEvent::StartCdata),
            5 => self.lexical(LexicalEvent::EndCdata),
            6 => self.content(ContentEvent::StartPrefixMapping(
                ctext(e.first)?.unwrap_or_else(|| text("")).as_ref(),
                ctext(e.second)?.unwrap_or_else(|| text("")).as_ref(),
            )),
            7 => self.content(ContentEvent::EndPrefixMapping(
                ctext(e.first)?.unwrap_or_else(|| text("")).as_ref(),
            )),
            8 => self.lexical(LexicalEvent::StartDtd(
                ctext(e.first)?.unwrap().as_ref(),
                ctext(e.second)?.as_deref(),
                ctext(e.third)?.as_deref(),
            )),
            9 => self.lexical(LexicalEvent::EndDtd),
            10 => self.content(ContentEvent::ProcessingInstruction(
                ctext(e.first)?.unwrap().as_ref(),
                ctext(e.second)?.unwrap().as_ref(),
            )),
            11 => {
                if let Some(handler) = self.reader.dtd_handler() {
                    handler.notation_decl(
                        ctext(e.first)?.unwrap().as_ref(),
                        ctext(e.second)?.as_deref(),
                        ctext(e.third)?.as_deref(),
                    )
                } else {
                    Ok(())
                }
            }
            12 => {
                if let Some(handler) = self.reader.dtd_handler() {
                    handler.unparsed_entity_decl(
                        ctext(e.first)?.unwrap().as_ref(),
                        ctext(e.second)?.as_deref(),
                        ctext(e.third)?.as_deref(),
                        ctext(e.fourth)?.unwrap().as_ref(),
                    )
                } else {
                    Ok(())
                }
            }
            13 => self.external(e),
            _ => unreachable!("fixed Expat callback kind"),
        }
    }
}
unsafe fn ctext(p: *const c_char) -> Result<Option<Text>> {
    if p.is_null() {
        return Ok(None);
    }
    // Original NewStringUTF string codec, distinct from the ICU UTF-8 text
    // callback below; no supplementary or modified-UTF8 assumption is added.
    let length = native_string_utf_length(p);
    let mut chars = Vec::new();
    chars
        .try_reserve_exact(length)
        .map_err(|_| throwable::out_of_memory_failure())?;
    chars.resize(length, 0);
    native_platform_string_decode(p, chars.as_mut_ptr());
    Ok(Some(Arc::from(chars)))
}
fn decode(bytes: &[u8]) -> Result<Vec<u16>> {
    let utf8 = String::from_utf8_lossy(bytes);
    let mut chars = Vec::new();
    chars
        .try_reserve_exact(utf8.encode_utf16().count())
        .map_err(|_| throwable::out_of_memory_failure())?;
    chars.extend(utf8.encode_utf16());
    Ok(chars)
}
unsafe fn name(p: *const c_char, namespaces: bool, attribute: bool) -> Result<Name> {
    let full = ctext(p)?.expect("libexpat nonnull element or attribute name");
    let mut parts = full.split(|&c| c == 124);
    let first = parts.next().unwrap_or(&[]);
    let (uri, local, prefix) = match parts.next() {
        Some(local) => (first, local, parts.next().unwrap_or(&[])),
        None => (&[][..], first, &[][..]),
    };
    let mut q_name = Vec::new();
    q_name
        .try_reserve_exact(
            local.len()
                + if prefix.is_empty() {
                    0
                } else {
                    prefix.len() + 1
                },
        )
        .map_err(|_| throwable::out_of_memory_failure())?;
    if !prefix.is_empty() {
        q_name.extend_from_slice(prefix);
        q_name.push(58);
    }
    q_name.extend_from_slice(local);
    Ok(Name {
        uri: Arc::from(if namespaces || attribute { uri } else { &[] }),
        local_name: Arc::from(if namespaces || attribute { local } else { &[] }),
        q_name: Arc::from(q_name),
    })
}
// ABI-INTEROP: startElement, endElement, bufferAndInvoke, handleExternalEntity
unsafe extern "C" fn dispatch(raw: *mut c_void, event: *const Event) -> i32 {
    let parser = &*raw.cast::<ExpatParser>();
    match parser.event(&*event) {
        Ok(()) => 1,
        Err(error) => {
            *parser.failure.borrow_mut() = Some(error);
            0
        }
    }
}
