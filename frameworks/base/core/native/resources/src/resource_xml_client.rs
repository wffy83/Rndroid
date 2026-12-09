// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/content/res/Resources.java
// Copyright (C) 2006 The Android Open Source Project

//! Unique cursor client; the parser, source generation and XML cache stay in the Resources DSO.
use std::ffi::{c_char, c_void, CStr};
use std::ptr::NonNull;
use native_resources_read_abi::{ReadFailure, ResourceReadError};

extern "C" {
    fn native_resources_xml_source_resource_id(handle: *const c_void) -> u32;
    fn native_resources_xml_depth(handle: *const c_void) -> i32;
    fn native_resources_layout(resources: *const c_void, id: u32,
        output: *mut XmlParserSdkView, failure: *const ReadFailure) -> bool;
    fn native_resources_xml_position_description(handle: *const c_void, context: *mut c_void,
        receive: unsafe extern "C" fn(*mut c_void, *const u16, usize),
        failure: *const ReadFailure) -> bool;
    fn native_resources_system_xml(id: u32, failure: *const ReadFailure,
        object: *mut native_application_abi::Reference) -> *mut c_void;
    fn native_resources_system_xml_classified(id: u32, failure: *const ReadFailure,
        object: *mut native_application_abi::Reference) -> *mut c_void;
    fn native_resources_system_animation(id: u32, failure: *const ReadFailure,
        object: *mut native_application_abi::Reference) -> *mut c_void;
    fn native_resources_xml_next(handle: *mut c_void, context: *mut c_void,
        receive: unsafe extern "C" fn(*mut c_void, i32, i32, u32, *const u8, usize, *const u8, usize),
        error: *mut c_char, capacity: usize) -> i32;
    fn native_resources_xml_next_classified(handle: *mut c_void, context: *mut c_void,
        receive: unsafe extern "C" fn(*mut c_void, i32, i32, u32, *const u8, usize, *const u8, usize),
        failure: *const ReadFailure) -> i32;
    fn native_resources_xml_attribute(index: u32,
        raw: *const u8, raw_len: usize, data_type: u8, data: u32,
        context: *mut c_void, receive: unsafe extern "C" fn(*mut c_void, *const u8, usize),
        error: *mut c_char, capacity: usize, failure: *const ReadFailure) -> bool;
    fn native_resources_xml_attributes(handle: *const c_void, context: *mut c_void,
        receive: unsafe extern "C" fn(*mut c_void, u32, *const u8, usize, *const u8, usize,
            *const u8, usize, u8, u32), error: *mut c_char, capacity: usize) -> i32;
    fn native_resources_xml_attributes_classified(handle: *const c_void, context: *mut c_void,
        receive: unsafe extern "C" fn(*mut c_void, u32, *const u8, usize, *const u8, usize,
            *const u8, usize, u8, u32), failure: *const ReadFailure) -> i32;
    fn native_resources_xml_close(handle: *mut c_void);
    fn native_resources_xml_release(handle: *mut c_void);
    #[cfg(not(target_os = "android"))]
    fn native_resources_xml_pooled_string(handle: *const c_void, index: u32,
        receive: unsafe extern "C" fn(*mut c_void, *const c_char) -> bool, context: *mut c_void,
        error: *mut c_char, capacity: usize) -> bool;
}

/// Narrow XmlPullParser event view needed by resource document consumers.
#[derive(Debug)]
pub struct XmlResourceEvent {
    /// Original XmlPullParser constants: document 0/1, tags 2/3, text 4.
    pub event_type: i32,
    /// End tags retain their depth until the next call.
    pub depth: i32,
    /// Source line, or u32::MAX when the native parser has no current line.
    pub line: u32,
    /// Complete element name, absent for non-tag events.
    pub name: Option<String>,
    /// XmlBlock.Parser.getText; absent is distinct from an empty text node.
    pub text: Option<String>,
}

/// One original-index-order attribute of the current compiled XML START_TAG.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct XmlResourceAttribute {
    /// Original XmlBlock attribute index, including in IndexOutOfBoundsException's message.
    pub index: u32,
    /// Raw namespace URI; `None` retains an absent namespace rather than an empty URI.
    pub namespace: Option<String>,
    /// Attribute name from the compiled XML string pool.
    pub name: String,
    /// Original rawValue; absent differs from a present empty string for every compiled type.
    pub raw_value: Option<String>,
    /// Original compiled XmlBlock value type; reference identity is not inferred from text.
    pub data_type: u8,
    /// Original compiled data, including resource ID zero for an @null reference.
    pub data: u32,
}

