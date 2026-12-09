// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/net/Uri.java
// Copyright (C) 2007 The Android Open Source Project

//! Stateless public Uri/Builder/UriMatcher SDK. All URI kind, parts, builder
//! fields and matching tree state remain in the original Framework owner.
pub use native_uri_abi::{UriReference, Text};
use native_uri_abi::{BuilderReference, MatcherReference, TextList, TextValue};
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void, mem::MaybeUninit};

/// Same immutable original Uri allocation, issued by Framework.
#[derive(Clone)]
pub struct Uri { reference: UriReference }
impl Uri {
    /// Original Uri.parse, including null's original constructor failure.
    pub fn parse(value: Option<&[u16]>) -> Result<Self, CallbackFailure> {
        let mut output = MaybeUninit::uninit();
        complete(unsafe { native_uri_sdk_parse(Text::new(value), output.as_mut_ptr()) })?;
        Ok(Self { reference: unsafe { output.assume_init() } })
    }
    /// Retains an owner-issued immutable capability without reparsing its spelling.
    pub fn from_reference(reference: &UriReference) -> Self { Self { reference: reference.clone() } }
    /// Borrows this same original object for Resolver/Provider public API arguments.
    pub fn as_reference(&self) -> &UriReference { &self.reference }
    /// Original Object.hashCode override on this SAME immutable Uri.
    pub fn hash_code(&self)->i32{unsafe{native_uri_sdk_hash_code(&self.reference)}}
    /// Nullable Object equality, delegated to the same Uri owner. This narrow
    /// ordinary SDK callback adapter does not read a private owner layout.
    /// # Safety
    /// receiver is this Uri's original object.data; other is a live borrowed
    /// original Object and output is exclusive writable bool storage.
    // API: M:java.lang.Object#equals(Object)
    pub unsafe extern "C" fn equals_object(receiver:*const c_void,
        other:*const native_application_abi::Reference,output:*mut bool)->*mut c_void{
        output.write(native_uri_sdk_equals_object(receiver,other));std::ptr::null_mut()
    }
    /// Parcelable projection of this same Uri, not a serialized/reparsed APP value.
    pub fn as_parcelable(&self) -> native_bundle_object_client::Parcelable {
        let reference = self.reference.parcelable;
        let object = unsafe { ((*reference.operations).clone_reference)(reference.object) };
        unsafe { native_bundle_object_client::Parcelable::from_owned(
            native_bundle_object_abi::ParcelableReference { object, operations: reference.operations }) }
    }
    fn text(&self, operation: u32, key: Option<&[u16]>) -> Result<Option<Vec<u16>>, CallbackFailure> {
        let mut output = MaybeUninit::uninit();
        complete(unsafe { (self.reference.text)(self.reference.object.as_ptr(),
            operation, Text::new(key), output.as_mut_ptr()) })?;
        let value: TextValue = unsafe { output.assume_init() };
        Ok(unsafe { value.text.borrowed() }.map(<[u16]>::to_vec))
    }
    /// Original Uri.toString, not normalized or rebuilt by the APP.
    pub fn spelling(&self) -> Result<Vec<u16>, CallbackFailure> {
        Ok(self.text(0, None)?.expect("original Uri.toString is nonnull"))
    }
    /// Original system API's conservative diagnostic String from the same Uri owner.
    pub fn to_safe_string(&self) -> Result<Vec<u16>, CallbackFailure> {
        Ok(self.text(4, None)?.expect("original Uri.toSafeString is nonnull"))
    }
    /// Original decoded authority, preserving null versus empty.
    pub fn authority(&self) -> Result<Option<Vec<u16>>, CallbackFailure> { self.text(1, None) }
    /// Original decoded last path segment, null for an empty path.
    pub fn last_path_segment(&self) -> Result<Option<Vec<u16>>, CallbackFailure> { self.text(2, None) }
    /// Original immutable path segments, decoded individually after slash splitting.
    pub fn path_segments(&self) -> Result<Vec<Vec<u16>>, CallbackFailure> {
        let mut output = MaybeUninit::uninit();
        complete(unsafe { (self.reference.segments)(self.reference.object.as_ptr(), output.as_mut_ptr()) })?;
        let list: TextList = unsafe { output.assume_init() };
        let items = if list.length == 0 { &[] } else {
            unsafe { std::slice::from_raw_parts(list.items, list.length) }
        };
        Ok(items.iter().map(|item| unsafe { item.borrowed() }
            .expect("original nonnull path segment").to_vec()).collect())
    }
    /// Original decoded query names in first-occurrence LinkedHashSet order.
    pub fn query_parameter_names(&self) -> Result<Vec<Vec<u16>>, CallbackFailure> {
        let mut output = MaybeUninit::uninit();
        complete(unsafe { native_uri_sdk_query_parameter_names(&self.reference, output.as_mut_ptr()) })?;
        let list: TextList = unsafe { output.assume_init() };
        let items = if list.length == 0 { &[] } else {
            unsafe { std::slice::from_raw_parts(list.items, list.length) }
        };
        Ok(items.iter().map(|item| unsafe { item.borrowed() }
            .expect("original nonnull query name").to_vec()).collect())
    }
    /// Original hierarchy-before-null-key query operation.
    pub fn query_parameter(&self, key: Option<&[u16]>) -> Result<Option<Vec<u16>>, CallbackFailure> {
        self.text(3, key)
    }
    /// Original getQueryParameter followed by String.toLowerCase(Locale.ROOT).
    pub fn boolean_query_parameter(&self, key: Option<&[u16]>, default: bool)
        -> Result<bool, CallbackFailure> {
        let Some(value) = self.query_parameter(key)? else { return Ok(default); };
        let root = native_locale_client::LocaleValue::root();
        let lower = native_string_case_client::lowercase_locale(&value, Some(&root))?;
        let value = lower.as_deref().unwrap_or(&value);
        Ok(value != [102, 97, 108, 115, 101] && value != [48])
    }
    /// Original appendEncodedPath through buildUpon, retaining HierarchicalUri kind.
    pub fn with_appended_path(&self, segment: Option<&[u16]>) -> Self {
        Self { reference: unsafe { native_uri_sdk_with_appended_path(&self.reference, Text::new(segment)) } }
    }
}
/// Unique mutable original Builder; it is not a collection of APP-owned parts.
pub struct UriBuilder { reference: BuilderReference }
impl UriBuilder {
    /// Invokes the original empty Builder constructor once.
    pub fn new() -> Self { Self { reference: unsafe { native_uri_sdk_builder_new() } } }
    /// Original nullable scheme assignment; returns this same builder.
    pub fn scheme(&mut self, value: Option<&[u16]>) -> &mut Self {
        unsafe { (self.reference.set)(self.reference.data, 0, Text::new(value)) }; self
    }
    /// Original decoded authority assignment; returns this same builder.
    pub fn authority(&mut self, value: Option<&[u16]>) -> &mut Self {
        unsafe { (self.reference.set)(self.reference.data, 1, Text::new(value)) }; self
    }
    /// Original decoded whole-path assignment, not appendPath or APP encoding.
    pub fn path(&mut self, value: Option<&[u16]>) -> &mut Self {
        unsafe { (self.reference.set)(self.reference.data, 2, Text::new(value)) }; self
    }
    /// Original nullable decoded segment append; returns this same builder.
    pub fn append_path(&mut self, value: Option<&[u16]>) -> &mut Self {
        unsafe { (self.reference.append_path)(self.reference.data, Text::new(value)) }; self
    }
    /// Original nullable key/value append; duplicate order is retained.
    pub fn append_query_parameter(&mut self, key: Option<&[u16]>, value: Option<&[u16]>) -> &mut Self {
        unsafe { (self.reference.append_query)(self.reference.data, Text::new(key), Text::new(value)) }; self
    }
    /// Builds the original HierarchicalUri without mutating the builder's fields.
    pub fn build(&self) -> Uri { Uri { reference: unsafe { (self.reference.build)(self.reference.data) } } }
}
impl Default for UriBuilder { fn default() -> Self { Self::new() } }
/// Unique original UriMatcher; immutable matching may use the published APP static instance.
pub struct UriMatcher { reference: MatcherReference }
impl UriMatcher {
    /// Original constructor's supplied root code, including NO_MATCH=-1.
    pub fn new(code: i32) -> Self { Self { reference: unsafe { native_uri_matcher_sdk_new(code) } } }
    /// Original ordered tree mutation and invalid-code/nullable authority failures.
    pub fn add_uri(&mut self, authority: Option<&[u16]>, path: Option<&[u16]>, code: i32)
        -> Result<(), CallbackFailure> {
        complete(unsafe { (self.reference.add)(self.reference.data, Text::new(authority), Text::new(path), code) })
    }
    /// Original first-child wildcard matching, never APP-local URL matching.
    pub fn matches(&self, uri: &Uri) -> Result<i32, CallbackFailure> {
        let mut output = 0;
        complete(unsafe { (self.reference.matches)(self.reference.data, &uri.reference, &mut output) })?;
        Ok(output)
    }
}
fn complete(failure: *mut c_void) -> Result<(), CallbackFailure> {
    if failure.is_null() { Ok(()) } else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
}
extern "C" {
    fn native_uri_sdk_hash_code(receiver:*const UriReference)->i32;
    fn native_uri_sdk_equals_object(receiver:*const c_void,other:*const native_application_abi::Reference)->bool;
    fn native_uri_sdk_query_parameter_names(base: *const UriReference, output: *mut TextList) -> *mut c_void;
    fn native_uri_sdk_parse(value: Text, output: *mut UriReference) -> *mut c_void;
    fn native_uri_sdk_builder_new() -> BuilderReference;
    fn native_uri_sdk_with_appended_path(base: *const UriReference, segment: Text) -> UriReference;
    fn native_uri_matcher_sdk_new(code: i32) -> MatcherReference;
}
