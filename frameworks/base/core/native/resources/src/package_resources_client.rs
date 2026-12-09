// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/content/res/Resources.java
// Copyright (C) 2006 The Android Open Source Project

//! C-only strong Resources reference, with no client-local resource or APK cache.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_application_abi::{Reference, ReferenceClass, SharedReference};
use std::ffi::{c_char, c_void, CString};
use native_resources_read_abi::ReadFailure;
pub use native_resources_read_abi::ResourceReadError;
use native_handler_runtime::CallbackFailure;

type Strings = unsafe extern "C" fn(*mut c_void, *const u8, usize);
extern "C" {
    fn native_resources_open_raw_resource_fd(handle: *const c_void, id: u32,
        output: *mut native_resources_read_abi::AssetFileDescriptorReference) -> *mut c_void;
    fn native_resources_package_xml_classified(handle: *const c_void, id: u32,
        failure: *const ReadFailure, object: *mut native_application_abi::Reference) -> *mut c_void;
    fn native_resources_string_array_classified(handle: *const c_void, id: u32,
        callback: Strings, context: *mut c_void, failure: *const ReadFailure) -> i32;
    fn native_resources_float(handle: *const c_void, id: u32, output: *mut f32,
        failure: *const ReadFailure) -> i32;
    fn native_resources_typed_float_or_nan(handle: *const c_void, id: u32, output: *mut f32,
        failure: *const ReadFailure) -> i32;
    fn native_resources_integer_classified(handle: *const c_void, id: u32, output: *mut i32,
        failure: *const ReadFailure) -> i32;
    fn native_resources_int_array(handle: *const c_void, id: u32,
        callback: unsafe extern "C" fn(*mut c_void, *const i32, usize), context: *mut c_void,
        failure: *const ReadFailure) -> i32;
    fn native_resources_numeric_float_array(handle: *const c_void, id: u32, fallback: f32,
        callback: unsafe extern "C" fn(*mut c_void, *const f32, usize), context: *mut c_void,
        failure: *const ReadFailure) -> i32;
    fn native_resources_dimension_pixel_size(handle: *const c_void, id: u32, output: *mut i32,
        failure: *const ReadFailure) -> i32;
    fn native_resources_dimension_float(handle: *const c_void, id: u32, output: *mut f32,
        failure: *const ReadFailure) -> i32;
    fn native_resources_raw_value(handle: *const c_void, id: u32, resolve_refs: bool,
        data_type: *mut u8, data: *mut u32, failure: *const ReadFailure) -> i32;
    fn native_resources_color(handle: *const c_void, id: u32, output: *mut u32,
        failure: *const ReadFailure) -> i32;
    fn native_resources_color_with_theme(handle: *const c_void, id: u32,
        theme: *const c_void, output: *mut u32, failure: *const ReadFailure) -> i32;
    fn native_resources_resource_name(handle: *const c_void, id: u32,
        receive: Strings, context: *mut c_void, failure: *const ReadFailure) -> i32;
    fn native_resources_density(handle: *const c_void, output: *mut f32,
        failure: *const ReadFailure) -> i32;
    fn native_resources_string(handle: *const c_void, id: u32, callback: Strings,
        context: *mut c_void, failure: *const ReadFailure) -> i32;
    fn native_resources_boolean(handle: *const c_void, id: u32, output: *mut bool,
        failure: *const ReadFailure) -> i32;
    fn native_resources_named_identifier(handle: *const c_void, name: *const c_char,
        kind: *const c_char, package: *const c_char, output: *mut u32,
        failure: *const ReadFailure) -> bool;
    fn native_resources_package_animation(handle: *const c_void, id: u32,
        failure: *const ReadFailure, object: *mut native_application_abi::Reference) -> *mut c_void;
    fn native_resources_package_string(handle: *const c_void, id: u32, callback: Strings,
        context: *mut c_void, failure: *const ReadFailure) -> bool;
    fn native_resources_package_string_array(handle: *const c_void, id: u32, callback: Strings,
        context: *mut c_void, failure: *const ReadFailure) -> bool;
    fn native_resources_package_fraction(handle: *const c_void, id: u32, base: i32, parent_base: i32,
        output: *mut f32, failure: *const ReadFailure) -> i32;
    fn native_resources_entry_name(handle: *const c_void, id: u32,
        receive: unsafe extern "C" fn(*mut c_void, *const u16, usize), context: *mut c_void,
        failure: *const ReadFailure) -> i32;
}
pub use native_resources_read_abi::AssetFileDescriptorReference as AssetFileDescriptor;