impl XmlResourceAttribute {
    /// Original XmlBlock.getAttributeValue(index). Coercion and exception construction run in
    /// Resources at this call, preserving rawValue precedence and an absent typed STRING value.
    /// In particular, TYPE_NULL without rawValue throws rather than returning a missing value.
    pub fn value_classified(&self) -> Result<Option<String>, ResourceReadError> {
        unsafe extern "C" fn receive(context: *mut c_void, value: *const u8, len: usize) {
            *context.cast::<Option<Option<String>>>() = Some(if value.is_null() { None } else {
                Some(std::str::from_utf8_unchecked(std::slice::from_raw_parts(value, len)).to_owned())
            });
        }
        let mut value = None;
        let mut failure = None;
        let sink = unsafe { ReadFailure::receiver(&mut failure) };
        let raw = self.raw_value.as_ref();
        if unsafe { native_resources_xml_attribute(self.index,
            raw.map_or(std::ptr::null(), |value| value.as_ptr()), raw.map_or(0, String::len),
            self.data_type, self.data, (&mut value as *mut Option<Option<String>>).cast(), receive,
            std::ptr::null_mut(), 0, &sink) } {
            value.ok_or_else(|| ResourceReadError { not_found: false,
                message: "Resources XML attribute callback missing".to_owned(), original: None })
        } else {
            Err(failure.expect("paired Resources XML attribute value failure callback"))
        }
    }
}

/// One original XmlBlock.Parser, either a legacy owned handle or a retained SDK object.
/// This client remains non-Send/non-Sync; shared references share lifetime, not cursor access.
pub struct XmlResourceParser(NonNull<c_void>, Option<native_application_abi::Reference>);

impl std::fmt::Debug for XmlResourceParser {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        output.debug_struct("XmlResourceParser").field("handle", &self.0).finish()
    }
}

/// Same-version original XmlBlock.Parser return/callback view; no cursor or attribute copy.
#[repr(C)]
#[derive(Clone)]
pub struct XmlParserSdkView {
    object: native_application_abi::Reference,
    handle: *mut c_void,
}

impl XmlParserSdkView {
    /// Issues a retained view of the Framework XmlBlock.Parser owned by this lease.
    ///
    /// # Safety
    /// The reference must come from the allocating Framework parser owner on
    /// its serialized caller. Its data address is the live Cursor.
    pub unsafe fn from_owner_reference(object: native_application_abi::Reference) -> Self {
        let handle = object.as_ptr().cast_mut();
        Self { object, handle }
    }

    /// Address of the original cursor, borrowed through this retained view.
    pub fn as_handle(&self) -> *mut c_void {
        self.handle
    }

    /// Transfers the original parser lease to the current owner.
    pub fn into_reference(self) -> native_application_abi::Reference {
        self.object
    }
}

/// Parser syntax failures must not be confused with resource/owner failures by consumers.
#[derive(Debug)]
pub enum XmlResourceError {
    /// Original XmlPullParserException; DatabaseHelper catches this while loading bookmarks.
    Parser(String),
    /// Original resource/bridge lifetime or callback failure; never an empty document.
    Resource(String),
}
impl std::fmt::Display for XmlResourceError {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self { Self::Parser(text) | Self::Resource(text) => output.write_str(text) }
    }
}
impl std::error::Error for XmlResourceError {}

/// The actual XmlBlock producer's parser-versus-resource catch boundary, with its same Throwable.
#[derive(Debug)]
pub enum ClassifiedXmlResourceError {
    /// nativeNext reported BAD_DOCUMENT and the owner constructed XmlPullParserException.
    Parser(ResourceReadError),
    /// Other original resource/owner failure; a diagnostic is not parser membership proof.
    Resource(ResourceReadError),
}

fn original_units(value:&str)->Result<Vec<u16>,native_handler_runtime::CallbackFailure>{
    let mut units=Vec::new();units.try_reserve_exact(value.len())
        .map_err(|_|native_throwable_sdk::out_of_memory_failure())?;
    units.extend(value.encode_utf16());Ok(units)
}
fn diagnostic(buffer: &[c_char]) -> String {
    unsafe { CStr::from_ptr(buffer.as_ptr()) }.to_string_lossy().into_owned()
}

