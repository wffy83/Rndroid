// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Integer.parseInt's SDK entry in the original core-oj product.

#[cfg(native_framework_libcore)]
use crate::native_core_oj::native_decimal_parse;
#[cfg(native_framework_libcore)]
use crate::native_long as native_long_client;

#[cfg(native_framework_libcore)]
use crate::native_throwable_sdk_owner;
#[cfg(not(native_framework_libcore))]
extern crate self as native_integer_sdk_owner;
#[cfg(not(native_framework_libcore))]
extern crate native_java_lang_object;
#[cfg(not(native_framework_libcore))]
extern crate native_throwable_sdk_owner;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void,sync::{Arc,Mutex}};
mod object_methods;
use object_methods::METHODS as INTEGER_METHODS;
#[cfg(target_os = "android")]
mod string_cache;
#[cfg(target_os = "android")]
pub use string_cache::decimal_value;

/// Original Integer.toString(int), reusing the existing Core signed-decimal
/// algorithm. Widening to long preserves every int, including Integer.MIN_VALUE.
pub fn decimal_string(value: i32) -> Result<Vec<u16>, CallbackFailure> {
    native_long_client::decimal_string(i64::from(value))
        .map_err(|_| native_throwable_sdk::out_of_memory_failure())
}
/// Original public Integer.toString(int) API. The same Core text is borrowed
/// only during receive; false means the SDK could not allocate its result.
/// # Safety
/// The receiver and context remain valid until return and do not retain the span.
// API: M:java.lang.Integer#toString(int)
#[no_mangle]
pub unsafe extern "C" fn native_integer_to_string_sdk(value: i32, context: *mut c_void,
    receive: unsafe extern "C" fn(*mut c_void, *const u16, usize) -> bool) -> *mut c_void {
    #[cfg(target_os = "android")]
    let result = decimal_value(value);
    #[cfg(not(target_os = "android"))]
    let result = decimal_string(value);
    match result {
        Ok(text) => {
            let units = text.as_slice();
            if receive(context, units.as_ptr(), units.len()) { std::ptr::null_mut() }
            else { native_throwable_sdk::out_of_memory_failure().into_owned_handle() }
        },
        Err(error) => error.into_owned_handle(),
    }
}

/// Original immutable Integer object. value / instance scalar / Number value /
/// instance end; identity_hash / instance scalar / shared Object issuer's lazy
/// hash slot / instance end. IntegerCache and outward References retain this
/// SAME allocation; no caller-side wrapper supplies its object identity.
pub struct Integer { value:i32, identity_hash:std::sync::atomic::AtomicI32,
    message_identity: std::sync::OnceLock<native_handler_runtime::ObjectToken> }