pub(super) fn open_raw_resource_fd(handle: *const c_void, id: u32)
    -> Result<AssetFileDescriptor, CallbackFailure> {
    let mut output = std::mem::MaybeUninit::uninit();
    let error = unsafe { native_resources_open_raw_resource_fd(handle, id, output.as_mut_ptr()) };
    if error.is_null() { Ok(unsafe { output.assume_init() }) }
    else { Err(unsafe { CallbackFailure::from_owned_handle(error) }) }
}
/// Strong lease of the original shared package Resources object.
#[derive(Clone)]
pub struct PackageResources(SharedReference);

impl std::fmt::Debug for PackageResources {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.debug_tuple("PackageResources").field(&self.0.as_ptr()).finish()
    }
}

pub(super) fn read_float(handle: *const c_void, id: u32) -> Result<f32, ResourceReadError> {
    classified_scalar(|value, failure| unsafe { native_resources_float(handle, id, value, failure) })
}

/// Reads the original unconverted TypedValue.type/data pair after reference resolution.
pub(super) fn read_raw_value(handle: *const c_void, id: u32, resolve_refs: bool)
    -> Result<(u8, u32), ResourceReadError> {
    let mut kind = 0;
    let mut data = 0;
    let mut output = None;
    match unsafe { native_resources_raw_value(handle, id, resolve_refs, &mut kind, &mut data,
        &ReadFailure::receiver(&mut output)) } {
        0 => Ok((kind, data)),
        _ => Err(output.expect("Resources supplied its raw-value failure")),
    }
}
pub(super) fn read_int_array(handle: *const c_void, id: u32) -> Result<Vec<i32>, ResourceReadError> {
    unsafe extern "C" fn receive(context: *mut c_void, data: *const i32, count: usize) {
        if count != 0 { (*context.cast::<Vec<i32>>()).extend_from_slice(std::slice::from_raw_parts(data, count)); }
    }
    let mut values = Vec::new();
    let mut output = None;
    match unsafe { native_resources_int_array(handle, id, receive,
        (&mut values as *mut Vec<i32>).cast(), &ReadFailure::receiver(&mut output)) } {
        0 => Ok(values), _ => Err(output.expect("Resources supplied its int-array failure")),
    }
}
pub(super) fn read_integer(handle: *const c_void, id: u32) -> Result<i32, ResourceReadError> {
    classified_scalar(|value, failure| unsafe { native_resources_integer_classified(handle, id, value, failure) })
}
pub(super) fn read_boolean(handle: *const c_void, id: u32) -> Result<bool, ResourceReadError> {
    let mut value = false;
    let mut error = None;
    match unsafe { native_resources_boolean(handle, id, &mut value, &ReadFailure::receiver(&mut error)) } {
        0 => Ok(value),
        _ => Err(error.expect("Resources supplied its read failure")),
    }
}

pub(super) fn named_identifier(handle: *const c_void, name: &str, kind: &str, package: &str)
    -> Result<u32, ResourceReadError> {
    let text = |value: &str| CString::new(value).map_err(|e|
        ResourceReadError { not_found: false, message: e.to_string(), original: None });
    let (name, kind, package) = (text(name)?, text(kind)?, text(package)?);
    let mut value = 0;
    let mut output = None;
    if unsafe { native_resources_named_identifier(handle, name.as_ptr(), kind.as_ptr(),
        package.as_ptr(), &mut value, &ReadFailure::receiver(&mut output)) } { Ok(value) }
    else { Err(output.expect("Resources supplied its identifier failure")) }
}

impl PackageResources {
    /// The original retained Resources reference from the allocating owner.
    pub fn as_reference(&self) -> Reference { self.0.as_reference().clone() }

    /// Same Resources and read handle through the issued SDK lease.
    pub fn sdk_view(&self) -> super::ResourcesSdkView {
        super::ResourcesSdkView::from_reference(self.as_reference()).unwrap_or_else(|_| {
            unreachable!("PackageResources carries its checked owner class")
        })
    }