unsafe extern "C" fn receive_event(context: *mut c_void, event_type: i32, depth: i32,
    line: u32, name: *const u8, len: usize, text: *const u8, text_len: usize) {
    *context.cast::<Option<XmlResourceEvent>>() = Some(XmlResourceEvent {
        event_type, depth, line,
        name: if name.is_null() { None } else {
            Some(std::str::from_utf8_unchecked(std::slice::from_raw_parts(name, len)).to_owned())
        },
        text: if text.is_null() { None } else {
            Some(std::str::from_utf8_unchecked(std::slice::from_raw_parts(text, text_len)).to_owned())
        },
    });
}

unsafe extern "C" fn receive_attributes(context: *mut c_void, index: u32, namespace: *const u8,
    namespace_len: usize, name: *const u8, name_len: usize, value: *const u8,
    value_len: usize, data_type: u8, data: u32) {
    let copy = |pointer: *const u8, len: usize| {
        (!pointer.is_null()).then(|| {
            // The Resources owner passes borrowed bytes from its Rust UTF-8 Strings.
            std::str::from_utf8_unchecked(std::slice::from_raw_parts(pointer, len)).to_owned()
        })
    };
    context.cast::<Vec<XmlResourceAttribute>>().as_mut().expect("live XML output")
        .push(XmlResourceAttribute {
            index,
            namespace: copy(namespace, namespace_len),
            name: copy(name, name_len).expect("compiled XML attribute name"),
            raw_value: copy(value, value_len),
            data_type,
            data,
        });
}

impl XmlResourceParser {
    /// Original named getter on this same serialized XmlBlock.Parser cursor.
    /// Null namespace remains distinct from a present empty namespace, and
    /// StringBlock text is transported without a UTF-8 replacement round trip.
    pub fn attribute_value_original(&self,namespace:Option<&str>,name:&str)
        ->Result<Option<Vec<u16>>,native_handler_runtime::CallbackFailure>{
        // API: M:org.xmlpull.v1.XmlPullParser#getAttributeValue(String,String)
        unsafe extern "C" fn receive(context:*mut c_void,present:bool,text:*const u16,length:usize)->*mut c_void{
            let result=(||{
                let value=if present{
                    let mut value=Vec::new();value.try_reserve_exact(length)
                        .map_err(|_|native_throwable_sdk::out_of_memory_failure())?;
                    if length!=0{value.extend_from_slice(std::slice::from_raw_parts(text,length));}
                    Some(value)
                }else{None};
                *context.cast::<Option<Vec<u16>>>()=value;Ok::<_,native_handler_runtime::CallbackFailure>(())
            })();result.err().map_or(std::ptr::null_mut(),native_handler_runtime::CallbackFailure::into_owned_handle)
        }
        extern "C"{fn native_resources_xml_attribute_value_original(handle:*const c_void,
            namespace:*const u16,namespace_length:usize,name:*const u16,name_length:usize,context:*mut c_void,
            receive:unsafe extern "C" fn(*mut c_void,bool,*const u16,usize)->*mut c_void)->*mut c_void;}
        let namespace=namespace.map(original_units).transpose()?;let name=original_units(name)?;
        let mut output=None;
        let failure=unsafe{native_resources_xml_attribute_value_original(self.0.as_ptr(),
            namespace.as_ref().map_or(std::ptr::null(),|value|value.as_ptr()),
            namespace.as_ref().map_or(0,Vec::len),name.as_ptr(),name.len(),
            (&mut output as *mut Option<Vec<u16>>).cast(),receive)};
        if failure.is_null(){Ok(output)}else{Err(unsafe{native_handler_runtime::CallbackFailure::from_owned_handle(failure)})}
    }
    /// Original named resource getter, preserving TYPE_REFERENCE and its real
    /// supplied default rather than parsing an attributes() text snapshot.
    pub fn attribute_resource_value_original(&self,namespace:Option<&str>,name:&str,default_value:i32)
        ->Result<i32,native_handler_runtime::CallbackFailure>{
        extern "C"{fn native_resources_xml_attribute_resource_value_original(handle:*const c_void,
            namespace:*const u16,namespace_length:usize,name:*const u16,name_length:usize,default_value:i32,
            output:*mut i32)->*mut c_void;}
        let namespace=namespace.map(original_units).transpose()?;let name=original_units(name)?;
        let mut output=default_value;
        let failure=unsafe{native_resources_xml_attribute_resource_value_original(self.0.as_ptr(),
            namespace.as_ref().map_or(std::ptr::null(),|value|value.as_ptr()),
            namespace.as_ref().map_or(0,Vec::len),name.as_ptr(),name.len(),default_value,&mut output)};
        if failure.is_null(){Ok(output)}else{Err(unsafe{native_handler_runtime::CallbackFailure::from_owned_handle(failure)})}
    }
    pub(crate) fn layout(resources: *const c_void, id: u32) -> Result<Self, ResourceReadError> {
        let mut output = std::mem::MaybeUninit::<XmlParserSdkView>::uninit();
        let mut failure = None;
        if unsafe { native_resources_layout(resources, id, output.as_mut_ptr(),
            &ReadFailure::receiver(&mut failure)) } {
            // This producer is the allocating owner and returns a proven original non-null pair.
            unsafe { Self::from_sdk_view(output.assume_init()) }.map_err(|_view|
                ResourceReadError { not_found: false,
                    message: "Resources.getLayout returned an invalid owner/parser pair".to_owned(),
                    original: None })
        } else { Err(failure.expect("paired Resources.getLayout failure callback")) }
    }

