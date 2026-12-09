// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original java.lang.String operations in the CoreOj product. The default
//! byte-array constructor remains with Android's CoreLibart StringFactory.


#[cfg(native_core_oj_image)]
use crate::native_core_oj as core_oj_root;
#[cfg(not(native_core_oj_image))]
use crate as core_oj_root;
#[cfg(native_core_oj_image)]
use core_oj_root::native_core_libart;
#[cfg(all(target_os = "android", not(native_core_oj_image)))]
use native_core_oj::native_core_libart;
#[cfg(not(native_core_oj_image))]
extern crate self as native_java_lang_string;

use native_core_libart::native_charset_utils;
use native_handler_runtime::CallbackFailure;
pub mod value;
use std::ffi::c_void;
/// Native String content hash over UTF-16 code units, independent of instance identity.
pub fn value_hash_code(units:&[u16])->i32 {
    units.iter().fold(0i32,|hash,unit|hash.wrapping_mul(31).wrapping_add(i32::from(*unit)))
}

/// Original nonnull String.compareTo value operation (ART String::CompareTo).
/// The first unequal UTF-16 code units determine their exact arithmetic
/// difference; equal prefixes use the original signed String-length difference.
/// Both loans are immutable original String values, of at most i32::MAX units.
pub fn compare_to(left: &[u16], right: &[u16]) -> i32 {
    let length_difference = (left.len() as i32).wrapping_sub(right.len() as i32);
    for (&left, &right) in left.iter().zip(right) {
        let difference = i32::from(left) - i32::from(right);
        if difference != 0 { return difference; }
    }
    length_difference
}

/// Original String.compareToIgnoreCase / CASE_INSENSITIVE_ORDER. Android 14
/// compares UTF-16 chars, uppercases first, then lowercases those upper chars;
/// it does not perform locale collation, full case folding or code-point iteration.
pub fn compare_to_ignore_case(left: &[u16], right: &[u16]) -> i32 {
    for (&left, &right) in left.iter().zip(right) {
        if left == right { continue; }
        let left = crate::native_character_client::upper_char(left);
        let right = crate::native_character_client::upper_char(right);
        if left == right { continue; }
        let left = crate::native_character_client::lower_char(left);
        let right = crate::native_character_client::lower_char(right);
        if left != right { return i32::from(left) - i32::from(right); }
    }
    (left.len() as i32).wrapping_sub(right.len() as i32)
}

/// Original String.split(regex, 0) selected literal path. UTF-16 values and
/// trailing-empty semantics are supplied by the one original Pattern owner.
/// A non-fast expression is not treated as a literal or an empty result.
pub fn split_zero(input: &[u16], regex: &[u16]) -> Result<Vec<Vec<u16>>, CallbackFailure> {
    core_oj_root::native_regex_sdk_owner::fast_split(regex, input, 0)?.ok_or_else(|| CallbackFailure::new(
        std::io::Error::new(std::io::ErrorKind::Unsupported,
            "String.split non-fast Pattern path is unpaired")))
}

/// Original immutable String.hashCode over its retained UTF-16 value.
/// # Safety
/// Non-null input is a readable length-unit String value loan.
// API: M:java.lang.Object#hashCode()
#[no_mangle]
pub unsafe extern "C" fn native_string_sdk_hash_code(units:*const u16,length:usize)->i32{
    let units=if length==0{&[][..]}else{std::slice::from_raw_parts(units,length)};
    value_hash_code(units)
}

/// Copies the current char-array value into immutable native UTF-16 data.
/// # Safety
/// A present array is readable for length units until return. Output is aligned,
/// exclusively writable storage for one typed owning UTF-16 view, written only
/// on success. No Java object, class row or identity slot is constructed.
// API: C:java.lang.String#<init>(char[])
#[no_mangle]
pub unsafe extern "C" fn native_string_sdk_from_chars(units:*const u16,length:usize,
    present:bool,output:*mut native_java_lang_string_sdk::Utf16String)->*mut c_void{
    // StringFactory.newStringFromChars(char[]) evaluates data.length first.
    if !present{
        let message:Vec<u16>="Attempt to get length of null array".encode_utf16().collect();
        return native_throwable_sdk::null_pointer_message(Some(&message)).into_owned_handle();
    }
    let mut copy=Vec::new();
    if copy.try_reserve_exact(length).is_err(){
        return native_throwable_sdk::out_of_memory_failure().into_owned_handle();
    }
    if length!=0{copy.extend_from_slice(std::slice::from_raw_parts(units,length));}
    output.write(value::into_sdk(std::sync::Arc::new(copy)));
    std::ptr::null_mut()
}