impl Integer {
    /// Original Integer(int), always a fresh object and never a cache lookup.
    pub fn new(value:i32)->Arc<Self>{Arc::new(Self{value,
        identity_hash:std::sync::atomic::AtomicI32::new(0), message_identity: std::sync::OnceLock::new()})}
    /// Original intValue.
    pub fn int_value(&self)->i32{self.value}
    /// Original Number.longValue widening.
    pub fn long_value(&self)->i64{i64::from(self.value)}
    /// Original Integer.hashCode.
    pub fn hash_code(&self)->i32{self.value}
    /// Original Integer.equals after the actual producer has admitted the
    /// nullable other receiver's Integer class. A failed class projection is
    /// not swallowed here as false.
    pub fn equals(&self,other:Option<&Self>)->bool{other.is_some_and(|other|self.value==other.value)}
    /// SAME live allocation fact, read only while the original owner is held.
    pub fn identity(&self)->usize{self as *const Self as usize}
    /// Original System.identityHashCode, distinct from Integer.hashCode.
    pub fn identity_hash_code(&self)->i32{
        crate::native_java_lang_object::identity_hash_code(&self.identity_hash)
    }
    /// Original Integer.toString using this owner's existing decimal algorithm.
    pub fn to_string_units(&self)->Result<Vec<u16>,CallbackFailure>{decimal_string(self.value)}
    /// Original compareTo(Integer), including the exact null field-read site. The other
    /// value is already a typed original Integer; no foreign layout/class inference occurs.
    pub fn compare_to(&self,other:Option<&Self>)->Result<i32,CallbackFailure>{
        let other=other.ok_or_else(||native_throwable_sdk::null_pointer_message(Some(
            &"Attempt to read from field 'int java.lang.Integer.value' on a null object reference in method 'int java.lang.Integer.compareTo(java.lang.Integer)'"
                .to_utf16_vec())))?;
        Ok(match self.value.cmp(&other.value){std::cmp::Ordering::Less=>-1,
            std::cmp::Ordering::Equal=>0,std::cmp::Ordering::Greater=>1})
    }
    /// Decimal UTF-16 value using this owner's shared formatter.
    #[cfg(target_os = "android")]
    pub fn to_string(&self)->Result<Arc<Vec<u16>>,CallbackFailure>{
        decimal_value(self.value)
    }
}
// Android removes the VM property/CDS alternatives: the one original
// IntegerCache is exactly [-128,127], initialized on first cache access.
static INTEGER_CACHE:Mutex<Option<Vec<Arc<Integer>>>>=Mutex::new(None);
// API: M:java.lang.Integer#valueOf(int)
unsafe extern "C" fn retain_integer(data:*const c_void){Arc::increment_strong_count(data.cast::<Integer>());}
// API: M:java.lang.Integer#valueOf(int)
unsafe extern "C" fn release_integer(data:*const c_void){drop(Arc::from_raw(data.cast::<Integer>()));}

fn into_reference(value: Arc<Integer>) -> Reference {
    // The cache produces the same shared allocation for all aliases.
    unsafe { Reference::from_class_parts(Arc::into_raw(value).cast(), retain_integer, release_integer, INTEGER_REFERENCE_CLASS.identity()) }
}

#[cfg(native_framework_libcore)]
pub(crate) fn value_of_reference(value: i32) -> Result<Reference, CallbackFailure> {
    value_of(value).map(into_reference)
}

/// Original Integer.valueOf, sharing this one Core IntegerCache.
pub fn value_of(value:i32)->Result<Arc<Integer>,CallbackFailure>{
    // The original short circuit reads IntegerCache.high only when i >= low.
    if value>=-128{
        let mut cache=INTEGER_CACHE.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if cache.is_none(){
            let mut values=Vec::new();values.try_reserve_exact(256)
                .map_err(|_|native_throwable_sdk::out_of_memory_failure())?;
            for value in -128..=127{values.push(Integer::new(value));}
            *cache=Some(values);
        }
        if value<=127{return Ok(cache.as_ref().expect("initialized IntegerCache")[(value+128)as usize].clone());}
    }
    Ok(Integer::new(value))
}
/// Original boxed valueOf, retaining the same IntegerCache objects in core-oj.
/// # Safety
/// Output receives one canonical owned Integer reference only on success.
// API: M:java.lang.Integer#valueOf(int)
#[no_mangle]
pub unsafe extern "C" fn native_integer_value_of_sdk(value:i32,output:*mut native_object_sdk::Object)->*mut c_void{
    match value_of(value){Ok(value)=>{output.write(native_object_sdk::Object::from_owner(
        into_reference(value),
        &INTEGER_METHODS));std::ptr::null_mut()},
        Err(cause)=>cause.into_owned_handle()}
}
const _:native_object_sdk::IntObjectConstructor=native_integer_value_of_sdk;