    /// Adopts the Framework's original Package Resources reference after validating its class.
    #[doc(hidden)]
    pub fn from_owned_reference(reference: Reference) -> Result<Self, Reference> {
        if !reference.has_class(ReferenceClass::PACKAGE_RESOURCES) {
            return Err(reference);
        }
        // The original allocating owner supports retain/release on any thread.
        Ok(Self(unsafe { SharedReference::from_owned(reference) }))
    }

    /// Resources.obtainAttributes on this retained Resources and its current XML parser.
    pub fn obtain_attributes(&self, parser: &mut super::XmlResourceParser,
        attributes: &[u32]) -> Result<super::UnthemedTypedArray, String> {
        super::resource_unthemed_client::obtain(self.borrowed_handle(), parser, attributes)
    }
    /// Same Resources.obtainAttributes allocation/source and original Throwable,
    /// for a caller whose catch is not a generic diagnostic String boundary.
    pub fn obtain_attributes_classified(&self, parser: &mut super::XmlResourceParser,
        attributes: &[u32]) -> Result<super::UnthemedTypedArray, native_handler_runtime::CallbackFailure> {
        super::resource_unthemed_client::obtain_classified(self.borrowed_handle(), parser, attributes)
    }
    pub(super) fn borrowed_handle(&self) -> *const c_void { self.0.as_ptr() }
    /// Resources.obtainTypedArray on this exact Resources reference.
    pub fn typed_array(&self, id: u32) -> Result<super::TypedArray, ResourceReadError> {
        unsafe { super::TypedArray::obtain(self.0.as_ptr(), id) }
    }
    /// Resources.newTheme on this exact Resources reference, initially empty.
    pub fn new_theme(&self) -> Result<super::Theme, native_handler_runtime::CallbackFailure> {
        unsafe { super::resource_theme_client::Theme::new(self.0.as_ptr()) }
    }
    /// Resources.getFloat accepts TYPE_FLOAT only, unlike TypedArray.getFloat.
    pub fn float(&self, id: u32) -> Result<f32, ResourceReadError> {
        read_float(self.0.as_ptr(), id)
    }
    /// Resolved TYPE_FLOAT value, or NaN for a different type; missing resources still fail.
    pub fn typed_float_or_nan(&self, id: u32) -> Result<f32, ResourceReadError> {
        classified_scalar(|value, failure| unsafe {
            native_resources_typed_float_or_nan(self.0.as_ptr(), id, value, failure) })
    }
    /// Resources.getInteger retaining the original missing/type exception classification.
    pub fn integer_classified(&self, id: u32) -> Result<i32, ResourceReadError> {
        read_integer(self.0.as_ptr(), id)
    }
    /// One retained AssetManager call; no numeric or string coercion in the client.
    pub fn int_array(&self, id: u32) -> Result<Vec<i32>, ResourceReadError> {
        read_int_array(self.0.as_ptr(), id)
    }
    /// Numeric/default TypedArray.getFloat projection on this same ResourcesImpl.
    pub fn numeric_float_array(&self, id: u32, fallback: f32) -> Result<Vec<f32>, ResourceReadError> {
        read_numeric_float_array(self.0.as_ptr(), id, fallback)
    }
    /// Original dimension conversion on this retained ResourcesImpl, with typed NotFound.
    pub fn dimension_pixel_size(&self, id: u32) -> Result<i32, ResourceReadError> {
        read_dimension_pixel_size(self.0.as_ptr(), id)
    }
    /// Original unrounded Resources.getDimension on this retained ResourcesImpl.
    pub fn dimension_float(&self, id: u32) -> Result<f32, ResourceReadError> {
        read_dimension_float(self.0.as_ptr(), id)
    }
    /// Original unthemed color read, preserving errors that are not eligible for fallback.
    pub fn color(&self, id: u32) -> Result<u32, ResourceReadError> {
        read_color(self.0.as_ptr(), id)
    }
    /// Actual logical density; never inferred from a resource's own density qualifier.
    pub fn density(&self) -> Result<f32, ResourceReadError> {
        read_density(self.0.as_ptr())
    }
    /// Resources.getString(id, argument); no resource/formatter implementation in this client.
    pub fn string_with_argument(&self, id: u32, argument: &str) -> Result<String, String> {
        super::resource_string_format_client::string_argument(Some(self.0.as_ptr()), id, argument)
            .map_err(|error| error.to_string())
    }
    /// Resources.getXml uses this exact ResourcesImpl's cookie/path and XML block cache.
    pub fn xml(&self, id: u32) -> Result<super::XmlResourceParser, String> {
        read_xml(self.0.as_ptr(), id).map_err(|error| error.to_string())
    }
    /// Resources.getXml retaining the actual NotFound producer and unknown owner failures.
    /// PackageManager may catch the former; it must not silently erase the latter.
    pub fn xml_classified(&self, id: u32) -> Result<super::XmlResourceParser, ResourceReadError> {
        read_xml(self.0.as_ptr(), id)
    }
    /// Resources.getAnimation uses this same ResourcesImpl and XML cache with the `anim` type.
    pub fn animation(&self, id: u32) -> Result<super::XmlResourceParser, String> {
        self.animation_classified(id).map_err(|error| error.to_string())
    }
    /// Resources.getAnimation retaining its original NotFound/other Throwable and cause.
    pub fn animation_classified(&self, id: u32) -> Result<super::XmlResourceParser, ResourceReadError> {
        read_animation(self.0.as_ptr(), id)
    }
    /// Resources.getInteger through the retained owner.
    pub fn integer(&self, id: u32) -> Result<i32, String> {
        self.integer_classified(id).map_err(|error| error.to_string())
    }
    /// Resources.getBoolean accepts every original integral type.
    pub fn boolean(&self, id: u32) -> Result<bool, String> {
        self.boolean_classified(id).map_err(|error| error.to_string())
    }
    /// Reads a boolean while retaining the original catchable NotFound category.
    pub fn boolean_classified(&self, id: u32) -> Result<bool, ResourceReadError> {
        read_boolean(self.0.as_ptr(), id)
    }
    /// Resolves a symbolic name against this retained package ResourcesImpl.
    pub fn named_identifier(&self, name: &str, kind: &str, package: &str) -> Result<u32, String> {
        named_identifier(self.0.as_ptr(), name, kind, package).map_err(|error| error.to_string())
    }
    /// Resources.getFraction with both original bases.
    pub fn fraction(&self, id: u32, base: i32, parent_base: i32) -> Result<f32, String> {
        self.fraction_classified(id, base, parent_base).map_err(|error| error.to_string())
    }
    /// Original missing/wrong-type NotFoundException, distinct from resource backend failure.
    pub fn fraction_classified(&self, id: u32, base: i32, parent_base: i32) -> Result<f32, ResourceReadError> {
        read_fraction(self.0.as_ptr(), id, base, parent_base)
    }
    fn strings(&self, id: u32, array: bool) -> Result<Vec<Option<String>>, ResourceReadError> {
        unsafe extern "C" fn receive(context: *mut c_void, bytes: *const u8, len: usize) {
            let values = &mut *context.cast::<Vec<Option<String>>>();
            values.push(if bytes.is_null() { None } else {
                Some(std::str::from_utf8(std::slice::from_raw_parts(bytes, len))
                    .expect("Resources owner UTF-8").to_owned())
            });
        }
        let mut values = Vec::<Option<String>>::new();
        let mut output = None;
        let call = if array { native_resources_package_string_array } else { native_resources_package_string };
        if unsafe { call(self.0.as_ptr(), id, receive, (&mut values as *mut Vec<Option<String>>).cast(),
            &ReadFailure::receiver(&mut output)) } { Ok(values) }
        else { Err(output.expect("Resources supplied its string-array failure")) }
    }
    /// Resources.getString preserves the complete returned UTF-8 contents.
    pub fn string(&self, id: u32) -> Result<String, String> {
        self.string_classified(id).map_err(|error| error.to_string())
    }
    /// Resources.getString with its original catchable NotFound category.
    pub fn string_classified(&self, id: u32) -> Result<String, ResourceReadError> {
        read_string(self.0.as_ptr(), id)
    }
    /// Resources.getStringArray preserves order and null elements.
    pub fn string_array(&self, id: u32) -> Result<Vec<Option<String>>, String> {
        self.strings(id, true).map_err(|error| error.to_string())
    }
    /// Same ordered nullable entries, preserving the original catchable resource exception.
    pub fn string_array_classified(&self, id: u32) -> Result<Vec<Option<String>>, ResourceReadError> {
        read_string_array(self.0.as_ptr(), id)
    }
}