    /// Strong reference to this exact returned parser. Legacy unique APIs have no resident
    /// object projection and must not manufacture a Reference or copy their cursor.
    pub fn as_reference(&self)
        -> Result<native_application_abi::Reference, native_handler_runtime::CallbackFailure> {
        self.1.as_ref().cloned().ok_or_else(|| native_handler_runtime::CallbackFailure::new(
            ResourceReadError { not_found: false,
                message: "legacy XML handle has no paired owner object projection".to_owned(),
                original: None }))
    }

    /// Return/callback view of the same parser, including its original owned object lease.
    pub fn sdk_view(&self) -> Result<XmlParserSdkView, native_handler_runtime::CallbackFailure> {
        Ok(XmlParserSdkView { object: self.as_reference()?, handle: self.0.as_ptr() })
    }

    /// Retains this same parser allocation. Closing one view closes the original shared parser;
    /// an escaped AttributeSet reference still addresses that same closed object.
    pub fn clone_sdk(&self) -> Result<Self, native_handler_runtime::CallbackFailure> {
        Ok(Self(self.0, Some(self.as_reference()?)))
    }

    /// Adopts the actual original parser returned by its Framework API or callback.
    /// The retained view keeps the cursor on its serialized caller.
    pub fn from_sdk_view(view: XmlParserSdkView) -> Result<Self, XmlParserSdkView> {
        match NonNull::new(view.handle) {
            Some(handle) if view.object.as_ptr() == view.handle.cast_const() =>
                Ok(Self(handle, Some(view.object))),
            _ => Err(view),
        }
    }

    // Same original API producer has transferred object only when its handle is non-null.
    pub(crate) unsafe fn adopt_returned(handle: *mut c_void,
        object: std::mem::MaybeUninit<native_application_abi::Reference>) -> Option<Self> {
        NonNull::new(handle).map(|handle| {
            Self(handle, Some(object.assume_init()))
        })
    }

    /// Original Resources.getAttributeSetSourceResId, reading the same native parser field.
    /// Closed parsers retain their object identity and return the original ID_NULL.
    pub fn source_resource_id(&self) -> u32 {
        unsafe { native_resources_xml_source_resource_id(self.0.as_ptr()) }
    }

    /// Original getDepth on this same parser at this call, also after close.
    pub fn depth(&self) -> i32 {
        unsafe { native_resources_xml_depth(self.0.as_ptr()) }
    }