// Same boxed Integer in Message.obj; this is a projection of the Core allocation,
// not an APP-owned boxed value or a second IntegerCache.
// API: M:java.lang.Object#toString()
unsafe extern "C" fn message_to_string(data: *const c_void, context: *mut c_void,
    emit: unsafe extern "C" fn(*mut c_void, *const u16, usize)) -> *mut c_void {
    match (&*data.cast::<Integer>()).to_string_units() {
        Ok(text) => { emit(context, text.as_ptr(), text.len()); std::ptr::null_mut() },
        Err(failure) => failure.into_owned_handle(),
    }
}
/// Original autoboxing/valueOf projected as the same non-Parcelable Message.obj.
/// # Safety
/// Output is writable; its instance and source each adopt one original Core reference.
// API: M:java.lang.Integer#valueOf(int)
#[no_mangle]
pub unsafe extern "C" fn native_integer_value_of_message_object_sdk(value: i32,
    output: *mut native_handler_runtime::runnable_abi::Object) -> *mut c_void {
    match value_of(value) {
        Ok(value) => {
            // Every alias of the same cached Integer must match the same
            // Message.obj token. Use the shared issuer, not a raw address that
            // could collide with the canonical Binder identity domain.
            let identity = value.message_identity.get_or_init(native_handler_runtime::ObjectToken::new).as_raw();
            let reference = into_reference(value);
            output.write(native_handler_runtime::runnable_abi::Object {
                instance: reference.clone(), identity, to_string: message_to_string,
                source: reference,
            });
            std::ptr::null_mut()
        },
        Err(failure) => failure.into_owned_handle(),
    }
}
/// Read this actual Integer's final primitive field, not a caller-side box.
/// # Safety
/// Receiver/output are valid borrowed API storage for this synchronous call.
// API: M:java.lang.Integer#intValue()
#[no_mangle]
pub unsafe extern "C" fn native_integer_int_value_sdk(value:*const Reference,output:*mut i32)->*mut c_void{
    let result=(||{let value=value.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if !value.has_class(INTEGER_REFERENCE_CLASS.identity()){
            return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::InvalidData,
                "Integer.intValue receiver has another original issuer")));
        }
        output.write((*value.as_ptr().cast::<Integer>()).value);Ok(())
    })();
    result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
/// Integer.parseInt(String), using this same original signed decimal algorithm.
/// Only this original parse failure creates NumberFormatException; no Native
/// protocol or diagnostic string is classified as an Android exception.
pub fn parse_int(input: Option<&[u16]>) -> Result<i32, native_handler_runtime::CallbackFailure> {
    let message = match input {
        Some(input) => {
            if let Some(value) = native_decimal_parse::i32_from_utf16(input) { return Ok(value); }
            let mut message: Vec<u16> = "For input string: \"".to_utf16_vec();
            message.extend_from_slice(input);
            message.push('"' as u16);
            message
        }
        None => "s == null".to_utf16_vec(),
    };
    // Direct Rust call to the original NumberFormatException constructor owner
    // in core-oj. The SDK adapter adopts that same owned Throwable once.
    let error = unsafe { native_throwable_sdk_owner::native_number_format_exception_sdk_new_message(
        message.as_ptr(), message.len()) };
    Err(unsafe { native_throwable_sdk::constructor_failure(error) })
}

/// Integer.decode followed by intValue at the original Intent flags consumer.
/// Boxing identity never escapes this call; the real Integer parser/Throwable
/// and NumberFormat-only retry retain their original owner and order.
pub fn decode(input: Option<&[u16]>) -> Result<i32, native_handler_runtime::CallbackFailure> {
    let input = input.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    if input.is_empty() { return Err(native_throwable_sdk::number_format_message(Some(
        &"Zero length string".to_utf16_vec()))); }
    let negative = input[0] == b'-' as u16;
    let mut index = usize::from(negative || input[0] == b'+' as u16);
    let mut radix = 10;
    let starts = |index: usize, prefix: &[u16]| input.get(index..)
        .map_or(false, |tail| tail.starts_with(prefix));
    if starts(index, &[48,120]) || starts(index, &[48,88]) { index += 2; radix = 16; }
    else if starts(index, &[35]) { index += 1; radix = 16; }
    else if starts(index, &[48]) && input.len() > 1 + index { index += 1; radix = 8; }
    if starts(index, &[45]) || starts(index, &[43]) {
        return Err(native_throwable_sdk::number_format_message(Some(
            &"Sign character in wrong position".to_utf16_vec())));
    }
    match parse_int_radix(Some(&input[index..]), radix) {
        Ok(value) => Ok(if negative { value.wrapping_neg() } else { value }),
        Err(cause) if native_throwable_sdk::has_catch_membership(&cause,
            native_throwable_sdk::CatchMembership::NumberFormat) => {
            let mut constant = Vec::new();
            if negative { constant.push(b'-' as u16); }
            constant.extend_from_slice(&input[index..]);
            parse_int_radix(Some(&constant), radix)
        },
        Err(cause) => Err(cause),
    }
}
/// Original Integer.decode API primitive readout; no boxed value crosses ABI.
/// # Safety
/// Present input is live for length UTF-16 units; output is written on success.
// API: M:java.lang.Integer#decode(String)
#[no_mangle]
pub unsafe extern "C" fn native_integer_decode_sdk(input: *const u16, length: usize,
    present: bool, output: *mut i32) -> *mut std::ffi::c_void {
    let input = if !present { None } else if length == 0 { Some(&[][..]) }
        else { Some(std::slice::from_raw_parts(input, length)) };
    match decode(input) {
        Ok(value) => { output.write(value); std::ptr::null_mut() },
        Err(cause) => cause.into_owned_handle(),
    }
}

