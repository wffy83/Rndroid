// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/os/SystemProperties.java
// Copyright (C) 2006 The Android Open Source Project

//! frameworks/base/core/java/android/os/SystemProperties.java (value/native members).
//! All mutable callback state stays in the same Framework owner in callback_owner.rs.
//! TRACK_KEY_ACCESS is the original compile-time false. sRoReads stays null and
//! onKeyAccess's unreachable tracking branch generates no Native map/VM objects.

#[cfg(native_core_oj_image)]
use crate::native_core_oj;
#[cfg(all(target_os = "android", not(native_core_oj_image)))]
use native_framework::native_core_oj;
#[cfg(not(native_framework_libcore))]
extern crate self as native_system_properties_values_owner;

#[cfg(target_os = "android")]
use native_core_oj::native_core_libart;
#[cfg(native_framework_libcore)]
use crate::native_system_properties_write;
use native_handler_runtime::CallbackFailure as Failure;
use native_utf16::EncodeUtf16;
use std::{
    ffi::{c_char, c_void, CStr, CString},
    mem::MaybeUninit,
    ptr::NonNull,
};
extern "C" {
    fn __system_property_find(name: *const c_char) -> *const c_void;
    fn __system_property_read_callback(
        property: *const c_void,
        callback: unsafe extern "C" fn(*mut c_void, *const c_char, *const c_char, u32),
        cookie: *mut c_void,
    );
    fn native_system_properties_parse_int(value: *const c_char, fallback: i32) -> i32;
    fn native_system_properties_parse_long(value: *const c_char, fallback: i64) -> i64;
    fn native_system_properties_parse_bool(value: *const c_char, fallback: bool) -> bool;
    fn native_system_properties_write(key: *const c_char, value: *const c_char) -> bool;
    fn native_platform_string_encoded_length(input: *const u16, length: usize) -> usize;
    fn native_platform_string_encode(
        input: *const u16,
        length: usize,
        output: *mut c_char,
    ) -> usize;
    fn native_charset_utils_utf8_length(input: *const u16, length: usize) -> usize;
}
/// Original static utility class; its constructor remains private.
pub struct SystemProperties {
    _private: (),
}
impl SystemProperties {
    /// Original historical reflection constant; no Native key length limit is invented.
    pub const PROP_NAME_MAX: i32 = i32::MAX;
    /// Original preflight limit in standard UTF-8 bytes, not UTF-16 units.
    pub const PROP_VALUE_MAX: usize = 91;
    /// Original get(String), with an empty default.
    pub fn get(key: Option<&[u16]>) -> Result<Vec<u16>, Failure> {
        Self::get_with_default(key, None)
    }
    /// Original nonempty value selection; null and empty defaults remain distinct inputs.
    pub fn get_with_default(
        key: Option<&[u16]>,
        fallback: Option<&[u16]>,
    ) -> Result<Vec<u16>, Failure> {
        let Some(property) = Self::find(key)? else {
            return copy_units(fallback.unwrap_or(&[]));
        };
        property.read(|value| {
            if value.is_empty() {
                copy_units(fallback.unwrap_or(&[]))
            } else {
                decode(value)
            }
        })
    }
    /// Original libbase ParseInt<int32_t> over bytes, not a Java decimal parser.
    pub fn get_int(key: Option<&[u16]>, fallback: i32) -> Result<i32, Failure> {
        Ok(Self::find(key)?.map_or(fallback, |property| property.get_int(fallback)))
    }
    /// Original libbase ParseInt<int64_t>.
    pub fn get_long(key: Option<&[u16]>, fallback: i64) -> Result<i64, Failure> {
        Ok(Self::find(key)?.map_or(fallback, |property| property.get_long(fallback)))
    }
    /// Original case-sensitive ParseBool and default handling.
    pub fn get_boolean(key: Option<&[u16]>, fallback: bool) -> Result<bool, Failure> {
        Ok(Self::find(key)?.map_or(fallback, |property| property.get_boolean(fallback)))
    }
    /// Original find retains a stable property-area location, not a cached value.
    pub fn find(key: Option<&[u16]>) -> Result<Option<Handle>, Failure> {
        let key = encode_key(key)?;
        Ok(NonNull::new(unsafe { __system_property_find(key.as_ptr()) }.cast_mut()).map(Handle))
    }
    /// Original nullable-value set, with standard UTF-8 length preflight followed by
    /// the distinct GetStringUTFChars platform encoding at the native boundary.
    pub fn set(key: Option<&[u16]>, value: Option<&[u16]>) -> Result<(), Failure> {
        let key = key.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if let Some(value) = value {
            if !key.starts_with(&[114, 111, 46])
                && unsafe { native_charset_utils_utf8_length(value.as_ptr(), value.len()) }
                    > Self::PROP_VALUE_MAX
            {
                let mut message = "value of system property '".to_utf16_vec();
                message.extend_from_slice(key);
                message.extend("' is longer than 91 bytes: ".encode_utf16());
                message.extend_from_slice(value);
                return Err(native_throwable_sdk::illegal_argument_message(Some(
                    &message,
                )));
            }
        }
        let key = encode(key)?;
        let value = value.map(encode).transpose()?;
        if unsafe {
            native_system_properties_write(
                key.as_ptr(),
                value.as_ref().map_or(c"".as_ptr(), |v| v.as_ptr()),
            )
        } {
            Ok(())
        } else {
            Err(native_throwable_sdk::runtime_exception_message(Some(
                &"failed to set system property (check logcat for reason)".to_utf16_vec(),
            )))
        }
    }
    /// Rust literal convenience in the same owner, for paired platform callers.
    pub fn set_str(key: &str, value: &str) -> Result<(), native_system_properties_write::Error> {
        Self::set(Some(&key.to_utf16_vec()), Some(&value.to_utf16_vec()))
            .map_err(native_system_properties_write::Error::from_failure)
    }
    /// Same original setter for the cache's decimal nonce; it does not bypass preflight.
    pub fn set_nonce(key: &CStr, value: i64) -> Result<(), native_system_properties_write::Error> {
        let key = key.to_str().map_err(|error| {
            native_system_properties_write::Error::from_failure(Failure::new(error))
        })?;
        Self::set_str(key, &value.to_string())
    }

}
/// property / non-owning stable Bionic handle / original property-area location /
/// process exit (Bionic owns its storage; there is no deletion or caller release).
#[derive(Clone, Copy)]
pub struct Handle(NonNull<c_void>);
// Bionic property locations do not move; read_callback implements the native serial protocol.
unsafe impl Send for Handle {}
unsafe impl Sync for Handle {}
impl Handle {
    /// Original native_get(handle), including an empty stored value.
    pub fn get(&self) -> Result<Vec<u16>, Failure> {
        self.read(decode)
    }
    /// Original handle integral read has no key lookup, UTF-16 conversion or temporary String.
    pub fn get_int(&self, fallback: i32) -> i32 {
        self.read(|v| unsafe { native_system_properties_parse_int(v.as_ptr(), fallback) })
    }
    /// Original long handle read.
    pub fn get_long(&self, fallback: i64) -> i64 {
        self.read(|v| unsafe { native_system_properties_parse_long(v.as_ptr(), fallback) })
    }
    /// Original boolean handle read.
    pub fn get_boolean(&self, fallback: bool) -> bool {
        self.read(|v| unsafe { native_system_properties_parse_bool(v.as_ptr(), fallback) })
    }
    fn read<T, F: FnOnce(&CStr) -> T>(&self, operation: F) -> T {
        // operation / synchronous loan / original ReadProperty functor / read_callback return.
        struct Cookie<F, T> {
            operation: Option<F>,
            result: MaybeUninit<T>,
        }
        // ABI-INTEROP: ReadProperty
        unsafe extern "C" fn receive<T, F: FnOnce(&CStr) -> T>(
            cookie: *mut c_void,
            _name: *const c_char,
            value: *const c_char,
            _serial: u32,
        ) {
            let cookie = &mut *cookie.cast::<Cookie<F, T>>();
            let operation = cookie
                .operation
                .take()
                .expect("Bionic read_callback invokes its synchronous functor exactly once");
            cookie.result.write(operation(CStr::from_ptr(value)));
        }
        let mut cookie = Cookie {
            operation: Some(operation),
            result: MaybeUninit::<T>::uninit(),
        };
        // SAFETY: find issued this stable prop_info; Bionic always calls once synchronously.
        unsafe {
            __system_property_read_callback(
                self.0.as_ptr(),
                receive::<T, F>,
                (&mut cookie as *mut Cookie<F, T>).cast(),
            );
            cookie.result.assume_init()
        }
    }
}
fn decode(value: &CStr) -> Result<Vec<u16>, Failure> {
    native_core_libart::native_string_factory_owner::from_platform_c_str(value)
}
/// Copies the original UTF-16 units using the Android allocation failure.
pub fn copy_units(value: &[u16]) -> Result<Vec<u16>, Failure> {
    let mut output = Vec::new();
    output
        .try_reserve_exact(value.len())
        .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
    output.extend_from_slice(value);
    Ok(output)
}
fn encode_key(key: Option<&[u16]>) -> Result<CString, Failure> {
    encode(key.ok_or_else(native_throwable_sdk::null_pointer_failure)?)
}
fn encode(input: &[u16]) -> Result<CString, Failure> {
    let length = unsafe { native_platform_string_encoded_length(input.as_ptr(), input.len()) };
    let capacity = length
        .checked_add(1)
        .ok_or_else(native_throwable_sdk::out_of_memory_failure)?;
    let mut output = Vec::new();
    output
        .try_reserve_exact(capacity)
        .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
    output.resize(capacity, 0);
    let used = unsafe {
        native_platform_string_encode(input.as_ptr(), input.len(), output.as_mut_ptr().cast())
    };
    debug_assert_eq!(used, length);
    // The platform codec encodes U+0000 as C0 80 and appends one terminating NUL.
    Ok(unsafe { CString::from_vec_with_nul_unchecked(output) })
}