    /// Original AttributeSet.getPositionDescription at call time on this same parser.
    /// This concrete XmlBlock always returns Some on success; null-document is its actual NPE.
    pub fn position_description(&self)
        -> Result<Option<Vec<u16>>, native_handler_runtime::CallbackFailure> {
        // API: M:android.util.AttributeSet#getPositionDescription()
        unsafe extern "C" fn receive_position_description(context: *mut c_void, text: *const u16, length: usize) {
            *context.cast::<Option<Vec<u16>>>() = Some(std::slice::from_raw_parts(text, length).to_vec());
        }
        let mut output = None;
        let mut failure = None;
        if unsafe { native_resources_xml_position_description(self.0.as_ptr(),
            (&mut output as *mut Option<Vec<u16>>).cast(), receive_position_description,
            &ReadFailure::receiver(&mut failure)) } {
            Ok(Some(output.expect("paired XmlBlock position description callback")))
        } else {
            let mut error = failure.expect("paired XmlBlock position failure callback");
            Err(match error.original.take() {
                Some(original) => native_binder_failure_sdk::status_to_callback_failure(
                    binder::Status::new_service_specific_error_str(0, Some(&error.message))
                        .with_local_exception(original)),
                None => native_handler_runtime::CallbackFailure::new(error),
            })
        }
    }

    pub(crate) fn owner_handle(&mut self) -> *const c_void { self.0.as_ptr() }

    #[cfg(not(target_os = "android"))]
    pub(crate) fn pooled_string(&self, index: u32) -> Result<String, String> {
        unsafe extern "C" fn receive(context: *mut c_void, value: *const c_char) -> bool {
            if value.is_null() { return false; }
            *context.cast::<Option<String>>() = Some(CStr::from_ptr(value).to_string_lossy().into_owned());
            true
        }
        let mut value = None;
        let mut error = [0 as c_char; 512];
        if unsafe { native_resources_xml_pooled_string(self.0.as_ptr(), index, receive,
            (&mut value as *mut Option<String>).cast(), error.as_mut_ptr(), error.len()) } {
            value.ok_or_else(|| "Resources XML pooled string callback missing".to_owned())
        } else { Err(diagnostic(&error)) }
    }

    /// Adopts a cursor transferred through the original Resources C boundary.
    /// # Safety
    /// A non-null handle is uniquely owned, live, and created by this process's Resources DSO.
    pub unsafe fn adopt(handle: *mut c_void) -> Option<Self> { NonNull::new(handle).map(|handle| Self(handle, None)) }

    /// Transfers ownership without closing; the recipient must adopt/release exactly once.
    pub fn into_raw(self) -> *mut c_void {
        let owned = std::mem::ManuallyDrop::new(self);
        // A paired direct owner Reference and a legacy raw handle carry the same one original
        // Cursor strong obligation. Transfer it, rather than releasing it before return.
        if let Some(source) = unsafe { std::ptr::read(&owned.1) } { std::mem::forget(source); }
        owned.0.as_ptr()
    }

    /// Opens XML through the original Resources.getSystem owner.
    pub fn system(id: u32) -> Result<Self, String> {
        let mut error = None;
        let mut object = std::mem::MaybeUninit::uninit();
        let handle = unsafe { native_resources_system_xml(id, &ReadFailure::receiver(&mut error), object.as_mut_ptr()) };
        unsafe { Self::adopt_returned(handle, object) }
            .ok_or_else(|| error.expect("Resources supplied its XML failure").to_string())
    }

    /// Resources.getSystem().getXml with the original catchable NotFound producer/cause.
    pub fn system_classified(id: u32) -> Result<Self, ResourceReadError> {
        let mut failure = None;
        let sink = unsafe { ReadFailure::receiver(&mut failure) };
        let mut object = std::mem::MaybeUninit::uninit();
        let handle = unsafe { native_resources_system_xml_classified(id, &sink, object.as_mut_ptr()) };
        unsafe { Self::adopt_returned(handle, object) }
            .ok_or_else(|| failure.expect("paired system Resources XML failure callback"))
    }

    /// Resources.getAnimation through system Resources, retaining the original `anim` type.
    pub fn system_animation(id: u32) -> Result<Self, String> {
        Self::system_animation_classified(id).map_err(|error| error.to_string())
    }

    /// Same system getAnimation, preserving the actual resource producer's error object.
    pub fn system_animation_classified(id: u32) -> Result<Self, ResourceReadError> {
        let mut failure = None;
        let mut object = std::mem::MaybeUninit::uninit();
        let handle = unsafe { native_resources_system_animation(id, &ReadFailure::receiver(&mut failure), object.as_mut_ptr()) };
        unsafe { Self::adopt_returned(handle, object) }.ok_or_else(|| failure.expect("paired system animation failure callback"))
    }