// The live Resources object keeps this API handle borrowed through the original
// synchronous getXml call. Successful output transfers one same-parser reference.
pub(super) fn read_xml(handle: *const c_void, id: u32)
    -> Result<super::XmlResourceParser, ResourceReadError> {
    let mut failure = None;
    let sink = unsafe { ReadFailure::receiver(&mut failure) };
    let mut object = std::mem::MaybeUninit::uninit();
    let handle = unsafe { native_resources_package_xml_classified(handle, id,
        &sink, object.as_mut_ptr()) };
    unsafe { super::XmlResourceParser::adopt_returned(handle, object) }
        .ok_or_else(|| failure.expect("paired Resources XML failure callback"))
}

pub(super) fn read_animation(handle: *const c_void, id: u32)
    -> Result<super::XmlResourceParser, ResourceReadError> {
        let mut failure = None;
        let mut object = std::mem::MaybeUninit::uninit();
        let handle = unsafe { native_resources_package_animation(handle, id,
            &ReadFailure::receiver(&mut failure), object.as_mut_ptr()) };
        unsafe { super::XmlResourceParser::adopt_returned(handle, object) }
            .ok_or_else(|| failure.expect("paired package animation failure callback"))
}

pub(super) fn read_string_array(handle: *const c_void, id: u32)
    -> Result<Vec<Option<String>>, ResourceReadError> {
    unsafe extern "C" fn receive(context: *mut c_void, bytes: *const u8, length: usize) {
        (*context.cast::<Vec<Option<String>>>()).push(if bytes.is_null() { None } else {
            Some(std::str::from_utf8(std::slice::from_raw_parts(bytes, length))
                .expect("Resources owner UTF-8").to_owned())
        });
    }
    let mut values = Vec::<Option<String>>::new();
    let mut error = None;
    let status = unsafe { native_resources_string_array_classified(handle, id, receive,
        (&mut values as *mut Vec<Option<String>>).cast(), &ReadFailure::receiver(&mut error)) };
    if status == 0 { Ok(values) } else { Err(error.expect("Resources supplied its read failure")) }
}