/// Public SDK call to this same Integer.parseInt, not a copied parser in APP.
/// # Safety
/// If present, input is live for length UTF-16 units (zero length may use null).
/// Output is writable i32 storage. Returned non-null failure is uniquely owned.
// API: M:java.lang.Integer#parseInt(String)
#[no_mangle]
pub unsafe extern "C" fn native_integer_parse_int_sdk(input: *const u16, length: usize,
    present: bool, output: *mut i32) -> *mut std::ffi::c_void {
    let input = if !present { None } else if length == 0 { Some(&[][..]) }
        else { Some(std::slice::from_raw_parts(input, length)) };
    match parse_int(input) {
        Ok(value) => { output.write(value); std::ptr::null_mut() }
        Err(error) => error.into_owned_handle(),
    }
}

/// Integer.parseInt(String,int), preserving its original null/radix checks
/// before the shared Character.digit/negative-accumulation algorithm.
pub fn parse_int_radix(input: Option<&[u16]>, radix: i32)
    -> Result<i32, native_handler_runtime::CallbackFailure> {
    let message: Vec<u16> = match input {
        None => "s == null".to_utf16_vec(),
        Some(_) if radix < 2 => format!("radix {radix} less than Character.MIN_RADIX")
            .to_utf16_vec(),
        Some(_) if radix > 36 => format!("radix {radix} greater than Character.MAX_RADIX")
            .to_utf16_vec(),
        Some(input) => {
            if let Some(value) = native_decimal_parse::i32_radix_from_utf16(input, radix) {
                return Ok(value);
            }
            // Original NumberFormatException.forInputString(s, radix); keep all
            // UTF-16 units, including unpaired surrogates, in the actual message.
            let mut message: Vec<u16> = "For input string: \"".to_utf16_vec();
            message.extend_from_slice(input);
            message.push('"' as u16);
            if radix != 10 { message.extend(format!(" under radix {radix}").encode_utf16()); }
            message
        }
    };
    let error = unsafe { native_throwable_sdk_owner::native_number_format_exception_sdk_new_message(
        message.as_ptr(), message.len()) };
    Err(unsafe { native_throwable_sdk::constructor_failure(error) })
}

/// Public Integer.parseInt(String,int) SDK, transferring the same owned error.
/// # Safety
/// If present, input is live for length UTF-16 units (zero length may use null).
/// Output is writable i32 storage; a returned non-null failure is uniquely owned.
// API: M:java.lang.Integer#parseInt(String,int)
#[no_mangle]
pub unsafe extern "C" fn native_integer_parse_int_radix_sdk(input: *const u16,
    length: usize, present: bool, radix: i32, output: *mut i32) -> *mut std::ffi::c_void {
    let input = if !present { None } else if length == 0 { Some(&[][..]) }
        else { Some(std::slice::from_raw_parts(input, length)) };
    match parse_int_radix(input, radix) {
        Ok(value) => { output.write(value); std::ptr::null_mut() }
        Err(error) => error.into_owned_handle(),
    }
}

static INTEGER_REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();
