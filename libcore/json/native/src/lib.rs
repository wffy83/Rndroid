// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Selected original org.json stash parsing and serialization, owned by core-libart.
#[cfg(native_framework_libcore)]
use crate::native_floating_decimal as native_float_client;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
mod json_array;
mod json_exception;
mod json_object;
mod json_stringer;
mod json_tokener;
use json_exception::{Error, Result};
use std::{cell::RefCell, rc::Rc};

type ValueRef = Rc<Value>;
enum Value {
    JavaNull,
    Null,
    Boolean(bool),
    Integer(i32),
    Long(i64),
    Double(f64),
    String(Vec<u16>),
    Array(RefCell<Vec<ValueRef>>),
    Object(RefCell<Vec<(Vec<u16>, ValueRef)>>),
}
impl Value {
    fn kind(&self) -> u32 {
        match self { Self::JavaNull => 0, Self::Null => 1, Self::Boolean(_) => 2,
            Self::Integer(_) => 3, Self::Long(_) => 4, Self::Double(_) => 5,
            Self::String(_) => 6, Self::Array(_) => 7, Self::Object(_) => 8 }
    }
    fn class(&self) -> &'static str {
        match self { Self::JavaNull => "null", Self::Null => "org.json.JSONObject$1",
            Self::Boolean(_) => "java.lang.Boolean", Self::Integer(_) => "java.lang.Integer",
            Self::Long(_) => "java.lang.Long", Self::Double(_) => "java.lang.Double",
            Self::String(_) => "java.lang.String", Self::Array(_) => "org.json.JSONArray",
            Self::Object(_) => "org.json.JSONObject" }
    }
    fn text(&self) -> Result<Option<Vec<u16>>> {
        Ok(match self {
            Self::JavaNull => None, Self::Null => Some(units("null")),
            Self::Boolean(value) => Some(units(if *value { "true" } else { "false" })),
            Self::Integer(value) => Some(units(&value.to_string())),
            Self::Long(value) => Some(units(&value.to_string())),
            Self::Double(value) => Some(units(&native_float_client::to_string_double(*value))),
            Self::String(value) => Some(value.clone()),
            Self::Array(_) | Self::Object(_) => json_stringer::to_string(self)?,
        })
    }
}
fn units(value: &str) -> Vec<u16> { value.to_utf16_vec() }
fn equals_ignore_case(value: &[u16], ascii: &str) -> bool {
    value.len() == ascii.len() && value.iter().zip(ascii.bytes()).all(|(left, right)| {
        *left == u16::from(right) || crate::native_character_client::upper_char(*left)
            == crate::native_character_client::upper_char(u16::from(right))
    })
}
fn parse_long(value: &[u16], radix: i32) -> Option<i64> {
    let (negative, digits) = match value.first()? {
        45 => (true, &value[1..]), 43 => (false, &value[1..]), _ => (false, value),
    };
    if digits.is_empty() { return None; }
    let limit = if negative { i64::MIN } else { -i64::MAX };
    let mut result = 0_i64;
    for unit in digits {
        let digit = crate::native_character_client::digit_char(*unit, radix);
        if digit < 0 { return None; }
        result = result.checked_mul(i64::from(radix))?.checked_sub(i64::from(digit))?;
        if result < limit { return None; }
    }
    Some(if negative { result } else { -result })
}
fn parse_double(value: &[u16]) -> Option<f64> {
    let text = String::from_utf16(value).ok()?;
    native_float_client::parse_double(&text).ok()
}
fn mismatch(value: &Value, at: Option<&[u16]>, required: &str) -> Error {
    let mut message = units("Value");
    if !matches!(value, Value::JavaNull) {
        message.push(32);
        match value.text() { Ok(Some(text)) => message.extend(text), Ok(None) => message.extend(units("null")),
            Err(error) => return error }
    }
    if let Some(at) = at { message.extend(units(" at ")); message.extend_from_slice(at); }
    if matches!(value, Value::JavaNull) { message.extend(units(" is null.")); }
    else {
        message.extend(units(" of type ")); message.extend(units(value.class()));
        message.extend(units(" cannot be converted to ")); message.extend(units(required));
    }
    Error::json(message)
}