pub(super) fn read_numeric_float_array(handle: *const c_void, id: u32, fallback: f32)
    -> Result<Vec<f32>, ResourceReadError> {
    unsafe extern "C" fn receive(context: *mut c_void, values: *const f32, length: usize) {
        *context.cast::<Vec<f32>>() = std::slice::from_raw_parts(values, length).to_vec();
    }
    let mut values = Vec::<f32>::new();
    let mut output = None;
    match unsafe { native_resources_numeric_float_array(handle, id, fallback, receive,
        (&mut values as *mut Vec<f32>).cast(), &ReadFailure::receiver(&mut output)) } {
        0 => Ok(values),
        _ => Err(output.expect("Resources supplied its numeric-array failure")),
    }
}

fn classified_scalar<T: Default>(operation: impl FnOnce(*mut T, *const ReadFailure) -> i32)
    -> Result<T, ResourceReadError> {
    let mut value = T::default();
    let mut error = None;
    let code = operation(&mut value, &unsafe { ReadFailure::receiver(&mut error) });
    if code == 0 { Ok(value) }
    else { Err(error.expect("Resources supplied its original scalar read failure")) }
}

pub(super) fn read_dimension_pixel_size(handle: *const c_void, id: u32) -> Result<i32, ResourceReadError> {
    classified_scalar(|value, failure| unsafe { native_resources_dimension_pixel_size(handle, id, value, failure) })
}
pub(super) fn read_dimension_pixel_offset(handle:*const c_void,id:u32)->Result<i32,ResourceReadError>{
    extern "C"{fn native_resources_dimension_pixel_offset(handle:*const c_void,id:u32,output:*mut i32,failure:*const ReadFailure)->i32;}
    classified_scalar(|value,failure|unsafe{native_resources_dimension_pixel_offset(handle,id,value,failure)})
}
pub(super) fn read_dimension_float(handle: *const c_void, id: u32) -> Result<f32, ResourceReadError> {
    classified_scalar(|value, failure| unsafe { native_resources_dimension_float(handle, id, value, failure) })
}
pub(super) fn read_color(handle: *const c_void, id: u32) -> Result<u32, ResourceReadError> {
    classified_scalar(|value, failure| unsafe { native_resources_color(handle, id, value, failure) })
}
pub(super) fn read_color_with_theme(handle: *const c_void, id: u32,
    theme: Option<&super::Theme>) -> Result<u32, ResourceReadError> {
    let mut value = 0;
    let mut error = None;
    if unsafe { native_resources_color_with_theme(handle, id,
        theme.map_or(std::ptr::null(), super::Theme::borrowed_handle), &mut value,
        &ReadFailure::receiver(&mut error)) } == 0 { Ok(value) }
    else { Err(error.expect("Resources supplied its original getColor failure")) }
}
pub(super) fn read_resource_name(handle: *const c_void, id: u32)
    -> Result<String, ResourceReadError> {
    // API: M:android.content.res.Resources#getResourceName(int)
    unsafe extern "C" fn receive_resource_name(context: *mut c_void, bytes: *const u8, len: usize) {
        *context.cast::<String>() = std::str::from_utf8_unchecked(
            std::slice::from_raw_parts(bytes, len)).to_owned();
    }
    let mut name = String::new();
    let mut error = None;
    if unsafe { native_resources_resource_name(handle, id, receive_resource_name,
        (&mut name as *mut String).cast(), &ReadFailure::receiver(&mut error)) } == 0 {
        Ok(name)
    } else { Err(error.expect("Resources supplied its original getResourceName failure")) }
}
pub(super) fn read_density(handle: *const c_void) -> Result<f32, ResourceReadError> {
    classified_scalar(|value, failure| unsafe { native_resources_density(handle, value, failure) })
}