const _: native_java_lang_string_sdk::FromCharsApi = native_string_sdk_from_chars;

/// String.getBytes(StandardCharsets.UTF_8), the selected non-null Charset
/// operand. CharsetUtils retains its original allocation/OOME and calls the
/// existing shared platform-string codec, not an APP or second UTF-8 encoder.
/// # Safety
/// Present String units and synchronous byte receiver remain live throughout.
// API: M:java.lang.String#getBytes(java.nio.charset.Charset)
#[no_mangle]
pub unsafe extern "C" fn native_string_sdk_get_bytes_utf8(units:*const u16,length:usize,
    present:bool,context:*mut c_void,receive:unsafe extern "C" fn(*mut c_void,*const u8,usize)->*mut c_void)
    ->*mut c_void{
    if !present{return native_throwable_sdk::null_pointer_failure().into_owned_handle();}
    let units=if length==0{&[][..]}else{std::slice::from_raw_parts(units,length)};
    match get_bytes_utf8(units){
        Ok(bytes)=>receive(context,bytes.as_ptr(),bytes.len()),
        Err(original)=>original.into_owned_handle(),
    }
}

/// Original nonnull String.getBytes(StandardCharsets.UTF_8) value operation.
/// The same CoreLibart producer owns encoding and the same original failure;
/// this direct platform entry does not copy a codec or reconstruct a Throwable.
pub fn get_bytes_utf8(units: &[u16]) -> Result<Vec<u8>, CallbackFailure> {
    native_charset_utils::to_utf8_bytes(units).map_err(|original| {
        let cause = original.into_cause();
        // Transfer this same Core producer's owned cause/readout together.
        unsafe { CallbackFailure::from_uncaught(native_thread_abi::UncaughtFailure {
            error: native_thread_abi::Failure {
                payload: cause.context, destroy: cause.release, describe: cause.describe,
            },
            thread_death: cause.readout.operations.thread_death,
            print_stack: cause.print_stack,
            readout: cause.readout,
        }) }
    })
}

/// Original String.getBytes(String) charset path used by the Expat external
/// entity wrappers. Charset lookup/cache and the converter remain in CoreOj;
/// this does not clone an encoder into CoreLibart or add a provider mechanism.
pub fn get_bytes_named(units: &[u16], name: &[u16]) -> Result<Vec<u8>, CallbackFailure> {
    use crate::native_charset_encoder::{input_charset_name, ConversionError, Encoder};
    fn failure(error: crate::native_charset_encoder::Error) -> CallbackFailure {
        let readout = error.readout();
        let original = error.into_original();
        unsafe { CallbackFailure::from_uncaught(native_thread_abi::UncaughtFailure {
            error: native_thread_abi::Failure { payload: original.payload,
                destroy: original.destroy, describe: original.describe },
            thread_death: readout.operations.thread_death,
            print_stack: None, readout,
        }) }
    }
    let selected = match input_charset_name(name) {
        Ok(Some(name)) => Ok(name),
        Ok(None) => Err(native_throwable_sdk::illegal_argument_declared_message(
            "java.nio.charset.UnsupportedCharsetException", Some(name))),
        Err(error) => Err(failure(error.into_error())),
    };
    let selected = match selected {
        Ok(selected) => selected,
        Err(cause) => {
            if !native_throwable_sdk::is_exception(&cause) { return Err(cause); }
            let retained = native_throwable_sdk::retained_cause(&cause)
                .expect("same constructed Charset lookup failure");
            return Err(unsafe { native_throwable_sdk::constructor_failure(
                crate::native_throwable_sdk_owner::io_subclass_message_cause(
                    "java.io.UnsupportedEncodingException", Some(name), retained)) });
        }
    };
    let mut encoder = Encoder::new(&selected).map_err(failure)?;
    let length = i32::try_from(units.len()).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
    let mut position = 0;
    unsafe { encoder.encode_all(units.as_ptr(), length, &mut position) }.map_err(|error| match error {
        ConversionError::Allocation(_) => native_throwable_sdk::out_of_memory_failure(),
        ConversionError::NegativeCapacity(capacity) => native_throwable_sdk::illegal_argument_message(
            Some(&format!("Negative capacity: {capacity}").encode_utf16().collect::<Vec<_>>())),
        ConversionError::Throwable(error) => failure(error),
        // This encoder's REPLACE/REPLACE loop always consumes malformed and
        // unmappable input; only REPORT can return a Coder failure. No Java
        // ThreadLocalCoders object/cache is necessary for immutable wrappers.
        ConversionError::Coder(_) => unreachable!("REPLACE encoder cannot report a coding error"),
    })
}