    /// XmlBlock.Parser.next, including synthetic START_DOCUMENT and automatic close at EOF.
    pub fn next_event(&mut self) -> Result<XmlResourceEvent, XmlResourceError> {
        let mut event = None;
        let mut error = [0 as c_char; 512];
        match unsafe { native_resources_xml_next(self.0.as_ptr(),
            (&mut event as *mut Option<XmlResourceEvent>).cast(), receive_event,
            error.as_mut_ptr(), error.len()) } {
            1 => event.ok_or_else(|| XmlResourceError::Resource("Resources XML event callback missing".to_owned())),
            -1 => Err(XmlResourceError::Parser(diagnostic(&error))),
            _ => Err(XmlResourceError::Resource(diagnostic(&error))),
        }
    }

    /// Same XmlBlock.Parser.next, retaining its producer Throwable when nativeNext reports
    /// BAD_DOCUMENT. Unknown bridge failures remain unclassified, never a fabricated parser error.
    pub fn next_event_classified(&mut self) -> Result<XmlResourceEvent, ResourceReadError> {
        self.next_event_typed().map_err(|error| match error {
            ClassifiedXmlResourceError::Parser(original)
            | ClassifiedXmlResourceError::Resource(original) => original,
        })
    }

    /// Same next operation, also retaining the producer's original selected catch category.
    pub fn next_event_typed(&mut self) -> Result<XmlResourceEvent, ClassifiedXmlResourceError> {
        let mut event = None;
        let mut failure = None;
        let sink = unsafe { ReadFailure::receiver(&mut failure) };
        let status = unsafe { native_resources_xml_next_classified(self.0.as_ptr(),
            (&mut event as *mut Option<XmlResourceEvent>).cast(), receive_event, &sink) };
        if status == 1 {
            event.ok_or_else(|| ClassifiedXmlResourceError::Resource(ResourceReadError { not_found: false,
                message: "Resources XML event callback missing".to_owned(), original: None }))
        } else {
            let original = failure.expect("paired Resources XML parser failure callback");
            Err(if status == -1 { ClassifiedXmlResourceError::Parser(original) }
                else { ClassifiedXmlResourceError::Resource(original) })
        }
    }

    /// XmlBlock.getAttributeValue(namespace, name), preserving null versus empty namespace/value.
    pub fn attribute_value(&self, namespace: Option<&str>, name: &str) -> Result<Option<String>, String> {
        let attributes = self.attributes().map_err(|error| error.to_string())?;
        match attributes.iter().find(|attribute|
            attribute.name == name && attribute.namespace.as_deref() == namespace) {
            Some(attribute) => attribute.value_classified().map_err(|error| error.to_string()),
            None => Ok(None),
        }
    }

    /// XmlBlock.Parser attributes at the current START_TAG, retaining source index order.
    pub fn attributes(&self) -> Result<Vec<XmlResourceAttribute>, XmlResourceError> {
        let mut attributes = Vec::new();
        let mut error = [0 as c_char; 512];
        match unsafe { native_resources_xml_attributes(self.0.as_ptr(),
            (&mut attributes as *mut Vec<XmlResourceAttribute>).cast(), receive_attributes,
            error.as_mut_ptr(), error.len()) } {
            1 => Ok(attributes),
            -1 => Err(XmlResourceError::Parser(diagnostic(&error))),
            _ => Err(XmlResourceError::Resource(diagnostic(&error))),
        }
    }

    /// Current START_TAG attributes with the same classified producer-error boundary as next.
    pub fn attributes_classified(&self) -> Result<Vec<XmlResourceAttribute>, ResourceReadError> {
        let mut attributes = Vec::new();
        let mut failure = None;
        let sink = unsafe { ReadFailure::receiver(&mut failure) };
        let status = unsafe { native_resources_xml_attributes_classified(self.0.as_ptr(),
            (&mut attributes as *mut Vec<XmlResourceAttribute>).cast(), receive_attributes, &sink) };
        if status == 1 {
            Ok(attributes)
        } else {
            Err(failure.expect("paired Resources XML attribute failure callback"))
        }
    }

    /// Idempotent XmlBlock.Parser.close; later next calls return END_DOCUMENT once started.
    pub fn close(&mut self) { unsafe { native_resources_xml_close(self.0.as_ptr()) } }
}

impl Drop for XmlResourceParser {
    fn drop(&mut self) {
        if self.1.is_none() { unsafe { native_resources_xml_release(self.0.as_ptr()) } }
        // A paired object field releases its one original strong obligation after this body.
    }
}