use crate::native_json_sdk_abi as abi;
use std::ffi::c_void;
fn reference(value: ValueRef) -> abi::ValueReference {
    let kind = value.kind();
    abi::ValueReference { data: Rc::into_raw(value).cast_mut().cast(), kind, operations: &VALUE_OPS }
}
fn completed(value: Result<ValueRef>) -> abi::ValueResult {
    match value { Ok(value) => abi::ValueResult { value: reference(value), failure: abi::Failure::NONE },
        Err(error) => abi::ValueResult { value: abi::ValueReference::EMPTY, failure: error.transfer() } }
}
fn text_completed(text: Result<Option<Vec<u16>>>) -> abi::TextResult {
    match text {
        Ok(Some(text)) => {
            let backing = Box::new(text);
            abi::TextResult { data: backing.as_ptr(), length: backing.len(),
                owner: Box::into_raw(backing).cast(), release: release_text,
                is_null: false, failure: abi::Failure::NONE }
        }
        Ok(None) => abi::TextResult { data: std::ptr::null(), length: 0,
            owner: std::ptr::null_mut(), release: release_text, is_null: true, failure: abi::Failure::NONE },
        Err(error) => abi::TextResult { data: std::ptr::null(), length: 0,
            owner: std::ptr::null_mut(), release: release_text, is_null: true, failure: error.transfer() },
    }
}
// API: C:org.json.JSONArray#<init>(), C:org.json.JSONArray#<init>(String), M:org.json.JSONArray#get(int), M:org.json.JSONObject#getJSONArray(String), C:org.json.JSONObject#<init>(), C:org.json.JSONObject#<init>(String)
unsafe extern "C" fn retain(data: *mut c_void) { Rc::increment_strong_count(data.cast::<Value>()); }
// API: C:org.json.JSONArray#<init>(), C:org.json.JSONArray#<init>(String), M:org.json.JSONArray#get(int), M:org.json.JSONObject#getJSONArray(String), C:org.json.JSONObject#<init>(), C:org.json.JSONObject#<init>(String)
unsafe extern "C" fn release(data: *mut c_void) { drop(Rc::from_raw(data.cast::<Value>())); }
// API: M:org.json.JSONObject#getString(String), M:java.lang.Object#toString()
unsafe extern "C" fn release_text(data: *mut c_void) {
    if !data.is_null() { drop(Box::from_raw(data.cast::<Vec<u16>>())); }
}
// API: M:org.json.JSONArray#get(int)
unsafe extern "C" fn array_get(data: *mut c_void, index: i32) -> abi::ValueResult {
    completed(json_array::get(&*data.cast::<Value>(), index))
}
// API: M:org.json.JSONArray#length()
unsafe extern "C" fn array_length(data: *mut c_void) -> i32 {
    match &*data.cast::<Value>() { Value::Array(values) => values.borrow().len() as i32,
        _ => unreachable!("producer-issued JSONArray reference") }
}
// API: M:org.json.JSONArray#put(Object)
unsafe extern "C" fn array_put(data: *mut c_void, value: abi::ValueReference) -> abi::Failure {
    let value = if value.data.is_null() { Rc::new(Value::JavaNull) } else {
        Rc::increment_strong_count(value.data.cast::<Value>());
        Rc::from_raw(value.data.cast::<Value>())
    };
    match &*data.cast::<Value>() { Value::Array(values) => values.borrow_mut().push(value),
        _ => unreachable!("producer-issued JSONArray reference") }
    abi::Failure::NONE
}
unsafe fn name<'a>(data: *const u16, length: usize) -> Option<&'a [u16]> {
    if data.is_null() { None } else if length == 0 { Some(&[]) }
    else { Some(std::slice::from_raw_parts(data, length)) }
}
// API: M:org.json.JSONObject#getString(String)
unsafe extern "C" fn object_string(data: *mut c_void, key: *const u16, length: usize) -> abi::TextResult {
    text_completed(json_object::get_string(&*data.cast::<Value>(), name(key, length)))
}
// API: M:org.json.JSONObject#getBoolean(String)
unsafe extern "C" fn object_boolean(data: *mut c_void, key: *const u16, length: usize) -> abi::IntegerResult {
    integer_completed(json_object::get_boolean(&*data.cast::<Value>(), name(key, length)).map(i32::from))
}
// API: M:org.json.JSONObject#getInt(String)
unsafe extern "C" fn object_integer(data: *mut c_void, key: *const u16, length: usize) -> abi::IntegerResult {
    integer_completed(json_object::get_int(&*data.cast::<Value>(), name(key, length)))
}
fn integer_completed(value: Result<i32>) -> abi::IntegerResult {
    match value { Ok(value) => abi::IntegerResult { value, failure: abi::Failure::NONE },
        Err(error) => abi::IntegerResult { value: 0, failure: error.transfer() } }
}
// API: M:org.json.JSONObject#getJSONArray(String)
unsafe extern "C" fn object_array(data: *mut c_void, key: *const u16, length: usize) -> abi::ValueResult {
    completed(json_object::get_array(&*data.cast::<Value>(), name(key, length)))
}
// API: M:java.lang.Object#toString()
unsafe extern "C" fn to_string(data: *mut c_void) -> abi::TextResult {
    text_completed(json_stringer::to_string(&*data.cast::<Value>()))
}
static VALUE_OPS: abi::ValueOperations = abi::ValueOperations { retain, release,
    array_get, array_length, array_put, object_string, object_boolean, object_integer,
    object_array, to_string };

