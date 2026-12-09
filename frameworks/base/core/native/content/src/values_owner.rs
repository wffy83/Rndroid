// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original ContentValues' one mutable String-keyed ArrayMap and admitted boxed values.
//! These are the actual DictionaryProvider metadata inputs, not another Provider cache.

#[cfg(native_framework_libcore)]
use crate::native_core_oj::native_decimal_parse;

#[cfg(native_core_oj_image)]
use crate::native_core_oj;
#[cfg(all(target_os = "android", not(native_core_oj_image)))]
use native_framework::native_core_oj;
#[cfg(native_framework_libcore)]
use crate::native_log_output::write_exception_callback_failure as write_exception_utf16;
#[cfg(not(native_framework_libcore))]
use native_log_output::write_exception_utf16;
#[cfg(not(native_framework_libcore))]
extern crate self as native_content_values;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_content_values_abi as abi;
use native_handler_runtime::CallbackFailure;
use native_throwable_sdk::{CatchMembership, has_catch_membership};
use std::{ffi::c_void, sync::{Arc, Mutex}};

/// Original currently consumed immutable boxed values.
#[derive(Clone)]
pub enum Value {
    /// Null boxed object.
    Null,
    /// Original String, retaining its exact code units.
    String(Vec<u16>),
    /// Original Integer, distinct from a Long on Parcel.
    Integer(i32),
    /// Original Long.
    Long(i64),
    /// Original boxed Boolean; never replaced by an Integer in the object or Parcel.
    Boolean(bool),
    /// Original byte[] object, retained across map snapshots and SQL bindings.
    Blob(Arc<Vec<u8>>),
}
fn blob_spelling(value: &Arc<Vec<u8>>) -> Result<Vec<u16>, CallbackFailure> {
    native_core_oj::native_java_lang_object::default_to_string("[B", Arc::as_ptr(value) as usize as i32)
        .map_err(|_| native_throwable_sdk::out_of_memory_failure())
}
fn hash(key: Option<&[u16]>) -> i32 {
    key.map_or(0, |key| key.iter().fold(0_i32, |hash, unit|
        hash.wrapping_mul(31).wrapping_add(i32::from(*unit))))
}
fn display(value: Option<&[u16]>) -> Vec<u16> {
    value.map_or_else(|| "null".to_utf16_vec(), <[u16]>::to_vec)
}
/// One Framework object. A local Provider receives this same allocation; a remote
/// Parcel reconstructs the separate original receiving-process object.
#[derive(Default)]
pub struct ContentValues(Mutex<Vec<(Option<Vec<u16>>, Value)>>);
impl ContentValues {
    /// Original no-argument constructor.
    pub fn new_owned() -> Arc<Self> { Arc::new(Self::default()) }
    /// Same ArrayMap.put: replace in its existing slot; append a new collision after
    /// existing equal signed hashes. No lexical-key reordering or nullable-key flattening.
    pub fn put(&self, key: Option<Vec<u16>>, value: Value) -> Result<(), CallbackFailure> {
        let mut map = self.0.lock().unwrap_or_else(|error| error.into_inner());
        if let Some(entry) = map.iter_mut().find(|entry| entry.0 == key) { entry.1 = value; }
        else {
            if map.try_reserve(1).is_err() {
                drop(map);
                return Err(native_throwable_sdk::out_of_memory_failure());
            }
            let current_hash = hash(key.as_deref());
            let index = map.iter().position(|entry| hash(entry.0.as_deref()) > current_hash)
                .unwrap_or(map.len());
            map.insert(index, (key, value));
        }
        Ok(())
    }
    fn get(&self, key: Option<&[u16]>) -> Value {
        self.0.lock().unwrap_or_else(|error| error.into_inner()).iter()
            .find(|entry| entry.0.as_deref() == key).map_or(Value::Null, |entry| entry.1.clone())
    }
    /// Original get(String)==null; absent and an explicitly stored null are both null.
    pub fn is_null(&self, key: Option<&[u16]>) -> bool {
        matches!(self.get(key), Value::Null)
    }
    /// Original containsKey distinguishes a missing key from a stored null.
    pub fn contains_key(&self, key: Option<&[u16]>) -> bool {
        self.0.lock().unwrap_or_else(|error| error.into_inner()).iter()
            .any(|entry| entry.0.as_deref() == key)
    }
    /// Original ArrayMap.remove, preserving the other slots' iteration order.
    pub fn remove(&self, key: Option<&[u16]>) {
        let mut map = self.0.lock().unwrap_or_else(|error| error.into_inner());
        if let Some(index) = map.iter().position(|entry| entry.0.as_deref() == key) { map.remove(index); }
    }
    /// Original Boolean cast, String Boolean.valueOf-or-"1", or Number.intValue.
    /// All currently issued boxed values are covered; no Native failure is coerced.
    pub fn boolean(&self, key: Option<&[u16]>) -> Result<Option<bool>, CallbackFailure> {
        Ok(match self.get(key) {
            Value::Null => None, Value::Boolean(value) => Some(value),
            Value::Integer(value) => Some(value != 0), Value::Long(value) => Some(value as i32 != 0),
            Value::String(value) => Some(value == [49] || (value.len() == 4 && value.iter()
                .zip([116u16, 114, 117, 101]).all(|(actual, lower)| *actual == lower || *actual == lower - 32))),
            Value::Blob(value) => { Self::blob_cast(key, &value, "Boolean", "java.lang.Boolean")?; None },
        })
    }
    /// Original ContentValues.toString uses its complete current ArrayMap order.
    pub fn string_representation(&self) -> Result<Vec<u16>, CallbackFailure> {
        let entries = self.entries();
        let mut result = Vec::new();
        for (index, (key, value)) in entries.iter().enumerate() {
            if index != 0 { result.push(32); }
            result.extend(display(key.as_deref()));
            result.push(61);
            result.extend(match value {
                Value::Null => "null".to_utf16_vec(),
                Value::String(value) => value.clone(),
                Value::Integer(value) => value.to_string().to_utf16_vec(),
                Value::Long(value) => value.to_string().to_utf16_vec(),
                Value::Boolean(value) => if *value { "true" } else { "false" }.to_utf16_vec(),
                Value::Blob(value) => blob_spelling(value)?,
            });
        }
        Ok(result)
    }
    /// Original getAsString for the admitted String/Integer/Long/null values.
    pub fn string(&self, key: Option<&[u16]>) -> Result<Option<Vec<u16>>, CallbackFailure> {
        Ok(match self.get(key) { Value::Null => None, Value::String(value) => Some(value),
            Value::Integer(value) => Some(value.to_string().to_utf16_vec()),
            Value::Long(value) => Some(value.to_string().to_utf16_vec()),
            Value::Boolean(value) => Some(if value { "true" } else { "false" }.to_utf16_vec()),
            Value::Blob(value) => Some(blob_spelling(&value)?),
        })
    }
    fn parse_failure(key: Option<&[u16]>, value: &[u16], target: &str) -> Result<(), CallbackFailure> {
        // Original valueOf throws NumberFormatException; only that catch logs/nulls.
        // Allocation/report failures are not converted into a successful absent value.
        let mut message: Vec<u16> = "For input string: \"".to_utf16_vec();
        message.extend_from_slice(value);
        message.push(34);
        let failure = native_throwable_sdk::number_format_message(Some(&message));
        if !has_catch_membership(&failure, CatchMembership::NumberFormat) { return Err(failure); }
        drop(failure);
        let mut message: Vec<u16> = format!("Cannot parse {target} value for ").to_utf16_vec();
        message.extend_from_slice(value);
        message.extend(" at key ".encode_utf16());
        message.extend(display(key));
        crate::native_log_output::error_nullable(crate::native_log_output::MAIN,
            Some(&"ContentValues".to_utf16_vec()),
            Some(&message)).map(|_| ())
    }
    /// Original getAsInteger's Number.intValue or String parse/catch.
    pub fn integer(&self, key: Option<&[u16]>) -> Result<Option<i32>, CallbackFailure> {
        Ok(match self.get(key) {
            Value::Null => None, Value::Integer(value) => Some(value), Value::Long(value) => Some(value as i32),
            Value::String(value) => match native_decimal_parse::i32_from_utf16(&value) {
                Some(value) => Some(value), None => { Self::parse_failure(key, &value, "Integer")?; None }
            },
            Value::Boolean(value) => { Self::boolean_number_cast(key, value, "Integer")?; None },
            Value::Blob(value) => { Self::blob_cast(key, &value, "Integer", "java.lang.Number")?; None },
        })
    }
    /// Original getAsLong's Number.longValue or String parse/catch.
    pub fn long(&self, key: Option<&[u16]>) -> Result<Option<i64>, CallbackFailure> {
        Ok(match self.get(key) {
            Value::Null => None, Value::Integer(value) => Some(i64::from(value)), Value::Long(value) => Some(value),
            Value::String(value) => match native_decimal_parse::i64_from_utf16(&value) {
                Some(value) => Some(value), None => { Self::parse_failure(key, &value, "Long")?; None }
            },
            Value::Boolean(value) => { Self::boolean_number_cast(key, value, "Long")?; None },
            Value::Blob(value) => { Self::blob_cast(key, &value, "Long", "java.lang.Number")?; None },
        })
    }
    fn blob_cast(key: Option<&[u16]>, value: &Arc<Vec<u8>>, target: &str, cast: &str)
        -> Result<(), CallbackFailure> {
        let throwable = native_throwable_sdk::runtime_exception_declared("java.lang.ClassCastException",
            Some(&format!("byte[] cannot be cast to {cast}").to_utf16_vec()))?;
        let original = throwable.into_callback_failure();
        let readout = native_throwable_sdk::borrowed_readout(&original).ok_or_else(|| original.clone())?;
        let mut message: Vec<u16> = "Cannot cast value for ".to_utf16_vec();
        message.extend(display(key));
        message.extend(format!(" to a {target}: ").encode_utf16());
        message.extend(blob_spelling(value)?);
        unsafe { write_exception_utf16(crate::native_log_output::MAIN, 6,
            &"ContentValues".to_utf16_vec(), &message, readout)?; }
        Ok(())
    }
    /// Original clear, preserving this same ContentValues/ArrayMap allocation.
    pub fn clear(&self) { self.0.lock().unwrap_or_else(|error| error.into_inner()).clear(); }
    fn boolean_number_cast(key: Option<&[u16]>, value: bool, target: &str) -> Result<(), CallbackFailure> {
        // This is a known failed Boolean->Number cast, not classification of an
        // arbitrary supplier failure. A failed CCE constructor must escape the catch.
        let throwable = native_throwable_sdk::runtime_exception_declared("java.lang.ClassCastException",
            Some(&"java.lang.Boolean cannot be cast to java.lang.Number".to_utf16_vec()))?;
        let original = throwable.into_callback_failure();
        let readout = native_throwable_sdk::borrowed_readout(&original).ok_or_else(|| original.clone())?;
        let mut message: Vec<u16> = "Cannot cast value for ".to_utf16_vec();
        message.extend(display(key));
        message.extend(format!(" to a {target}: {value}").encode_utf16());
        // SAFETY: original retains this exact successfully constructed Throwable
        // through the synchronous original Log.e overload, including printing errors.
        unsafe { write_exception_utf16(crate::native_log_output::MAIN, 6,
            &"ContentValues".to_utf16_vec(), &message, readout)?; }
        Ok(())
    }
    /// Borrowed same-owner access for a local Provider's SQL builder. This is not an
    /// APP DTO or a new public entries ABI. Copying immutable scalar Strings here does
    /// not replace the ContentValues object supplied to the actual local Provider.
    pub fn entries(&self) -> Vec<(Option<Vec<u16>>, Value)> {
        self.0.lock().unwrap_or_else(|error| error.into_inner()).clone()
    }
    /// Retains an owner-issued SDK capability for local dispatch, without copying its map.
    /// # Safety
    /// The capability was issued by this Frame ContentValues owner and remains live.
    pub unsafe fn from_reference(reference: &abi::Reference) -> Arc<Self> {
        Arc::increment_strong_count(reference.data.cast::<Self>());
        Arc::from_raw(reference.data.cast::<Self>())
    }
    /// Original ContentValues.writeToParcel -> Parcel.writeArrayMap, including both
    /// size words and the distinct Integer/Long value tags. Only remote Binder copies
    /// this object; a local Provider is called with the retained original allocation.
    pub fn write(&self, output: &mut binder::binder_impl::BorrowedParcel<'_>) -> binder::Result<()> {
        use native_binder_death::proxy as parcel;
        let count = self.0.lock().unwrap_or_else(|error| error.into_inner()).len();
        parcel::write_int(output, count as i32)?;
        let count = self.0.lock().unwrap_or_else(|error| error.into_inner()).len();
        parcel::write_int(output, count as i32)?;
        for index in 0..count {
            let entry = self.0.lock().unwrap_or_else(|error| error.into_inner())
                .get(index).cloned().ok_or(binder::Status::from(binder::StatusCode::BAD_INDEX))?;
            parcel::write_string16(output, entry.0.as_deref())?;
            match entry.1 {
                Value::Null => parcel::write_int(output, -1)?,
                Value::String(value) => {
                    parcel::write_int(output, 0)?;
                    parcel::write_string16(output, Some(&value))?;
                },
                Value::Integer(value) => { parcel::write_int(output, 1)?; parcel::write_int(output, value)?; },
                Value::Long(value) => { parcel::write_int(output, 6)?; parcel::write_long(output, value)?; },
                Value::Boolean(value) => { parcel::write_int(output, 9)?; parcel::write_int(output, i32::from(value))?; },
                Value::Blob(value) => { parcel::write_int(output, 13)?; parcel::write_byte_array(output, Some(&value))?; },
            }
        }
        Ok(())
    }
    /// Original private Parcel constructor for the actual admitted scalar writers.
    /// Invalid order follows ArrayMap.append's warning/put path; duplicate keys
    /// follow its validate, rather than silently overwriting a hostile duplicate.
    pub fn read(input: &binder::binder_impl::BorrowedParcel<'_>) -> Result<Arc<Self>, CallbackFailure> {
        use native_binder_death::proxy as parcel;
        let capacity = parcel::read_int(input).max(0) as usize;
        let result = Self::new_owned();
        result.0.lock().unwrap_or_else(|error| error.into_inner()).try_reserve_exact(capacity)
            .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        let count = parcel::read_int(input);
        for _ in 0..count {
            let key = parcel::read_string16(input);
            let value = match parcel::read_int(input) {
                -1 => Value::Null,
                0 => parcel::read_string16(input).map_or(Value::Null, Value::String),
                1 => Value::Integer(parcel::read_int(input)),
                6 => Value::Long(parcel::read_long(input)),
                9 => Value::Boolean(parcel::read_int(input) != 0),
                13 => parcel::create_byte_array(input)?.map_or(Value::Null, |value| Value::Blob(Arc::new(value))),
                _ => return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
                    "ContentValues Parcel value owner is outside the selected scalar writers"))),
            };
            let (index, last_hash) = {
                let map = result.0.lock().unwrap_or_else(|error| error.into_inner());
                (map.len(), map.last().map(|entry| hash(entry.0.as_deref())))
            };
            if index >= capacity {
                return Err(native_throwable_sdk::illegal_state_message(Some(
                    &"Array is full".to_utf16_vec())));
            }
            let current_hash = hash(key.as_deref());
            if let Some(last_hash) = last_hash.filter(|last_hash| *last_hash > current_hash) {
                let failure = native_throwable_sdk::runtime_exception_message(Some(
                    &"here".to_utf16_vec()));
                let readout = native_throwable_sdk::borrowed_readout(&failure).ok_or_else(|| failure.clone())?;
                let message: Vec<u16> = format!("New hash {current_hash} is before end of array hash {last_hash} at index {index}")
                    .to_utf16_vec();
                #[cfg(native_framework_libcore)]
                unsafe {
                    write_exception_utf16(
                        crate::native_log_output::MAIN, 5, &"ArrayMap".to_utf16_vec(), &message, readout,
                    )
                }?;
                #[cfg(not(native_framework_libcore))]
                unsafe { native_log_output::warning_with_exception_utf16(
                    &"ArrayMap".to_utf16_vec(), &message, readout) }?;
                result.put(key, value)?;
            } else {
                result.0.lock().unwrap_or_else(|error| error.into_inner()).push((key, value));
            }
        }
        let duplicate = {
            let map = result.0.lock().unwrap_or_else(|error| error.into_inner());
            map.iter().enumerate().find_map(|(index, entry)| map[..index].iter()
                .any(|previous| previous.0 == entry.0).then(|| entry.0.clone()))
        };
        if let Some(key) = duplicate {
            let mut message: Vec<u16> = "Duplicate key in ArrayMap: ".to_utf16_vec();
            message.extend(display(key.as_deref()));
            return Err(native_throwable_sdk::illegal_argument_message(Some(&message)));
        }
        Ok(result)
    }
}
unsafe fn units(text: abi::Text) -> Option<Vec<u16>> {
    if text.data.is_null() { None } else { Some(std::slice::from_raw_parts(text.data, text.length).to_vec()) }
}
fn result(value: Result<(), CallbackFailure>) -> *mut c_void {
    value.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
/// Original put(String,Boolean), retaining the same ContentValues owner and nullable boxing.
/// # Safety
/// Reference and nullable key span are live and issued by this Framework owner.
// API: M:android.content.ContentValues#put(String,Boolean)
#[no_mangle]
pub unsafe extern "C" fn native_content_values_sdk_put_boolean(value: *const abi::Reference,
    key: abi::Text, boolean: bool, present: bool) -> *mut c_void {
    result((*(*value).data.cast::<ContentValues>()).put(units(key),
        if present { Value::Boolean(boolean) } else { Value::Null }))
}
/// Original put(String,byte[]) on the same mutable map.
/// # Safety
/// The owner reference and nullable key/bytes remain live through this call.
// API: M:android.content.ContentValues#put(String,byte[])
#[no_mangle]
pub unsafe extern "C" fn native_content_values_sdk_put_blob(value: *const abi::Reference,
    key: abi::Text, bytes: *const u8, length: usize, present: bool) -> *mut c_void {
    let blob = if present {
        let mut data = Vec::new();
        if data.try_reserve_exact(length).is_err() { return native_throwable_sdk::out_of_memory_failure().into_owned_handle(); }
        if length != 0 { data.extend_from_slice(std::slice::from_raw_parts(bytes, length)); }
        Value::Blob(Arc::new(data))
    } else { Value::Null };
    result((*(*value).data.cast::<ContentValues>()).put(units(key), blob))
}
/// Original clear; no new map replaces the supplied API object.
/// # Safety
/// The same owner-issued reference remains live for this call.
// API: M:android.content.ContentValues#clear()
#[no_mangle]
pub unsafe extern "C" fn native_content_values_sdk_clear(value: *const abi::Reference) {
    (*(*value).data.cast::<ContentValues>()).clear();
}
/// Original containsKey, including a present null key/value.
/// # Safety
/// Live same-owner reference, readable nullable key and writable Boolean output.
// API: M:android.content.ContentValues#containsKey(String)
#[no_mangle]
pub unsafe extern "C" fn native_content_values_sdk_contains_key(value: *const abi::Reference,
    key: abi::Text, output: *mut bool) {
    *output = (*(*value).data.cast::<ContentValues>()).contains_key(units(key).as_deref());
}
/// Original remove; absent keys return normally without changing the map.
/// # Safety
/// Live same-owner reference and readable nullable key.
// API: M:android.content.ContentValues#remove(String)
#[no_mangle]
pub unsafe extern "C" fn native_content_values_sdk_remove(value: *const abi::Reference, key: abi::Text) {
    (*(*value).data.cast::<ContentValues>()).remove(units(key).as_deref());
}
/// Original nullable getAsBoolean, with the original conversion rules.
/// # Safety
/// Live same-owner reference/key and writable value/presence outputs.
// API: M:android.content.ContentValues#getAsBoolean(String)
#[no_mangle]
pub unsafe extern "C" fn native_content_values_sdk_get_boolean(value: *const abi::Reference,
    key: abi::Text, output: *mut bool, present: *mut bool) -> *mut c_void {
    result((*(*value).data.cast::<ContentValues>()).boolean(units(key).as_deref()).map(|value| {
        *present = value.is_some(); if let Some(value) = value { *output = value; }
    }))
}
/// Constructs one original ContentValues object and transfers its owned SDK reference.
///
/// # Safety
/// Output must point to writable Reference storage. A successful call transfers one
/// reference that the caller must release through the issued operations.
// API: C:android.content.ContentValues#<init>()
#[no_mangle]
pub unsafe extern "C" fn native_content_values_sdk_new(output: *mut abi::Reference) -> *mut c_void {
    *output = reference(ContentValues::new_owned());
    std::ptr::null_mut()
}
/// Issues one owned SDK reference to the same original ContentValues object.
pub fn reference(value: Arc<ContentValues>) -> abi::Reference {
    abi::Reference { data: Arc::into_raw(value).cast(), retain, release,
        put_string, put_integer, put_long, string, integer, long, spelling, is_null }
}
// API: C:android.content.ContentValues#<init>()
unsafe extern "C" fn retain(data: *const c_void) { Arc::increment_strong_count(data.cast::<ContentValues>()); }
// API: C:android.content.ContentValues#<init>()
unsafe extern "C" fn release(data: *const c_void) { drop(Arc::from_raw(data.cast::<ContentValues>())); }
// API: M:android.content.ContentValues#put(String,String)
unsafe extern "C" fn put_string(data: *const c_void, key: abi::Text, value: abi::Text) -> *mut c_void {
    result((*data.cast::<ContentValues>()).put(units(key), units(value).map_or(Value::Null, Value::String)))
}
// API: M:android.content.ContentValues#put(String,Integer)
unsafe extern "C" fn put_integer(data: *const c_void, key: abi::Text, value: i32, present: bool) -> *mut c_void {
    result((*data.cast::<ContentValues>()).put(units(key), if present { Value::Integer(value) } else { Value::Null }))
}
// API: M:android.content.ContentValues#put(String,Long)
unsafe extern "C" fn put_long(data: *const c_void, key: abi::Text, value: i64, present: bool) -> *mut c_void {
    result((*data.cast::<ContentValues>()).put(units(key), if present { Value::Long(value) } else { Value::Null }))
}
// API: M:android.content.ContentValues#getAsString(String)
unsafe extern "C" fn string(data: *const c_void, key: abi::Text, output: *mut c_void,
    receive: abi::TextReceiver) -> *mut c_void {
    result((*data.cast::<ContentValues>()).string(units(key).as_deref()).map(|value| {
        receive(output, value.as_ref().map_or(abi::Text { data: std::ptr::null(), length: 0 },
            |value| abi::Text { data: value.as_ptr(), length: value.len() }));
    }))
}
// API: M:android.content.ContentValues#getAsInteger(String)
unsafe extern "C" fn integer(data: *const c_void, key: abi::Text, output: *mut i32, present: *mut bool) -> *mut c_void {
    result((*data.cast::<ContentValues>()).integer(units(key).as_deref()).map(|value| {
        *present = value.is_some(); if let Some(value) = value { *output = value; }
    }))
}
// API: M:java.lang.Object#toString()
unsafe extern "C" fn spelling(data: *const c_void, output: *mut c_void,
    receive: abi::TextReceiver) -> *mut c_void {
    result((*data.cast::<ContentValues>()).string_representation().map(|value| {
        receive(output, abi::Text { data: value.as_ptr(), length: value.len() });
    }))
}
// API: M:android.content.ContentValues#get(String)
unsafe extern "C" fn is_null(data: *const c_void, key: abi::Text, output: *mut bool) -> *mut c_void {
    *output = (*data.cast::<ContentValues>()).is_null(units(key).as_deref());
    std::ptr::null_mut()
}
// API: M:android.content.ContentValues#getAsLong(String)
unsafe extern "C" fn long(data: *const c_void, key: abi::Text, output: *mut i64, present: *mut bool) -> *mut c_void {
    result((*data.cast::<ContentValues>()).long(units(key).as_deref()).map(|value| {
        *present = value.is_some(); if let Some(value) = value { *output = value; }
    }))
}
