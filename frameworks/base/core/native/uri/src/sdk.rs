// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/net/Uri.java
// Copyright (C) 2007 The Android Open Source Project

//! Original public Uri/Builder/Matcher APIs executed by their Framework owner.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::{Uri, UriBuilder, UriMatcher};
use native_uri_abi::{BuilderReference, MatcherReference, Reference, Text, TextList, TextValue, UriReference};
use std::{ffi::c_void, sync::Arc};

// API: M:android.net.Uri#parse(String), M:android.net.Uri.Builder#build(), M:android.net.Uri#withAppendedPath(android.net.Uri,String)
unsafe extern "C" fn retain_uri(data: *const c_void) { Arc::<Uri>::increment_strong_count(data.cast()); }
// API: M:android.net.Uri#parse(String), M:android.net.Uri.Builder#build(), M:android.net.Uri#withAppendedPath(android.net.Uri,String)
unsafe extern "C" fn release_uri(data: *const c_void) { Arc::<Uri>::decrement_strong_count(data.cast()); }
/// Issues a reference to this same original Uri, without reconstructing its implementation.
pub fn sdk_reference(value: Arc<Uri>) -> UriReference {
    let parcelable = parcelable_reference(value);
    let data = parcelable.object;
    let object = unsafe { native_application_abi::Reference::from_class_parts(
        data, retain_uri, release_uri, native_application_abi::ReferenceClass::URI,
    ) };
    UriReference { object, text, segments,
        parcelable }
}
/// Transfers the same Uri through its original declaring Parcelable operations.
pub fn parcelable_reference(value: Arc<Uri>) -> native_bundle_object_abi::ParcelableReference {
    native_bundle_object_abi::ParcelableReference {
        object: Arc::into_raw(value).cast(),
        operations: &PARCELABLE,
    }
}
/// Retains the actual Uri only after authenticating this Framework issuer's operations.
/// # Safety
/// The reference is borrowed and its original object remains live through return.
pub unsafe fn retain_parcelable(value: &native_bundle_object_abi::ParcelableReference) -> Option<Arc<Uri>> {
    if value.object.is_null() || !std::ptr::eq(value.operations, &PARCELABLE) {
        return None;
    }
    let object = value.object.cast::<Uri>();
    Arc::increment_strong_count(object);
    Some(Arc::from_raw(object))
}
// API: M:android.os.Bundle#putParcelable(String,android.os.Parcelable)
unsafe extern "C" fn clone_parcelable(data: *const c_void) -> *const c_void { retain_uri(data); data }
// API: M:android.os.Bundle#putParcelable(String,android.os.Parcelable)
unsafe extern "C" fn parcelable_class(data: *const c_void) -> native_bundle_object_abi::Text {
    let name: &[u8] = match (*data.cast::<Uri>()).parcel_kind() {
        1 => b"android.net.Uri$StringUri", 2 => b"android.net.Uri$OpaqueUri",
        3 => b"android.net.Uri$HierarchicalUri",
        _ => unreachable!("original reached Uri implementation"),
    };
    native_bundle_object_abi::Text { data: name.as_ptr(), length: name.len() }
}
// API: M:android.os.Parcelable#describeContents()
unsafe extern "C" fn describe_parcelable(_: *const c_void) -> i32 { 0 }
// API: M:android.os.Parcelable#writeToParcel(android.os.Parcel,int)
unsafe extern "C" fn write_parcelable(data: *const c_void, raw: *mut c_void, _: i32)
    -> native_bundle_object_abi::ParcelResult {
    let mut parcel = binder::binder_impl::BorrowedParcel::from_raw(raw.cast())
        .expect("original borrowed Uri Parcel");
    match (*data.cast::<Uri>()).write_to_parcel(&mut parcel) {
        Ok(()) => native_bundle_object_abi::ParcelResult::success(),
        Err(status) => native_bundle_object_abi::ParcelResult { status: 0,
            failure: native_binder_death::failure::status_to_callback_failure(status).into_owned_handle() },
    }
}
static PARCELABLE: native_bundle_object_abi::ParcelableOps = native_bundle_object_abi::ParcelableOps {
    clone_reference: clone_parcelable, release: release_uri, class_name: parcelable_class,
    write: write_parcelable, describe_contents: describe_parcelable,
};
/// Adopts an unchanged Framework-issued capability as a same-object Rust lease.
/// # Safety
/// The reference is borrowed live and unchanged from this owner, not forged or from another owner.
pub unsafe fn retain_reference(reference: &UriReference) -> Arc<Uri> {
    let data = reference.object.as_ptr().cast::<Uri>();
    Arc::increment_strong_count(data); Arc::from_raw(data)
}
/// Original Uri.hashCode delegates to its actual toString String.
/// # Safety
/// receiver is this owner's unchanged live canonical Uri reference.
// API: M:java.lang.Object#hashCode()
#[no_mangle]
pub unsafe extern "C" fn native_uri_sdk_hash_code(receiver:*const UriReference)->i32{
    native_string_factory_sdk::hash_code(&(*(*receiver).object.as_ptr().cast::<Uri>()).spelling())
}
/// Original Uri.equals: the class test precedes both actual toString calls.
/// # Safety
/// receiver is this owner's same live Uri; other is a nullable borrowed Object
/// reference, whose producer operations remain live for this synchronous call.
// API: M:java.lang.Object#equals(Object)
#[no_mangle]
pub unsafe extern "C" fn native_uri_sdk_equals_object(receiver:*const c_void,
    other:*const native_application_abi::Reference)->bool{
    let Some(other)=other.as_ref()else{return false;};
    if !other.has_class(native_application_abi::ReferenceClass::URI) { return false; }
    (*receiver.cast::<Uri>()).equals(&*other.as_ptr().cast::<Uri>())
}
// API: M:android.net.Uri#toString(), M:android.net.Uri#getAuthority(), M:android.net.Uri#getLastPathSegment(), M:android.net.Uri#getQueryParameter(String), M:android.net.Uri#toSafeString()
unsafe extern "C" fn retain_text(data: *const c_void) { if !data.is_null() { Arc::<Vec<u16>>::increment_strong_count(data.cast()); } }
// API: M:android.net.Uri#toString(), M:android.net.Uri#getAuthority(), M:android.net.Uri#getLastPathSegment(), M:android.net.Uri#getQueryParameter(String), M:android.net.Uri#toSafeString()
unsafe extern "C" fn release_text(data: *const c_void) { if !data.is_null() { Arc::<Vec<u16>>::decrement_strong_count(data.cast()); } }
fn text_value(value: Option<Vec<u16>>) -> TextValue {
    let (data, text) = value.map_or((std::ptr::null(), Text::new(None)), |value| {
        let value = Arc::new(value); let text = Text::new(Some(&value)); (Arc::into_raw(value).cast(), text)
    });
    TextValue { object: Reference { data, retain: retain_text, release: release_text }, text }
}
// API: M:android.net.Uri#toString(), M:android.net.Uri#getAuthority(), M:android.net.Uri#getLastPathSegment(), M:android.net.Uri#getQueryParameter(String), M:android.net.Uri#toSafeString()
unsafe extern "C" fn text(data: *const c_void, operation: u32, key: Text, output: *mut TextValue) -> *mut c_void {
    let uri = &*data.cast::<Uri>();
    let result = match operation { 0 => Ok(Some(uri.spelling())), 1 => uri.authority(),
        2 => uri.last_path_segment(), 3 => uri.query_parameter(key.borrowed()),
        4 => uri.to_safe_string().map(Some),
        _ => unreachable!("original owner-issued Uri String operation") };
    match result { Ok(value) => { output.write(text_value(value)); std::ptr::null_mut() },
        Err(failure) => failure.into_owned_handle() }
}
struct Segments { _values: Vec<Vec<u16>>, spans: Vec<Text> }
fn text_list(values: Vec<Vec<u16>>) -> TextList {
    let spans = values.iter().map(|value| Text::new(Some(value))).collect();
    let result = Arc::new(Segments { _values: values, spans });
    TextList { items: result.spans.as_ptr(), length: result.spans.len(),
        object: Reference { data: Arc::into_raw(result).cast(),
            retain: retain_segments, release: release_segments } }
}
// Immutable spans point into _values' retained unit allocations; neither vector
// nor a segment can change after this result is issued.
unsafe impl Send for Segments {}
unsafe impl Sync for Segments {}
// API: M:android.net.Uri#getPathSegments(), M:android.net.Uri#getQueryParameterNames()
unsafe extern "C" fn retain_segments(data: *const c_void) { Arc::<Segments>::increment_strong_count(data.cast()); }
// API: M:android.net.Uri#getPathSegments(), M:android.net.Uri#getQueryParameterNames()
unsafe extern "C" fn release_segments(data: *const c_void) { Arc::<Segments>::decrement_strong_count(data.cast()); }
// API: M:android.net.Uri#getPathSegments()
unsafe extern "C" fn segments(data: *const c_void, output: *mut TextList) -> *mut c_void {
    match (*data.cast::<Uri>()).path_segments() {
        Ok(values) => {
            output.write(text_list(values)); std::ptr::null_mut()
        }
        Err(failure) => failure.into_owned_handle(),
    }
}
/// Original LinkedHashSet query names in first-occurrence order, including the
/// original opaque-URI exception, decoded names and duplicate suppression.
/// # Safety
/// base is an unchanged owner-issued Uri; output is writable for one owned TextList.
// API: M:android.net.Uri#getQueryParameterNames()
#[no_mangle]
pub unsafe extern "C" fn native_uri_sdk_query_parameter_names(base: *const UriReference,
    output: *mut TextList) -> *mut c_void {
    match (*(*base).object.as_ptr().cast::<Uri>()).query_parameter_names() {
        Ok(values) => { output.write(text_list(values)); std::ptr::null_mut() },
        Err(failure) => failure.into_owned_handle(),
    }
}
// API: M:android.net.Uri#parse(String)
/// Invokes original StringUri constructor, preserving its null failure.
/// # Safety
/// Present input units are live for this call; output is writable for one owned capability.
#[no_mangle]
pub unsafe extern "C" fn native_uri_sdk_parse(value: Text, output: *mut UriReference) -> *mut c_void {
    let Some(value) = value.borrowed() else {
        return native_throwable_sdk::null_pointer_message(Some(&"uriString".to_utf16_vec()))
            .into_owned_handle();
    };
    output.write(sdk_reference(Arc::new(Uri::parse(value)))); std::ptr::null_mut()
}
// API: M:android.net.Uri#withAppendedPath(android.net.Uri,String)
/// Original same-base buildUpon -> appendEncodedPath -> build.
/// # Safety
/// base is an unchanged borrowed capability issued by this owner; segment is synchronously readable.
#[no_mangle]
pub unsafe extern "C" fn native_uri_sdk_with_appended_path(base: *const UriReference, segment: Text) -> UriReference {
    sdk_reference(Arc::new(retain_reference(&*base).with_appended_path(segment.borrowed())))
}
// API: C:android.net.Uri.Builder#<init>()
unsafe extern "C" fn release_builder(data: *mut c_void) { drop(Box::from_raw(data.cast::<UriBuilder>())); }
// API: M:android.net.Uri.Builder#scheme(String), M:android.net.Uri.Builder#authority(String), M:android.net.Uri.Builder#path(String)
unsafe extern "C" fn set_builder(data: *mut c_void, field: u32, value: Text) {
    let builder = &mut *data.cast::<UriBuilder>();
    match field { 0 => builder.scheme(value.borrowed()), 1 => builder.authority(value.borrowed()),
        2 => builder.path(value.borrowed()), _ => unreachable!("original owner-issued Builder setter") }
}
// API: M:android.net.Uri.Builder#appendPath(String)
unsafe extern "C" fn append_path(data: *mut c_void, value: Text) { (*data.cast::<UriBuilder>()).append_path(value.borrowed()); }
// API: M:android.net.Uri.Builder#appendQueryParameter(String,String)
unsafe extern "C" fn append_query(data: *mut c_void, key: Text, value: Text) {
    (*data.cast::<UriBuilder>()).append_query_parameter(key.borrowed(), value.borrowed());
}
// API: M:android.net.Uri.Builder#build()
unsafe extern "C" fn build(data: *const c_void) -> UriReference { sdk_reference(Arc::new((*data.cast::<UriBuilder>()).build())) }
// API: C:android.net.Uri.Builder#<init>()
/// Allocates the original empty builder, returning its unique mutable lease.
#[no_mangle]
pub extern "C" fn native_uri_sdk_builder_new() -> BuilderReference {
    BuilderReference { data: Box::into_raw(Box::new(UriBuilder::new())).cast(), release: release_builder,
        set: set_builder, append_path, append_query, build }
}
// API: C:android.content.UriMatcher#<init>(int)
unsafe extern "C" fn release_matcher(data: *mut c_void) { drop(Box::from_raw(data.cast::<UriMatcher>())); }
// API: M:android.content.UriMatcher#addURI(String,String,int)
unsafe extern "C" fn add(data: *mut c_void, authority: Text, path: Text, code: i32) -> *mut c_void {
    match (*data.cast::<UriMatcher>()).add_uri(authority.borrowed(), path.borrowed(), code) {
        Ok(()) => std::ptr::null_mut(), Err(failure) => failure.into_owned_handle(),
    }
}
// API: M:android.content.UriMatcher#match(android.net.Uri)
unsafe extern "C" fn matches(data: *const c_void, uri: *const UriReference, output: *mut i32) -> *mut c_void {
    let uri = retain_reference(&*uri);
    match (*data.cast::<UriMatcher>()).matches(&uri) {
        Ok(code) => { output.write(code); std::ptr::null_mut() }, Err(failure) => failure.into_owned_handle(),
    }
}
// API: C:android.content.UriMatcher#<init>(int)
/// Allocates the original root matcher with its supplied code unchanged.
#[no_mangle]
pub extern "C" fn native_uri_matcher_sdk_new(code: i32) -> MatcherReference {
    MatcherReference { data: Box::into_raw(Box::new(UriMatcher::new(code))).cast(), release: release_matcher, add, matches }
}