/// Original JSONObject.has, including its nullable-key false result.
/// # Safety
/// The receiver is its issued JSONObject; the nullable key is borrowed for this call.
// API: M:org.json.JSONObject#has(String)
#[no_mangle]
pub unsafe extern "C" fn native_json_object_sdk_has(data:*mut c_void,key:*const u16,length:usize)->bool {
    let Value::Object(values)=&*data.cast::<Value>() else{unreachable!("issued JSONObject")};
    let Some(key)=name(key,length) else{return false;};
    values.borrow().iter().any(|(name,_)|name==key)
}
/// Original getString: first untyped get, then JSON.toString conversion/type mismatch.
/// # Safety
/// The receiver is its issued JSONArray; the returned text/failure is independently owned.
// API: M:org.json.JSONArray#getString(int)
#[no_mangle]
pub unsafe extern "C" fn native_json_array_sdk_get_string(data:*mut c_void,index:i32)->abi::TextResult {
    let result=(||{
        let actual=json_array::get(&*data.cast::<Value>(),index)?;
        let value=actual.text()?;
        match value {
            Some(value)=>Ok(Some(value)),
            None=>Err(mismatch(&actual,Some(&units(&index.to_string())),"String")),
        }
    })();
    text_completed(result)
}

/// Original empty JSONArray constructor; one owned resident reference is returned.
// API: C:org.json.JSONArray#<init>()
#[no_mangle]
pub extern "C" fn native_json_array_sdk_new_empty() -> abi::ValueResult {
    completed(Ok(Rc::new(Value::Array(RefCell::new(Vec::new())))))
}
/// Original JSONArray(String), parsing its first lenient JSON value without an EOF check.
///
/// # Safety
/// Non-null input spans `length` readable UTF-16 units. Null preserves the original null input.
// API: C:org.json.JSONArray#<init>(String)
#[no_mangle]
pub unsafe extern "C" fn native_json_array_sdk_new_text(input: *const u16, length: usize) -> abi::ValueResult {
    completed(json_array::from_text(name(input, length)))
}

/// Original empty JSONObject; state is the same insertion-ordered name/value map.
// API: C:org.json.JSONObject#<init>()
#[no_mangle]
pub extern "C" fn native_json_object_sdk_new_empty() -> abi::ValueResult {
    completed(Ok(Rc::new(Value::Object(RefCell::new(Vec::new())))))
}

/// Original JSONObject(String), including JSONTokener leniency and type mismatch.
/// # Safety
/// Input is null or synchronously borrowed readable UTF-16. No EOF check is added.
// API: C:org.json.JSONObject#<init>(String)
#[no_mangle]
pub unsafe extern "C" fn native_json_object_sdk_new_text(input: *const u16, length: usize)
    -> abi::ValueResult {
    completed(json_object::from_text(name(input, length)))
}

fn object_put(data: *mut c_void, key: Option<&[u16]>, value: ValueRef) -> abi::Failure {
    let Some(key) = key else { return Error::json(units("Names must be non-null")).transfer(); };
    match json_object::put(unsafe { &*data.cast::<Value>() }, key.to_vec(), value) {
        Ok(()) => abi::Failure::NONE, Err(error) => error.transfer(),
    }
}

/// Original put(String,boolean), before the caller serializes the same object.
/// # Safety
/// data is a live constructor-issued JSONObject; nullable key is borrowed until return.
// API: M:org.json.JSONObject#put(String,boolean)
#[no_mangle]
pub unsafe extern "C" fn native_json_object_sdk_put_boolean(data: *mut c_void,
    key: *const u16, key_length: usize, value: bool) -> abi::Failure {
    object_put(data, name(key, key_length), Rc::new(Value::Boolean(value)))
}

/// Selected actual nonnull String of put(String,Object). Null preserves removal.
/// # Safety
/// Object and nullable key/value are borrowed until return. Only this original
/// owner inspects its map; the APP does not construct/cast a resident Value.
// API: M:org.json.JSONObject#put(String,Object)
#[no_mangle]
pub unsafe extern "C" fn native_json_object_sdk_put_string(data: *mut c_void,
    key: *const u16, key_length: usize, value: *const u16, value_length: usize)
    -> abi::Failure {
    let key = name(key, key_length);
    let Some(value) = name(value, value_length) else {
        // JSONObject.put(name,null) removes even a null name, and does not
        // execute checkName. This is separate from JSONObject.NULL.
        let Value::Object(values) = &*data.cast::<Value>() else {
            unreachable!("producer-issued JSONObject receiver") };
        let retired = key.and_then(|key| {
            let mut values = values.borrow_mut();
            values.iter().position(|(name, _)| name == key).map(|index| values.remove(index))
        });
        drop(retired);
        return abi::Failure::NONE;
    };
    object_put(data, key, Rc::new(Value::String(value.to_vec())))
}
