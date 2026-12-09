// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Pure SDK calls into the original shared core-libart JSON owner.

#[cfg(not(native_framework_libcore))]
extern crate self as native_json_sdk;
#[cfg(not(native_framework_libcore))]
extern crate native_json_sdk_abi;

use native_handler_runtime::CallbackFailure;
use crate::native_json_sdk_abi as abi;
use std::{marker::PhantomData, rc::Rc};
extern "C" {
    fn native_json_array_sdk_new_empty() -> abi::ValueResult;
    fn native_json_array_sdk_new_text(input: *const u16, length: usize) -> abi::ValueResult;
    fn native_json_object_sdk_new_empty() -> abi::ValueResult;
    fn native_json_object_sdk_new_text(input: *const u16, length: usize) -> abi::ValueResult;
    fn native_json_object_sdk_put_boolean(data: *mut std::ffi::c_void,
        key: *const u16, length: usize, value: bool) -> abi::Failure;
    fn native_json_object_sdk_put_string(data: *mut std::ffi::c_void,
        key: *const u16, length: usize, value: *const u16, value_length: usize) -> abi::Failure;
}
/// Original failure and exact producer-declared JSONException catch membership.
pub struct Error {
    /// The same owned Throwable/Native capture received from the producer.
    pub original: CallbackFailure,
    /// Whether the original JSONException catch applies.
    pub is_json: bool,
}
fn result(failure: abi::Failure) -> Result<(), Error> {
    if failure.original.is_null() { Ok(()) } else {
        Err(Error { original: unsafe { CallbackFailure::from_owned_handle(failure.original) },
            is_json: failure.is_json })
    }
}
fn key(value: Option<&[u16]>) -> (*const u16, usize) {
    value.map_or((std::ptr::null(), 0), |value| (value.as_ptr(), value.len()))
}
/// Original resident JSON value returned by untyped JSONArray.get.
/// Like the original mutable org.json values, this is not made thread-safe by the SDK.
pub struct Value { reference: abi::ValueReference, _thread: PhantomData<Rc<()>> }
impl Value {
    fn adopt(value: abi::ValueResult) -> Result<Self, Error> {
        result(value.failure)?;
        Ok(Self { reference: value.value, _thread: PhantomData })
    }
    fn operations(&self) -> &abi::ValueOperations { unsafe { &*self.reference.operations } }
    /// Actual selected producer kind, kept at the original untyped-get/cast boundary.
    pub fn kind(&self) -> u32 { self.reference.kind }
    /// Original concrete class identity for the selected JSON value producers.
    pub fn class_name(&self) -> &'static str {
        match self.kind() { 0 => "null", 1 => "org.json.JSONObject$1", 2 => "java.lang.Boolean",
            3 => "java.lang.Integer", 4 => "java.lang.Long", 5 => "java.lang.Double",
            6 => "java.lang.String", 7 => "org.json.JSONArray", 8 => "org.json.JSONObject",
            _ => unreachable!("original JSON producer kind") }
    }
    /// Checks the explicit JSONObject cast without changing JSONArray.get's own failures.
    pub fn as_object(&self) -> Option<Object> {
        if self.kind() == 8 { Some(Object(self.clone())) } else { None }
    }
}
impl Clone for Value {
    fn clone(&self) -> Self {
        unsafe { (self.operations().retain)(self.reference.data); }
        Self { reference: self.reference, _thread: PhantomData }
    }
}
impl Drop for Value { fn drop(&mut self) { unsafe { (self.operations().release)(self.reference.data); } } }
struct TextLease(abi::TextResult);
impl Drop for TextLease { fn drop(&mut self) { unsafe { (self.0.release)(self.0.owner); } } }
fn text(value: abi::TextResult) -> Result<Option<Vec<u16>>, Error> {
    // The failure and String backing each have their own producer-issued lifetime.
    let abi::TextResult { failure, data, length, owner, release, is_null } = value;
    let lease = TextLease(abi::TextResult { failure: abi::Failure::NONE,
        data, length, owner, release, is_null });
    result(failure)?;
    if is_null { Ok(None) } else if length == 0 { Ok(Some(Vec::new())) }
    else { Ok(Some(unsafe { std::slice::from_raw_parts(lease.0.data, lease.0.length) }.to_vec())) }
}
/// Original JSONArray resident reference; clones do not clone its values.
#[derive(Clone)]
pub struct Array(Value);
impl Array {
    /// Original getString on the same array, including coercion and JSONException.
    pub fn get_string(&self,index:i32)->Result<Vec<u16>,Error> {
        extern "C" {fn native_json_array_sdk_get_string(data:*mut std::ffi::c_void,index:i32)->abi::TextResult;}
        Ok(text(unsafe{native_json_array_sdk_get_string(self.0.reference.data,index)})?
            .expect("successful original JSONArray.getString is nonnull"))
    }
    /// Original empty JSONArray constructor.
    pub fn new() -> Result<Self, Error> { Value::adopt(unsafe { native_json_array_sdk_new_empty() }).map(Self) }
    /// Original nullable String constructor; parsing and errors execute in core-libart.
    pub fn from_text(input: Option<&[u16]>) -> Result<Self, Error> {
        let (input, length) = key(input);
        Value::adopt(unsafe { native_json_array_sdk_new_text(input, length) }).map(Self)
    }
    /// Original length at this call, not a cached SDK snapshot.
    pub fn length(&self) -> i32 { unsafe { (self.0.operations().array_length)(self.0.reference.data) } }
    /// Original untyped get, preserving null-hole and bounds failures before any cast.
    pub fn get(&self, index: i32) -> Result<Value, Error> {
        Value::adopt(unsafe { (self.0.operations().array_get)(self.0.reference.data, index) })
    }
    /// Appends the same producer-owned value, retaining its original identity and order.
    pub fn put(&self, value: &Value) -> Result<(), Error> {
        result(unsafe { (self.0.operations().array_put)(self.0.reference.data, value.reference) })
    }
    /// Original JSONArray.toString override; null is its caught JSONException result.
    pub fn to_string_utf16(&self) -> Result<Option<Vec<u16>>, Error> {
        text(unsafe { (self.0.operations().to_string)(self.0.reference.data) })
    }
}
/// Original JSONObject value retained from a successful explicit cast.
#[derive(Clone)]
pub struct Object(Value);
impl Object {
    /// Original contains-key test, including a present JSONObject.NULL value.
    pub fn has(&self,name:Option<&[u16]>)->bool {
        extern "C" {fn native_json_object_sdk_has(data:*mut std::ffi::c_void,key:*const u16,length:usize)->bool;}
        let (name,length)=key(name);
        unsafe{native_json_object_sdk_has(self.0.reference.data,name,length)}
    }
    /// Original empty JSONObject on its one shared allocating owner.
    pub fn new() -> Result<Self, Error> {
        Value::adopt(unsafe { native_json_object_sdk_new_empty() }).map(Self)
    }
    /// Original nullable String constructor; no APP-local JSON parsing/caches.
    pub fn from_text(input: Option<&[u16]>) -> Result<Self, Error> {
        let (input, length) = key(input);
        Value::adopt(unsafe { native_json_object_sdk_new_text(input, length) }).map(Self)
    }
    /// Original Boolean field insertion/replacement on this same object.
    pub fn put_boolean(&self, name: Option<&[u16]>, value: bool) -> Result<&Self, Error> {
        let (name, length) = key(name);
        result(unsafe { native_json_object_sdk_put_boolean(self.0.reference.data,
            name, length, value) }).map(|()| self)
    }
    /// Selected String of put(String,Object); null removes instead of inserting NULL.
    pub fn put_string(&self, name: Option<&[u16]>, value: Option<&[u16]>)
        -> Result<&Self, Error> {
        let (name, length) = key(name);
        let (value, value_length) = key(value);
        result(unsafe { native_json_object_sdk_put_string(self.0.reference.data,
            name, length, value, value_length) }).map(|()| self)
    }
    /// Original compact JSONObject.toString with its caught nullable result.
    pub fn to_string_utf16(&self) -> Result<Option<Vec<u16>>, Error> {
        text(unsafe { (self.0.operations().to_string)(self.0.reference.data) })
    }
    /// Original String coercion, preserving every UTF-16 unit.
    pub fn get_string(&self, name: Option<&[u16]>) -> Result<Vec<u16>, Error> {
        let (name, length) = key(name);
        text(unsafe { (self.0.operations().object_string)(self.0.reference.data, name, length) })
            .map(|value| value.expect("successful JSONObject.getString is non-null"))
    }
    /// Original Boolean or case-insensitive String coercion.
    pub fn get_boolean(&self, name: Option<&[u16]>) -> Result<bool, Error> {
        let (name, length) = key(name);
        let value = unsafe { (self.0.operations().object_boolean)(self.0.reference.data, name, length) };
        result(value.failure).map(|()| value.value != 0)
    }
    /// Original Number.intValue or String/Double coercion.
    pub fn get_int(&self, name: Option<&[u16]>) -> Result<i32, Error> {
        let (name, length) = key(name);
        let value = unsafe { (self.0.operations().object_integer)(self.0.reference.data, name, length) };
        result(value.failure).map(|()| value.value)
    }
    /// Original getJSONArray check, as distinct from the helper's explicit JSONObject cast.
    pub fn get_array(&self, name: Option<&[u16]>) -> Result<Array, Error> {
        let (name, length) = key(name);
        Value::adopt(unsafe { (self.0.operations().object_array)(self.0.reference.data, name, length) }).map(Array)
    }
}