pub(super) fn read_fraction(handle: *const c_void, id: u32, base: i32, parent_base: i32)
    -> Result<f32, ResourceReadError> {
    classified_scalar(|value, failure| unsafe {
        native_resources_package_fraction(handle, id, base, parent_base, value, failure)
    })
}
pub(super) fn read_entry_name(handle: *const c_void, id: u32)
    -> Result<Vec<u16>, ResourceReadError> {
    // API: M:android.content.res.Resources#getResourceEntryName(int)
    unsafe extern "C" fn receive(context: *mut c_void, units: *const u16, length: usize) {
        if length != 0 {
            (*context.cast::<Vec<u16>>()).extend_from_slice(std::slice::from_raw_parts(units, length));
        }
    }
    let mut value = Vec::new();
    let mut error = None;
    if unsafe { native_resources_entry_name(handle, id, receive,
        (&mut value as *mut Vec<u16>).cast(), &ReadFailure::receiver(&mut error)) } == 0 {
        Ok(value)
    } else { Err(error.expect("Resources supplied its original getResourceEntryName failure")) }
}

pub(super) fn read_text(handle: *const c_void, id: u32) -> Result<Vec<u16>, ResourceReadError> {
    unsafe extern "C" fn receive(context: *mut c_void, bytes: *const u8, len: usize) {
        // The shared owner currently emits its selected unstyled, valid UTF-8 pool value.
        // UTF-16 preserves that value; styled spans/unpaired source units remain unported.
        *context.cast::<Vec<u16>>() = std::str::from_utf8_unchecked(
            std::slice::from_raw_parts(bytes, len)).to_utf16_vec();
    }
    let mut value = Vec::new();
    let mut error = None;
    // This existing owner read is ResourceAssets::string -> getResourceText/coerceToString,
    // not formatted getString. It emits empty-but-present values too and has typed failure.
    match unsafe { native_resources_string(handle, id, receive, (&mut value as *mut Vec<u16>).cast(),
        &ReadFailure::receiver(&mut error)) } {
        0 => Ok(value), _ => Err(error.expect("Resources supplied its read failure")),
    }
}

pub(super) fn read_string(handle: *const c_void, id: u32) -> Result<String, ResourceReadError> {
    unsafe extern "C" fn receive(context: *mut c_void, bytes: *const u8, len: usize) {
        *context.cast::<String>() = std::str::from_utf8_unchecked(
            std::slice::from_raw_parts(bytes, len)).to_owned();
    }
    let mut value = String::new();
    let mut error = None;
    match unsafe { native_resources_string(handle, id, receive, (&mut value as *mut String).cast(),
        &ReadFailure::receiver(&mut error)) } {
        0 => Ok(value), _ => Err(error.expect("Resources supplied its read failure")),
    }
}
